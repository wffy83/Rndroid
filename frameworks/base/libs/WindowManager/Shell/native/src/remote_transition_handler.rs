// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shell's original filter registration and its remote Binder lifetime.
use crate::sorted_map::TransitionMap;
use crate::{handler_executor::{HandlerExecutor, Runnable}, transition_class::ClassFields,
    transitions::{TransitionFinish, TransitionHandler}};
use binder::SpIBinder;
use native_application_abi::SourceBinding;
use native_binder_death::BinderDeathRecipient;
use native_binder_failure_sdk::status_to_callback_failure;
use native_display_change_sdk::WindowContainerTransaction;
use native_handler_runtime::CallbackFailure;
use native_remote_transition_client::{RemoteTransition, TransitionFilter};
use native_surface_control_sdk::Transaction;
use native_transition_player_sdk::{remote_transition_playback::{completion_receiver, send_animation},
    TransitionInfo, TransitionRequestInfo};
use std::{sync::{Arc, Mutex, MutexGuard, PoisonError, Weak,
    atomic::{AtomicBool, Ordering}}};

struct Registration {
    peer: SpIBinder,
    filter: Option<TransitionFilter>,
    transition: RemoteTransition,
}

#[derive(Default)]
struct Fields {
    filters: Vec<Registration>,
    deaths: TransitionMap<BinderDeathRecipient>,
    requested: TransitionMap<RemoteTransition>,
    playing: TransitionMap<PlayingRemote>,
}

struct PlayingRemote {
    peer: SpIBinder,
    finish: Transaction,
    callback: TransitionFinish,
}

/// Same Shell-owned remote handler. Binder threads hand death back to its
/// original main executor, where filter mutations are serialized.
pub struct RemoteTransitionHandler {
    executor: Arc<HandlerExecutor>,
    fields: Mutex<Fields>,
    source: SourceBinding,
    classes: Arc<ClassFields>,
    same: Weak<Self>,
}

impl RemoteTransitionHandler {
    /// Keep the actual Shell Executor and code source for registrations.
    pub fn new(executor: Arc<HandlerExecutor>, source: SourceBinding, classes: Arc<ClassFields>) -> Arc<Self> {
        Arc::new_cyclic(|same| Self { executor, fields: Mutex::new(Fields::default()), source,
            classes, same: same.clone() })
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Append the filter after linking the underlying Binder to death.
    pub fn add_filtered(self: &Arc<Self>, filter: Option<TransitionFilter>, transition: RemoteTransition)
        -> Result<(), CallbackFailure> {
        let peer = transition.as_binder()?;
        self.handle_death(&peer)?;
        self.fields().filters.push(Registration { peer, filter, transition });
        Ok(())
    }

    /// Original reverse registered-filter scan, when there is no explicit requested remote.
    pub fn match_transition(&self, info: &native_transition_player_sdk::TransitionInfo)
        -> Result<Option<RemoteTransition>, CallbackFailure> {
        let registrations = self.fields().filters.iter().map(|entry|
            (entry.filter.clone(), entry.transition.clone())).collect::<Vec<_>>();
        for (filter, transition) in registrations.into_iter().rev() {
            let filter = filter.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if info.matches_filter(&filter)? {
                return Ok(Some(transition));
            }
        }
        Ok(None)
    }

    /// Remove every filter that references the same remote Binder.
    pub fn remove_filtered(&self, transition: &RemoteTransition) -> Result<(), CallbackFailure> {
        let peer = transition.as_binder()?;
        if self.remove_filters(&peer) {
            self.unhandle_death(&peer)?;
        }
        Ok(())
    }

    fn remove_filters(&self, peer: &SpIBinder) -> bool {
        let retired = {
            let mut fields = self.fields();
            let mut retired = Vec::new();
            for index in (0..fields.filters.len()).rev() {
                if fields.filters[index].peer == *peer {
                    retired.push(fields.filters.remove(index));
                }
            }
            retired
        };
        !retired.is_empty()
    }

    fn handle_death(&self, peer: &SpIBinder) -> Result<(), CallbackFailure> {
        let mut fields = self.fields();
        if fields.deaths.contains_key(peer) {
            return Ok(());
        }
        let owner = self.same.clone();
        let recipient = BinderDeathRecipient::new_fallible(move |dead| {
            let (Some(owner), Some(dead)) = (owner.upgrade(), dead) else { return Ok(()); };
            let executor = owner.executor.clone();
            executor.execute(Runnable::new(move || owner.remote_died(&dead)))
        });
        // Keep the callback code mapped through Binder retirement. The callback
        // upgrades the same Shell owner only for the queued invocation.
        let code = Arc::new(self.source.weak_owner().clone());
        match recipient.link_rooted(peer, &code) {
            Ok(()) => {
                fields.deaths.insert(peer.clone(), recipient);
                Ok(())
            }
            Err(error) if error.is_remote_failure() => {
                native_log_output::error_nullable(native_log_output::SYSTEM,
                    Some(&"RemoteTransitionHandler".encode_utf16().collect::<Vec<_>>()),
                    Some(&"Failed to link to death".encode_utf16().collect::<Vec<_>>())).map(|_| ())
            }
            Err(error) => Err(status_to_callback_failure(error.original_link_exception_status())),
        }
    }

    fn unhandle_death(&self, peer: &SpIBinder) -> Result<(), CallbackFailure> {
        let mut fields = self.fields();
        if fields.filters.iter().any(|entry| entry.peer == *peer)
            || fields.playing.values().any(|playing| playing.peer == *peer) {
            return Ok(());
        }
        let Some(recipient) = fields.deaths.get(peer) else { return Ok(()); };
        recipient.unlink(peer).map_err(|error| status_to_callback_failure(error.unlink_exception_status()))?;
        let removed = fields.deaths.remove(peer);
        drop(fields);
        drop(removed);
        Ok(())
    }

    fn remote_died(&self, peer: &SpIBinder) -> Result<(), CallbackFailure> {
        self.remove_filters(peer);
        let (death, retired, active) = {
            let mut fields = self.fields();
            let death = fields.deaths.remove(peer);
            let tokens: Vec<_> = fields.playing.iter().filter_map(|(token, active)|
                (&active.peer == peer).then(|| token.clone())).collect();
            let mut retired = Vec::new();
            let mut active = Vec::new();
            for token in tokens {
                retired.extend(fields.requested.remove(&token));
                active.extend(fields.playing.remove(&token));
            }
            (death, retired, active)
        };
        drop(death);
        drop(retired);
        let mut result = Ok(());
        for active in active { result = result.and((active.callback)(None, None)); }
        result
    }

    fn complete(&self, token: &SpIBinder, wct: Option<WindowContainerTransaction>, surface: Option<Transaction>)
        -> Result<(), CallbackFailure> {
        let (requested, playing) = {
            let mut fields = self.fields();
            (fields.requested.remove(token), fields.playing.remove(token))
        };
        drop(requested);
        let Some(playing) = playing else { return Ok(()); };
        let unlinked = self.unhandle_death(&playing.peer);
        let merged = surface.as_ref().map_or(Ok(()), |surface| playing.finish.merge(surface));
        let completed = (playing.callback)(wct, None);
        unlinked.and(merged).and(completed)
    }

    fn includes_display_change(&self, info: &TransitionInfo) -> Result<bool, CallbackFailure> {
        const FLAG_IS_DISPLAY: i32 = 1 << 5;
        const CHANGE: i32 = 6;
        for index in 0..info.fields()?.change_count {
            let Some(change) = info.change(index)? else { continue; };
            if change.mode == CHANGE && change.flags & FLAG_IS_DISPLAY != 0 { return Ok(true); }
        }
        Ok(false)
    }
}

impl TransitionHandler for RemoteTransitionHandler {
    fn set_animation_scale(&self, _scale: f32) -> Result<(), CallbackFailure> {
        Ok(())
    }

    fn handle_request(&self, token: &SpIBinder, request: &TransitionRequestInfo)
        -> Result<Option<WindowContainerTransaction>, CallbackFailure> {
        let Some(remote) = request.fields()?.remote else { return Ok(None); };
        let wct = WindowContainerTransaction::new()?;
        let previous = self.fields().requested.insert(token.clone(), remote);
        drop(previous);
        Ok(Some(wct))
    }

    fn start_animation(&self, token: &SpIBinder, info: &TransitionInfo, start: &Transaction,
        finish: &Transaction, finished: TransitionFinish) -> Result<bool, CallbackFailure> {
        if !self.classes.rotation()? && self.includes_display_change(info)? {
            let retired = self.fields().requested.remove(token);
            drop(retired);
            return Ok(false);
        }
        let remote = self.fields().requested.get(token).cloned();
        // The explicitly requested Recents runner is paired here. Filtered producers also
        // require their own playable callbacks before they may accept a transition.
        let Some(remote) = remote else { return Ok(false); };
        let peer = remote.as_binder()?;
        let source = self.source.rooted().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let owner = self.same.clone();
        let completed_token = token.clone();
        let callback = completion_receiver(&source, move |wct, surface| {
            let Some(owner) = owner.upgrade() else { return Ok(()); };
            let executor = owner.executor.clone();
            let completed_token = completed_token.clone();
            executor.execute(Runnable::new(move || owner.complete(&completed_token, wct.clone(), surface.clone())))
        })?;
        self.handle_death(&peer)?;
        self.fields().playing.insert(token.clone(), PlayingRemote {
            peer: peer.clone(), finish: finish.clone(), callback: finished,
        });
        match send_animation(&peer, token, info, start, None, &callback) {
            Ok(()) => start.clear()?,
            Err(error) => {
                if !error.remote_exception {
                    self.consumed(token, true, None)?;
                    return Err(error.failure);
                }
                native_log_output::error_record(native_log_output::SYSTEM, "RemoteTransitionHandler",
                    "Error running remote transition");
                let owner = self.same.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let token = token.clone();
                self.executor.execute(Runnable::new(move || owner.complete(&token, None, None)))?;
            }
        }
        Ok(true)
    }

    fn merge_animation(&self, token: &SpIBinder, info: &TransitionInfo, start: &Transaction,
        playing: &SpIBinder, finished: TransitionFinish) -> Result<(), CallbackFailure> {
        let peer = self.fields().playing.get(playing).map(|playing| playing.peer.clone());
        let Some(peer) = peer else { return Ok(()); };
        let source = self.source.rooted().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let owner = self.same.clone();
        let target = playing.clone();
        let merged_start = start.clone();
        let delivered = AtomicBool::new(false);
        let callback = completion_receiver(&source, move |wct, _| {
            if delivered.swap(true, Ordering::AcqRel) { return Ok(()); }
            let Some(owner) = owner.upgrade() else { return Ok(()); };
            merged_start.clear()?;
            let executor = owner.executor.clone();
            let target = target.clone();
            let finished = finished.clone();
            executor.execute(Runnable::new(move || {
                if !owner.fields().requested.contains_key(&target) {
                    native_log_output::error_record(native_log_output::SYSTEM, "RemoteTransitionHandler",
                        "Merged transition finished after its mergeTarget");
                }
                finished(wct.clone(), None)
            }))
        })?;
        match send_animation(&peer, token, info, start, Some(playing), &callback) {
            Ok(()) => Ok(()),
            Err(error) if error.remote_exception => {
                native_log_output::error_record(native_log_output::SYSTEM, "RemoteTransitionHandler",
                    "Error attempting to merge remote transition");
                Ok(())
            }
            Err(error) => Err(error.failure),
        }
    }

    fn consumed(&self, token: &SpIBinder, _aborted: bool, _finish: Option<&Transaction>)
        -> Result<(), CallbackFailure> {
        let (requested, playing) = {
            let mut fields = self.fields();
            (fields.requested.remove(token), fields.playing.remove(token))
        };
        drop(requested);
        if let Some(playing) = playing { self.unhandle_death(&playing.peer)?; }
        Ok(())
    }
}

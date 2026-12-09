// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Keyguard's transition handler on the original Shell MAIN executor.
use crate::sorted_map::TransitionMap;
use crate::{
    handler_executor::{HandlerExecutor, Runnable},
    shell_init::ShellInit,
    transition_surfaces::{KEYGUARD_GOING_AWAY, KEYGUARD_VISIBILITY, OPEN, SLEEP, TO_FRONT},
    transitions::{TransitionFinish, TransitionHandler, Transitions},
};
use binder::SpIBinder;
use native_display_change_sdk::WindowContainerTransaction;
use native_handler_runtime::{CallbackFailure, Handler};
use native_surface_control_sdk::Transaction;
use native_transition_player_sdk::TransitionInfo;
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

const KEYGUARD_APPEARING: i32 = 1 << 11;
const KEYGUARD_OCCLUDING: i32 = 1 << 12;
const KEYGUARD_UNOCCLUDING: i32 = 1 << 13;
const ACTIVITY_TYPE_DREAM: i32 = 5;
const TAG: &str = "KeyguardTransition";

/// The original local IRemoteTransition call from Shell to the SystemUI Keyguard owner.
/// The caller and registrant are in one image. Rust dispatch retains the same
/// objects and avoids a Binder round trip for these in-process calls.
pub trait KeyguardTransitionPlayer: Send + Sync {
    /// Starts the selected original Keyguard runner on the supplied leashes.
    fn start_animation(
        &self,
        token: &SpIBinder,
        info: &TransitionInfo,
        start: &Transaction,
        finished: KeyguardTransitionFinished,
    ) -> Result<(), CallbackFailure>;

    /// Offers another transition or a cancellation signal to the running player.
    fn merge_animation(
        &self,
        token: &SpIBinder,
        info: &TransitionInfo,
        start: &Transaction,
        playing: &SpIBinder,
        finished: KeyguardTransitionFinished,
    ) -> Result<(), CallbackFailure>;
}

/// Same local completion, carrying optional WCT and SurfaceControl changes.
pub type KeyguardTransitionFinished =
    Arc<dyn Fn(Option<WindowContainerTransaction>, Option<Transaction>) -> Result<(), CallbackFailure>
        + Send + Sync>;

/// The four original KeyguardViewMediator registrations.
pub struct KeyguardPlayers {
    /// Unlocking or leaving Keyguard.
    pub exit: Arc<dyn KeyguardTransitionPlayer>,
    /// An activity starts above Keyguard.
    pub occlude: Arc<dyn KeyguardTransitionPlayer>,
    /// A Dream starts above Keyguard.
    pub occlude_by_dream: Arc<dyn KeyguardTransitionPlayer>,
    /// Keyguard becomes visible again after occlusion.
    pub unocclude: Arc<dyn KeyguardTransitionPlayer>,
}

struct StartedTransition {
    flags: i32,
    transaction: Transaction,
    player: Arc<dyn KeyguardTransitionPlayer>,
    finished: TransitionFinish,
}

#[derive(Default)]
struct Fields {
    started: TransitionMap<Arc<StartedTransition>>,
    players: Option<Arc<KeyguardPlayers>>,
    exit: Option<Arc<dyn KeyguardTransitionPlayer>>,
}

/// The reverse edge to Transitions is inward. Started transitions retain their
/// own finish transaction and runner until finish or consumption.
pub struct KeyguardTransitionHandler {
    same: Weak<Self>,
    transitions: Weak<Transitions>,
    _handler: Handler,
    executor: Arc<HandlerExecutor>,
    fields: Mutex<Fields>,
}

/// Same original inner interface. The reference WM component scopes its getter.
pub struct KeyguardTransitions {
    enclosing: Arc<KeyguardTransitionHandler>,
    _transitions: Arc<Transitions>,
}

impl KeyguardTransitions {
    /// The same enclosing handler retained by the interface.
    pub fn enclosing(&self) -> Arc<KeyguardTransitionHandler> {
        self.enclosing.clone()
    }

    /// Replaces the current runner set on the existing Shell MAIN.
    pub fn register(&self, players: KeyguardPlayers) -> Result<(), CallbackFailure> {
        let enclosure = self.enclosing.clone();
        let players = Arc::new(players);
        self.enclosing.executor.execute(Runnable::new(move || {
            let retired = {
                let mut fields = enclosure.fields();
                (fields.players.replace(players.clone()), fields.exit.take())
            };
            drop(retired);
            Ok(())
        }))
    }

    /// Registers the primary credential exit for the basic SystemUI validation
    /// profile. Occlusion still requires the corresponding original player.
    pub fn register_exit(&self, player: Arc<dyn KeyguardTransitionPlayer>) -> Result<(), CallbackFailure> {
        let enclosure = self.enclosing.clone();
        self.enclosing.executor.execute(Runnable::new(move || {
            let retired = enclosure.fields().exit.replace(player.clone());
            drop(retired);
            Ok(())
        }))
    }
}

impl KeyguardTransitionHandler {
    /// Constructs the handler and queues its registration in ShellInit.
    pub fn new(
        init: &Arc<ShellInit>,
        transitions: &Arc<Transitions>,
        handler: Handler,
        executor: Arc<HandlerExecutor>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new_cyclic(|same| Self {
            same: same.clone(),
            transitions: Arc::downgrade(transitions),
            _handler: handler,
            executor,
            fields: Mutex::new(Fields::default()),
        });
        let same = owner.clone();
        let player = transitions.clone();
        init.add_init_callback(
            Runnable::new(move || player.add_handler(same.clone(), "KeyguardTransitionHandler")),
            "KeyguardTransitionHandler",
        )?;
        Ok(owner)
    }

    /// Constructs the original outward instance for the reference component to scope.
    pub fn as_keyguard_transitions(self: &Arc<Self>) -> Result<Arc<KeyguardTransitions>, CallbackFailure> {
        let player = self.transitions.upgrade().ok_or_else(retired)?;
        Ok(Arc::new(KeyguardTransitions { enclosing: self.clone(), _transitions: player }))
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn player_for(
        &self, info: &TransitionInfo, flags: i32, change_count: usize,
    ) -> Result<Option<Arc<dyn KeyguardTransitionPlayer>>, CallbackFailure> {
        let (players, exit) = {
            let fields = self.fields();
            (fields.players.clone(), fields.exit.clone())
        };
        if flags & KEYGUARD_GOING_AWAY != 0 {
            if exit.is_some() { return Ok(exit); }
            return Ok(Some(players.ok_or_else(native_throwable_sdk::null_pointer_failure)?.exit.clone()));
        }
        if flags & KEYGUARD_OCCLUDING != 0 {
            let players = players.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for index in (0..change_count).rev() {
                let change = info.change(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if matches!(change.mode, OPEN | TO_FRONT)
                    && change.task.is_some_and(|task| task.activity_type() == ACTIVITY_TYPE_DREAM)
                {
                    return Ok(Some(players.occlude_by_dream.clone()));
                }
            }
            return Ok(Some(players.occlude.clone()));
        }
        if flags & KEYGUARD_UNOCCLUDING != 0 {
            return Ok(Some(players.ok_or_else(native_throwable_sdk::null_pointer_failure)?.unocclude.clone()));
        }
        native_log_output::info_record(native_log_output::MAIN, TAG,
            &format!("Refused to play keyguard transition with flags {flags:#x}"));
        Ok(None)
    }

    fn finish_immediately(
        &self, token: &SpIBinder, playing: &StartedTransition,
    ) -> Result<(), CallbackFailure> {
        // A fresh Binder and an empty SLEEP info are the original signal to the
        // local runner. Neither is ever registered as an actual WM transition.
        let cancel = native_binder_constructor_sdk::new_plain_token()?;
        let info = TransitionInfo::new(SLEEP, 0);
        let transaction = Transaction::new()?;
        playing.player.merge_animation(
            &cancel, &info, &transaction, token, Arc::new(|_, _| Ok(())),
        )
    }
}

impl TransitionHandler for KeyguardTransitionHandler {
    fn set_animation_scale(&self, _scale: f32) -> Result<(), CallbackFailure> { Ok(()) }

    fn start_animation(
        &self, token: &SpIBinder, info: &TransitionInfo, start: &Transaction,
        finish: &Transaction, finished: TransitionFinish,
    ) -> Result<bool, CallbackFailure> {
        let fields = info.fields()?;
        if fields.flags & KEYGUARD_VISIBILITY == 0 {
            return Ok(false);
        }
        let Some(player) = self.player_for(info, fields.flags, fields.change_count)? else {
            return Ok(false);
        };
        let entry = Arc::new(StartedTransition {
            flags: fields.flags,
            transaction: finish.clone(),
            player: player.clone(),
            finished,
        });
        let accepted = Arc::downgrade(&entry);
        let replaced = self.fields().started.insert(token.clone(), entry);
        drop(replaced);

        let owner = self.same.clone();
        let finished_token = token.clone();
        let completion: KeyguardTransitionFinished = Arc::new(move |wct, transaction| {
            let (Some(owner), Some(accepted)) = (owner.upgrade(), accepted.upgrade()) else {
                // Shell already consumed the transition and released its result.
                return Ok(());
            };
            let token = finished_token.clone();
            let handler = owner.clone();
            owner.executor.execute_delayed(Runnable::new(move || {
                let retired = {
                    let mut fields = handler.fields();
                    if !fields.started.get(&token).is_some_and(|entry| Arc::ptr_eq(entry, &accepted)) {
                        return Ok(());
                    }
                    fields.started.remove(&token)
                };
                let merged = transaction.as_ref().map_or(Ok(()), |transaction|
                    accepted.transaction.merge(transaction));
                drop(retired);
                merged.and((accepted.finished)(wct.clone(), None))
            }), 0)
        });
        if let Err(failure) = player.start_animation(token, info, start, completion) {
            let retired = self.fields().started.remove(token);
            drop(retired);
            return Err(failure);
        }
        start.clear()?;
        Ok(true)
    }

    fn merge_animation(
        &self, token: &SpIBinder, info: &TransitionInfo, start: &Transaction,
        playing_token: &SpIBinder, finished: TransitionFinish,
    ) -> Result<(), CallbackFailure> {
        let playing = self.fields().started.get(playing_token).cloned();
        let Some(playing) = playing else {
            native_log_output::error_record(native_log_output::MAIN, TAG, "unknown keyguard transition");
            return Ok(());
        };
        let fields = info.fields()?;
        if fields.flags & KEYGUARD_APPEARING != 0 && playing.flags & KEYGUARD_GOING_AWAY != 0 {
            playing.transaction.merge(start)?;
            playing.player.merge_animation(token, info, start, playing_token, Arc::new(|_, _| Ok(())))?;
            return finished(None, None);
        }
        if fields.transition_type != SLEEP && fields.flags & KEYGUARD_VISIBILITY != 0 {
            self.finish_immediately(playing_token, &playing)?;
        }
        Ok(())
    }

    fn consumed(&self, token: &SpIBinder, _aborted: bool, _finish: Option<&Transaction>)
        -> Result<(), CallbackFailure> {
        let playing = self.fields().started.remove(token);
        if let Some(playing) = playing { self.finish_immediately(token, &playing)?; }
        Ok(())
    }
}

fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::NotConnected, "KeyguardTransitionHandler original enclosing graph retired"))
}

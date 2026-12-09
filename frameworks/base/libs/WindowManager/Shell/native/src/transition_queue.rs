// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Transitions records, ready tracks and commit/finish sequencing on Shell MAIN.

use super::{
    lock, TransitionFinish, TransitionHandler, Transitions,
    TransitionObserver, WindowContainerTransaction, WindowOrganizer,
};
use crate::{handler_executor::Runnable, transition_surfaces as surfaces};
use binder::SpIBinder;
use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::Transaction;
use native_throwable_sdk::null_pointer_failure;
use native_transition_player_sdk::{TransitionInfo, TransitionRequestInfo};
use std::{collections::VecDeque, sync::{Arc, Mutex}};

type Result<T> = std::result::Result<T, CallbackFailure>;

struct Pending {
    token: Option<SpIBinder>,
    handler: Option<Arc<dyn TransitionHandler>>,
}

struct Playback {
    handler: Option<Arc<dyn TransitionHandler>>,
    aborted: bool,
    merged: Vec<Arc<Active>>,
}

struct Active {
    token: SpIBinder,
    info: TransitionInfo,
    start: Option<Transaction>,
    finish: Option<Transaction>,
    track: usize,
    playback: Mutex<Playback>,
}

#[derive(Default)]
struct Track {
    playing: Option<Arc<Active>>,
    ready: VecDeque<Arc<Active>>,
}
impl Track {
    fn is_idle(&self) -> bool {
        self.playing.is_none() && self.ready.is_empty()
    }
}

#[derive(Default)]
pub(super) struct Queues {
    pending: Vec<Pending>,
    ready_during_sync: VecDeque<Arc<Active>>,
    tracks: Vec<Track>,
    run_when_idle: Vec<Arc<Runnable>>,
}

impl Queues {
    fn tracks_idle(&self) -> bool {
        self.tracks.iter().all(Track::is_idle)
    }

    fn contains(&self, token: &SpIBinder) -> bool {
        self.pending.iter().any(|item| item.token.as_ref() == Some(token))
            || self.ready_during_sync.iter().any(|item| item.token == *token)
            || self.tracks.iter().any(|track| {
                track.ready.iter().any(|item| item.token == *token)
                    || track.playing.as_ref().is_some_and(|item| {
                        item.token == *token || lock(&item.playback).merged.iter().any(|item| item.token == *token)
                    })
            })
    }
}

enum Work {
    Play(Arc<Active>),
    OfferMerge { playing: Arc<Active>, next: Arc<Active> },
    Drain,
    Wait,
}

#[derive(Default)]
pub(super) struct SleepHandler { pending: Mutex<Vec<SpIBinder>> }

impl SleepHandler {
    fn remove(&self, token: &SpIBinder) {
        let mut pending = lock(&self.pending);
        if let Some(index) = pending.iter().position(|entry| entry == token) {
            pending.remove(index);
        }
    }
}

impl TransitionHandler for SleepHandler {
    fn set_animation_scale(&self, _scale: f32) -> Result<()> { Ok(()) }

    fn handle_request(&self, token: &SpIBinder, _request: &TransitionRequestInfo)
        -> Result<Option<WindowContainerTransaction>> {
        lock(&self.pending).push(token.clone());
        Ok(Some(WindowContainerTransaction::new()?))
    }

    fn start_animation(&self, token: &SpIBinder, _info: &TransitionInfo, start: &Transaction,
        _finish: &Transaction, finished: TransitionFinish) -> Result<bool> {
        self.remove(token);
        start.apply()?;
        finished(None, None)?;
        Ok(true)
    }

    fn consumed(&self, token: &SpIBinder, _aborted: bool, _finish: Option<&Transaction>) -> Result<()> {
        self.remove(token);
        Ok(())
    }
}

impl Transitions {
    /// Original direct Shell start. Keep the pending record even on the real null result.
    pub fn start_transition(&self, transition_type: i32, wct: &WindowContainerTransaction,
        handler: Option<Arc<dyn TransitionHandler>>,
    ) -> Result<Option<SpIBinder>> {
        let token = WindowOrganizer::new().start_new_transition(transition_type, Some(wct))?;
        lock(&self.queues).pending.push(Pending { token: token.clone(), handler });
        Ok(token)
    }

    /// Runs on MAIN after the last pending and active transition has finished.
    pub fn run_on_idle(&self, runnable: Arc<Runnable>) -> Result<()> {
        {
            let mut queues = lock(&self.queues);
            if !queues.pending.is_empty() || !queues.ready_during_sync.is_empty() || !queues.tracks_idle() {
                queues.run_when_idle.push(runnable);
                return Ok(());
            }
        }
        runnable.run()
    }

    pub(super) fn handle_player_request(&self, token: &SpIBinder, request: &TransitionRequestInfo) -> Result<()> {
        if lock(&self.queues).contains(token) {
            return Err(runtime("Transition already started"));
        }
        let request_fields = request.fields()?;
        let (handler, mut wct) = if request_fields.transition_type == surfaces::SLEEP {
            self.sleep.handle_request(token, request)?;
            (Some(self.sleep.clone() as Arc<dyn TransitionHandler>), None)
        } else {
            self.dispatch_request(token, request)?
        };
        if let Some(display) = request_fields.display_change.as_ref() {
            if display.start_rotation != display.end_rotation && request_fields.transition_type != surfaces::SLEEP {
                if wct.is_none() { wct = Some(WindowContainerTransaction::new()?); }
                self.display.on_display_rotate_requested(
                    wct.as_ref().ok_or_else(null_pointer_failure)?, display.display_id,
                    display.start_rotation, display.end_rotation,
                )?;
            }
        }
        if request_fields.transition_type == surfaces::KEYGUARD_OCCLUDE {
            if let Some(task) = request_fields.trigger_task {
                if task.windowing_mode() == 5 {
                    if wct.is_none() { wct = Some(WindowContainerTransaction::new()?); }
                    let wct = wct.as_ref().ok_or_else(null_pointer_failure)?;
                    let task = task.token();
                    wct.set_windowing_mode(&task, 1)?;
                    wct.set_bounds(&task, 0, 0, 0, 0)?;
                }
            }
        }
        if wct.as_ref().map(WindowContainerTransaction::is_empty).transpose()?.unwrap_or(false) {
            wct = None;
        }
        WindowOrganizer::new().start_transition(token, wct.as_ref())?;
        lock(&self.queues).pending.insert(0, Pending { token: Some(token.clone()), handler });
        Ok(())
    }

    fn dispatch_request(&self, token: &SpIBinder, request: &TransitionRequestInfo)
        -> Result<(Option<Arc<dyn TransitionHandler>>, Option<WindowContainerTransaction>)> {
        for handler in self.handlers().into_iter().rev() {
            if let Some(wct) = handler.handle_request(token, request)? {
                return Ok((Some(handler), Some(wct)));
            }
        }
        Ok((None, None))
    }

    pub(super) fn handle_player_ready(self: &Arc<Self>, token: SpIBinder, info: TransitionInfo,
        start: Option<Transaction>, finish: Option<Transaction>,
    ) -> Result<()> {
        info.set_unreleased_warning_site("Transitions.onTransitionReady")?;
        let pending = {
            let mut queues = lock(&self.queues);
            let index = queues.pending.iter().rposition(|entry| entry.token.as_ref() == Some(&token))
                .ok_or_else(|| illegal_state("Got transitionReady for non-pending transition"))?;
            if index > 0 {
                native_log_output::info(native_log_output::SYSTEM, "ShellTransitions",
                    &format!("Transition might be ready out-of-order {index}"));
            }
            queues.pending.remove(index)
        };
        let track = usize::try_from(info.fields()?.track).map_err(|_| native_throwable_sdk::index_out_of_bounds_failure())?;
        let active = Arc::new(Active { token, info, start, finish, track,
            playback: Mutex::new(Playback { handler: pending.handler, aborted: false, merged: Vec::new() }),
        });
        {
            let mut queues = lock(&self.queues);
            if !queues.ready_during_sync.is_empty() {
                queues.ready_during_sync.push_back(active);
                return Ok(());
            }
        }
        self.dispatch_ready(active)?;
        Ok(())
    }

    fn dispatch_ready(self: &Arc<Self>, active: Arc<Active>) -> Result<bool> {
        let fields = active.info.fields()?;
        if fields.transition_type == surfaces::SLEEP || fields.flags & surfaces::SYNC != 0 {
            let tracks = {
                let mut queues = lock(&self.queues);
                queues.ready_during_sync.push_front(active.clone());
                queues.tracks.iter().enumerate().filter_map(|(index, track)|
                    (!track.is_idle()).then_some(index)).collect::<Vec<_>>()
            };
            if !tracks.is_empty() {
                for track in tracks {
                    self.finish_for_sync(active.clone(), track, None)?;
                }
                return Ok(false);
            }
            let mut queues = lock(&self.queues);
            if let Some(index) = queues.ready_during_sync.iter().position(|entry| Arc::ptr_eq(entry, &active)) {
                queues.ready_during_sync.remove(index);
            }
        }
        {
            let mut queues = lock(&self.queues);
            if queues.tracks.len() <= active.track {
                let additional = active.track + 1 - queues.tracks.len();
                queues.tracks.try_reserve(additional).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                queues.tracks.resize_with(active.track + 1, Track::default);
            }
            queues.tracks[active.track].ready.push_back(active.clone());
        }
        for observer in self.observers() {
            observer.ready(&active.token, &active.info, active.start.as_ref(), active.finish.as_ref())?;
        }
        if fields.root_count == 0 && !handles_keyguard(fields.flags) {
            let _ = native_log_output::debug(native_log_output::SYSTEM, "ShellTransitions",
                &format!("Transition {} has no animation root ({} changes)", fields.debug_id, fields.change_count));
            self.abort(&active)?;
            return Ok(true);
        }
        let mut task_change = false;
        let mut starting_transfer = false;
        let mut all_occluded = fields.change_count > 0;
        for index in (0..fields.change_count).rev() {
            let change = surfaces::change(&active.info, index)?;
            task_change |= change.task.is_some();
            starting_transfer |= change.flags & surfaces::TRANSFER_STARTING != 0;
            all_occluded &= change.flags & surfaces::OCCLUDED != 0;
        }
        if (!task_change && starting_transfer && fields.change_count == 2)
            || (matches!(fields.transition_type, surfaces::TO_FRONT | surfaces::TO_BACK) && all_occluded) {
            self.abort(&active)?;
            return Ok(true);
        }

        let start = active.start.as_ref().ok_or_else(null_pointer_failure)?;
        let finish = active.finish.as_ref().ok_or_else(null_pointer_failure)?;
        surfaces::setup_start(&active.info, start, finish)?;
        if lock(&self.queues).tracks[active.track].ready.len() == 1 {
            self.process_track(active.track)?;
        }
        Ok(true)
    }

    fn process_track(self: &Arc<Self>, index: usize) -> Result<()> {
        let work = {
            let mut queues = lock(&self.queues);
            let playing = queues.tracks[index].playing.clone();
            let next = queues.tracks[index].ready.front().cloned();
            match (playing, next) {
                (None, None) if queues.tracks_idle() => Work::Drain,
                (_, None) => Work::Wait,
                (Some(playing), Some(next)) => Work::OfferMerge { playing, next },
                (None, Some(next)) => {
                    let track = &mut queues.tracks[index];
                    track.ready.pop_front();
                    track.playing = Some(next.clone());
                    Work::Play(next)
                }
            }
        };
        match work {
            Work::Wait => Ok(()),
            Work::Drain => self.drain_idle(),
            Work::Play(active) => {
                if lock(&active.playback).aborted {
                    if let Some(start) = &active.start { start.apply()?; }
                    return self.finish(&active, None, None);
                }
                self.play(&active)?;
                self.process_track(index)
            }
            Work::OfferMerge { playing, next } => {
                if lock(&next.playback).aborted {
                    return self.merged(&playing, &next);
                }
                let handler = lock(&playing.playback).handler.clone().ok_or_else(null_pointer_failure)?;
                let owner = self.clone();
                let target = playing.clone();
                let incoming = next.clone();
                handler.merge_animation(
                    &next.token, &next.info, next.start.as_ref().ok_or_else(null_pointer_failure)?,
                    &playing.token, Arc::new(move |_, _| owner.merged(&target, &incoming)),
                )
            }
        }
    }

    fn drain_idle(self: &Arc<Self>) -> Result<()> {
        loop {
            let next = lock(&self.queues).ready_during_sync.pop_front();
            let Some(next) = next else { break; };
            if !self.dispatch_ready(next)? { return Ok(()); }
        }
        let idle = {
            let mut queues = lock(&self.queues);
            if queues.pending.is_empty() && queues.tracks_idle() {
                std::mem::take(&mut queues.run_when_idle)
            } else {
                Vec::new()
            }
        };
        for callback in idle {
            callback.run()?;
        }
        Ok(())
    }

    fn play(self: &Arc<Self>, active: &Arc<Active>) -> Result<()> {
        for observer in self.observers() {
            observer.starting(&active.token)?;
        }
        let start = active.start.as_ref().ok_or_else(null_pointer_failure)?;
        let finish = active.finish.as_ref().ok_or_else(null_pointer_failure)?;
        surfaces::setup_hierarchy(&active.info, start)?;
        let preferred = lock(&active.playback).handler.clone();
        let owner = Arc::downgrade(self);
        let running = Arc::downgrade(active);
        let finished: TransitionFinish = Arc::new(move |wct, callback| {
            // The track owns the playing transition. A local animation runner
            // may retain this result until cancellation or process teardown.
            if let (Some(owner), Some(running)) = (owner.upgrade(), running.upgrade()) {
                owner.finish(&running, wct, callback)?;
            }
            Ok(())
        });
        if let Some(handler) = preferred.as_ref() {
            if handler.start_animation(&active.token, &active.info, start, finish, finished.clone())? {
                return Ok(());
            }
        }
        for handler in self.handlers().into_iter().rev() {
            if preferred.as_ref().is_some_and(|preferred| Arc::ptr_eq(preferred, &handler)) {
                continue;
            }
            if handler.start_animation(&active.token, &active.info, start, finish, finished.clone())? {
                lock(&active.playback).handler = Some(handler);
                return Ok(());
            }
        }
        Err(illegal_state("This shouldn't happen, maybe the default handler is broken."))
    }

    fn abort(self: &Arc<Self>, active: &Arc<Active>) -> Result<()> {
        let handler = {
            let mut fields = lock(&active.playback);
            fields.aborted = true;
            fields.handler.clone()
        };
        if let Some(handler) = handler {
            handler.consumed(&active.token, true, None)?;
        }
        active.info.release_animation_surfaces()?;
        if lock(&self.queues).tracks[active.track].ready.len() == 1 {
            self.process_track(active.track)?;
        }
        Ok(())
    }

    fn merged(self: &Arc<Self>, playing: &Arc<Active>, incoming: &Arc<Active>) -> Result<()> {
        if playing.track != incoming.track {
            return Err(illegal_state("Can't merge across tracks"));
        }
        {
            let mut queues = lock(&self.queues);
            let track = &mut queues.tracks[playing.track];
            let Some(index) = track.ready.iter().position(|active| Arc::ptr_eq(active, incoming)) else {
                native_log_output::error(native_log_output::SYSTEM, "ShellTransitions", "Merged a transition no longer queued");
                return Ok(());
            };
            track.ready.remove(index);
        }
        lock(&playing.playback).merged.push(incoming.clone());
        let (handler, aborted) = {
            let fields = lock(&incoming.playback);
            (fields.handler.clone(), fields.aborted)
        };
        if let Some(handler) = handler.filter(|_| !aborted) {
            handler.consumed(&incoming.token, false, incoming.finish.as_ref())?;
        }
        for observer in self.observers() {
            observer.merged(&incoming.token, &playing.token)?;
        }
        self.process_track(playing.track)
    }

    fn finish(self: &Arc<Self>, active: &Arc<Active>, wct: Option<WindowContainerTransaction>,
        callback: Option<native_transition_player_sdk::TransactionCallback>,
    ) -> Result<()> {
        {
            let mut queues = lock(&self.queues);
            let track = &mut queues.tracks[active.track];
            if !track.playing.as_ref().is_some_and(|playing| Arc::ptr_eq(playing, active)) {
                native_log_output::error(native_log_output::SYSTEM, "ShellTransitions", "Trying to finish a non-running transition");
                return Ok(());
            }
            track.playing = None;
        }
        let (aborted, merged) = {
            let fields = lock(&active.playback);
            (fields.aborted, fields.merged.clone())
        };
        for observer in self.observers() {
            observer.finished(&active.token, aborted)?;
        }
        if let Some(start) = &active.start { start.clear()?; }
        let mut full_finish = active.finish.clone();
        for item in &merged {
            for transaction in [item.start.as_ref(), item.finish.as_ref()].into_iter().flatten() {
                match &full_finish {
                    Some(value) => value.merge(transaction)?,
                    None => full_finish = Some(transaction.clone()),
                }
            }
        }
        if let Some(finish) = full_finish {
            finish.apply()?;
        }
        let organizer = WindowOrganizer::new();
        active.info.release_animation_surfaces()?;
        organizer.finish_transition(&active.token, wct.as_ref(), callback.as_ref())?;
        for item in merged {
            organizer.finish_transition(&item.token, None, None)?;
            item.info.release_animation_surfaces()?;
        }
        lock(&active.playback).merged.clear();
        self.process_track(active.track)
    }

    fn finish_for_sync(self: &Arc<Self>, reason: Arc<Active>, index: usize, force: Option<Arc<Active>>) -> Result<()> {
        if !lock(&self.queues).contains(&reason.token) { return Ok(()); }
        if let Some(force) = force {
            if self.is_playing(index, &force) {
                let handler = {
                    let mut playback = lock(&force.playback);
                    playback.aborted = true;
                    playback.handler.clone()
                };
                if let Some(handler) = handler { handler.consumed(&force.token, true, None)?; }
                self.finish(&force, None, None)?;
            }
        }
        {
            let queues = lock(&self.queues);
            if queues.tracks[index].is_idle() || queues.ready_during_sync.is_empty() {
                return Ok(());
            }
        }
        let transaction = Transaction::new()?;
        let signal = TransitionInfo::new(surfaces::SLEEP, 0);
        loop {
            let (playing, sync) = {
                let queues = lock(&self.queues);
                (queues.tracks[index].playing.clone(), queues.ready_during_sync.front().cloned())
            };
            let (Some(playing), Some(sync)) = (playing, sync) else { return Ok(()); };
            let handler = lock(&playing.playback).handler.clone().ok_or_else(null_pointer_failure)?;
            // This merge is an original signal only. It does not consume the queued sync.
            handler.merge_animation(&sync.token, &signal, &transaction, &playing.token, Arc::new(|_, _| Ok(())))?;
            if self.is_playing(index, &playing) {
                let delay = if handles_keyguard(playing.info.fields()?.flags) { 2000 } else { 120 };
                let owner = self.clone();
                self.main.execute_delayed(Runnable::new(move ||
                    owner.finish_for_sync(reason.clone(), index, Some(playing.clone()))), delay)?;
                return Ok(());
            }
        }
    }

    fn is_playing(&self, index: usize, active: &Arc<Active>) -> bool {
        lock(&self.queues).tracks[index].playing.as_ref().is_some_and(|playing| Arc::ptr_eq(playing, active))
    }

    fn observers(&self) -> Vec<Arc<dyn TransitionObserver>> {
        lock(&self.fields).observers.clone()
    }

    fn handlers(&self) -> Vec<Arc<dyn TransitionHandler>> {
        lock(&self.fields).handlers.clone()
    }
}

fn handles_keyguard(flags: i32) -> bool { flags & surfaces::KEYGUARD_VISIBILITY != 0 }

fn illegal_state(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}

fn runtime(message: &str) -> CallbackFailure {
    native_throwable_sdk::runtime_exception_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}

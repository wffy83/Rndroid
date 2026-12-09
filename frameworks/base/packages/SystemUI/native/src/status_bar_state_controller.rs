// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StatusBarStateControllerImpl state shared by CentralSurfaces, Shade, Keyguard and navigation.
use crate::{
    dump_manager::{DumpManager, Dumpable},
    shade_expansion_state_manager::{FullExpansionListener, ShadeExpansionStateManager},
};
use native_handler_runtime::CallbackFailure;
use native_ui_event_logger_sdk::UiEventLogger;
use parking_lot::ReentrantMutex;
use std::{
    cell::RefCell,
    collections::VecDeque,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) const SHADE: i32 = 0;
pub(crate) const KEYGUARD: i32 = 1;
pub(crate) const SHADE_LOCKED: i32 = 2;
pub(crate) const RANK_STATUS_BAR_WINDOW_CONTROLLER: i32 = 1;
const HISTORY_SIZE: usize = 32;

pub(crate) trait StateListener: Send + Sync {
    fn on_state_pre_change(&self, _old: i32, _next: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_state_changed(&self, _state: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_state_post_change(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_upcoming_state_changed(&self, _state: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_expanded_changed(&self, _expanded: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_dozing_changed(&self, _dozing: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_dreaming_changed(&self, _dreaming: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_fullscreen_state_changed(&self, _fullscreen: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_pulsing_changed(&self, _pulsing: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_doze_amount_changed(&self, _linear: f32, _eased: f32) -> Result<(), CallbackFailure> { Ok(()) }
}

struct RankedListener {
    rank: i32,
    listener: Arc<dyn StateListener>,
}

#[derive(Clone, Copy)]
struct HistoricalState {
    next: i32,
    previous: i32,
    timestamp_ms: u128,
    upcoming: bool,
}

#[derive(Default)]
struct Fields {
    state: i32,
    previous: i32,
    upcoming: i32,
    fullscreen: bool,
    pulsing: bool,
    dozing: bool,
    dreaming: bool,
    expanded: bool,
    keyguard_requested: bool,
    leave_open_on_keyguard_hide: bool,
    doze_amount: f32,
    history: VecDeque<HistoricalState>,
    listeners: Vec<RankedListener>,
}

pub(crate) struct StatusBarStateController {
    // Phase callbacks can synchronously call back into this owner. The original
    // monitor remains held while a phase's independent listener copy is invoked.
    fields: ReentrantMutex<RefCell<Fields>>,
    events: UiEventLogger,
}

impl StatusBarStateController {
    pub(crate) fn new(dump: &DumpManager, events: UiEventLogger, shade: &ShadeExpansionStateManager)
        -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self { fields: ReentrantMutex::new(RefCell::new(Fields::default())), events });
        let listener: Arc<dyn FullExpansionListener> = owner.clone();
        shade.add_full_listener(listener.clone())?;
        if let Err(failure) = dump.register_dumpable("StatusBarStateControllerImpl", owner.clone()) {
            shade.remove_full_listener(&listener);
            return Err(failure);
        }
        Ok(owner)
    }

    pub(crate) fn add_callback(&self, listener: Arc<dyn StateListener>, rank: i32) {
        let owner = self.fields.lock();
        let mut fields = owner.borrow_mut();
        if !fields.listeners.iter().any(|entry| Arc::ptr_eq(&entry.listener, &listener)) {
            let index = fields.listeners.partition_point(|entry| entry.rank <= rank);
            fields.listeners.insert(index, RankedListener { rank, listener });
        }
    }

    pub(crate) fn remove_callback(&self, listener: &Arc<dyn StateListener>) {
        let retired = {
            let owner = self.fields.lock();
            let mut fields = owner.borrow_mut();
            fields.listeners.iter().position(|entry| Arc::ptr_eq(&entry.listener, listener))
                .map(|index| fields.listeners.remove(index))
        };
        drop(retired);
    }

    fn for_each(&self, callback: impl Fn(&dyn StateListener) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let owner = self.fields.lock();
        let listeners: Vec<_> = owner.borrow().listeners.iter().map(|entry| entry.listener.clone()).collect();
        for listener in listeners {
            callback(listener.as_ref())?;
        }
        Ok(())
    }

    pub(crate) fn state(&self) -> i32 {
        self.fields.lock().borrow().state
    }

    pub(crate) fn current_or_upcoming_state(&self) -> i32 {
        self.fields.lock().borrow().upcoming
    }

    pub(crate) fn set_state(&self, state: i32, force: bool) -> Result<bool, CallbackFailure> {
        if !(SHADE..=SHADE_LOCKED).contains(&state) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!("Invalid state {state}").encode_utf16().collect::<Vec<_>>())));
        }
        let owner = self.fields.lock();
        let (previous, upcoming) = {
            let fields = owner.borrow();
            (fields.state, fields.upcoming)
        };
        if !force && state == previous && state == upcoming {
            return Ok(false);
        }
        if state != upcoming {
            native_log_output::warning_record(native_log_output::MAIN, "SysuiStatusBarStateController",
                &format!("setState: requested state {} != upcomingState: {}", describe(state), describe(upcoming)));
        }
        self.record(state, previous, false);
        if previous == SHADE && state == SHADE_LOCKED {
            native_log_output::warning_record(native_log_output::MAIN, "SysuiStatusBarStateController",
                "Invalid state transition: SHADE -> SHADE_LOCKED");
        }
        self.for_each(|listener| listener.on_state_pre_change(self.state(), state))?;
        {
            let mut fields = owner.borrow_mut();
            fields.previous = fields.state;
            fields.state = state;
        }
        self.update_upcoming_state(state)?;
        self.events.log_id(match self.state() {
            SHADE => 429,
            KEYGUARD => 430,
            SHADE_LOCKED => 431,
            _ => 428,
        });
        self.for_each(|listener| listener.on_state_changed(self.state()))?;
        self.for_each(|listener| listener.on_state_post_change())?;
        Ok(true)
    }

    pub(crate) fn set_upcoming_state(&self, state: i32) -> Result<(), CallbackFailure> {
        let _owner = self.fields.lock();
        self.record(state, self.state(), true);
        self.update_upcoming_state(state)
    }

    fn update_upcoming_state(&self, state: i32) -> Result<(), CallbackFailure> {
        self.change(
            |fields| &mut fields.upcoming,
            state,
            |listener| listener.on_upcoming_state_changed(self.current_or_upcoming_state()),
        ).map(|_| ())
    }

    fn record(&self, next: i32, previous: i32, upcoming: bool) {
        let timestamp_ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        let owner = self.fields.lock();
        let mut fields = owner.borrow_mut();
        if fields.history.len() == HISTORY_SIZE {
            fields.history.pop_front();
        }
        fields.history.push_back(HistoricalState { next, previous, timestamp_ms, upcoming });
    }

    fn change<T: PartialEq>(&self, field: impl FnOnce(&mut Fields) -> &mut T, value: T,
        notification: impl Fn(&dyn StateListener) -> Result<(), CallbackFailure>)
        -> Result<bool, CallbackFailure> {
        let owner = self.fields.lock();
        {
            let mut fields = owner.borrow_mut();
            let target = field(&mut fields);
            if *target == value {
                return Ok(false);
            }
            *target = value;
        }
        self.for_each(notification)?;
        Ok(true)
    }

    pub(crate) fn set_dozing(&self, value: bool) -> Result<bool, CallbackFailure> {
        self.change(|fields| &mut fields.dozing, value, |listener| listener.on_dozing_changed(value))
    }

    pub(crate) fn is_dozing(&self) -> bool {
        self.fields.lock().borrow().dozing
    }

    pub(crate) fn doze_amount(&self) -> f32 {
        self.fields.lock().borrow().doze_amount
    }

    pub(crate) fn is_pulsing(&self) -> bool {
        self.fields.lock().borrow().pulsing
    }

    pub(crate) fn set_dreaming(&self, value: bool) -> Result<bool, CallbackFailure> {
        self.change(|fields| &mut fields.dreaming, value, |listener| listener.on_dreaming_changed(value))
    }

    pub(crate) fn set_pulsing(&self, value: bool) -> Result<(), CallbackFailure> {
        self.change(|fields| &mut fields.pulsing, value, |listener| listener.on_pulsing_changed(value))
            .map(|_| ())
    }

    pub(crate) fn set_system_bar_attributes(&self, requested_visible_types: i32) -> Result<(), CallbackFailure> {
        const SYSTEM_BARS: i32 = 1 | 2;
        let fullscreen = requested_visible_types & SYSTEM_BARS != SYSTEM_BARS;
        self.change(|fields| &mut fields.fullscreen, fullscreen,
            |listener| listener.on_fullscreen_state_changed(fullscreen)).map(|_| ())
    }

    pub(crate) fn set_keyguard_requested(&self, requested: bool) {
        self.fields.lock().borrow_mut().keyguard_requested = requested;
    }

    pub(crate) fn is_keyguard_requested(&self) -> bool {
        self.fields.lock().borrow().keyguard_requested
    }

    pub(crate) fn set_leave_open_on_keyguard_hide(&self, leave_open: bool) {
        self.fields.lock().borrow_mut().leave_open_on_keyguard_hide = leave_open;
    }

    pub(crate) fn going_to_full_shade(&self) -> bool {
        let owner = self.fields.lock();
        let fields = owner.borrow();
        fields.state == SHADE && fields.leave_open_on_keyguard_hide
    }

    pub(crate) fn leave_open_on_keyguard_hide(&self) -> bool {
        self.fields.lock().borrow().leave_open_on_keyguard_hide
    }

    pub(crate) fn apply_doze_amount(&self, linear: f32, eased: f32) -> Result<(), CallbackFailure> {
        let owner = self.fields.lock();
        {
            let mut fields = owner.borrow_mut();
            if fields.doze_amount.to_bits() == linear.to_bits()
                || fields.doze_amount.is_nan() && linear.is_nan() {
                return Ok(());
            }
            fields.doze_amount = linear;
        }
        self.for_each(|listener| listener.on_doze_amount_changed(linear, eased))
    }
}

impl FullExpansionListener for StatusBarStateController {
    fn on_shade_expansion_fully_changed(&self, expanded: bool) -> Result<(), CallbackFailure> {
        self.change(|fields| &mut fields.expanded, expanded, |listener| listener.on_expanded_changed(expanded))
            .map(|_| ())
    }
}

impl Dumpable for StatusBarStateController {}

fn describe(state: i32) -> &'static str {
    match state {
        SHADE => "SHADE",
        KEYGUARD => "KEYGUARD",
        SHADE_LOCKED => "SHADE_LOCKED",
        _ => "UNKNOWN",
    }
}

// Copyright (C) 2021 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original statusbar/window/StatusBarWindowStateController.kt and
//! StatusBarWindowStateListener.kt. The sole state is owned by this controller.
use crate::command_queue::{CommandCallback, CommandQueue};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};

const WINDOW_STATUS_BAR: i32 = 1;
const WINDOW_STATE_SHOWING: i32 = 0;

pub trait StatusBarWindowStateListener: Send + Sync {
    fn on_status_bar_window_state_changed(&self, state: i32) -> Result<(), CallbackFailure>;
}

struct Fields {
    state: i32,
    // Original HashSet: identity-unique members, with no iteration-order promise.
    listeners: Vec<Arc<dyn StatusBarWindowStateListener>>,
    modification_count: u32,
}

/// Holding table:
/// * fields.listeners / strong registration / original HashSet membership /
///   removeListener or controller's final drop, outside the short field guard.
/// * CommandQueue registration / strong projection of this same controller /
///   original private commandQueueCallback recipient / CommandQueue release.
///
/// The private anonymous forwarding object is folded into this allocation's
/// CommandCallback projection. It has no externally queried identity and no
/// reverse queue field: the queue still retains the actual state recipient,
/// without the Java controller→anonymous→controller self-cycle.
pub struct StatusBarWindowStateController {
    display_id: i32,
    fields: Mutex<Fields>,
}

impl StatusBarWindowStateController {
    pub fn new(display_id: i32, queue: &CommandQueue) -> Result<Arc<Self>, CallbackFailure> {
        Self::construct(display_id, |callback| queue.add_callback(callback))
    }

    fn construct(display_id: i32,
        register: impl FnOnce(Arc<dyn CommandCallback>) -> Result<(), CallbackFailure>)
        -> Result<Arc<Self>, CallbackFailure> {
        let controller = Arc::new(Self { display_id,
            fields: Mutex::new(Fields { state: WINDOW_STATE_SHOWING,
                listeners: Vec::new(), modification_count: 0 }) });
        // All instance fields exist before the original init registration. The
        // original addCallback may synchronously deliver cached disable flags.
        register(controller.clone())?;
        Ok(controller)
    }

    pub fn add_listener(&self, listener: Arc<dyn StatusBarWindowStateListener>) {
        let mut fields = lock(&self.fields);
        if !fields.listeners.iter().any(|entry| Arc::ptr_eq(entry, &listener)) {
            fields.listeners.push(listener);
            fields.modification_count = fields.modification_count.wrapping_add(1);
        }
    }

    pub fn remove_listener(&self, listener: &Arc<dyn StatusBarWindowStateListener>) {
        let retired = {
            let mut fields = lock(&self.fields);
            match fields.listeners.iter().position(|entry| Arc::ptr_eq(entry, listener)) {
                Some(index) => {
                    fields.modification_count = fields.modification_count.wrapping_add(1);
                    Some(fields.listeners.remove(index))
                },
                None => None,
            }
        };
        drop(retired);
    }

    pub fn window_is_showing(&self) -> bool { lock(&self.fields).state == WINDOW_STATE_SHOWING }

    fn accept_window_state(&self, display_id: i32, window: i32, state: i32)
        -> Result<(), CallbackFailure> {
        if display_id != self.display_id || window != WINDOW_STATUS_BAR { return Ok(()); }
        let (listeners, expected_modifications) = {
            let mut fields = lock(&self.fields);
            if fields.state == state { return Ok(()); }
            fields.state = state;
            (fields.listeners.clone(), fields.modification_count)
        };
        // CentralSurfaces.DEBUG_WINDOW_STATE is the original constant false.
        // Original iteration is live and fail-fast, not ConfigurationController's
        // snapshot-with-membership-filter protocol. Do not conflate the two.
        for listener in listeners {
            if lock(&self.fields).modification_count != expected_modifications {
                return Err(native_throwable_sdk::concurrent_modification_failure());
            }
            listener.on_status_bar_window_state_changed(state)?;
        }
        Ok(())
    }
}

impl CommandCallback for StatusBarWindowStateController {
    fn set_window_state(&self, display: i32, window: i32, state: i32)
        -> Result<(), CallbackFailure> {
        self.accept_window_state(display, window, state)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

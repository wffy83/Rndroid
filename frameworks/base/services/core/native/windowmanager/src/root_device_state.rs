// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RootWindowContainer's API-34 DeviceStateController and DisplayRotationCoordinator.
//! Their state remains WMS-owned. DisplayManager's notification must first be posted to
//! WMS.mH, then enter ATMS/WMS's one global monitor before calling the controller.

use crate::native_activity_task_manager::WindowManagerGlobalLock;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, HandlerExecutor};
use std::error::Error;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

mod resources {
    include!(concat!(env!("OUT_DIR"), "/wm_device_state_resource_ids.rs"));
}
use resources::*;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}

/// `DeviceStateController.DeviceState`, distinct from DeviceStateManager's integer state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::window_manager) enum DeviceState {
    /// No configured physical posture matched the raw state.
    Unknown,
    /// The device is open.
    Open,
    /// The device is folded.
    Folded,
    /// The device is half-folded.
    HalfFolded,
    /// The rear display is active.
    Rear,
    /// The configured concurrent rear-display state is active.
    Concurrent,
}

/// One original `Consumer<DeviceState>` retained by the Root's ArrayMap.
pub(in crate::window_manager) type StateConsumer = dyn Fn(DeviceState) -> Result<(), CallbackFailure> + Send + Sync;

fn same_consumer(left: &Arc<StateConsumer>, right: &Arc<StateConsumer>) -> bool {
    // Java Consumer equals is object identity here. Rust trait-object vtables are not
    // part of the object's identity; compare only the stable allocation/data pointer.
    std::ptr::eq(Arc::as_ptr(left) as *const (), Arc::as_ptr(right) as *const ())
}

struct CallbackEntry {
    consumer: Arc<StateConsumer>,
    executor: HandlerExecutor,
    hash: i32,
}

struct ControllerState {
    current_state: i32,
    current_device_state: DeviceState,
    // ArrayMap's signed hash order; equal hashes retain insertion order.
    callbacks: Vec<CallbackEntry>,
}

/// The original RootWindowContainer-owned controller. Registration and snapshotting use
/// ATMS's exact WindowManagerGlobalLock; a new per-owner monitor is not introduced.
pub(in crate::window_manager) struct DeviceStateController {
    wm_lock: WindowManagerGlobalLock,
    open: Vec<i32>,
    half_folded: Vec<i32>,
    folded: Vec<i32>,
    rear: Vec<i32>,
    concurrent: i32,
    reverse_z: Vec<i32>,
    match_built_in_orientation: bool,
    state: Mutex<ControllerState>,
}

impl DeviceStateController {
    /// Reads the seven Resources values in API-34 constructor order without querying
    /// DeviceStateManager or registering a callback before Root.setWindowManager.
    pub(in crate::window_manager) fn new(context: &NativeApplicationContext, wm_lock: WindowManagerGlobalLock)
        -> Result<Self, Box<dyn Error + Send + Sync>> {
        let open = context.context_int_array(CONFIG_OPENDEVICESTATES)?;
        let half_folded = context.context_int_array(CONFIG_HALFFOLDEDDEVICESTATES)?;
        let folded = context.context_int_array(CONFIG_FOLDEDDEVICESTATES)?;
        let rear = context.context_int_array(CONFIG_REARDISPLAYDEVICESTATES)?;
        let concurrent = context.context_integer_classified(CONFIG_DEVICESTATECONCURRENTREARDISPLAY)?;
        let reverse_z = context.context_int_array(
            CONFIG_DEVICESTATESTOREVERSEDEFAULTDISPLAYROTATIONAROUNDZAXIS)?;
        let match_built_in_orientation = context.context_boolean_classified(
            CONFIG_MATCHSECONDARYINTERNALDISPLAYSORIENTATIONTOREVERSEDEFAULTDISPLAY)?;
        Ok(Self { wm_lock, open, half_folded, folded, rear, concurrent, reverse_z,
            match_built_in_orientation,
            state: Mutex::new(ControllerState { current_state: 0,
                current_device_state: DeviceState::Unknown, callbacks: Vec::new() }) })
    }

    /// ArrayMap.put: identity-equal Consumer replaces its Executor without changing index;
    /// a new identity is inserted in signed hash order, with collisions appended.
    pub(in crate::window_manager) fn register_callback(&self, consumer: Arc<StateConsumer>, executor: HandlerExecutor) {
        let hash = ((Arc::as_ptr(&consumer) as *const () as usize >> 3) & 0x7fff_ffff) as i32;
        let displaced = self.wm_lock.with_lock(|| {
            let mut state = lock(&self.state);
            if let Some(entry) = state.callbacks.iter_mut()
                .find(|entry| same_consumer(&entry.consumer, &consumer)) {
                Some(std::mem::replace(&mut entry.executor, executor))
            } else {
                let index = state.callbacks.partition_point(|entry| entry.hash <= hash);
                state.callbacks.insert(index, CallbackEntry { consumer, executor, hash });
                None
            }
        });
        drop(displaced);
    }

    /// ArrayMap.remove under the same global monitor; queued Handler work keeps its Arc.
    pub(in crate::window_manager) fn unregister_callback(&self, consumer: &Arc<StateConsumer>) {
        let removed = self.wm_lock.with_lock(|| {
            let mut state = lock(&self.state);
            state.callbacks.iter().position(|entry| same_consumer(&entry.consumer, consumer))
                .map(|index| state.callbacks.remove(index))
        });
        drop(removed);
    }

    /// Caller is WMS.mH's posted runnable while holding mGlobalLock, as in LocalService.
    /// This method does not post or acquire an alternate lock. Every accepted callback is
    /// enqueued in ArrayMap order; a later rejection retains earlier posts and new state.
    pub(in crate::window_manager) fn on_device_state_received_by_display_manager(&self, raw_state: i32)
        -> Result<(), HandlerError> {
        lock(&self.state).current_state = raw_state;
        let device_state = if self.half_folded.contains(&raw_state) {
            DeviceState::HalfFolded
        } else if self.folded.contains(&raw_state) {
            DeviceState::Folded
        } else if self.rear.contains(&raw_state) {
            DeviceState::Rear
        } else if self.open.contains(&raw_state) {
            DeviceState::Open
        } else if raw_state == self.concurrent {
            DeviceState::Concurrent
        } else {
            DeviceState::Unknown
        };
        let changed = {
            let mut state = lock(&self.state);
            if state.current_device_state == device_state { false }
            else { state.current_device_state = device_state; true }
        };
        if !changed { return Ok(()); }
        // copyDeviceStateCallbacks takes mWmLock reentrantly, copying Pair values rather
        // than live ArrayMap entries; callbacks may unregister while these posts are made.
        let callbacks = self.wm_lock.with_lock(|| {
            lock(&self.state).callbacks.iter().map(|entry| {
                (Arc::clone(&entry.consumer), entry.executor.clone())
            }).collect::<Vec<_>>()
        });
        for (consumer, executor) in callbacks {
            executor.execute_fallible(move || consumer(device_state))?;
        }
        Ok(())
    }

    /// Original default-display guard precedes ArrayUtils.contains on the current raw state.
    pub(in crate::window_manager) fn should_reverse_rotation_direction_around_z_axis(&self,
        is_default_display: bool) -> bool {
        is_default_display && self.reverse_z.contains(&lock(&self.state).current_state)
    }

    /// Original resource-backed match policy, not a DeviceStateManager lookup.
    pub(in crate::window_manager) fn should_match_built_in_display_orientation_to_reverse_default_display(&self) -> bool {
        self.match_built_in_orientation
    }

    /// The classified current state retained for Root/DisplayContent consumers.
    pub(in crate::window_manager) fn current_device_state(&self) -> DeviceState {
        lock(&self.state).current_device_state
    }
}

/// The original coordinator rejects a second callback before changing its first reference.
#[derive(Debug)]
pub(in crate::window_manager) enum RotationCallbackError {
    /// API-34 `UnsupportedOperationException("Multiple clients unsupported")`.
    MultipleClientsUnsupported,
    /// The already-retained callback failed during its synchronous invocation.
    Callback(CallbackFailure),
}
impl fmt::Display for RotationCallbackError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MultipleClientsUnsupported => out.write_str("Multiple clients unsupported"),
            Self::Callback(error) => fmt::Display::fmt(error, out),
        }
    }
}
impl Error for RotationCallbackError {}

type RotationCallback = dyn Fn() -> Result<(), CallbackFailure> + Send + Sync;

struct RotationState {
    default_rotation: i32,
    current_rotation: i32,
    callback: Option<Arc<RotationCallback>>,
}

/// WMS Root's one DisplayRotationCoordinator. Its caller owns mGlobalLock; the short Rust
/// borrow is released before a callback so same-lock reentry preserves original behavior.
pub(in crate::window_manager) struct DisplayRotationCoordinator(Mutex<RotationState>);

impl DisplayRotationCoordinator {
    /// The Java constructor has only zero/null field initializers and no external calls.
    pub(in crate::window_manager) fn new() -> Self {
        Self(Mutex::new(RotationState { default_rotation: 0, current_rotation: 0,
            callback: None }))
    }

    /// Store the new rotation before invoking the retained callback under caller's WMS lock.
    pub(in crate::window_manager) fn on_default_display_rotation_changed(&self, rotation: i32)
        -> Result<(), CallbackFailure> {
        let callback = {
            let mut state = lock(&self.0);
            state.current_rotation = rotation;
            state.callback.clone()
        };
        if let Some(callback) = callback { callback()?; }
        Ok(())
    }

    /// Retains the default rotation; a later registration compares current against it.
    pub(in crate::window_manager) fn set_default_display_default_rotation(&self, rotation: i32) {
        lock(&self.0).default_rotation = rotation;
    }

    /// Returns the last current rotation, initially Surface.ROTATION_0.
    pub(in crate::window_manager) fn default_display_current_rotation(&self) -> i32 {
        lock(&self.0).current_rotation
    }

    /// One callback only; after retention, immediately invokes it when rotations differ.
    pub(in crate::window_manager) fn set_default_display_rotation_changed_callback(&self,
        callback: Arc<RotationCallback>) -> Result<(), RotationCallbackError> {
        let changed = {
            let mut state = lock(&self.0);
            if state.callback.is_some() { return Err(RotationCallbackError::MultipleClientsUnsupported); }
            state.callback = Some(Arc::clone(&callback));
            state.current_rotation != state.default_rotation
        };
        if changed { callback().map_err(RotationCallbackError::Callback)?; }
        Ok(())
    }

    /// Clears the retained callback without cancelling a currently executing clone.
    pub(in crate::window_manager) fn remove_default_display_rotation_changed_callback(&self) {
        let removed = lock(&self.0).callback.take();
        drop(removed);
    }

    /// Original check is `!isDefaultDisplay && mDisplay != null && type == TYPE_INTERNAL`.
    pub(in crate::window_manager) fn is_secondary_internal_display(is_default_display: bool,
        display_type: Option<i32>) -> bool {
        !is_default_display && display_type == Some(1)
    }
}
impl Default for DisplayRotationCoordinator {
    fn default() -> Self { Self::new() }
}

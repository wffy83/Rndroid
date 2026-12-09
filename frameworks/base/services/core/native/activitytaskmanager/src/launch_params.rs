// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LaunchParamsController value and concrete WMS projections. The Supervisor retains
//! one controller/persister; every calculation runs below the original ATMS global monitor.

use native_framework::native_configuration::Configuration;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::Utf16ComponentName;
use native_framework::native_rect::Rect;
use std::any::Any;
use std::sync::Arc;

/// Original modifier phases, not a sequence of new asynchronous tasks.
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Phase {
    /// Preferred launch display only.
    Display,
    /// Resolve the launch windowing mode.
    WindowingMode,
    /// Finalize the TaskDisplayArea.
    DisplayArea,
    /// Resolve launch and last-non-fullscreen bounds.
    Bounds,
}

/// The same TaskDisplayArea selected by the original modifiers. No token/ID reconstruction.
pub trait LaunchTaskDisplayArea: Send + Sync + 'static {
    /// Concrete-class projection to this same WMS allocation.
    fn into_wms_display_area(self: Arc<Self>) -> Arc<dyn Any + Send + Sync>;
    /// Original display identity, read from its current DisplayContent relationship.
    fn display_id(&self) -> Result<i32, CallbackFailure>;
}

/// Original Task selected before the modifier runs, including an attached reusable Task.
pub trait LaunchTask: Send + Sync + 'static {
    /// Concrete-class projection preserves this Task allocation and its live tree.
    fn into_wms_task(self: Arc<Self>) -> Arc<dyn Any + Send + Sync>;
    /// Original activity type, used by DesktopModeLaunchParamsModifier before reading bounds.
    fn activity_type(&self) -> i32;
    /// Original Task full configuration, read only when the modifier actually needs it.
    fn configuration(&self) -> Result<Configuration, CallbackFailure>;
    /// mRealActivity, mUserId and mWindowLayoutAffinity at the persister query point.
    fn persistence_identity(&self)
        -> Result<(Option<Utf16ComponentName>, i32, Option<Vec<u16>>), CallbackFailure>;
}

/// Original LaunchParams value. Cloning retains the same preferred area and copies Rect/int.
#[derive(Clone, Default)]
pub struct LaunchParams {
    /// Bounds relative to the selected parent container.
    pub bounds: Rect,
    /// Nullable original TaskDisplayArea, never a synthetic display record.
    pub preferred_area: Option<Arc<dyn LaunchTaskDisplayArea>>,
    /// WINDOWING_MODE_UNDEFINED means inherit, not fullscreen substitution.
    pub windowing_mode: i32,
}

impl LaunchParams {
    /// Original isEmpty: all three fields participate.
    pub fn is_empty(&self) -> bool {
        self.bounds.is_empty() && self.preferred_area.is_none() && self.windowing_mode == 0
    }
}

/// The real request's Binder caller fields, evaluated by fallback display selection.
#[derive(Clone, Copy)]
pub struct LaunchRequest {
    /// Binder realCallingPid captured before clearing identity.
    pub real_calling_pid: i32,
    /// Binder realCallingUid captured before clearing identity.
    pub real_calling_uid: i32,
}

/// Original modifier return values determine whether later modifiers/VR adjustment execute.
pub enum ModifierResult {
    /// Do not replace current params.
    Skip,
    /// Replace params and terminate calculation before the later VR adjustment.
    Done(LaunchParams),
    /// Replace params and continue through the remaining original modifiers.
    Continue(LaunchParams),
}

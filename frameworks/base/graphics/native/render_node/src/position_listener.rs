// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original immutable CompositePositionUpdateListener snapshots. HWUI keeps
//! WeakReference(comp), never a permanent View/component/image root.
use super::{RenderNode, CallbackFailure};
use std::{ffi::c_void, sync::{Arc, Weak}};

/// Original applyStretch values from the mature HWUI transform/stretch calculation.
#[repr(C)]
pub struct StretchUpdate {
    /// Original parent width.
    pub width: f32,
    /// Original parent height.
    pub height: f32,
    /// Original stretch vector x.
    pub vector_x: f32,
    /// Original stretch vector y.
    pub vector_y: f32,
    /// Original maximum x stretch.
    pub max_x: f32,
    /// Original maximum y stretch.
    pub max_y: f32,
    /// Original child-relative left.
    pub left: f32,
    /// Original child-relative top.
    pub top: f32,
    /// Original child-relative right.
    pub right: f32,
    /// Original child-relative bottom.
    pub bottom: f32,
}
/// Same RenderNode listener allocation, called on the original attached HWUI thread.
/// Its resident inward edge must be weak; accepted queue work retains independent
/// whole View/Root/component/code sources before the callback returns.
pub trait PositionUpdateListener: Send + Sync {
    /// Same positionChanged synchronous call, not a replacement worker/task.
    fn position_changed(&self, frame: i64, bounds: [i32; 4]) -> Result<(), CallbackFailure>;
    /// Same positionLost synchronous call.
    fn position_lost(&self, frame: i64) -> Result<(), CallbackFailure>;
    /// Original interface's empty default applyStretch; concrete Surface receivers
    /// must override it, while View's actual listener inherits this empty body.
    fn apply_stretch(&self, _frame: i64, _update: &StretchUpdate) -> Result<(), CallbackFailure> { Ok(()) }
}
pub(super) struct Composite(Vec<Arc<dyn PositionUpdateListener>>);
struct WeakComposite(Weak<Composite>);
#[repr(C)]
struct NativeCallbacks {
    context: *const c_void,
    retain: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
    changed: unsafe extern "C" fn(*const c_void, i64, i32, i32, i32, i32, *mut *mut c_void) -> bool,
    lost: unsafe extern "C" fn(*const c_void, i64, *mut *mut c_void) -> bool,
    stretch: unsafe extern "C" fn(*const c_void, i64, *const StretchUpdate, *mut *mut c_void) -> bool,
    release_error: unsafe extern "C" fn(*mut c_void),
    report_error: unsafe extern "C" fn(*mut c_void),
}
extern "C" {
    fn native_render_node_request_position_updates(node: *mut c_void, callback: *const NativeCallbacks);
}
impl RenderNode {
    /// Original addPositionUpdateListener: publish a NEW immutable composite
    /// before nRequestPositionUpdates, preserving old in-flight snapshots.
    /// # Safety
    /// Same serialized original node staging owner and live inward listener object.
    pub unsafe fn add_position_update_listener(&self, listener: Arc<dyn PositionUpdateListener>) {
        let previous = self.native.fields.position_listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let mut listeners = previous.as_ref().map_or_else(Vec::new, |previous| previous.0.clone());
        // Actual View PositionUpdateListener has no equals override.
        if !listeners.iter().any(|value| std::ptr::eq(Arc::as_ptr(value).cast::<()>(), Arc::as_ptr(&listener).cast::<()>())) {
            listeners.push(listener);
        }
        self.publish_position_composite(Arc::new(Composite(listeners)));
    }
    /// Original removePositionUpdateListener preserves the nullable-no-op case
    /// and still publishes a new empty composite after removing the last listener.
    /// # Safety
    /// Same original node staging owner, callback identity and complete View roots.
    pub unsafe fn remove_position_update_listener(&self, listener: &Arc<dyn PositionUpdateListener>) {
        let previous = self.native.fields.position_listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(previous) = previous else { return; };
        let mut listeners = previous.0.clone();
        if let Some(index) = listeners.iter().position(|value|
            std::ptr::eq(Arc::as_ptr(value).cast::<()>(), Arc::as_ptr(listener).cast::<()>())) {
            listeners.remove(index);
        }
        self.publish_position_composite(Arc::new(Composite(listeners)));
    }
    unsafe fn publish_position_composite(&self, composite: Arc<Composite>) {
        let retired = self.native.fields.position_listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(composite.clone());
        drop(retired);
        let weak = Arc::new(WeakComposite(Arc::downgrade(&composite)));
        let callback = NativeCallbacks { context: Arc::as_ptr(&weak).cast(),
            retain, release, changed, lost, stretch, release_error, report_error };
        native_render_node_request_position_updates(self.borrowed_native_handle(), &callback);
    }
}
// ABI-INTEROP: android_view_RenderNode_requestPositionUpdates
unsafe extern "C" fn retain(context: *const c_void) { Arc::increment_strong_count(context.cast::<WeakComposite>()); }
// ABI-INTEROP: android_view_RenderNode_requestPositionUpdates
unsafe extern "C" fn release(context: *const c_void) { Arc::decrement_strong_count(context.cast::<WeakComposite>()); }
unsafe fn invoke(context: *const c_void, failure: *mut *mut c_void,
    call: impl Fn(&dyn PositionUpdateListener) -> Result<(), CallbackFailure>) -> bool {
    let Some(composite) = (*context.cast::<WeakComposite>()).0.upgrade() else { return false; };
    for listener in &composite.0 {
        if let Err(error) = call(listener.as_ref()) {
            failure.write(error.into_owned_handle());
            // The original boolean JNI call has no normal return on failure;
            // its zero result retires the weak global before the operation completes.
            return false;
        }
    }
    true
}
// ABI-INTEROP: android_view_RenderNode_requestPositionUpdates
unsafe extern "C" fn changed(context: *const c_void, frame: i64,
    left: i32, top: i32, right: i32, bottom: i32, failure: *mut *mut c_void) -> bool {
    invoke(context, failure, |listener| listener.position_changed(frame, [left, top, right, bottom]))
}
// ABI-INTEROP: android_view_RenderNode_requestPositionUpdates
unsafe extern "C" fn lost(context: *const c_void, frame: i64, failure: *mut *mut c_void) -> bool {
    invoke(context, failure, |listener| listener.position_lost(frame))
}
// ABI-INTEROP: android_view_RenderNode_requestPositionUpdates
unsafe extern "C" fn stretch(context: *const c_void, frame: i64,
    update: *const StretchUpdate, failure: *mut *mut c_void) -> bool {
    invoke(context, failure, |listener| listener.apply_stretch(frame, &*update))
}
// ABI-INTEROP: android_view_RenderNode_requestPositionUpdates
unsafe extern "C" fn release_error(failure: *mut c_void) {
    drop(CallbackFailure::from_owned_handle(failure));
}
// ABI-INTEROP: android_view_RenderNode_requestPositionUpdates
unsafe extern "C" fn report_error(failure: *mut c_void) {
    native_thread_client::report_uncaught(CallbackFailure::from_owned_handle(failure).into_uncaught());
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original HWUI frame callbacks across the replaced JNI language boundary.
//! Resident bindings have weak enclosing owners. Native DrawFrameTask takes
//! its outward same-owner snapshot before it unblocks UI; copies of that
//! escaping snapshot retain its existing roots, never reacquire a weak owner.
use native_application_abi::SourceLease;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

/// Original frame-drawing callback, whose outward snapshot retains its whole sources before UI unblock.
pub trait FrameDrawingCallback: Send + Sync {
    /// # Safety
    /// Invoke on the original attached HWUI callback thread, with the outward
    /// same-allocation snapshot and all concrete callback/component/code sources
    /// retained through callback return and failure release. Any returned commit
    /// callback must supply its own actual outward roots through final release.
    unsafe fn on_frame_draw(&self, sync_result: i32, frame: i64)
        -> Result<Option<Arc<dyn FrameCommitCallback>>, CallbackFailure>;
    /// Completes the actual enclosing allocation/code pair before native escape.
    /// A failure retains its same targets and any already completed sources.
    fn source_roots(&self) -> Result<Vec<SourceLease>, CallbackFailure>;
}
/// Original one-shot commit callback, retained through callback and failure release.
pub trait FrameCommitCallback: Send + Sync {
    /// # Safety
    /// Invoke on the original attached HWUI callback thread, with the outward
    /// same-allocation snapshot and all concrete callback/component/code sources
    /// retained through callback return and failure release. Any returned commit
    /// callback must supply its own actual outward roots through final release.
    unsafe fn on_frame_commit(&self, did_produce_buffer: bool) -> Result<(), CallbackFailure>;
    /// Completes the actual enclosing allocation/code pair before native escape.
    /// A failure retains its same targets and any already completed sources.
    fn source_roots(&self) -> Result<Vec<SourceLease>, CallbackFailure>;
}
#[repr(C)]
pub(super) struct NativeFrameDrawingReference {
    context: *const c_void,
    retain: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
    outward: unsafe extern "C" fn(*const c_void, *mut *const c_void) -> *mut c_void,
    invoke: unsafe extern "C" fn(*const c_void, i32, i64, *mut NativeFrameCommitReference) -> *mut c_void,
    release_error: unsafe extern "C" fn(*mut c_void),
    report_error: unsafe extern "C" fn(*mut c_void),
}
#[repr(C)]
pub(super) struct NativeFrameCommitReference {
    context: *const c_void,
    release: Option<unsafe extern "C" fn(*const c_void)>,
    invoke: Option<unsafe extern "C" fn(*const c_void, bool) -> *mut c_void>,
    release_error: Option<unsafe extern "C" fn(*mut c_void)>,
    report_error: Option<unsafe extern "C" fn(*mut c_void)>,
}
impl NativeFrameCommitReference {
    fn empty() -> Self { Self { context: std::ptr::null(), release: None, invoke: None, release_error: None, report_error: None } }
}
struct DrawingLease {
    callback: Arc<dyn FrameDrawingCallback>,
    // Release the callback before its actual supplying data-owner roots; code is resident.
    _roots: Vec<SourceLease>,
    outward: bool,
}
struct CommitLease {
    callback: Arc<dyn FrameCommitCallback>,
    _roots: Vec<SourceLease>,
}
// ABI-INTEROP: android_view_ThreadedRenderer_setFrameCallback
unsafe extern "C" fn retain_drawing(context: *const c_void) {
    Arc::increment_strong_count(context.cast::<DrawingLease>());
}
// ABI-INTEROP: android_view_ThreadedRenderer_setFrameCallback
unsafe extern "C" fn release_drawing(context: *const c_void) {
    Arc::decrement_strong_count(context.cast::<DrawingLease>());
}
// ABI-INTEROP: android_view_ThreadedRenderer_setFrameCallback
unsafe extern "C" fn outward_drawing(context: *const c_void, output: *mut *const c_void) -> *mut c_void {
    output.write(std::ptr::null());
    let original = &*context.cast::<DrawingLease>();
    if original.outward {
        retain_drawing(context);
        output.write(context);
    } else {
        let roots = match original.callback.source_roots() {
            Ok(roots) => roots,
            Err(error) => return error.into_owned_handle(),
        };
        let source = Arc::new(DrawingLease { callback: original.callback.clone(),
            _roots: roots, outward: true });
        output.write(Arc::into_raw(source).cast());
    }
    std::ptr::null_mut()
}
// ABI-INTEROP: android_view_ThreadedRenderer_setFrameCallback
unsafe extern "C" fn invoke_drawing(context: *const c_void, sync_result: i32, frame: i64,
    output: *mut NativeFrameCommitReference) -> *mut c_void {
    output.write(NativeFrameCommitReference::empty());
    let source = &*context.cast::<DrawingLease>();
    match source.callback.on_frame_draw(sync_result, frame) {
        Ok(None) => std::ptr::null_mut(),
        Ok(Some(callback)) => {
            let roots = match callback.source_roots() {
                Ok(roots) => roots,
                Err(error) => {
                    // This new commit never publishes on failure.
                    return error.into_owned_handle();
                },
            };
            let lease = Arc::new(CommitLease { callback, _roots: roots });
            output.write(NativeFrameCommitReference { context: Arc::into_raw(lease).cast(),
                release: Some(release_commit), invoke: Some(invoke_commit),
                release_error: Some(super::RootErrorReporter::release_error),
                report_error: Some(super::RootErrorReporter::report_error) });
            std::ptr::null_mut()
        },
        Err(error) => error.into_owned_handle(),
    }
}
// ABI-INTEROP: FrameCommitWrapper
unsafe extern "C" fn release_commit(context: *const c_void) {
    Arc::decrement_strong_count(context.cast::<CommitLease>());
}
// ABI-INTEROP: onFrameCommit
unsafe extern "C" fn invoke_commit(context: *const c_void, produced: bool) -> *mut c_void {
    let source = &*context.cast::<CommitLease>();
    match source.callback.on_frame_commit(produced) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}
pub(super) unsafe fn set_frame_callback(proxy: *mut c_void,
    callback: Option<Arc<dyn FrameDrawingCallback>>) {
    let lease = callback.map(|callback| Arc::new(DrawingLease { callback, _roots: Vec::new(), outward: false }));
    let reference = lease.as_ref().map(|lease| NativeFrameDrawingReference {
        context: Arc::as_ptr(lease).cast(), retain: retain_drawing, release: release_drawing,
        outward: outward_drawing, invoke: invoke_drawing, release_error: super::RootErrorReporter::release_error,
        report_error: super::RootErrorReporter::report_error });
    native_hwui_hardware_renderer_set_frame_callback(proxy,
        reference.as_ref().map_or(std::ptr::null(), |reference| reference));
}
extern "C" {
    fn native_hwui_hardware_renderer_set_frame_callback(proxy: *mut c_void,
        callback: *const NativeFrameDrawingReference);
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original renderer WebView prepare/merge registrations, not another overlay owner.
use super::{CallbackFailure, HardwareRenderer, RootErrorReporter};
use std::{ffi::c_void, sync::Arc};

/// Original callback object, invoked on the mature render caller.
pub trait PrepareSurfaceControlForWebviewCallback: Send + Sync {
    /// # Safety
    /// Use the original renderer registration or attached mature render callback
    /// thread, as appropriate to this operation. The concrete independent provider
    /// and its code remain retained through queued replacement, callbacks and release.
    /// Borrowed native Transaction/SurfaceControl pointers stay live for the call
    /// and are not adopted; no enclosing Renderer/Root cycle is introduced.
    unsafe fn prepare(&self) -> Result<(), CallbackFailure>;
}
/// The callback receives the actual borrowed C++ Transaction/SurfaceControl
/// pointers. Their native owner retains them through this synchronous call.
pub trait ASurfaceTransactionCallback: Send + Sync {
    /// # Safety
    /// Use the original renderer registration or attached mature render callback
    /// thread, as appropriate to this operation. The concrete independent provider
    /// and its code remain retained through queued replacement, callbacks and release.
    /// Borrowed native Transaction/SurfaceControl pointers stay live for the call
    /// and are not adopted; no enclosing Renderer/Root cycle is introduced.
    unsafe fn on_merge_transaction(&self, transaction: *mut c_void,
        surface_control: *mut c_void, frame: i64) -> Result<bool, CallbackFailure>;
}
#[repr(C)]
struct PrepareReference {
    context: *mut c_void,
    release: unsafe extern "C" fn(*mut c_void),
    invoke: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    release_error: unsafe extern "C" fn(*mut c_void),
    report_error: unsafe extern "C" fn(*mut c_void),
}
#[repr(C)]
struct MergeReference {
    context: *mut c_void,
    release: unsafe extern "C" fn(*mut c_void),
    invoke: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, i64, *mut bool) -> *mut c_void,
    release_error: unsafe extern "C" fn(*mut c_void),
    report_error: unsafe extern "C" fn(*mut c_void),
}
// ABI-INTEROP: android_view_ThreadedRenderer_setPrepareSurfaceControlForWebviewCallback
unsafe extern "C" fn release_prepare(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<dyn PrepareSurfaceControlForWebviewCallback>>()));
}
// ABI-INTEROP: android_view_ThreadedRenderer_setPrepareSurfaceControlForWebviewCallback
unsafe extern "C" fn invoke_prepare(context: *mut c_void) -> *mut c_void {
    match (*context.cast::<Arc<dyn PrepareSurfaceControlForWebviewCallback>>()).prepare() {
        Ok(()) => std::ptr::null_mut(), Err(failure) => failure.into_owned_handle(),
    }
}
// ABI-INTEROP: android_view_ThreadedRenderer_setASurfaceTransactionCallback
unsafe extern "C" fn release_merge(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<dyn ASurfaceTransactionCallback>>()));
}
// ABI-INTEROP: android_view_ThreadedRenderer_setASurfaceTransactionCallback
unsafe extern "C" fn invoke_merge(context: *mut c_void, transaction: *mut c_void,
    surface: *mut c_void, frame: i64, output: *mut bool) -> *mut c_void {
    output.write(false);
    match (*context.cast::<Arc<dyn ASurfaceTransactionCallback>>()).on_merge_transaction(transaction, surface, frame) {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(failure) => failure.into_owned_handle(),
    }
}
impl HardwareRenderer {
    /// Original nSetASurfaceTransactionCallback transfers one actual callback
    /// lease to the existing RT/context slot, including queued replacement/clear.
    /// # Safety
    /// Use the original renderer registration or attached mature render callback
    /// thread, as appropriate to this operation. The concrete independent provider
    /// and its code remain retained through queued replacement, callbacks and release.
    /// Borrowed native Transaction/SurfaceControl pointers stay live for the call
    /// and are not adopted; no enclosing Renderer/Root cycle is introduced.
    pub unsafe fn set_a_surface_transaction_callback(&self, callback: Option<Arc<dyn ASurfaceTransactionCallback>>) {
        let callback = callback.map(|callback| MergeReference {
            context: Box::into_raw(Box::new(callback)).cast(), release: release_merge,
            invoke: invoke_merge, release_error: RootErrorReporter::release_error, report_error: RootErrorReporter::report_error,
        });
        native_hwui_hardware_renderer_set_a_surface_transaction_callback(self.proxy.0.as_ptr(),
            callback.as_ref().map_or(std::ptr::null(), |value| value));
    }
    /// Original independent prepare slot; there is no new Handler or replay.
    /// # Safety
    /// Use the original renderer registration or attached mature render callback
    /// thread, as appropriate to this operation. The concrete independent provider
    /// and its code remain retained through queued replacement, callbacks and release.
    /// Borrowed native Transaction/SurfaceControl pointers stay live for the call
    /// and are not adopted; no enclosing Renderer/Root cycle is introduced.
    pub unsafe fn set_prepare_surface_control_for_webview_callback(&self,
        callback: Option<Arc<dyn PrepareSurfaceControlForWebviewCallback>>) {
        let callback = callback.map(|callback| PrepareReference {
            context: Box::into_raw(Box::new(callback)).cast(), release: release_prepare,
            invoke: invoke_prepare, release_error: RootErrorReporter::release_error, report_error: RootErrorReporter::report_error,
        });
        native_hwui_hardware_renderer_set_prepare_surface_control_for_webview_callback(self.proxy.0.as_ptr(),
            callback.as_ref().map_or(std::ptr::null(), |value| value));
    }
}
extern "C" {
    fn native_hwui_hardware_renderer_set_a_surface_transaction_callback(proxy: *mut c_void, callback: *const MergeReference);
    fn native_hwui_hardware_renderer_set_prepare_surface_control_for_webview_callback(proxy: *mut c_void, callback: *const PrepareReference);
}

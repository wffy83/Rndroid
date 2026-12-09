// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/common/SystemWindows.java
// Copyright (C) 2019 The Android Open Source Project

//! Original SystemWindows constructor, display listener and same WMS Session.
//! View/SurfaceControlViewHost creation is not a constructor side effect.
use crate::display_controller::{DisplayController, OnDisplaysChangedListener};
use native_application_abi::{Reference, SourceBinding};
use native_configuration_client::Configuration;
use native_handler_runtime::CallbackFailure;
use native_window_manager_service_sdk::WindowManagerService;
use native_window_session_sdk::{Callbacks, WindowSession, WindowSessionCallback};
use std::{collections::BTreeMap, ffi::c_void, sync::{Arc, Mutex, Weak}};
const TAG: &str = "SystemWindows";
const CALLBACK_CLASS: &str = "com.android.wm.shell.common.SystemWindows$2";
/// Original constructor owner, with its one actual nullable Session result.
pub struct SystemWindows {
    session: Mutex<Option<WindowSession>>,
    service: Option<WindowManagerService>,
    // DisplayController owns the escaped display callback; this inverse edge is inward.
    _display: Weak<DisplayController>,
    per_display: Mutex<BTreeMap<i32, native_application_abi::LocalFieldValue>>,
    // Original maps start empty; no addView producer is supplied by this group.
    _view_roots: Mutex<BTreeMap<usize, native_view_client::ViewMember>>,
    source: SourceBinding,
}
struct DisplayListener { enclosing: Arc<SystemWindows> }
impl OnDisplaysChangedListener for DisplayListener {
    // Original onDisplayAdded/onDisplayRemoved overrides are genuinely empty.
    fn on_display_configuration_changed(&self, id: i32, configuration: Option<&Configuration>)
        -> Result<(), CallbackFailure> {
        let fields = self.enclosing.per_display.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.get(&id).is_none() { return Ok(()); }
        drop(fields);
        let _ = configuration;
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "NativeBoundary: SystemWindows positive PerDisplay WindowManager configuration is not paired")))
    }
}
struct ScaleCallback { enclosing: Weak<SystemWindows> }
impl SystemWindows {
    /// Original field allocation/assignment, immediate display replay, then openSession.
    pub fn new(display: &Arc<DisplayController>, service: Option<WindowManagerService>, source: SourceBinding)
        -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self { session: Mutex::new(None), service, _display: Arc::downgrade(display),
            per_display: Mutex::new(BTreeMap::new()), _view_roots: Mutex::new(BTreeMap::new()), source });
        // Registration retains the real outer even if a later constructor step throws.
        display.add_display_window_listener(Arc::new(DisplayListener { enclosing: owner.clone() }))?;
        // The original argument is constructed before nullable receiver dereference.
        let object = Arc::new(ScaleCallback { enclosing: Arc::downgrade(&owner) });
        let callback = unsafe { WindowSessionCallback::new(Callbacks {
            object: Reference::from_raw_parts(Arc::into_raw(object).cast(), retain_callback, release_callback),
            class_name: CALLBACK_CLASS.as_ptr(), class_name_length: CALLBACK_CLASS.len(),
            root: root_callback, scale_changed }, &owner.source) }?;
        let session = match owner.service.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .open_session(Some(&callback)) {
            Ok(session) => session,
            Err(failure) if failure.remote_exception => {
                let original = failure.original;
                let Some(readout) = native_throwable_sdk::borrowed_readout(&original) else { return Err(original); };
                unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM, 6,
                    &TAG.encode_utf16().collect::<Vec<_>>(),
                    &"Unable to create layer".encode_utf16().collect::<Vec<_>>(), readout) }?;
                None
            }
            Err(failure) => return Err(failure.original),
        };
        *owner.session.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = session;
        Ok(owner)
    }
    /// The exact returned Session for subsequently reached original window operations.
    pub fn session(&self) -> Option<WindowSession> {
        self.session.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain_callback(data: *const c_void) { Arc::increment_strong_count(data.cast::<ScaleCallback>()); }
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release_callback(data: *const c_void) { drop(Arc::from_raw(data.cast::<ScaleCallback>())); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_outer(data: *const c_void) { Arc::increment_strong_count(data.cast::<SystemWindows>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_outer(data: *const c_void) { drop(Arc::from_raw(data.cast::<SystemWindows>())); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn root_callback(data: *const c_void, output: *mut Reference) -> *mut c_void {
    match (*data.cast::<ScaleCallback>()).enclosing.upgrade() {
        Some(owner) => { output.write(unsafe { Reference::from_raw_parts( Arc::into_raw(owner).cast(),
            retain_outer, release_outer ) }); std::ptr::null_mut() }
        None => retired().into_owned_handle(),
    }
}
// API: M:android.view.IWindowSessionCallback#onAnimatorScaleChanged(float)
unsafe extern "C" fn scale_changed(_: *const c_void, _: f32) -> *mut c_void {
    // Original SystemWindows$2 override is empty, unlike WindowManagerGlobal$1.
    std::ptr::null_mut()
}
fn retired() -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
    "NativeBoundary: original SystemWindows/Application graph retired")) }

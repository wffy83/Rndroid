// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/WindowlessWindowManager.java
// Copyright (C) 2019 The Android Open Source Project

//! Original WindowlessWindowManager construction and Configuration owner.
//! Window/view APIs belong to the later original SurfaceControlViewHost path;
//! this constructor does not manufacture a Session or a window registration.
use native_application_abi::Reference;
use crate::native_configuration::{ConfigurationReference, MergedConfiguration};
use native_handler_runtime::CallbackFailure;
use crate::native_surface_control_client::SurfaceControl;
use crate::native_surface_session_client::SurfaceSession;
use crate::native_window_session_client::WindowSession;
use std::{collections::HashMap, ffi::c_void, sync::{Arc, Mutex}};

/// Same WindowlessWindowManager instance, wholly inside the Framework artifact.
pub struct WindowlessWindowManager {
    _window_states: Mutex<HashMap<usize, Reference>>,
    _resize_completions: Mutex<HashMap<usize, Reference>>,
    _surface_session: SurfaceSession,
    _root_surface: Option<Arc<SurfaceControl>>,
    configuration: ConfigurationReference,
    _real_wm: Option<WindowSession>,
    _host_input_token: Option<binder::SpIBinder>,
    _focus_grant_token: binder::SpIBinder,
    _insets_state: Mutex<Option<Reference>>,
    _temp_frames: Mutex<([i32; 4], [i32; 4], [i32; 4], bool)>,
    _temp_configuration: MergedConfiguration,
    // Original WindowlessWindowLayout has an empty constructor, no owner state.
}
impl WindowlessWindowManager {
    /// Original field initializers, root assignment, Configuration copy,
    /// same WindowManagerGlobal.getWindowSession, then input-token assignment.
    pub fn new(configuration: Option<&ConfigurationReference>, root_surface: Option<Arc<SurfaceControl>>,
        host_input_token: Option<binder::SpIBinder>) -> Result<Arc<Self>, CallbackFailure> {
        let window_states = Mutex::new(HashMap::new());
        let resize_completions = Mutex::new(HashMap::new());
        let surface_session = SurfaceSession::new();
        let focus_grant_token = unsafe { binder::unstable_api::new_spibinder(
            crate::native_framework_binder::new_plain_token_handle().cast()) }
            .ok_or_else(|| native_binder_failure_sdk::status_to_callback_failure(binder::StatusCode::NO_MEMORY.into()))?;
        let temp_frames = Mutex::new(([0; 4], [0; 4], [0; 4], false));
        let temp_configuration = MergedConfiguration::empty();
        let copied = ConfigurationReference::new();
        copied.set_to(&configuration.ok_or_else(native_throwable_sdk::null_pointer_failure)?.copy_for_set_to()?);
        let real_wm = crate::native_window_manager_global_session::get_window_session()?;
        Ok(Arc::new(Self { _window_states: window_states, _resize_completions: resize_completions,
            _surface_session: surface_session, _root_surface: root_surface, configuration: copied,
            _real_wm: real_wm, _host_input_token: host_input_token, _focus_grant_token: focus_grant_token,
            _insets_state: Mutex::new(None), _temp_frames: temp_frames, _temp_configuration: temp_configuration }))
    }
    /// Same final Configuration object; setTo source reconciliation and error stay in Frame.
    pub fn set_configuration(&self, configuration: Option<&ConfigurationReference>) -> Result<(), CallbackFailure> {
        self.configuration.set_to(&configuration.ok_or_else(native_throwable_sdk::null_pointer_failure)?.copy_for_set_to()?);
        Ok(())
    }
}
fn result(value: Result<(), CallbackFailure>) -> *mut c_void {
    value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: C:android.view.WindowlessWindowManager#<init>(android.content.res.Configuration,android.view.SurfaceControl,android.os.IBinder)
unsafe extern "C" fn retain(value: *const c_void) { Arc::increment_strong_count(value.cast::<WindowlessWindowManager>()); }
// API: C:android.view.WindowlessWindowManager#<init>(android.content.res.Configuration,android.view.SurfaceControl,android.os.IBinder)
unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<WindowlessWindowManager>())); }
/// SDK projection of the real no-root/no-host-input-token superclass constructors.
/// # Safety
/// configuration borrows its allocating Frame object; output is writable.
// API: C:android.view.WindowlessWindowManager#<init>(android.content.res.Configuration,android.view.SurfaceControl,android.os.IBinder)
#[no_mangle]
pub unsafe extern "C" fn native_windowless_window_manager_sdk_new_null_surface(
    configuration: *const Reference, output: *mut Reference) -> *mut c_void {
    result((|| {
        let configuration = configuration.as_ref().map(|value|
            ConfigurationReference::from_borrowed_reference(value)).transpose()?;
        let owner = WindowlessWindowManager::new(configuration.as_ref(), None, None)?;
        output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(), retain, release) }); Ok(())
    })())
}
/// Original setConfiguration on the same superclass allocation.
/// # Safety
/// both references remain live and are issued by these same Frame owners.
// API: M:android.view.WindowlessWindowManager#setConfiguration(android.content.res.Configuration)
#[no_mangle]
pub unsafe extern "C" fn native_windowless_window_manager_sdk_set_configuration(
    value: *const Reference, configuration: *const Reference) -> *mut c_void {
    result((|| {
        let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = configuration.as_ref().map(|value|
            ConfigurationReference::from_borrowed_reference(value)).transpose()?;
        (*value.as_ptr().cast::<WindowlessWindowManager>()).set_configuration(configuration.as_ref())
    })())
}

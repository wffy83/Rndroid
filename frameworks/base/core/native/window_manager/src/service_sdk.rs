// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Android IWindowManager API view. The WMG cache and service,
//! DisplayChange class object and Parcelable state stay in their Frame owners.

#[cfg(not(native_framework_libcore))]
extern crate self as native_window_manager_service_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_display_change_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_display_window_insets_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_display_window_listener_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_pinned_task_listener_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_window_session_sdk;

use native_application_abi::{Reference, SharedReference};
use native_context_abi::StatusRef;
use native_handler_runtime::CallbackFailure;
use crate::native_display_change_sdk::Controller;
use std::ffi::c_void;
#[path = "navigation_watchers_sdk.rs"]
pub mod navigation_watchers;

/// Same failure and actual RemoteException membership from its producer.
pub struct CallFailure {
    /// Retained original completion, never scalar/string reconstruction.
    pub original: CallbackFailure,
    /// Only the actual owner/transaction producer can set this fact.
    pub remote_exception: bool,
}
/// Reference issued by the existing shared WMG service object.
#[derive(Clone)]
pub struct WindowManagerService { object: SharedReference }

/// Opaque lease of the shared Framework WindowManagerGlobal instance.
#[derive(Clone)]
pub struct WindowManagerGlobal(SharedReference);

impl WindowManagerGlobal {
    /// Original synchronized class getter, without selecting WMS or a session.
    pub fn get_instance() -> Self {
        let mut object = std::mem::MaybeUninit::uninit();
        unsafe {
            native_window_manager_global_get_instance(object.as_mut_ptr());
            Self(SharedReference::from_owned(object.assume_init()))
        }
    }

    /// Borrow the exact same Framework instance.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }

    /// Original addView(view, params, display, null parent Window, userId).
    /// # Safety
    /// view/params are live View/WindowManager.LayoutParams API References rooted on
    /// the caller's main owner through ViewRoot construction and callbacks.
    pub unsafe fn add_view(&self, view: &Reference, params: &Reference,
        display: Option<&native_display_client::Display>, user_id: i32) -> Result<(), CallbackFailure> {
        extern "C" { fn native_window_manager_global_sdk_add_view(global: *const Reference, view: *const Reference,
            params: *const Reference, display: *const native_display_client::Display, user_id: i32) -> *mut c_void; }
        let failure = native_window_manager_global_sdk_add_view(self.0.as_reference(), view, params,
            display.map_or(std::ptr::null(), std::ptr::from_ref), user_id);
        if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    }

    /// Original removeView(view, immediate).
    /// # Safety
    /// view is a live View API Reference on its main owner.
    pub unsafe fn remove_view(&self, view: &Reference, immediate: bool) -> Result<(), CallbackFailure> {
        extern "C" { fn native_window_manager_global_sdk_remove_view(global: *const Reference,
            view: *const Reference, immediate: bool) -> *mut c_void; }
        let failure = native_window_manager_global_sdk_remove_view(self.0.as_reference(), view, immediate);
        if failure.is_null() { Ok(()) } else { Err(CallbackFailure::from_owned_handle(failure)) }
    }
}

/// Opaque lease of a Framework StartingWindowRemovalInfo allocation.
#[derive(Clone)]
pub struct StartingWindowRemovalInfo(SharedReference);

impl StartingWindowRemovalInfo {
    /// Every record manager receives a distinct original temporary object.
    pub fn new() -> Self {
        let mut object = std::mem::MaybeUninit::uninit();
        unsafe {
            native_starting_window_removal_info_sdk_new(object.as_mut_ptr());
            Self(SharedReference::from_owned(object.assume_init()))
        }
    }

    /// Borrow this original temporary removal-info object.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}

impl Default for StartingWindowRemovalInfo {
    fn default() -> Self { Self::new() }
}

type Complete = unsafe extern "C" fn(*mut c_void, StatusRef, *mut c_void, *const SharedReference);
type DisplayIds = unsafe extern "C" fn(*mut c_void, *const i32, usize, bool);
extern "C" {
    fn native_wm_sdk_letterbox_background_color(service: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_wm_sdk_letterbox_background_is_multi_colored(
        service: *const Reference, output: *mut bool,
    ) -> *mut c_void;
    fn native_window_manager_global_get_instance(output: *mut Reference);
    fn native_starting_window_removal_info_sdk_new(output: *mut Reference);
    fn native_window_manager_sdk_register_pinned_task_listener(service: *const Reference,
        display: i32, listener: *const Reference, remote_exception: *mut bool) -> *mut c_void;
    fn native_window_manager_sdk_open_session(service: *const Reference, callback: *const Reference,
        remote_exception: *mut bool, output: *mut Reference, present: *mut bool) -> *mut c_void;
    fn native_window_manager_sdk_update_display_window_requested_visible_types(service: *const Reference,
        display: i32, types: i32, remote_exception: *mut bool) -> *mut c_void;
    fn native_window_manager_global_get_service(complete: Complete, output: *mut c_void);
    fn native_window_manager_sdk_set_display_change_controller(service: *const Reference,
        controller: *const Reference, remote_exception: *mut bool) -> *mut c_void;
    fn native_window_manager_sdk_set_display_window_insets_controller(service: *const Reference,
        display: i32, controller: *const Reference, remote_exception: *mut bool) -> *mut c_void;
    fn native_window_manager_sdk_register_display_window_listener(service: *const Reference,
        listener: *const Reference, remote_exception: *mut bool, receive: DisplayIds,
        output: *mut c_void) -> *mut c_void;
}
/// Original synchronized getWindowManagerService selection and side effects.
pub fn get_window_manager_service() -> Result<Option<WindowManagerService>, CallbackFailure> {
    // API: M:android.view.WindowManagerGlobal#getWindowManagerService()
    unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef, failure: *mut c_void,
        service: *const SharedReference) {
        let result = if !failure.is_null() { Err(CallbackFailure::from_owned_handle(failure)) }
            else { status.copy_result().map_err(native_binder_failure_sdk::status_to_callback_failure)
                .map(|()| service.as_ref().map(|service| WindowManagerService { object: service.clone() })) };
        *output.cast::<Option<Result<Option<WindowManagerService>, CallbackFailure>>>() = Some(result);
    }
    let mut output: Option<Result<Option<WindowManagerService>, CallbackFailure>> = None;
    unsafe { native_window_manager_global_get_service(receive,
        (&mut output as *mut Option<Result<Option<WindowManagerService>, CallbackFailure>>).cast()); }
    output.expect("original synchronous WMG receive")
}
impl WindowManagerService {
    /// Reads the original WMS-owned dynamic letterbox background color.
    pub fn letterbox_background_color(&self) -> Result<i32, CallbackFailure> {
        let mut value = 0;
        let failure = unsafe { native_wm_sdk_letterbox_background_color(self.object.as_reference(), &mut value) };
        letterbox_status(failure)?;
        Ok(value)
    }

    /// Original WMS classification of the configured letterbox background type.
    pub fn letterbox_background_is_multi_colored(&self) -> Result<bool, CallbackFailure> {
        let mut value = false;
        let failure = unsafe { native_wm_sdk_letterbox_background_is_multi_colored(self.object.as_reference(), &mut value) };
        letterbox_status(failure)?;
        Ok(value)
    }

    /// Original caller-attributed setting of system navigation key haptics.
    pub fn set_nav_bar_virtual_key_haptic_feedback_enabled(&self, enabled: bool)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_window_manager_sdk_set_nav_bar_virtual_key_haptic_feedback_enabled(
                service: *const Reference, enabled: bool) -> *mut c_void;
        }
        let failure = unsafe {
            native_window_manager_sdk_set_nav_bar_virtual_key_haptic_feedback_enabled(self.object.as_reference(), enabled)
        };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }

    /// Original WMS system-decor navigation query, preserving RemoteException.
    pub fn has_navigation_bar(&self, display: i32) -> Result<bool, CallFailure> {
        extern "C" {
            fn native_window_manager_sdk_has_navigation_bar(service: *const Reference, display: i32,
                output: *mut bool, remote_exception: *mut bool) -> *mut c_void;
        }
        let mut remote_exception = false;
        let mut enabled = false;
        let failure = unsafe { native_window_manager_sdk_has_navigation_bar(
            self.object.as_reference(), display, &mut enabled, &mut remote_exception) };
        if failure.is_null() { Ok(enabled) }
        else { Err(CallFailure { remote_exception,
            original: unsafe { CallbackFailure::from_owned_handle(failure) } }) }
    }

    /// Original one-way privacy bounds update. Null array and nullable elements
    /// remain distinct; each actual mutable Rect stays retained through the call.
    pub fn update_static_privacy_indicator_bounds(&self, display: i32,
        bounds: Option<&[Option<&native_rect_client::Rect>]>) -> Result<(), CallFailure> {
        extern "C" { fn native_wm_sdk_update_static_privacy_indicator_bounds(
            service: *const Reference, display: i32, bounds: *const *const Reference,
            count: usize, present: bool, remote: *mut bool) -> *mut c_void; }
        let pointers: Vec<_> = bounds.unwrap_or(&[]).iter()
            .map(|rect| rect.map_or(std::ptr::null(), |rect| rect.as_reference() as *const Reference)).collect();
        let mut remote_exception = false;
        let failure = unsafe { native_wm_sdk_update_static_privacy_indicator_bounds(self.object.as_reference(),
            display, pointers.as_ptr(), pointers.len(), bounds.is_some(), &mut remote_exception) };
        if failure.is_null() { Ok(()) } else { Err(CallFailure {
            original: unsafe { CallbackFailure::from_owned_handle(failure) }, remote_exception }) }
    }
    /// Original registerPinnedTaskListener, preserving same listener object and
    /// actual checked RemoteException fact through local/remote WMS paths.
    pub fn register_pinned_task_listener(&self, display: i32,
        listener: Option<&crate::native_pinned_task_listener_sdk::Listener>) -> Result<(), CallFailure> {
        let mut remote_exception = false;
        let failure = unsafe { native_window_manager_sdk_register_pinned_task_listener(self.object.as_reference(),
            display, listener.map_or(std::ptr::null(), |value| value.as_reference()),
            &mut remote_exception) };
        if failure.is_null() { Ok(()) } else { Err(CallFailure {
            original: unsafe { CallbackFailure::from_owned_handle(failure) }, remote_exception }) }
    }
    /// Original openSession on this captured service, preserving the actual nullable result.
    pub fn open_session(&self, callback: Option<&crate::native_window_session_sdk::WindowSessionCallback>)
        -> Result<Option<crate::native_window_session_sdk::WindowSession>, CallFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false; let mut remote_exception = false;
        let failure = unsafe { native_window_manager_sdk_open_session(self.object.as_reference(),
            callback.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference),
            &mut remote_exception, output.as_mut_ptr(), &mut present) };
        if failure.is_null() {
            Ok(if present { Some(unsafe { crate::native_window_session_sdk::WindowSession::from_owned_reference(output.assume_init()) }) }
                else { None })
        } else { Err(CallFailure { original: unsafe { CallbackFailure::from_owned_handle(failure) }, remote_exception }) }
    }
    /// Original requested mask mutation on this same captured IWindowManager service.
    pub fn update_display_window_requested_visible_types(&self, display: i32, types: i32)
        -> Result<(), CallFailure> {
        let mut remote_exception = false;
        let failure = unsafe { native_window_manager_sdk_update_display_window_requested_visible_types(
            self.object.as_reference(), display, types, &mut remote_exception) };
        if failure.is_null() { Ok(()) } else { Err(CallFailure {
            original: unsafe { CallbackFailure::from_owned_handle(failure) }, remote_exception }) }
    }
    /// Original nullable per-display Insets controller on this captured service.
    pub fn set_display_window_insets_controller(&self, display: i32,
        controller: Option<&crate::native_display_window_insets_sdk::Controller>) -> Result<(), CallFailure> {
        let mut remote_exception = false;
        let failure = unsafe { native_window_manager_sdk_set_display_window_insets_controller(self.object.as_reference(),
            display, controller.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference),
            &mut remote_exception) };
        if failure.is_null() { Ok(()) } else { Err(CallFailure {
            original: unsafe { CallbackFailure::from_owned_handle(failure) }, remote_exception }) }
    }
    /// Original registerDisplayWindowListener; null is preserved to its real WMS consumer.
    pub fn register_display_window_listener(&self, listener: Option<&crate::native_display_window_listener_sdk::Listener>)
        -> Result<Option<Vec<i32>>, CallFailure> {
        // API: M:android.view.IWindowManager#registerDisplayWindowListener(android.view.IDisplayWindowListener)
        unsafe extern "C" fn receive(output: *mut c_void, values: *const i32, length: usize, present: bool) {
            *output.cast::<Option<Vec<i32>>>() = if present {
                Some(if length == 0 { Vec::new() } else { std::slice::from_raw_parts(values, length).to_vec() })
            } else { None };
        }
        let mut ids = None;
        let mut remote_exception = false;
        let failure = unsafe { native_window_manager_sdk_register_display_window_listener(self.object.as_reference(),
            listener.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference),
            &mut remote_exception, receive, (&mut ids as *mut Option<Vec<i32>>).cast()) };
        if failure.is_null() { Ok(ids) } else { Err(CallFailure {
            original: unsafe { CallbackFailure::from_owned_handle(failure) }, remote_exception }) }
    }
    /// Original nullable controller setter on this captured IWindowManager.
    pub fn set_display_change_window_controller(&self, controller: Option<&Controller>)
        -> Result<(), CallFailure> {
        let mut remote_exception = false;
        let failure = unsafe { native_window_manager_sdk_set_display_change_controller(self.object.as_reference(),
            controller.map_or(std::ptr::null(), |value| value.as_reference() as *const Reference),
            &mut remote_exception) };
        if failure.is_null() { Ok(()) } else {
            Err(CallFailure { original: unsafe { CallbackFailure::from_owned_handle(failure) },
                remote_exception })
        }
    }
}

fn letterbox_status(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        return Ok(());
    }
    let failure = unsafe { CallbackFailure::from_owned_handle(failure) };
    if native_binder_failure_sdk::is_remote_callback_failure(&failure) {
        Err(native_binder_failure_sdk::rethrow_callback_failure_from_system_server(failure))
    } else {
        Err(failure)
    }
}

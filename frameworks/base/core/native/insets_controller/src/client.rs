// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless SDK for the exact active WindowInsetsController returned by View.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Same Root-owned controller and its complete outward lifetime.
#[derive(Clone)]
pub struct WindowInsetsController(Reference);
impl WindowInsetsController{
    /// # Safety
    /// Transfers the exact controller issuer's original owned public reference.
    pub unsafe fn from_owned_reference(value:Reference)->Self{Self(value)}
    /// Original hide; this does not imply that every IME token branch is supplied.
    /// # Safety
    /// Invoke on this window's original UI owner with this complete source live.
    pub unsafe fn hide(&self,types:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_window_insets_controller_sdk_hide(input:*const Reference,types:i32)->*mut c_void;}
        let failure=native_window_insets_controller_sdk_hide(&self.0,types);
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
    /// Original setSystemBarsAppearance(int, int) on this controller.
    /// # Safety
    /// Invoke on this window's original UI owner with this complete source live.
    pub unsafe fn set_system_bars_appearance(&self,appearance:i32,mask:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_window_insets_controller_sdk_set_system_bars_appearance(
            input:*const Reference,appearance:i32,mask:i32)->*mut c_void;}
        let failure=native_window_insets_controller_sdk_set_system_bars_appearance(&self.0,appearance,mask);
        if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original OnBackInvokedCallback parameter of registerOnBackInvokedCallback.
//! No manager/VM type or APP Rust layout crosses this Android API boundary.
use native_application_abi::SharedReference;
use std::ffi::c_void;
#[repr(C)]
#[derive(Clone)]
/// Same original OnBackInvokedCallback and its independently retained declaring code.
pub struct Callback{
    /// Owned original callback instance; retaining this does not invoke it.
    pub instance:SharedReference,
    /// Same complete callback's constructor-issued ObjectToken, never the SDK wrapper address.
    pub identity:u64,
    /// Invoke that same instance's original onBackInvoked and transfer any CF.
    pub invoke:unsafe extern "C" fn(*const c_void)->*mut c_void,
    /// Emit the same original callback's UTF-16 diagnostic text synchronously.
    pub describe:unsafe extern "C" fn(*const c_void,*mut c_void,
        unsafe extern "C" fn(*mut c_void,*const u16,usize)->*mut c_void)->*mut c_void,
}

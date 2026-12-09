// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque framework-connectivity value references for the original no-service NAI constructor.
#![allow(missing_docs)]

use std::{ffi::c_void, ptr::NonNull};

extern "C" {
    fn native_connectivity_link_properties_new(failure:*mut *mut c_void) -> *const c_void;
    fn native_connectivity_link_properties_retain(value: *const c_void);
    fn native_connectivity_link_properties_release(value: *const c_void);
    fn native_connectivity_link_properties_parcel_sensitive(value: *const c_void) -> bool;
    fn native_connectivity_network_score_new_legacy_zero() -> *const c_void;
    fn native_connectivity_network_score_retain(value: *const c_void);
    fn native_connectivity_network_score_release(value: *const c_void);
    fn native_connectivity_network_score_get(
        value: *const c_void,
        legacy_int: *mut i32,
        policies: *mut i64,
        keep_connected_reason: *mut i32,
    );
    fn native_connectivity_network_agent_config_new() -> *const c_void;
    fn native_connectivity_network_agent_config_retain(value: *const c_void);
    fn native_connectivity_network_agent_config_release(value: *const c_void);
    fn native_connectivity_network_agent_config_initial_fields(
        value: *const c_void,
        explicitly_selected: *mut bool,
        accept_unvalidated: *mut bool,
        skip_464xlat: *mut bool,
    );
}

macro_rules! value_client {
    ($name:ident, $new:ident, $retain:ident, $release:ident) => {
        pub struct $name(NonNull<c_void>);
        unsafe impl Send for $name {}
        unsafe impl Sync for $name {}
        impl $name {
            pub fn new() -> Self {
                Self(
                    NonNull::new(unsafe { $new().cast_mut() }).expect("framework value allocation"),
                )
            }
            pub fn as_owner_reference(&self) -> *const c_void {
                self.0.as_ptr()
            }
        }
        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }
        impl Clone for $name {
            fn clone(&self) -> Self {
                unsafe { $retain(self.0.as_ptr()) };
                Self(self.0)
            }
        }
        impl Drop for $name {
            fn drop(&mut self) {
                unsafe { $release(self.0.as_ptr()) };
            }
        }
    };
}

/// One retained original LinkProperties, including its actual Core collection fields.
pub struct LinkProperties(NonNull<c_void>);
unsafe impl Send for LinkProperties{}
unsafe impl Sync for LinkProperties{}
impl Clone for LinkProperties{fn clone(&self)->Self{
    unsafe{native_connectivity_link_properties_retain(self.0.as_ptr());}Self(self.0)
}}
impl Drop for LinkProperties{fn drop(&mut self){unsafe{native_connectivity_link_properties_release(self.0.as_ptr());}}}
value_client!(
    NetworkScore,
    native_connectivity_network_score_new_legacy_zero,
    native_connectivity_network_score_retain,
    native_connectivity_network_score_release
);
value_client!(
    NetworkAgentConfig,
    native_connectivity_network_agent_config_new,
    native_connectivity_network_agent_config_retain,
    native_connectivity_network_agent_config_release
);

impl LinkProperties {
    /// Original no-arg constructor with each required collection's failure
    /// before any subsequent original consumer construction.
    pub fn new()->Result<Self,native_handler_runtime::CallbackFailure>{
        let mut failure=std::ptr::null_mut();
        let value=unsafe{native_connectivity_link_properties_new(&mut failure)};
        if !failure.is_null(){return Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(failure)});}
        Ok(Self(NonNull::new(value.cast_mut()).expect("successful original LinkProperties allocation")))
    }
    /// Borrow only; the caller may not reinterpret this owner's object layout.
    pub fn as_owner_reference(&self)->*const c_void{self.0.as_ptr()}
    pub fn parcel_sensitive_fields(&self) -> bool {
        unsafe { native_connectivity_link_properties_parcel_sensitive(self.0.as_ptr()) }
    }
}

impl NetworkScore {
    /// Exact Builder fields after setLegacyInt(0).build().
    pub fn fields(&self) -> (i32, i64, i32) {
        let mut legacy = 0;
        let mut policies = 0;
        let mut keep = 0;
        unsafe {
            native_connectivity_network_score_get(
                self.0.as_ptr(),
                &mut legacy,
                &mut policies,
                &mut keep,
            )
        };
        (legacy, policies, keep)
    }
}

impl NetworkAgentConfig {
    pub fn initial_fields(&self) -> (bool, bool, bool) {
        let mut explicitly_selected = false;
        let mut accept_unvalidated = false;
        let mut skip_464xlat = false;
        unsafe {
            native_connectivity_network_agent_config_initial_fields(
                self.0.as_ptr(),
                &mut explicitly_selected,
                &mut accept_unvalidated,
                &mut skip_464xlat,
            )
        };
        (explicitly_selected, accept_unvalidated, skip_464xlat)
    }
}

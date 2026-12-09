// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original framework-connectivity value constructors reached by the no-service NAI.
#![allow(missing_docs)]

use std::{ffi::c_void, sync::Arc};

mod link_properties;
pub use link_properties::LinkProperties;

// NetworkScore.Builder().setLegacyInt(0).build(): policies and keep-connected reason remain
// Builder defaults. The legacy score is retained even though FullScore ranking ignores it.
struct NetworkScore {
    legacy_int: i32,
    policies: i64,
    keep_connected_reason: i32,
}

// NetworkAgentConfig() is mutable for real agents; the no-service NAI reads these initial
// public fields only during its constructor and never publishes the sentinel to applications.
#[allow(dead_code)] // Original mutable fields remain at their constructor defaults for the sentinel.
struct NetworkAgentConfig {
    explicitly_selected: bool,
    accept_unvalidated: bool,
    skip_464xlat: bool,
    has_shown_broken: bool,
    legacy_type: i32,
    legacy_sub_type: i32,
}

/// Original LinkProperties() allocation and ordered collection initializers.
/// # Safety
/// failure is writable for one owned CF; success owns the returned same value.
// API: C:android.net.LinkProperties#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_link_properties_new(failure:*mut *mut c_void) -> *const c_void {
    failure.write(std::ptr::null_mut());
    match LinkProperties::new(){Ok(value)=>Arc::into_raw(value).cast(),Err(original)=>{
        failure.write(original.into_owned_handle());std::ptr::null()
    }}
}

#[no_mangle]
pub extern "C" fn native_connectivity_network_score_new_legacy_zero() -> *const c_void {
    Arc::into_raw(Arc::new(NetworkScore {
        legacy_int: 0,
        policies: 0,
        keep_connected_reason: 0,
    }))
    .cast()
}

#[no_mangle]
pub extern "C" fn native_connectivity_network_agent_config_new() -> *const c_void {
    Arc::into_raw(Arc::new(NetworkAgentConfig {
        explicitly_selected: false,
        accept_unvalidated: false,
        skip_464xlat: false,
        has_shown_broken: false,
        legacy_type: -1,
        legacy_sub_type: -1,
    }))
    .cast()
}

macro_rules! retain_release {
    ($retain:ident, $release:ident, $type:ty) => {
        /// # Safety
        /// `value` must be a live handle from the matching type's constructor, with a
        /// strong reference held throughout this call.
        #[no_mangle]
        pub unsafe extern "C" fn $retain(value: *const c_void) {
            Arc::increment_strong_count(value.cast::<$type>());
        }
        /// # Safety
        /// `value` must be a matching constructor handle with one owned strong
        /// reference to transfer to this call. That reference must not be used again.
        #[no_mangle]
        pub unsafe extern "C" fn $release(value: *const c_void) {
            Arc::decrement_strong_count(value.cast::<$type>());
        }
    };
}
retain_release!(
    native_connectivity_link_properties_retain,
    native_connectivity_link_properties_release,
    LinkProperties
);
retain_release!(
    native_connectivity_network_score_retain,
    native_connectivity_network_score_release,
    NetworkScore
);
retain_release!(
    native_connectivity_network_agent_config_retain,
    native_connectivity_network_agent_config_release,
    NetworkAgentConfig
);

/// # Safety
/// `score` must be a live NetworkScore handle retained throughout the call.
/// Output pointers must be aligned, writable for their types, and non-overlapping.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_network_score_get(
    score: *const c_void,
    legacy_int: *mut i32,
    policies: *mut i64,
    keep_connected_reason: *mut i32,
) {
    let score = &*score.cast::<NetworkScore>();
    *legacy_int = score.legacy_int;
    *policies = score.policies;
    *keep_connected_reason = score.keep_connected_reason;
}

/// # Safety
/// `config` must be a live NetworkAgentConfig handle retained throughout the call.
/// Output pointers must be aligned, writable for their types, and non-overlapping.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_network_agent_config_initial_fields(
    config: *const c_void,
    explicitly_selected: *mut bool,
    accept_unvalidated: *mut bool,
    skip_464xlat: *mut bool,
) {
    let config = &*config.cast::<NetworkAgentConfig>();
    *explicitly_selected = config.explicitly_selected;
    *accept_unvalidated = config.accept_unvalidated;
    *skip_464xlat = config.skip_464xlat;
}

/// # Safety
/// `properties` must be a live LinkProperties handle retained throughout the call.
#[no_mangle]
pub unsafe extern "C" fn native_connectivity_link_properties_parcel_sensitive(
    properties: *const c_void,
) -> bool {
    (*properties.cast::<LinkProperties>()).parcel_sensitive_fields
}

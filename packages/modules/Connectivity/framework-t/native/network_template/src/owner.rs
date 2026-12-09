// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared `android.net.NetworkTemplate` value owner for the policy-file builder path.
#![allow(missing_docs)]

use std::ffi::c_void;
use std::slice;
use std::sync::Arc;

#[repr(C)]
pub struct PolicyBuilderInput {
    match_rule: i32,
    metered: i32,
    subscriber_match_rule: i32,
    subscriber_id: *const u8,
    subscriber_id_len: usize,
    network_id: *const u8,
    network_id_len: usize,
}

#[repr(C)]
pub struct PolicyPersistenceFields {
    match_rule: i32,
    subscriber_id: *const u8,
    subscriber_id_len: usize,
    network_id: *const u8,
    network_id_len: usize,
    meteredness: i32,
}

#[derive(Eq, PartialEq)]
#[allow(dead_code)] // The unmodified Builder defaults participate in value equality.
struct Template {
    match_rule: i32,
    subscriber_ids: Vec<String>,
    wifi_network_keys: Vec<String>,
    metered: i32,
    roaming: i32,
    default_network: i32,
    rat_type: i32,
    oem_managed: i32,
}

#[repr(C)]
pub struct IdentityFields {
    network_type: i32,
    rat_type: i32,
    subscriber_id: *const u16,
    subscriber_id_len: usize,
    wifi_network_key: *const u16,
    wifi_network_key_len: usize,
    roaming: bool,
    metered: bool,
    default_network: bool,
    oem_managed: i32,
}

fn optional_equals(value: *const u16, length: usize, expected: &str) -> bool {
    if value.is_null() {
        return false;
    }
    let units = unsafe { slice::from_raw_parts(value, length) };
    expected.encode_utf16().eq(units.iter().copied())
}

fn matches_any(values: &[String], candidate: *const u16, length: usize) -> bool {
    values.is_empty()
        || values
            .iter()
            .any(|value| optional_equals(candidate, length, value))
}

fn optional_string(pointer: *const u8, length: usize) -> Result<Option<String>, i32> {
    if pointer.is_null() {
        return Ok(None);
    }
    let bytes = unsafe { slice::from_raw_parts(pointer, length) };
    String::from_utf8(bytes.to_vec()).map(Some).map_err(|_| 5)
}

// NetworkTemplate.getSubscriberIds/getWifiNetworkKeys creates an ArraySet from the stored
// array before iterator().next(). ArraySet orders String entries by signed Java hash; equal
// hashes retain their stored-array order. The current restored Builder creates at most one,
// but this also preserves the original selection if the owner later admits multiple keys.
fn first_array_set_string(values: &[String]) -> Option<&String> {
    values.iter().min_by_key(|value| value.encode_utf16().fold(0i32,
        |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit))))
}

/// Reads the original template's fields for NetworkPolicyManagerService.writePolicyAL.
/// String pointers borrow this immutable owner object only for the caller's synchronous copy.
///
/// # Safety
/// `template` borrows a live NetworkTemplate owner reference and `output` is writable.
#[no_mangle]
pub unsafe extern "C" fn native_network_template_policy_persistence_fields(
    template: *const c_void,
    output: &mut PolicyPersistenceFields,
) {
    let template = &*template.cast::<Template>();
    let subscriber = first_array_set_string(&template.subscriber_ids);
    let network = first_array_set_string(&template.wifi_network_keys);
    *output = PolicyPersistenceFields {
        match_rule: template.match_rule,
        subscriber_id: subscriber.map_or(std::ptr::null(), |value| value.as_ptr()),
        subscriber_id_len: subscriber.map_or(0, String::len),
        network_id: network.map_or(std::ptr::null(), |value| value.as_ptr()),
        network_id_len: network.map_or(0, String::len),
        meteredness: template.metered,
    };
}

/// # Safety
/// `input` and `error` must be valid, aligned borrows for this call. Non-null string pointers
/// must address `*_len` readable bytes. The returned reference belongs to this owner DSO and
/// must eventually be released exactly once through `native_network_template_release`.
#[no_mangle]
pub unsafe extern "C" fn native_network_template_from_policy(
    input: &PolicyBuilderInput,
    error: &mut i32,
) -> *const c_void {
    // Builder(matchRule) checks this before setters. MATCH_PROXY is known but not requestable.
    if !matches!(input.match_rule, 1 | 4 | 5 | 8 | 10 | 11) {
        *error = 1;
        return std::ptr::null();
    }
    let subscriber = match optional_string(input.subscriber_id, input.subscriber_id_len) {
        Ok(value) => value,
        Err(code) => {
            *error = code;
            return std::ptr::null();
        }
    };
    let network = match optional_string(input.network_id, input.network_id_len) {
        Ok(value) => value,
        Err(code) => {
            *error = code;
            return std::ptr::null();
        }
    };
    // readPolicyAL calls Set.of(subscriberId) only for EXACT, before setWifiNetworkKeys.
    let subscriber_ids = if input.subscriber_match_rule == 0 {
        match subscriber {
            Some(id) => vec![id],
            None => {
                *error = 2;
                return std::ptr::null();
            }
        }
    } else {
        Vec::new()
    };
    let wifi_network_keys: Vec<String> = network.into_iter().collect();
    if !matches!(input.match_rule, 4 | 11) && !wifi_network_keys.is_empty() {
        *error = 4;
        return std::ptr::null();
    }
    // Builder.build eventually invokes NetworkTemplate's CARRIER-ID validation.
    if input.match_rule == 10 && subscriber_ids.is_empty() {
        *error = 3;
        return std::ptr::null();
    }
    *error = 0;
    Arc::into_raw(Arc::new(Template {
        match_rule: input.match_rule,
        subscriber_ids,
        wifi_network_keys,
        metered: input.metered,
        roaming: -1,
        default_network: -1,
        rat_type: -1,
        oem_managed: -1,
    }))
    .cast()
}

/// Constructs the reached Builder forms for NetworkStats sampling and NPMS usage callbacks.
/// All other Builder rules retain their existing owner entry and validation.
#[no_mangle]
pub extern "C" fn native_network_template_for_poll(match_rule: i32) -> *const c_void {
    let metered = match match_rule {
        1 => 1,  // Builder(MATCH_MOBILE).setMeteredness(METERED_YES).build()
        2 => -1, // Builder(MATCH_MOBILE).build()
        4 => -1, // Builder(MATCH_WIFI).build()
        _ => return std::ptr::null(),
    };
    Arc::into_raw(Arc::new(Template {
        match_rule: if match_rule == 2 { 1 } else { match_rule },
        subscriber_ids: Vec::new(),
        wifi_network_keys: Vec::new(),
        metered,
        roaming: -1,
        default_network: -1,
        rat_type: -1,
        oem_managed: -1,
    }))
    .cast()
}

/// Executes NetworkTemplate.matches for the reached mobile/Wi-Fi rule set.
/// Returns -1 for another rule so the caller cannot mistake absent matching for false.
///
/// # Safety
/// `template` and `identity` borrow live owner values. Non-null UTF-16 pointers cover
/// their lengths until this synchronous call returns.
#[no_mangle]
pub unsafe extern "C" fn native_network_template_matches_for_poll(
    template: *const c_void,
    identity: *const IdentityFields,
) -> i32 {
    let template = &*template.cast::<Template>();
    let ident = &*identity;
    if !matches!(template.match_rule, 1 | 4) {
        return -1;
    }
    if !(template.metered == -1
        || template.metered == 1 && ident.metered
        || template.metered == 0 && !ident.metered)
    {
        return 0;
    }
    if !(template.roaming == -1
        || template.roaming == 1 && ident.roaming
        || template.roaming == 0 && !ident.roaming)
    {
        return 0;
    }
    if !(template.default_network == -1
        || template.default_network == 1 && ident.default_network
        || template.default_network == 0 && !ident.default_network)
    {
        return 0;
    }
    if !(template.oem_managed == -1
        || template.oem_managed == -2 && ident.oem_managed != 0
        || template.oem_managed == ident.oem_managed)
    {
        return 0;
    }
    let matched = match template.match_rule {
        1 => {
            ident.network_type == 6
                || (ident.network_type == 0
                    && template.rat_type == -1
                    && matches_any(
                        &template.subscriber_ids,
                        ident.subscriber_id,
                        ident.subscriber_id_len,
                    ))
        }
        4 => match ident.network_type {
            1 => {
                matches_any(
                    &template.subscriber_ids,
                    ident.subscriber_id,
                    ident.subscriber_id_len,
                ) && matches_any(
                    &template.wifi_network_keys,
                    ident.wifi_network_key,
                    ident.wifi_network_key_len,
                )
            }
            13 => template.wifi_network_keys.is_empty(),
            _ => false,
        },
        _ => unreachable!(),
    };
    i32::from(matched)
}

/// # Safety
/// `template` must be a live reference returned by this owner; the caller retains the newly
/// acquired strong reference and must release it separately.
#[no_mangle]
pub unsafe extern "C" fn native_network_template_retain(template: *const c_void) {
    Arc::increment_strong_count(template.cast::<Template>());
}

/// # Safety
/// `template` must be one owned strong reference from this owner and must not be used after its
/// final release.
#[no_mangle]
pub unsafe extern "C" fn native_network_template_release(template: *const c_void) {
    Arc::decrement_strong_count(template.cast::<Template>());
}

/// # Safety
/// Both pointers must borrow live NetworkTemplate references from this owner for the call.
#[no_mangle]
pub unsafe extern "C" fn native_network_template_equal(
    left: *const c_void,
    right: *const c_void,
) -> bool {
    *left.cast::<Template>() == *right.cast::<Template>()
}

/// # Safety
/// `template` must borrow a live NetworkTemplate reference from this owner for the call.
#[no_mangle]
pub unsafe extern "C" fn native_network_template_persistable(template: *const c_void) -> bool {
    let template = &*template.cast::<Template>();
    match template.match_rule {
        5 | 8 => true,
        1 | 10 => !template.subscriber_ids.is_empty() && template.metered == 1,
        4 => !template.subscriber_ids.is_empty() || !template.wifi_network_keys.is_empty(),
        _ => false,
    }
}

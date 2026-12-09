// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque client of the one process-shared `NetworkTemplate` value owner.
#![allow(missing_docs)]

use std::ffi::c_void;
use std::ptr::NonNull;

#[repr(C)]
struct PolicyBuilderInput {
    match_rule: i32,
    metered: i32,
    subscriber_match_rule: i32,
    subscriber_id: *const u8,
    subscriber_id_len: usize,
    network_id: *const u8,
    network_id_len: usize,
}

#[repr(C)]
struct RawPolicyPersistenceFields {
    match_rule: i32,
    subscriber_id: *const u8,
    subscriber_id_len: usize,
    network_id: *const u8,
    network_id_len: usize,
    meteredness: i32,
}

/// The four original NetworkTemplate values observed by policy-file persistence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PolicyTemplateFields {
    /// Original match rule, including MATCH_CARRIER for restored carrier policies.
    pub match_rule: i32,
    /// First subscriber ID in getSubscriberIds()' ArraySet order, if any.
    pub subscriber_id: Option<String>,
    /// First Wi-Fi network key in getWifiNetworkKeys()' ArraySet order, if any.
    pub network_id: Option<String>,
    /// Original template meteredness, not the NetworkPolicy.metered flag.
    pub meteredness: i32,
}

fn copy_owner_string(pointer: *const u8, length: usize) -> Option<String> {
    if pointer.is_null() { return None; }
    let bytes = unsafe { std::slice::from_raw_parts(pointer, length) };
    Some(std::str::from_utf8(bytes).expect("NetworkTemplate owner emits UTF-8").to_owned())
}

#[repr(C)]
struct IdentityFields {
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

/// Borrowed original NetworkIdentity fields used by NetworkTemplate.matches.
pub struct IdentityView<'a> {
    pub network_type: i32,
    pub rat_type: i32,
    pub subscriber_id: Option<&'a [u16]>,
    pub wifi_network_key: Option<&'a [u16]>,
    pub roaming: bool,
    pub metered: bool,
    pub default_network: bool,
    pub oem_managed: i32,
}

/// A template rule outside the reached mobile/Wi-Fi sampling path.
#[derive(Debug)]
pub struct UnsupportedPollRule;
impl std::fmt::Display for UnsupportedPollRule {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("unsupported NetworkTemplate sampling rule")
    }
}
impl std::error::Error for UnsupportedPollRule {}

/// Borrows an existing Template owner reference; no Rust layout crosses products.
///
/// # Safety
/// `template` must remain live for this synchronous call.
pub unsafe fn matches_poll_reference(
    template: *const c_void,
    identity: &IdentityView<'_>,
) -> Result<bool, UnsupportedPollRule> {
    let (subscriber_id, subscriber_id_len) = identity
        .subscriber_id
        .map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
    let (wifi_network_key, wifi_network_key_len) = identity
        .wifi_network_key
        .map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
    let fields = IdentityFields {
        network_type: identity.network_type,
        rat_type: identity.rat_type,
        subscriber_id,
        subscriber_id_len,
        wifi_network_key,
        wifi_network_key_len,
        roaming: identity.roaming,
        metered: identity.metered,
        default_network: identity.default_network,
        oem_managed: identity.oem_managed,
    };
    match native_network_template_matches_for_poll(template, &fields) {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(UnsupportedPollRule),
    }
}

extern "C" {
    fn native_network_template_from_policy(
        input: &PolicyBuilderInput,
        error: &mut i32,
    ) -> *const c_void;
    fn native_network_template_retain(template: *const c_void);
    fn native_network_template_release(template: *const c_void);
    fn native_network_template_equal(left: *const c_void, right: *const c_void) -> bool;
    fn native_network_template_persistable(template: *const c_void) -> bool;
    fn native_network_template_for_poll(match_rule: i32) -> *const c_void;
    fn native_network_template_matches_for_poll(
        template: *const c_void,
        identity: *const IdentityFields,
    ) -> i32;
    fn native_network_template_policy_persistence_fields(
        template: *const c_void,
        output: &mut RawPolicyPersistenceFields,
    );
}

#[derive(Debug)]
pub enum BuildError {
    InvalidMatchRule,
    NullSubscriberId,
    EmptyCarrierSubscriberIds,
    NonWifiNetworkKeys,
    InvalidUtf8,
}
impl std::fmt::Display for BuildError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "NetworkTemplate.Builder failed: {self:?}")
    }
}
impl std::error::Error for BuildError {}

/// Original immutable NetworkTemplate object, retained in the framework-t owner DSO.
pub struct NetworkTemplate(NonNull<c_void>);
unsafe impl Send for NetworkTemplate {}
unsafe impl Sync for NetworkTemplate {}
/// Retains a borrowed owner pointer for an asynchronous observer or Binder-local call.
/// Null remains the Java-null template and is validated by the receiving service.
/// # Safety
/// Non-null pointer must be a live NetworkTemplate owner reference for this call.
pub unsafe fn retain_owner_reference(template: *const c_void) -> Option<NetworkTemplate> {
    let template = NonNull::new(template.cast_mut())?;
    native_network_template_retain(template.as_ptr());
    Some(NetworkTemplate(template))
}
impl NetworkTemplate {
    /// Original Builder(MATCH_MOBILE).build(), including METERED_ALL.
    pub fn mobile() -> Self {
        Self(
            NonNull::new(unsafe { native_network_template_for_poll(2) }.cast_mut())
                .expect("valid mobile NetworkTemplate Builder"),
        )
    }
    /// Original Builder(MATCH_MOBILE).setMeteredness(METERED_YES).build().
    pub fn mobile_metered() -> Self {
        Self(
            NonNull::new(unsafe { native_network_template_for_poll(1) }.cast_mut())
                .expect("valid mobile NetworkTemplate Builder"),
        )
    }
    /// Original Builder(MATCH_WIFI).build().
    pub fn wifi() -> Self {
        Self(
            NonNull::new(unsafe { native_network_template_for_poll(4) }.cast_mut())
                .expect("valid Wi-Fi NetworkTemplate Builder"),
        )
    }
    /// The exact Builder operations used by API-34 NPMS.readPolicyAL, in source order.
    pub fn from_policy_restore(
        match_rule: i32,
        metered: i32,
        subscriber_match_rule: i32,
        subscriber_id: Option<&str>,
        network_id: Option<&str>,
    ) -> Result<Self, BuildError> {
        let input = PolicyBuilderInput {
            match_rule,
            metered,
            subscriber_match_rule,
            subscriber_id: subscriber_id.map_or(std::ptr::null(), str::as_ptr),
            subscriber_id_len: subscriber_id.map_or(0, str::len),
            network_id: network_id.map_or(std::ptr::null(), str::as_ptr),
            network_id_len: network_id.map_or(0, str::len),
        };
        let mut error = 0;
        let value = unsafe { native_network_template_from_policy(&input, &mut error) };
        NonNull::new(value.cast_mut()).map(Self).ok_or(match error {
            1 => BuildError::InvalidMatchRule,
            2 => BuildError::NullSubscriberId,
            3 => BuildError::EmptyCarrierSubscriberIds,
            4 => BuildError::NonWifiNetworkKeys,
            _ => BuildError::InvalidUtf8,
        })
    }
    pub fn is_persistable(&self) -> bool {
        unsafe { native_network_template_persistable(self.0.as_ptr()) }
    }
    /// Snapshots only the values writePolicyAL reads, without rebuilding the owner template.
    pub fn policy_persistence_fields(&self) -> PolicyTemplateFields {
        let mut raw = RawPolicyPersistenceFields {
            match_rule: 0, subscriber_id: std::ptr::null(), subscriber_id_len: 0,
            network_id: std::ptr::null(), network_id_len: 0, meteredness: 0,
        };
        unsafe { native_network_template_policy_persistence_fields(self.0.as_ptr(), &mut raw) };
        PolicyTemplateFields {
            match_rule: raw.match_rule,
            subscriber_id: copy_owner_string(raw.subscriber_id, raw.subscriber_id_len),
            network_id: copy_owner_string(raw.network_id, raw.network_id_len),
            meteredness: raw.meteredness,
        }
    }
    pub fn as_owner_reference(&self) -> *const c_void {
        self.0.as_ptr()
    }
}
impl Clone for NetworkTemplate {
    fn clone(&self) -> Self {
        unsafe { native_network_template_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for NetworkTemplate {
    fn drop(&mut self) {
        unsafe { native_network_template_release(self.0.as_ptr()) };
    }
}
impl PartialEq for NetworkTemplate {
    fn eq(&self, other: &Self) -> bool {
        unsafe { native_network_template_equal(self.0.as_ptr(), other.0.as_ptr()) }
    }
}
impl Eq for NetworkTemplate {}

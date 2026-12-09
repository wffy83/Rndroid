// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Client of the original process-shared Framework Settings.NameValueCache provider holder.

use native_content_resolver_abi as abi;
use crate::native_content_runtime::{ContentError, ContentResolverClient, ProviderLeaseClient,
    import_content_error};
use std::ffi::c_void;

pub(in crate::native_content_settings_client) const GLOBAL: u32 = 0;
pub(in crate::native_content_settings_client) const SECURE: u32 = 1;
pub(in crate::native_content_settings_client) const SYSTEM: u32 = 2;

extern "C" {
    fn native_settings_config_read_app(resolver: *const abi::Resolver, user: i32,
        prefix: abi::Bytes, names: *const abi::Bytes, names_len: usize, output: *mut c_void,
        entry: unsafe extern "C" fn(*mut c_void, abi::Bytes, bool, abi::Bytes),
        error: abi::ErrorReceiver) -> bool;

    fn native_settings_name_value_get_provider(resolver: *const abi::Resolver, table: u32,
        user_id: i32, output: *mut c_void, result: abi::ProviderReceiver,
        error: abi::ErrorReceiver);
}

#[derive(Default)]
struct PrefixOutput {
    values: std::collections::BTreeMap<String, Option<String>>,
    error: Option<ContentError>,
}

pub(in crate::native_content_settings_client) fn read_prefix(resolver: &ContentResolverClient, user: i32, prefix: &str, names: &[String])
    -> Result<std::collections::BTreeMap<String, Option<String>>, ContentError> {
    let reference = resolver.as_c_reference();
    let names = names.iter().map(|name| abi::Bytes { data: name.as_ptr(), len: name.len() }).collect::<Vec<_>>();
    let mut output = PrefixOutput::default();
    let success = unsafe { native_settings_config_read_app(&reference, user,
        abi::Bytes { data: prefix.as_ptr(), len: prefix.len() }, names.as_ptr(), names.len(),
        (&mut output as *mut PrefixOutput).cast(), receive_entry, receive_prefix_error) };
    if success { Ok(output.values) } else { Err(output.error.expect("Config original error callback")) }
}

unsafe extern "C" fn receive_entry(output: *mut c_void, name: abi::Bytes, present: bool, value: abi::Bytes) {
    unsafe fn text(bytes: abi::Bytes) -> String {
        let bytes = if bytes.len == 0 { &[] } else { std::slice::from_raw_parts(bytes.data, bytes.len) };
        std::str::from_utf8_unchecked(bytes).to_owned()
    }
    (*output.cast::<PrefixOutput>()).values.insert(text(name), if present { Some(text(value)) } else { None });
}
unsafe extern "C" fn receive_prefix_error(output: *mut c_void, error: *const abi::Error) {
    (*output.cast::<PrefixOutput>()).error = Some(import_content_error(error));
}

pub(in crate::native_content_settings_client) fn read_app(resolver: &ContentResolverClient, table: u32, user: i32, name: &str)
    -> Result<Option<String>, ContentError> {
    native_settings_app_sdk::read_app(resolver.as_sdk_reference(), table, user, name)
}

pub(in crate::native_content_settings_client) fn provider(resolver: &ContentResolverClient, table: u32, user_id: i32)
    -> Result<ProviderLeaseClient, ContentError> {
    let reference = resolver.as_c_reference();
    let mut output = None;
    unsafe { native_settings_name_value_get_provider(&reference, table, user_id,
        (&mut output as *mut Option<Result<ProviderLeaseClient, ContentError>>).cast(),
        receive_provider, receive_error); }
    output.expect("Settings shared holder must complete provider lookup")
}

unsafe extern "C" fn receive_provider(output: *mut c_void, provider: abi::Provider) {
    *output.cast::<Option<Result<ProviderLeaseClient, ContentError>>>() =
        Some(Ok(ProviderLeaseClient::from_owned(provider)));
}

unsafe extern "C" fn receive_error(output: *mut c_void, error: *const abi::Error) {
    *output.cast::<Option<Result<ProviderLeaseClient, ContentError>>>() =
        Some(Err(import_content_error(error)));
}

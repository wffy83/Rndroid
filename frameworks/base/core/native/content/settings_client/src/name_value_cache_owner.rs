// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-shared Settings.NameValueCache provider holders.
//!
//! This owner is folded once into the shared Framework artifact, never into the Settings client
//! or an APP image. The original Context resolver allocates ProviderLease and executes calls; it
//! retains the one Global/Secure/System holder per process and has no Settings data authority.

#![allow(missing_docs)]

use native_content_resolver_abi as abi;
use crate::native_content_runtime::{ContentError, ContentResolverClient, ProviderLeaseClient,
    export_content_error};
use std::ffi::c_void;
use once_cell::sync::Lazy;
use std::sync::Mutex;
mod app_cache;
pub(crate) mod logging;

// Settings' original process-static flag and independent lock, not a provider/holder fact.
static IN_SYSTEM_SERVER: Mutex<bool> = Mutex::new(false);
fn is_in_system_server() -> bool {
    *IN_SYSTEM_SERVER.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// Original Settings.setInSystemServer, called at SettingsProvider.onCreate's first action.
// API: M:android.provider.Settings#setInSystemServer()
#[no_mangle]
pub extern "C" fn native_settings_set_in_system_server() {
    *IN_SYSTEM_SERVER.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
}

struct HolderState {
    resolver: Option<ContentResolverClient>,
    provider: Option<ProviderLeaseClient>,
}

struct Holder(Mutex<HolderState>, Mutex<app_cache::AppValueCache>);
impl Holder {
    fn new() -> Self { Self(Mutex::new(HolderState { resolver: None, provider: None }),
        Mutex::new(app_cache::AppValueCache::default())) }

    fn get(&self, current: ContentResolverClient, user_id: i32)
        -> Result<ProviderLeaseClient, ContentError> {
        let mut state = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(provider) = &state.provider { return Ok(provider.clone()); }
        let provider = current.acquire_stable("settings", user_id)?;
        state.provider = Some(provider.clone());
        // The current resolver owns the ProviderLease's connection/refcount bookkeeping. Keep
        // its original image mapped and state live until this process-static holder releases.
        state.resolver = Some(current);
        Ok(provider)
    }
}

struct NameValueHolders {
    global: Holder,
    secure: Holder,
    system: Holder,
    config: Holder,
}
static HOLDERS: Lazy<NameValueHolders> = Lazy::new(|| NameValueHolders {
    global: Holder::new(), secure: Holder::new(), system: Holder::new(), config: Holder::new(),
});

fn holder(table: u32) -> Result<&'static Holder, ContentError> {
    match table {
        0 => Ok(&HOLDERS.global),
        1 => Ok(&HOLDERS.secure),
        2 => Ok(&HOLDERS.system),
        3 => Ok(&HOLDERS.config),
        _ => Err(ContentError::Operation("unsupported Settings table".to_owned())),
    }
}

/// Returns one owned provider handle from the original process-static table holder.
/// # Safety
/// `resolver` must reference a live resolver ABI view. Exactly one result/error callback runs
/// synchronously; the result transfers one retained ProviderLease reference to the receiver.
#[no_mangle]
pub unsafe extern "C" fn native_settings_name_value_get_provider(
    resolver: *const abi::Resolver, table: u32, user_id: i32, output: *mut c_void,
    result: abi::ProviderReceiver, error: abi::ErrorReceiver,
) {
    let Some(resolver) = resolver.as_ref() else {
        return export_content_error(ContentError::NullPointer("Settings resolver".to_owned()),
            output, error);
    };
    let table = match holder(table) {
        Ok(table) => table,
        Err(cause) => return export_content_error(cause, output, error),
    };
    (resolver.retain)(resolver.data);
    let current = ContentResolverClient::from_owned(*resolver);
    match table.get(current, user_id) {
        Ok(provider) => {
            let view = provider.as_c_reference();
            (view.retain)(view.data);
            result(output, view);
        }
        Err(cause) => export_content_error(cause, output, error),
    }
}

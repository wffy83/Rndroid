// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/AttributionSource.java
// Copyright (C) 2021 The Android Open Source Project

//! Native form of the reached AttributionSource(uid, packageName, attributionTag) constructor.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_process_uid;
#[cfg(not(native_framework_libcore))]
extern crate self as native_attribution_source_client;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_thread_package_manager;
#[cfg(not(native_framework_libcore))]
extern crate native_attribution_source;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
use native_handler_runtime::CallbackFailure;
pub use crate::native_attribution_source::StateObject;

/// Original diagnostic over the same actual State owner, preserving its dependency cause.
pub fn object_to_string(source: &StateObject) -> Result<Vec<u16>, CallbackFailure> {
    crate::native_attribution_source::attribution_to_string_utf16(source).map_err(CallbackFailure::new)
}

/// Original checkCallingUid, sampling the live Binder identity at this call.
/// The root/system-app-id exceptions remain after ServiceImplHelper's clear.
pub fn check_calling_uid(source: &AttributionSourceState) -> bool {
    let uid = native_binder_process::BinderTransactionContext::capture().calling_uid() as i32;
    uid == 0 || uid % 100_000 == 1000 || uid == source.uid
}
/// Original enforceCallingUid, rereading the current UID for its error message.
pub fn enforce_calling_uid(source: &AttributionSourceState) -> Result<(), CallbackFailure> {
    if check_calling_uid(source) { return Ok(()); }
    let uid = native_binder_process::BinderTransactionContext::capture().calling_uid();
    Err(native_throwable_sdk::security_message(Some(&format!(
        "Calling uid: {uid} doesn't match source uid: {}", source.uid)
        .to_utf16_vec())))
}

/// Copies canonical immutable constructor fields for a state/Parcel carrier, retaining the
/// SAME Binder identities recursively. This does not resolve, register or replace tokens.
pub fn copy_state(source: &AttributionSourceState) -> AttributionSourceState {
    AttributionSourceState { r#pid: source.pid, uid: source.uid,
        r#packageName: source.packageName.clone(), r#attributionTag: source.attributionTag.clone(),
        token: source.token.clone(), r#renouncedPermissions: source.renouncedPermissions.clone(),
        r#next: source.next.iter().map(copy_state).collect() }
}

/// The original Parcelable constructor's post-read validation. A local asInterface call
/// does not invoke it. UID is checked before invalidating an unavailable one-way PID.
pub fn from_parcel_state(mut source: AttributionSourceState)
    -> Result<AttributionSourceState, CallbackFailure> {
    if !native_binder_process::is_directly_handling_transaction() {
        return Err(native_throwable_sdk::security_message(Some(
            &"AttributionSource should be unparceled during a binder transaction for proper verification."
                .to_utf16_vec())));
    }
    enforce_calling_uid(&source)?;
    let pid = native_binder_process::calling_pid();
    if pid == 0 { source.pid = -1; }
    if source.pid != -1 && native_binder_process::calling_pid() != source.pid {
        let pid = native_binder_process::calling_pid();
        let message = if pid == 0 { "Calling pid unavailable due to oneway Binder call.".into() }
            else { format!("Calling pid: {pid} doesn't match source pid: {}", source.pid) };
        return Err(native_throwable_sdk::security_message(Some(&message.to_utf16_vec())));
    }
    Ok(source)
}

/// AttributionSource.isTrusted: a null token short-circuits before Context service lookup.
/// Context retains its own cached PermissionManager; caller identity is never cleared here.
pub fn is_trusted(source: &AttributionSourceState,
    context: &native_context_abi::ContextAttributionTrust) -> binder::Result<bool> {
    if source.token.is_none() { return Ok(false); }
    let mut parcel = binder::binder_impl::Parcel::new();
    parcel.write(source)?;
    unsafe { parcel.set_data_position(0)?; }
    context.registered(&mut parcel)
}

pub use crate::native_attribution_source::default_token;

/// Constructs the original one-link value with PID_UNKNOWN and the shared default token.
/// No token registration, PID substitution, identity clearing, or chain fabrication occurs.
pub fn from_uid(
    uid: i32,
    package_name: Option<String>,
    attribution_tag: Option<String>,
) -> AttributionSourceState {
    let token = default_token();
    AttributionSourceState {
        r#pid: -1,
        uid,
        r#packageName: package_name,
        r#attributionTag: attribution_tag,
        token: Some(token),
        r#renouncedPermissions: None,
        r#next: Vec::new(),
    }
}

/// Original process attribution resolution: prefer the current Application's inherited
/// Context source; only its actual absence enters the AppGlobals PackageManager fallback.
/// No Binder identity is cleared, no Context substitute is installed, and no cache is added.
pub fn my_attribution_source() -> Result<AttributionSourceState, CallbackFailure> {
    if let Some(source) = crate::native_activity_thread_package_manager::current_attribution_source()? {
        return Ok(source);
    }
    let mut uid = native_process_uid::my_uid();
    if uid == 0 { uid = 1000; } // Process.ROOT_UID -> Process.SYSTEM_UID.
    let fallback = (|| {
        let pid = unsafe { libc::getpid() };
        let manager = crate::native_activity_thread_package_manager::get_package_manager()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager = native_package_uid_abi::from_original_binder(manager)
            .map_err(|error| native_binder_failure_sdk::status_to_callback_failure(
                binder::Status::from(error)))?;
        let packages = manager.getPackageNamesForUid(uid)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package = packages.first().cloned().ok_or_else(||
            native_throwable_sdk::array_index_out_of_bounds_message(
                Some(&"length=0; index=0".to_utf16_vec())))?;
        // Builder.build uses the original shared default token after evaluating pid/package.
        let mut source = from_uid(uid, package, None);
        source.r#pid = pid;
        Ok(source)
    })();
    match fallback {
        Ok(source) => Ok(source),
        Err(failure) => {
            // The original catches Exception, not Error or an unknown Native failure.
            // These facts come from the retained Throwable producer, never class text/status.
            let caught = native_throwable_sdk::borrowed_readout(&failure).map_or(false,
                |readout| !readout.context.is_null()
                    && !readout.operations.java_error && !readout.operations.thread_death
                    && (readout.operations.runtime_exception || readout.operations.unknown_host
                        || readout.operations.dead_system
                        || native_binder_death::is_remote_callback_failure(&failure)));
            if !caught { return Err(failure); }
            drop(failure); // ignored Exception scope ends before the final constructor.
            Err(native_throwable_sdk::illegal_state_message(
                Some(&"Failed to resolve AttributionSource".to_utf16_vec())))
        }
    }
}

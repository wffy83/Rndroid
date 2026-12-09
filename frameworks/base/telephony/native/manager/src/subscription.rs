// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SubscriptionManager queries; service and value caches have distinct shared owners.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub use native_subscription_listener_sdk::{OnSubscriptionsChangedListener, SubscriptionListenerReference};
use binder::{FromIBinder, SpIBinder, Status};
use binder::unstable_api::{AIBinder, new_spibinder};
use native_subscription_query_aidl::aidl::com::android::internal::telephony::ISub::ISub;
use std::ffi::c_void;
use native_context_abi::StatusRef;
type Complete = unsafe extern "C" fn(*mut c_void, i32, StatusRef);
type Compute = unsafe extern "C" fn(*mut c_void, Complete, *mut c_void);
extern "C" {
    fn native_subscription_default_cache_query(context: *mut c_void, compute: Compute,
        complete: Complete, output: *mut c_void);
    fn native_subscription_slot_cache_query(slot: i32, context: *mut c_void, compute: Compute,
        complete: Complete, output: *mut c_void);
    fn AIBinder_incStrong(binder: *mut AIBinder);
    fn native_telephony_subscription_service(context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *mut AIBinder, i32, i32, i32, *const u8, usize));
}

fn catches_exception(error: &Status) -> bool {
    if native_binder_death::is_remote_aidl_exception_status(error) { return true; }
    if let Some(original) = error.local_exception() {
        let Some(readout) = (unsafe { original.readout().cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref() })
            else { return false; };
        return readout.runtime_exception || readout.unknown_host || readout.dead_system;
    }
    // Parcel's declared service exceptions are Exceptions; raw native failures and opaque
    // Throwable producers are not silently recategorized (in particular, not Java Errors).
    !matches!(error.exception_code(), binder::ExceptionCode::NONE | binder::ExceptionCode::TRANSACTION_FAILED)
}

/// Original VoidPropertyInvalidatedCache.query: check the service BEFORE querying the cache;
/// recompute resolves it again. Missing service and caught Exception return INVALID_SUBSCRIPTION_ID.
pub fn default_subscription_id() -> binder::Result<i32> {
    let result = (|| {
        if service()?.is_none() { return Ok(-1); }
        unsafe extern "C" fn compute(_: *mut c_void, complete: Complete, output: *mut c_void) {
            let result = (|| {
                let binder = service()?.ok_or_else(|| Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER, None::<&str>))?;
                let descriptor: Vec<u16> = "com.android.internal.telephony.ISub".to_utf16_vec();
                let reply = native_binder_death::proxy::transact_with_descriptor(&binder,
                    &descriptor, 27, 0, true, |_| Ok(()))?
                    .parcel.expect("synchronous ISub default-sub reply");
                native_binder_death::proxy::read_exception(reply.borrowed_ref())?;
                Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()))
            })();
            // Original recompute's RuntimeException is immediately consumed by query's catch;
            // retain the failed result through the cache without storing it as a value.
            match result { Ok(value) => complete(output, value, StatusRef::OK),
                Err(error) => complete(output, 0, StatusRef::borrow(&error)) }
        }
        unsafe extern "C" fn receive(output: *mut c_void, value: i32, status: StatusRef) {
            *output.cast::<Option<binder::Result<i32>>>() = Some(status.copy_result().map(|()| value));
        }
        let mut result: Option<binder::Result<i32>> = None;
        unsafe { native_subscription_default_cache_query(std::ptr::null_mut(), compute, receive,
            (&mut result as *mut Option<binder::Result<i32>>).cast()); }
        result.expect("synchronous SubscriptionManager default cache")
    })();
    match result {
        Err(error) if catches_exception(&error) => {
            crate::native_log_output::warning(1 /* RADIO */, "SubscriptionManager",
                "Failed to recompute cache key for cache_key.telephony.subscription_manager_service");
            Ok(-1)
        },
        other => other,
    }
}

/// getSubscriptionId(slot): validate against the original context-less TelephonyManager,
/// then query sGetSubIdCache. No Binder lookup occurs for an invalid slot.
pub fn subscription_id(slot_index: i32) -> binder::Result<i32> {
    if slot_index < 0 { return Ok(-1); }
    let count = crate::native_telephony_manager_current_path::default_active_modem_count()
        .map_err(|error| Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(&error)))?;
    if slot_index >= count { return Ok(-1); }
    let result = (|| {
        if service()?.is_none() { return Ok(-1); }
        unsafe extern "C" fn compute(context: *mut c_void, complete: Complete, output: *mut c_void) {
            let slot = *context.cast::<i32>();
            let result = (|| {
                let binder = service()?.ok_or_else(|| Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER, None::<&str>))?;
                let descriptor: Vec<u16> = "com.android.internal.telephony.ISub".to_utf16_vec();
                let reply = native_binder_death::proxy::transact_with_descriptor(&binder,
                    &descriptor, 26, 0, true, |mut parcel| parcel.write(&slot))?
                    .parcel.expect("synchronous ISub slot reply");
                native_binder_death::proxy::read_exception(reply.borrowed_ref())?;
                Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()))
            })();
            match result {
                Ok(value) => complete(output, value, StatusRef::OK),
                Err(error) => complete(output, 0, StatusRef::borrow(&error)),
            }
        }
        unsafe extern "C" fn receive(output: *mut c_void, value: i32, status: StatusRef) {
            *output.cast::<Option<binder::Result<i32>>>() = Some(status.copy_result().map(|()| value));
        }
        let mut slot = slot_index;
        let mut result: Option<binder::Result<i32>> = None;
        unsafe { native_subscription_slot_cache_query(slot_index, (&mut slot as *mut i32).cast(),
            compute, receive, (&mut result as *mut Option<binder::Result<i32>>).cast()); }
        result.expect("synchronous SubscriptionManager slot cache")
    })();
    match result {
        Err(error) if catches_exception(&error) => {
            crate::native_log_output::warning(1 /* RADIO */, "SubscriptionManager",
                "Failed to recompute cache key for cache_key.telephony.subscription_manager_service");
            Ok(-1)
        },
        other => other,
    }
}
fn service() -> binder::Result<Option<SpIBinder>> {
    unsafe extern "C" fn receive(context: *mut c_void, raw: *mut AIBinder,
        exception: i32, transaction: i32, specific: i32, text: *const u8, length: usize) {
        let value = if exception == 0 {
            if !raw.is_null() { AIBinder_incStrong(raw); }
            Ok(new_spibinder(raw))
        } else {
            let text = if length == 0 { &[] } else { std::slice::from_raw_parts(text, length) };
            Err(Status::from_ndk_fields(exception, transaction, specific,
                Some(&String::from_utf8_lossy(text)), None))
        };
        *context.cast::<Option<binder::Result<Option<SpIBinder>>>>() = Some(value);
    }
    let mut result = None;
    unsafe { native_telephony_subscription_service(
        (&mut result as *mut Option<binder::Result<Option<SpIBinder>>>).cast(), receive); }
    result.expect("synchronous TelephonyManager service lookup")
}

/// Fields consumed from the original SubscriptionInfo, after complete Parcel decoding.
/// Non-null decoding remains unimplemented; this type never manufactures a partial success.
pub struct ActiveSubscriptionInfo {
    /// Original getSubscriptionId value.
    pub subscription_id: i32,
    /// Original getIccId. No null/empty or list-element normalization is performed here.
    pub icc_id: Option<Vec<u16>>,
    /// Original getCarrierId value.
    pub carrier_id: i32,
    /// Original getSimSlotIndex value.
    pub sim_slot_index: i32,
    /// Original getMcc value.
    pub mcc: i32,
    /// Original getMnc value (zero is normalized by the Resources consumer, not here).
    pub mnc: i32,
}

// SubscriptionController constructs these CharSequences from String-valued subscription records.
// A styled Parcelable would require TextUtils' span creators before advancing to the next field.
fn read_subscription_label(parcel: &binder::binder_impl::BorrowedParcel<'_>) -> binder::Result<()> {
    use native_binder_death::proxy;
    let kind = proxy::read_int(parcel);
    if proxy::read_string8_original(parcel)
        .map_err(native_binder_death::failure::callback_failure_to_status)?.is_some() && kind != 1 {
        return Err(Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
            Some("Styled SubscriptionInfo label requires TextUtils span decoding")));
    }
    Ok(())
}

fn skip_uicc_access_rules(parcel: &binder::binder_impl::BorrowedParcel<'_>) -> binder::Result<()> {
    use native_binder_death::proxy;
    let count = proxy::read_int(parcel);
    let remaining = parcel.get_data_size().saturating_sub(parcel.get_data_position());
    if count > remaining / 4 { return Err(binder::StatusCode::BAD_VALUE.into()); }
    for _ in 0..count {
        if proxy::read_int(parcel) != 0 {
            proxy::create_byte_array(parcel)
                .map_err(native_binder_death::failure::callback_failure_to_status)?;
            proxy::read_string16(parcel);
            let _: i64 = parcel.read()?;
        }
    }
    Ok(())
}

fn read_subscription_slot(parcel: &binder::binder_impl::BorrowedParcel<'_>)
    -> binder::Result<(i32, i32)> {
    use native_binder_death::proxy;
    use native_binder_death::failure::callback_failure_to_status;
    let subscription_id = proxy::read_int(parcel);
    proxy::read_string16(parcel); // iccId
    let sim_slot_index = proxy::read_int(parcel);
    read_subscription_label(parcel)?; // displayName
    read_subscription_label(parcel)?; // carrierName
    proxy::read_int(parcel); // displayNameSource
    proxy::read_int(parcel); // iconTint
    proxy::read_string16(parcel); // number
    proxy::read_int(parcel); // dataRoaming
    proxy::read_string16(parcel); // mcc
    proxy::read_string16(parcel); // mnc
    proxy::read_string16(parcel); // countryIso
    proxy::read_int(parcel); // embedded
    skip_uicc_access_rules(parcel)?;
    proxy::read_string16(parcel); // cardString
    proxy::read_int(parcel); // cardId
    proxy::read_int(parcel); // portIndex
    proxy::read_int(parcel); // opportunistic
    proxy::read_string8_original(parcel).map_err(callback_failure_to_status)?; // groupUuid
    proxy::read_int(parcel); // groupDisabled
    proxy::read_int(parcel); // carrierId
    proxy::read_int(parcel); // profileClass
    proxy::read_int(parcel); // type
    proxy::create_string16_array_classified(parcel).map_err(callback_failure_to_status)?; // ehplmns
    proxy::create_string16_array_classified(parcel).map_err(callback_failure_to_status)?; // hplmns
    proxy::read_string16(parcel); // groupOwner
    skip_uicc_access_rules(parcel)?;
    proxy::read_int(parcel); // uiccApplicationsEnabled
    proxy::read_int(parcel); // usageSetting
    Ok((subscription_id, sim_slot_index))
}

fn active_subscription_list_reply(package: impl FnOnce() -> binder::Result<String>, tag: Option<&str>)
    -> binder::Result<Option<binder::binder_impl::Parcel>> {
    use native_binder_death::proxy;
    let result = (|| {
        let Some(binder) = service()? else { return Ok(None); };
        let package = package()?;
        let descriptor: Vec<u16> = "com.android.internal.telephony.ISub".to_utf16_vec();
        let reply = proxy::transact_with_descriptor(&binder, &descriptor, 5, 0, true,
            |mut data| { data.write(&package)?; data.write(&tag) })?
            .parcel.expect("synchronous active-subscription-list reply");
        proxy::read_exception(reply.borrowed_ref())?;
        Ok(Some(reply))
    })();
    match result {
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => Ok(None),
        other => other,
    }
}

/// Subscription and logical slot IDs from the complete active list. The request uses
/// the original subscription-info permission and AppOps handling for the caller.
pub fn complete_active_subscription_slots(package: impl FnOnce() -> binder::Result<String>,
    tag: Option<&str>) -> binder::Result<Vec<Option<(i32, i32)>>> {
    let Some(reply) = active_subscription_list_reply(package, tag)? else { return Ok(Vec::new()); };
    let parcel = reply.borrowed_ref();
    let count: i32 = parcel.read()?;
    let remaining = parcel.get_data_size().saturating_sub(parcel.get_data_position());
    if count > remaining / 4 { return Err(binder::StatusCode::BAD_VALUE.into()); }
    let mut subscriptions = Vec::new();
    for _ in 0..count {
        let present: i32 = parcel.read()?;
        subscriptions.push(if present == 0 { None } else { Some(read_subscription_slot(parcel)?) });
    }
    Ok(subscriptions)
}

/// Original getAllSubscriptionInfoList: query every time and normalize only a null list,
/// absent service or caught RemoteException to Collections.emptyList, not a permission error.
pub fn all_subscription_info_list(package: impl FnOnce() -> binder::Result<String>, tag: Option<&str>)
    -> binder::Result<Vec<Option<ActiveSubscriptionInfo>>> {
    let result = (|| {
        let Some(binder) = service()? else { return Ok(Vec::new()); };
        let package = package()?;
        let descriptor: Vec<u16> = "com.android.internal.telephony.ISub".to_utf16_vec();
        let reply = native_binder_death::proxy::transact_with_descriptor(&binder, &descriptor,
            1, 0, true, |mut data| { data.write(&package)?; data.write(&tag) })?
            .parcel.expect("synchronous all-subscription-info reply");
        native_binder_death::proxy::read_exception(reply.borrowed_ref())?;
        let count = native_binder_death::proxy::read_int(reply.borrowed_ref());
        if count <= 0 { return Ok(Vec::new()); }
        // A null element is a real typed-list element, not an absent SubscriptionInfo.
        // Never return an empty list in place of a non-null unpaired Parcelable.
        let mut values = Vec::new();
        values.try_reserve_exact(count as usize).map_err(|_| binder::StatusCode::NO_MEMORY)?;
        for _ in 0..count {
            if native_binder_death::proxy::read_int(reply.borrowed_ref()) == 0 { values.push(None); }
            else {
                return Err(Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("Native non-null SubscriptionInfo Parcelable decoding is not implemented")));
            }
        }
        Ok(values)
    })();
    match result {
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => Ok(Vec::new()),
        result => result,
    }
}

/// Original visible active-list query. A missing service/checked remote failure is null, not
/// an empty list; an actual empty reply is empty. Nonempty decoding/visibility is unfinished.
pub fn active_subscription_info_list(package: impl FnOnce() -> binder::Result<String>,
    tag: Option<&str>) -> binder::Result<Option<Vec<ActiveSubscriptionInfo>>> {
    let Some(reply) = active_subscription_list_reply(package, tag)? else { return Ok(None); };
    match native_binder_death::proxy::read_int(reply.borrowed_ref()) {
        count if count < 0 => Ok(None),
        0 => Ok(Some(Vec::new())),
        _ => Err(Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
            Some("Native nonempty SubscriptionInfo decoding and visibility filtering are not implemented"))),
    }
}

/// Shared getActiveSubscriptionInfo entry: invalid IDs return null before service lookup
/// or Context argument getters. Non-null replies still require the complete original decoder.
pub fn active_subscription_info(sub_id: i32, package: impl FnOnce() -> binder::Result<String>,
    tag: Option<&str>) -> binder::Result<Option<ActiveSubscriptionInfo>> {
    if sub_id < 0 { return Ok(None); }
    let result = (|| {
        let Some(binder) = service()? else { return Ok(None); };
        // Argument getters are evaluated only after selecting a non-null service.
        let package = package()?;
        let descriptor: Vec<u16> = "com.android.internal.telephony.ISub".to_utf16_vec();
        let reply = native_binder_death::proxy::transact_with_descriptor(&binder, &descriptor, 2, 0, true, |mut data| {
            data.write(&sub_id)?; data.write(&package)?; data.write(&tag)
        })?.parcel.expect("synchronous active-subscription reply");
        native_binder_death::proxy::read_exception(reply.borrowed_ref())?;
        if native_binder_death::proxy::read_int(reply.borrowed_ref()) == 0 { return Ok(None); }
        Err(Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION, Some(
            "Native SubscriptionInfo non-null decoding is not implemented")))
    })();
    match result {
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => Ok(None),
        other => other,
    }
}

/// Existing getActiveSubscriptionInfo/getSimSlotIndex consumer, sharing the same query/exception
/// path as resource configuration; not a separate query or cache.
pub fn active_subscription_sim_slot(sub_id: i32, package: impl FnOnce() -> binder::Result<String>,
    tag: Option<&str>) -> binder::Result<Option<i32>> {
    active_subscription_info(sub_id, package, tag).map(|info| info.map(|info| info.sim_slot_index))
}

/// API-34 passes visibleOnly=false. Missing service, nullable result and checked remote failure
/// return an empty array; permission and other runtime failures are not caught by this method.
pub fn complete_active_subscription_id_list() -> binder::Result<Vec<i32>> {
    let result = (|| {
        let Some(service) = service()? else { return Ok(Vec::new()); };
        let service: binder::Strong<dyn ISub> = FromIBinder::try_from(service)?;
        // Use the shared Framework transport/catch semantics, not NDK's pruned transact status.
        // Original unversioned ISub ignores transact=false and then reads the reply.
        let reply = native_binder_death::proxy::transact(&service.as_binder(),
            binder::binder_impl::FIRST_CALL_TRANSACTION + 34, 0, true,
            |mut parcel| parcel.write(&false))?;
        let mut reply = reply.parcel.expect("synchronous ISub reply");
        native_binder_death::proxy::read_exception(&reply.borrowed())?;
        Ok(native_binder_death::proxy::create_int_array(&reply.borrowed()).unwrap_or_default())
    })();
    match result {
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => Ok(Vec::new()),
        other => other,
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TelephonyManager.getITelephony and getCarrierServicePackageNameForLogicalSlot.
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{FromIBinder, SpIBinder, Status};
use binder::unstable_api::{AIBinder, new_spibinder};
use native_telephony_query_aidl::aidl::com::android::internal::telephony::ITelephony::ITelephony;
use std::ffi::c_void;

extern "C" {
    fn AIBinder_incStrong(binder: *mut AIBinder);
    fn native_telephony_phone_service(context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *mut AIBinder, i32, i32, i32, *const u8, usize));
    fn native_telephony_subscriber_info_service(context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *mut AIBinder, i32, i32, i32, *const u8, usize));
}

/// Original TelephonyManager.getSubscriberInfoService uses the process-shared sIPhoneSubInfo,
/// including its common death recipient, rather than a per-subscription private lookup.
fn subscriber_info_service() -> binder::Result<Option<SpIBinder>> {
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
    unsafe { native_telephony_subscriber_info_service(
        (&mut result as *mut Option<binder::Result<Option<SpIBinder>>>).cast(), receive); }
    result.expect("synchronous TelephonyManager subscriber-info lookup")
}

/// createForSubscriptionId(subId).getSubscriberId(): service lookup precedes Context arguments.
/// Only the original RemoteException and NullPointerException return null; a permission denial
/// or another runtime exception still escapes to NetworkStatsSubscriptionsMonitor.
pub fn subscriber_id_for_subscription(sub_id: i32,
    package: impl FnOnce() -> binder::Result<String>, tag: Option<&str>)
    -> binder::Result<Option<String>> {
    let result = (|| {
        let Some(service) = subscriber_info_service()? else { return Ok(None); };
        let package = package()?;
        let descriptor: Vec<u16> = "com.android.internal.telephony.IPhoneSubInfo".to_utf16_vec();
        // IPhoneSubInfo.getSubscriberIdForSubscriber is the tenth method in this tree's
        // unversioned AIDL. Java's proxy reads its nullable String reply after readException.
        let reply = native_binder_death::proxy::transact_with_descriptor(&service,
            &descriptor, 10, 0, true, |mut data| {
                data.write(&sub_id)?; data.write(&package)?; data.write(&tag)
            })?.parcel.expect("synchronous IPhoneSubInfo subscriber-ID reply");
        native_binder_death::proxy::read_exception(reply.borrowed_ref())?;
        Ok(native_binder_death::proxy::read_string16(reply.borrowed_ref())
            .map(|units| String::from_utf16_lossy(&units)))
    })();
    match result {
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error)
            || error.exception_code() == binder::ExceptionCode::NULL_POINTER => Ok(None),
        other => other,
    }
}

/// The original shared phone cache, also used by registerTelephonyCallback's notifyNow test.
/// A missing service is genuinely None, never a fabricated readiness value or private cache.
pub fn phone_service() -> binder::Result<Option<SpIBinder>> {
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
    unsafe { native_telephony_phone_service(
        (&mut result as *mut Option<binder::Result<Option<SpIBinder>>>).cast(), receive); }
    result.expect("synchronous TelephonyManager phone service lookup")
}

/// Original TelephonyManager.getSimState(slot), including the LOADED-to-READY mapping.
pub fn sim_state_for_slot(slot: i32) -> binder::Result<i32> {
    const UNKNOWN: i32 = 0;
    const READY: i32 = 5;
    const LOADED: i32 = 10;
    let state = (|| {
        let Some(phone) = phone_service()? else { return Ok(UNKNOWN); };
        if !phone.is_remote() {
            let local: binder::Strong<dyn ITelephony> = FromIBinder::try_from(phone)?;
            return local.getSimStateForSlotIndex(slot);
        }
        let descriptor: Vec<u16> = "com.android.internal.telephony.ITelephony".to_utf16_vec();
        let reply = native_binder_death::proxy::transact_with_descriptor(&phone, &descriptor,
            binder::binder_impl::FIRST_CALL_TRANSACTION + 349, 0, true,
            |mut data| data.write(&slot))?.parcel.expect("synchronous ITelephony SIM state");
        native_binder_death::proxy::read_exception(reply.borrowed_ref())?;
        Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()))
    })();
    match state {
        Ok(LOADED) => Ok(READY),
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
            crate::native_log_output::error(1 /* RADIO */, "TelephonyManager",
                &format!("Error in getSimStateForSlotIndex: {error}"));
            Ok(UNKNOWN)
        }
        result => result,
    }
}

/// Original uncaught Binder error, or a failure while the original catch prints its exception.
#[derive(Debug)]
pub enum PhoneQueryError {
    /// Permission/runtime error not handled by this TelephonyManager method.
    Binder(Status),
    /// Logging failed before the checked catch could return its null result.
    Logging {
        /// Retains the exception being logged, including its original owner readout.
        original: Status,
        /// Retains any primary/suppressed failure from printing.
        failure: Box<crate::native_telephony_rlog::LoggingFailure>,
    },
}
impl std::fmt::Display for PhoneQueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Binder(error) => error.fmt(f),
            Self::Logging { original, failure } => write!(f, "{failure}; original: {original}"),
        }
    }
}
impl std::error::Error for PhoneQueryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Binder(error) => Some(error), Self::Logging { failure, .. } => Some(failure.as_ref()) }
    }
}

impl PhoneQueryError {
    /// Carries the producer's original Binder Throwable into a Handler/owner boundary.
    /// Logging failures retain their primary/suppressed owners but still lack a shared
    /// Throwable readout; that branch remains an explicit diagnostic, not a caught success.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::Binder(status) => native_binder_death::failure::status_to_callback_failure(status),
            error @ Self::Logging { .. } => native_handler_runtime::CallbackFailure::new(error),
        }
    }
}

/// Original any-phone carrier query used by NetworkStatsAccess before its UID check.
/// Missing phone returns NO_ACCESS; only RemoteException/NPE are logged and caught.
pub fn check_carrier_privileges_for_package_any_phone(package: Option<&str>)
    -> Result<i32, PhoneQueryError> {
    let result = (|| -> binder::Result<i32> {
        let Some(service) = phone_service()? else { return Ok(0); };
        if !service.is_remote() {
            use native_telephony_query_aidl::aidl::com::android::internal::telephony::
                ITelephony::BnTelephony;
            let local: binder::binder_impl::Binder<BnTelephony> = service.try_into()
                .map_err(|_| Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("ITelephony local interface from another image is not paired")))?;
            return local.checkCarrierPrivilegesForPackageAnyPhone(package);
        }
        // Verified against this tree's generated Java Stub: FIRST_CALL_TRANSACTION + 121.
        // Its Java proxy ignores transact(false), then performs readException/readInt.
        // Do not use NDK associateClass: Java Stub.asInterface does not query a remote
        // descriptor before the method's actual transaction.
        let descriptor: Vec<u16> = "com.android.internal.telephony.ITelephony".to_utf16_vec();
        let reply = native_binder_death::proxy::transact_with_descriptor(&service, &descriptor,
            binder::binder_impl::FIRST_CALL_TRANSACTION + 121, 0, true,
            |mut data| data.write(&package))?.parcel.expect("synchronous ITelephony reply");
        native_binder_death::proxy::read_exception(reply.borrowed_ref())?;
        Ok(native_binder_death::proxy::read_int(reply.borrowed_ref()))
    })();
    match result {
        Ok(value) => Ok(value),
        Err(error) => {
            let message = if native_binder_death::is_remote_aidl_exception_status(&error) {
                "checkCarrierPrivilegesForPackageAnyPhone RemoteException"
            } else if error.exception_code() == binder::ExceptionCode::NULL_POINTER {
                "checkCarrierPrivilegesForPackageAnyPhone NPE"
            } else { return Err(PhoneQueryError::Binder(error)); };
            let Some(original) = error.local_exception() else {
                return Err(PhoneQueryError::Binder(error));
            };
            let Some(operations) = (unsafe { original.readout()
                .cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref() }) else {
                return Err(PhoneQueryError::Binder(error));
            };
            let view = native_throwable_print_abi::BorrowedException {
                context: original.object(), operations: *operations,
            };
            unsafe { crate::native_telephony_rlog::error("TelephonyManager", message, view) }
                .map_err(|failure| PhoneQueryError::Logging {
                    original: error, failure: Box::new(failure),
                })?;
            Ok(0)
        }
    }
}

/// TelephonyManager's slot query through its original shared phone cache and catch boundary.
pub fn carrier_service_package_for_logical_slot(slot: i32)
    -> Result<Option<String>, PhoneQueryError> {
    let result = (|| -> binder::Result<Option<String>> {
        let Some(service) = phone_service()? else { return Ok(None); };
        let service: binder::Strong<dyn ITelephony> = FromIBinder::try_from(service)?;
        // Original unversioned Java proxy ignores transact=false and reads the reply.
        // Explicit AIDL ID verified against this tree's generated ITelephony.Stub constant.
        let reply = native_binder_death::proxy::transact(&service.as_binder(),
            binder::binder_impl::FIRST_CALL_TRANSACTION + 345, 0, true,
            |mut parcel| parcel.write(&slot))?;
        let mut reply = reply.parcel.expect("synchronous ITelephony reply");
        native_binder_death::proxy::read_exception(&reply.borrowed())?;
        Ok(native_binder_death::proxy::read_string16(&reply.borrowed())
            .map(|units| String::from_utf16_lossy(&units)))
    })();
    match result {
        Ok(value) => Ok(value),
        Err(error) => {
            let message = if native_binder_death::is_remote_aidl_exception_status(&error) {
                "getCarrierServicePackageNameForLogicalSlot RemoteException"
            } else if error.exception_code() == binder::ExceptionCode::NULL_POINTER {
                "getCarrierServicePackageNameForLogicalSlot NPE"
            } else { return Err(PhoneQueryError::Binder(error)); };
            // Catch only the original two classes. Logging must finish before returning null;
            // absent exception readout remains explicit, not a fake successful fallback.
            let Some(original) = error.local_exception() else { return Err(PhoneQueryError::Binder(error)); };
            let Some(operations) = (unsafe { original.readout()
                .cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref() })
                else { return Err(PhoneQueryError::Binder(error)); };
            let view = native_throwable_print_abi::BorrowedException {
                context: original.object(), operations: *operations,
            };
            // Borrow directly under the existing Status lease. No duplicate Throwable, stack
            // recapture, or Thread exception wrapper is needed for this synchronous catch.
            unsafe { crate::native_telephony_rlog::error("TelephonyManager", message, view) }
                .map_err(|failure| PhoneQueryError::Logging { original: error, failure: Box::new(failure) })?;
            Ok(None)
        },
    }
}

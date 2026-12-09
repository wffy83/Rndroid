// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Account(Parcel)'s ServiceManager/asInterface/onAccountAccessed path, independent of
//! AccountManager's Context cache and reconnecting service client.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(all(target_os = "android", native_services_image))]
use native_framework::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[cfg(native_services_image)]
use native_framework::native_framework_service_manager;
#[cfg(all(not(native_services_image), native_framework_libcore))]
use crate::native_framework_service_manager;
#[cfg(all(not(native_services_image), not(native_framework_libcore)))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_account_client::parcel_access_abi::{AccessTable, StatusRef, DESCRIPTOR};
use binder::{binder_impl::BorrowedParcel, ExceptionCode, Status};
use crate::native_account_framework_values::{Account, AccountParcelError};
use native_framework_binder_client::LocalInterface;
use native_throwable_print_abi::{BorrowedException, LocalExceptionReadout};
use std::{error::Error, ffi::c_void};

type Failure = Box<dyn Error + Send + Sync>;

/// Same actual Account(Parcel) tail for the typed AIDL proxy's Account records.
/// Only the producer's real Status/CallbackFailure types are adapted; opaque
/// native failures stay opaque instead of being assigned an Android catch class.
pub(super) fn note_access_status(access: &str) -> binder::Result<()> {
    note_access(access).map_err(|error| match error.downcast::<Status>() {
        Ok(original) => *original,
        Err(error) => {
            let original = match error.downcast::<native_handler_runtime::CallbackFailure>() {
                Ok(original) => *original,
                Err(error) => native_handler_runtime::CallbackFailure::from_boxed(error),
            };
            native_binder_death::failure::callback_failure_to_status(original)
        },
    })
}

/// Read the original Account body and finish its first-access side effect before publication.
pub fn read_account_parcel(parcel: &BorrowedParcel<'_>) -> Result<Account, Failure> {
    match Account::read_parcel_body(parcel, note_access) {
        Ok(result) => result,
        Err(AccountParcelError::EmptyName(_, original) | AccountParcelError::EmptyType(_, original)) =>
            Err(Box::new(original)),
        Err(error) => Err(Box::new(error)),
    }
}

unsafe extern "C" fn completed(output: *mut c_void, status: StatusRef) {
    *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
}

fn note_access(access: &str) -> Result<(), Failure> {
    let service = native_framework_service_manager::get_service("account")?
        .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
            Some("Account(Parcel): accountManager is null")))?;
    let result = if let Some(local) = LocalInterface::query(&service, DESCRIPTOR) {
        let mut result: Option<binder::Result<()>> = None;
        unsafe { (local.table::<AccessTable>().on_access)(local.context(), access.as_ptr(),
            access.len(), completed, (&mut result as *mut Option<binder::Result<()>>).cast()); }
        result.expect("synchronous onAccountAccessed result")
    } else {
        remote_access(&service, access)
    };
    match result {
        Ok(()) => Ok(()),
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
            // The producer owns the captured Throwable and stack; Log.e consumes that same
            // readout. Printing failures leave this original catch and retain their payloads.
            let view = error.local_exception().and_then(|original| unsafe {
                original.readout().cast::<LocalExceptionReadout>().as_ref().map(|operations|
                    BorrowedException { context: original.object(), operations: *operations })
            });
            let Some(view) = view else { return Err(Box::new(error)); };
            unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
                &"Account".to_utf16_vec(),
                &"Error noting account access".to_utf16_vec(), view) }
                .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
                .map_err(|error| Box::new(error) as Failure)
        }
        Err(error) => Err(Box::new(error)),
    }
}

fn remote_access(service: &binder::SpIBinder, access: &str) -> binder::Result<()> {
    // NativeAccount.aidl's owner-specific method 16; original unversioned Java AIDL
    // ignores transact=false and still reads the reply. No descriptor-query IPC is added.
    let reply = native_binder_death::proxy::transact_with_descriptor(service,
        &DESCRIPTOR.to_utf16_vec(), 16, 0, true,
        |mut request| request.write(access))?;
    let reply = reply.parcel.expect("synchronous Account reply");
    native_binder_death::proxy::read_exception(reply.borrowed_ref())
}

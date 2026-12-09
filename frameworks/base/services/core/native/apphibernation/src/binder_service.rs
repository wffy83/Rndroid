// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original `app_hibernation` Binder publication. None of the declared external transactions
//! is admitted by the current boot consumer, so each remains an explicit unsupported error.

use crate::native_app_hibernation_service::service::AppHibernationAuthority;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode,
    FIRST_CALL_TRANSACTION};
use binder::{ExceptionCode, Interface, Status, StatusCode};
use std::sync::{Arc, Once};

const SERVICE_NAME: &str = "app_hibernation";
const DESCRIPTOR: &str = "android.apphibernation.IAppHibernationService";
// IAppHibernationService.aidl declares seven synchronous methods in source order.
const LAST_KNOWN_TRANSACTION: TransactionCode = FIRST_CALL_TRANSACTION + 6;

struct AppHibernationBinder {
    _owner: Arc<AppHibernationAuthority>,
}
impl Interface for AppHibernationBinder {}

impl Remotable for AppHibernationBinder {
    fn get_descriptor() -> &'static str { DESCRIPTOR }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe { CLASS = Some(InterfaceClass::new::<Binder<Self>>()); });
        unsafe { CLASS.expect("AppHibernation Binder class initialized") }
    }

    fn on_transact(&self, code: TransactionCode, _data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        if (FIRST_CALL_TRANSACTION..=LAST_KNOWN_TRANSACTION).contains(&code) {
            let message = format!(
                "IAppHibernationService transaction {code} has no reached Native consumer");
            return reply.write(&Status::new_exception_str(
                ExceptionCode::UNSUPPORTED_OPERATION, Some(&message)));
        }
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }

    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr])
        -> Result<(), StatusCode> {
        // The original permission-gated dump body is not admitted by the current boot path.
        Err(StatusCode::INVALID_OPERATION)
    }
}

/// `SystemService.onStart` publishes the constructor-created service after LocalService and
/// UsageStats listener registration. Publication does not assert method-level readiness.
pub(in crate::native_app_hibernation_service) fn publish(owner: &Arc<AppHibernationAuthority>)
    -> Result<(), native_framework::native_framework_service_manager::BinderFailure> {
    let binder = Binder::new(AppHibernationBinder { _owner: Arc::clone(owner) }).as_binder();
    native_framework::native_framework_service_manager::add_service(SERVICE_NAME, binder)
}

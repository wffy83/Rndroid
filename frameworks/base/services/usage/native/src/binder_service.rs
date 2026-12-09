// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original `usagestats` SystemService Binder identity and declared API-34 transaction table.
//!
//! Publication is synchronous in UsageStatsService.onStart after both LocalServices entries.
//! Methods not reached by the current boot path fail explicitly, rather than returning empty
//! statistics or reporting an app idle state that the service has not computed.

use crate::native_usage_stats_service::UsageStatsService;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode,
    FIRST_CALL_TRANSACTION};
use binder::{ExceptionCode, Interface, Status, StatusCode};
use std::sync::{Arc, Once};

const SERVICE_NAME: &str = "usagestats";
const DESCRIPTOR: &str = "android.app.usage.IUsageStatsManager";
// API-34 IUsageStatsManager.aidl declares 36 synchronous methods in source order.
const LAST_KNOWN_TRANSACTION: TransactionCode = FIRST_CALL_TRANSACTION + 35;

struct UsageStatsBinder {
    _owner: Arc<UsageStatsService>,
}
impl Interface for UsageStatsBinder {}

impl Remotable for UsageStatsBinder {
    fn get_descriptor() -> &'static str { DESCRIPTOR }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe { CLASS = Some(InterfaceClass::new::<Binder<Self>>()); });
        unsafe { CLASS.expect("UsageStats Binder class initialized") }
    }

    fn on_transact(&self, code: TransactionCode, _data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        if (FIRST_CALL_TRANSACTION..=LAST_KNOWN_TRANSACTION).contains(&code) {
            let message = format!(
                "IUsageStatsManager transaction {code} has no reached Native consumer");
            return reply.write(&Status::new_exception_str(
                ExceptionCode::UNSUPPORTED_OPERATION, Some(&message)));
        }
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }

    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr])
        -> Result<(), StatusCode> {
        // The original permission-gated dump is not part of the current normal boot consumer.
        Err(StatusCode::INVALID_OPERATION)
    }
}

pub(in crate::native_usage_stats_service) fn publish(owner: &Arc<UsageStatsService>)
    -> Result<(), native_framework_service_manager::BinderFailure> {
    let binder = Binder::new(UsageStatsBinder { _owner: Arc::clone(owner) }).as_binder();
    native_framework_service_manager::add_service(SERVICE_NAME, binder)
}

#[cfg(native_services_image)]
use native_framework::{native_framework_service_manager};

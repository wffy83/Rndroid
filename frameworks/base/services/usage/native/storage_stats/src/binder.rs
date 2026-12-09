// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 `android.app.usage.IStorageStatsManager` Binder identity.
//!
//! The service is published under `storagestats`. Declared but unconnected transactions return
//! an explicit exception rather than UNKNOWN_TRANSACTION, which Java proxies may read as a
//! successful default scalar. The thirteen transaction numbers are the original AIDL order.

use crate::storage_stats_service::StorageStatsService;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{ExceptionCode, Interface, SpIBinder, Status, StatusCode};
use std::sync::{Arc, Once};

const DESCRIPTOR: &str = "android.app.usage.IStorageStatsManager";
const LAST_DECLARED_TRANSACTION: TransactionCode = 13;

struct StorageStatsBinder {
    // ServiceManager's Binder keeps the same service allocation alive. The service never owns
    // its Binder, so there is no Arc backedge through publication.
    _owner: Arc<StorageStatsService>,
}
impl Interface for StorageStatsBinder {}

pub(in crate::storage_stats_service) fn new(owner: Arc<StorageStatsService>) -> SpIBinder {
    Binder::new(StorageStatsBinder { _owner: owner }).as_binder()
}

impl Remotable for StorageStatsBinder {
    fn get_descriptor() -> &'static str { DESCRIPTOR }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe { CLASS = Some(InterfaceClass::new::<Binder<Self>>()); });
        unsafe { CLASS.expect("IStorageStatsManager Binder class initialized") }
    }

    fn on_transact(&self, code: TransactionCode, _data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        if !(1..=LAST_DECLARED_TRANSACTION).contains(&code) {
            return Err(StatusCode::UNKNOWN_TRANSACTION);
        }
        let error = Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
            Some(&format!("IStorageStatsManager transaction {code} has no Native consumer yet")));
        reply.write(&error)
    }

    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr])
        -> Result<(), StatusCode> {
        // StorageStatsService does not override Binder.dump in API 34.
        Ok(())
    }
}

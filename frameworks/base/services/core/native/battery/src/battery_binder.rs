// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryService's original plain `BinderService extends Binder` identity.
//!
//! It has no application AIDL methods. Dump and shell are not reached by this boot path, so
//! they remain explicit errors rather than empty successful output or synthetic battery state.

use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{Interface, SpIBinder, StatusCode};
use std::sync::Once;

const SHELL_COMMAND_TRANSACTION: TransactionCode = 0x5f43_4d44;

struct BatteryBinderService;

pub(super) fn new_binder() -> SpIBinder {
    Binder::new(BatteryBinderService).as_binder()
}

impl Remotable for BatteryBinderService {
    fn get_descriptor() -> &'static str {
        // Java's plain BinderService has no attached AIDL interface descriptor.
        ""
    }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            CLASS = Some(InterfaceClass::new::<Binder<Self>>());
        });
        unsafe { CLASS.expect("BatteryService Binder class initialized") }
    }

    fn on_transact(
        &self,
        code: TransactionCode,
        _data: &BorrowedParcel<'_>,
        _reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        if code == SHELL_COMMAND_TRANSACTION {
            native_framework::native_log_output::error(
                native_framework::native_log_output::SYSTEM,
                "BatteryService",
                "BatteryService shell command path is unfinished",
            );
            Err(StatusCode::INVALID_OPERATION)
        } else {
            Err(StatusCode::UNKNOWN_TRANSACTION)
        }
    }

    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        native_framework::native_log_output::error(
            native_framework::native_log_output::SYSTEM,
            "BatteryService",
            "BatteryService dump path is unfinished",
        );
        Err(StatusCode::INVALID_OPERATION)
    }
}

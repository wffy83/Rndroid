// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryService's original `batteryproperties` Binder identity.
//!
//! The reached AppStandby phase-500 path constructs a Context-cached BatteryManager and only
//! retains this Binder. The Health HAL property methods and their permission checks are not yet
//! reached; known transactions fail explicitly instead of returning a fabricated HAL value.

use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION};
use binder::{
    declare_binder_interface, BinderFeatures, ExceptionCode, Interface, SpIBinder, Status,
    StatusCode, Strong,
};

pub trait IBatteryPropertiesRegistrar: Interface {}

declare_binder_interface! {
    IBatteryPropertiesRegistrar["android.os.IBatteryPropertiesRegistrar"] {
        native: BnBatteryPropertiesRegistrar(on_transact),
        proxy: BpBatteryPropertiesRegistrar,
    }
}

impl IBatteryPropertiesRegistrar for Binder<BnBatteryPropertiesRegistrar> {}
impl IBatteryPropertiesRegistrar for BpBatteryPropertiesRegistrar {}

struct Registrar;
impl Interface for Registrar {}
impl IBatteryPropertiesRegistrar for Registrar {}

pub(super) fn new_binder() -> Strong<dyn IBatteryPropertiesRegistrar> {
    BnBatteryPropertiesRegistrar::new_binder(Registrar, BinderFeatures::default())
}

pub(super) fn as_binder(registrar: &Strong<dyn IBatteryPropertiesRegistrar>) -> SpIBinder {
    registrar.as_binder()
}

fn on_transact(
    _service: &dyn IBatteryPropertiesRegistrar,
    code: TransactionCode,
    data: &BorrowedParcel<'_>,
    reply: &mut BorrowedParcel<'_>,
) -> Result<(), StatusCode> {
    match code {
        FIRST_CALL_TRANSACTION => {
            let _property_id: i32 = data.read()?;
            if data.get_data_position() != data.get_data_size() {
                return Err(StatusCode::BAD_VALUE);
            }
            reply.write(&Status::new_exception_str(
                ExceptionCode::UNSUPPORTED_OPERATION,
                Some("BatteryPropertiesRegistrar.getProperty Health HAL/permission path is unfinished"),
            ))
        }
        code if code == FIRST_CALL_TRANSACTION + 1 => {
            if data.get_data_position() != data.get_data_size() {
                return Err(StatusCode::BAD_VALUE);
            }
            // AIDL declares scheduleUpdate oneway, so no exception reply can be returned.
            // A transport failure is the explicit gate until the same Health wrapper handles it.
            native_framework::native_log_output::error(
                native_framework::native_log_output::SYSTEM,
                "BatteryService",
                "BatteryPropertiesRegistrar.scheduleUpdate Health HAL path is unfinished",
            );
            Err(StatusCode::INVALID_OPERATION)
        }
        _ => Err(StatusCode::UNKNOWN_TRANSACTION),
    }
}

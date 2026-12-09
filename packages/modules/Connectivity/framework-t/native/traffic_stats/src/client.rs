// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TrafficStats.init public SDK facade, retaining the exact constructor-selected Context.
mod abi;
use abi::{ByteCountOutcome, Outcome};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;


extern "C" {
    fn native_traffic_stats_init(context: *const native_application_abi::Context) -> Outcome;
    fn native_traffic_stats_get_uid_rx_bytes(uid: i32) -> ByteCountOutcome;
    fn native_traffic_stats_get_uid_tx_bytes(uid: i32) -> ByteCountOutcome;
}

/// A zero counter and UNSUPPORTED (-1) are successful original values, not errors.
pub fn get_uid_rx_bytes(uid: i32) -> Result<i64, CallbackFailure> {
    byte_count(unsafe { native_traffic_stats_get_uid_rx_bytes(uid) })
}

/// Returns transmitted UID bytes; zero and UNSUPPORTED (-1) remain successful values.
pub fn get_uid_tx_bytes(uid: i32) -> Result<i64, CallbackFailure> {
    byte_count(unsafe { native_traffic_stats_get_uid_tx_bytes(uid) })
}

fn byte_count(result: ByteCountOutcome) -> Result<i64, CallbackFailure> {
    match result.outcome.code {
        0 => Ok(result.value),
        1 | 2 => Err(unsafe { CallbackFailure::from_owned_handle(result.outcome.failure) }),
        _ => unreachable!("TrafficStats byte-count result ABI"),
    }
}

/// Initializes the one original class cache after publication, through its actual module-lib API.
/// The lookup and private manager.getBinder remain inside framework-connectivity-t.
pub fn init(context: &Context) -> Result<(), CallbackFailure> {
    let result = unsafe { native_traffic_stats_init(context.as_abi()) };
    match result.code {
        0 => Ok(()),
        1 | 2 => Err(unsafe { CallbackFailure::from_owned_handle(result.failure) }),
        _ => unreachable!("TrafficStats result ABI"),
    }
}

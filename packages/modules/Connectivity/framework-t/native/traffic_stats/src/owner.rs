// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TrafficStats.init's original class monitor and process-shared sStatsService.
//! No statistics RPC, socket tagger replacement or profiling state is introduced here.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod abi;
use abi::{ByteCountOutcome, Outcome};
use binder::SpIBinder;
use native_monitor_client::Monitor;
use native_throwable_print_abi::BorrowedException;
use once_cell::sync::Lazy;
use std::{ptr, sync::Mutex};

static CLASS_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);
// Field borrows never span a Context callback. The original class monitor does.
static STATS_SERVICE: Mutex<Option<SpIBinder>> = Mutex::new(None);

fn get_uid_stat(uid: i32, kind: i32) -> ByteCountOutcome {
    let result = (|| -> Result<i64, native_handler_runtime::CallbackFailure> {
        // The synchronized original getter returns the existing interface; it does not
        // retain the class monitor over RPC and does not look up another service.
        let service = {
            let _monitor = CLASS_MONITOR.enter();
            STATS_SERVICE.lock().unwrap().clone()
        }.ok_or_else(|| {
            let message = format!("TrafficStats not initialized, uid={}",
                crate::native_binder_process::calling_uid() as i32);
            native_throwable_sdk::illegal_state_message(
                Some(&message.to_utf16_vec()))
        })?;
        let descriptor = "android.net.INetworkStatsService".to_utf16_vec();
        let reply = native_binder_failure_sdk::transact_with_descriptor(&service,
            &descriptor, 11, 0, true, |mut data| {
                data.write(&uid).map_err(|error|
                    native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
                data.write(&kind).map_err(|error|
                    native_binder_failure_sdk::status_to_callback_failure(error.into()))
            }).map_err(rethrow_remote)?;
        // The API-34 unversioned proxy ignores transact's boolean and still consumes the
        // same reply. In particular false is not invented as an UnsupportedOperation.
        let reply = reply.parcel.expect("original synchronous TrafficStats reply");
        native_binder_failure_sdk::read_exception(reply.borrowed_ref())
            .map_err(rethrow_remote)?;
        Ok(native_binder_failure_sdk::read_long(reply.borrowed_ref()))
    })();
    match result {
        Ok(value) => ByteCountOutcome { value, outcome: Outcome { code: 0,
            failure: ptr::null_mut(), readout: BorrowedException::UNAVAILABLE } },
        Err(failure) => ByteCountOutcome { value: 0, outcome: Outcome { code: 2,
            readout: native_throwable_sdk::borrowed_readout(&failure)
                .unwrap_or(BorrowedException::UNAVAILABLE),
            failure: failure.into_owned_handle() } },
    }
}

fn rethrow_remote(error: native_binder_failure_sdk::BinderTransactionFailure)
    -> native_handler_runtime::CallbackFailure {
    // Catch membership comes from the original Framework producer. Do not guess from
    // a message, transport code or a pruned Status, and do not reconstruct its cause.
    if error.remote_exception {
        native_binder_failure_sdk::rethrow_callback_failure_from_system_server(error.failure)
    } else { error.failure }
}

/// Returns the original UID received-byte count, preserving zero and UNSUPPORTED as values.
// API: M:android.net.TrafficStats#getUidRxBytes(int)
#[no_mangle]
pub extern "C" fn native_traffic_stats_get_uid_rx_bytes(uid: i32) -> ByteCountOutcome {
    get_uid_stat(uid, 0)
}

/// Returns the original UID transmitted-byte count, preserving zero and UNSUPPORTED as values.
// API: M:android.net.TrafficStats#getUidTxBytes(int)
#[no_mangle]
pub extern "C" fn native_traffic_stats_get_uid_tx_bytes(uid: i32) -> ByteCountOutcome {
    get_uid_stat(uid, 2)
}

/// Original synchronized TrafficStats.init. A missing manager only logs; a manager holding
/// null stores null, so a later init may retry. Only a non-null existing service rejects init.
/// # Safety
/// Context is the same original SDK API object, borrowed synchronously. No private Context,
/// manager Rust layout, lookup closure or authority state crosses the independently updated ABI.
// API: M:android.net.TrafficStats#init(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_traffic_stats_init(
    context: *const native_application_abi::Context,
) -> Outcome {
    let _monitor = CLASS_MONITOR.enter();
    if STATS_SERVICE.lock().unwrap().is_some() {
        let message = format!(
            "TrafficStats is already initialized, uid={}",
            crate::native_binder_process::calling_uid() as i32
        );
        let failure = native_throwable_sdk::illegal_state_message(
            Some(&message.to_utf16_vec()));
        return Outcome { code: 1,
            readout: native_throwable_sdk::borrowed_readout(&failure)
                .unwrap_or(BorrowedException::UNAVAILABLE),
            failure: failure.into_owned_handle() };
    }
    let context = native_context_sdk::Context::from_borrowed(&*context);
    match context.network_stats_manager() {
        Ok(Some(manager)) => {
            // Original private getBinder is a same-framework-connectivity-t Rust call;
            // nullable mService, flags and manager/Context identity are never recreated.
            *STATS_SERVICE.lock().unwrap() = crate::native_network_stats_manager::get_binder(manager.as_abi());
        }
        Ok(None) => {
            crate::native_log_output::error(
                crate::native_log_output::MAIN,
                "TrafficStats",
                &format!(
                    "TrafficStats not initialized, uid={}",
                    crate::native_binder_process::calling_uid() as i32
                ),
            );
        }
        Err(error) => {
            return Outcome {
                code: 2,
                failure: error.into_callback_failure().into_owned_handle(),
                readout: BorrowedException::UNAVAILABLE,
            }
        }
    }
    Outcome {
        code: 0,
        failure: ptr::null_mut(),
        readout: BorrowedException::UNAVAILABLE,
    }
}

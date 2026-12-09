// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BluetoothAdapter.getDefaultAdapter's actual attribution, initializer and Binder-null path.
//! A nonnull manager Binder does not become a fake adapter or an absence result.
use binder::SpIBinder;
use framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::Lazy;
use parking_lot::ReentrantMutex;
use std::cell::RefCell;
use std::sync::Arc;

/// The original adapter's manager and attribution members. Its positive constructor,
/// manager callback registration and activity-energy request are not paired by this null path.
struct BluetoothAdapter {
    _manager_service: SpIBinder,
    _attribution_source: AttributionSourceState,
}

static ADAPTER: Lazy<ReentrantMutex<RefCell<Option<Arc<BluetoothAdapter>>>>> =
    Lazy::new(|| ReentrantMutex::new(RefCell::new(None)));

/// Original synchronized default-adapter getter. A null create result is assigned to the
/// same static slot and retried next call, after resolving attribution again.
fn get_default_adapter() -> Result<Option<Arc<BluetoothAdapter>>, CallbackFailure> {
    let monitor = ADAPTER.lock();
    if monitor.borrow().is_none() {
        let attribution = crate::native_attribution_source_client::my_attribution_source()?;
        let adapter = create_adapter(attribution)?;
        let previous = std::mem::replace(&mut *monitor.borrow_mut(), adapter);
        drop(previous);
    }
    let result = monitor.borrow().clone();
    Ok(result)
}

/// Availability via the original BluetoothAdapter default query.
pub fn bluetooth_has_default_adapter() -> Result<bool, CallbackFailure> {
    Ok(get_default_adapter()?.is_some())
}

/// Original createAdapter evaluation order. The local manager/registerer/Binder and source
/// remain retained through lookup or the explicit nonnull unpaired boundary.
fn create_adapter(attribution: AttributionSourceState)
    -> Result<Option<Arc<BluetoothAdapter>>, CallbackFailure> {
    let manager = match super::native_bluetooth_framework_initializer::bluetooth_service_manager() {
        Some(manager) => manager,
        None => {
            crate::native_log_output::error_record(0, "BluetoothAdapter",
                "BluetoothServiceManager is null");
            return Ok(None);
        }
    };
    let registerer = manager.bluetooth_manager_service_registerer();
    let service = registerer.get()?;
    match service {
        None => {
            crate::native_log_output::error_record(0, "BluetoothAdapter",
                "Bluetooth service is null");
            Ok(None)
        }
        Some(service) => {
            // Do not drop a real manager service into the null branch. The original
            // asInterface/getBluetoothService(callback) constructor must be paired before
            // any adapter is published; Bluetooth service itself is outside this batch.
            let _source = attribution;
            let _service = service;
            Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "BluetoothAdapter nonnull manager constructor is not paired")))
        }
    }
}

// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

//! BluetoothSatelliteModeListener.java

use super::settings::{SATELLITE_MODE_ENABLED, SATELLITE_MODE_RADIOS};
use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentError, ContentObserverTransport, ContentUri,
    NativeContentObserverTransport, NativeContentResolver,
};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, HandlerExecutor};
use std::sync::Arc;

const TAG: &str = "BluetoothSatelliteModeListener";

/// Register one observer for both original settings. The manager supplies its Bluetooth
/// Looper and a callback that can promote its enclosing service without a strong cycle.
/// ContentService retains registrations for the original process lifetime, including a
/// successful first registration if the second fails.
pub fn register(
    resolver: &NativeContentResolver,
    target_sdk: i32,
    handler: HandlerExecutor,
    on_satellite_mode_changed: impl Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static,
) -> Result<Arc<dyn ContentObserverTransport>, CallbackFailure> {
    log::debug!(target: TAG, " BluetoothSatelliteModeListener");
    let on_satellite_mode_changed = Arc::new(on_satellite_mode_changed);
    let observer = NativeContentObserverTransport::new_fallible_direct_original(
        allocate_content_observer_id(),
        Arc::new(move |change| {
            // ContentObserver(null) receives the batch directly and its inherited overload
            // calls onChange once per URI. Each such call queues a separate Handler turn.
            for _ in change.uris {
                let callback = Arc::clone(&on_satellite_mode_changed);
                match handler.execute_fallible(move || callback()) {
                    Ok(()) | Err(HandlerError::QueueClosed) => {}
                    Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
                    Err(error) => return Err(CallbackFailure::new(error)),
                }
            }
            Ok(())
        }),
    )
    .map_err(ContentError::into_callback_failure)?;
    for setting in [SATELLITE_MODE_RADIOS, SATELLITE_MODE_ENABLED] {
        let uri = ContentUri::parse(format!("content://settings/global/{setting}"))
            .map_err(ContentError::into_callback_failure)?;
        let service = native_framework::native_content_adapter::framework_content_service()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        resolver
            .register_retained_content_observer(
                &service,
                &uri,
                false,
                observer.clone(),
                resolver.context_user_id(),
                target_sdk,
            )
            .map_err(ContentError::into_callback_failure)?;
    }
    Ok(observer)
}

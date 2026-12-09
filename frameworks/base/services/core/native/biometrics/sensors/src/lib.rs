// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original com.android.server.biometrics.sensors shared components.
//! Registries and state callbacks remain individual objects of their original service.
//! This crate is linked into services, not an independently installed sensor authority.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod registry;
pub mod state_callback;
pub mod client_monitor;
pub mod sensor_list;
pub mod base_monitor;
pub mod operation;
pub mod scheduler;
pub mod template_clients;
pub mod invalidation;
pub mod lockout_cache;
pub mod lockout_reset_dispatcher;
pub mod user_state;
pub mod performance_tracker;

use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original Framework sensor-property value; its fields are not owned by services.
pub use native_framework::native_biometric_interfaces::properties::SensorProperties;

/// Same original List<P>, including null elements received from a Parcelable list.
pub type Properties<P> = Arc<[Option<Arc<P>>]>;

/// Selected methods of the original BiometricServiceProvider interface.
/// Enrollment persistence, HAL sessions and authenticator IDs stay in that provider.
pub trait BiometricServiceProvider<P: SensorProperties>: Send + Sync {
    /// Original containsSensor on the provider's own sensor collection.
    fn contains_sensor(&self, sensor: i32) -> bool;
    /// Original getSensorProperties list; no copied or independently cached properties.
    fn sensor_properties(&self) -> Option<Properties<P>>;
    /// Original FingerprintUtils enrollment query for this sensor/user.
    fn has_enrollments(&self, sensor: i32, user: i32) -> Result<bool, CallbackFailure>;
    /// Original provider's authenticator-ID map, populated by its actual HAL clients.
    fn authenticator_id(&self, sensor: i32, user: i32) -> Result<i64, CallbackFailure>;
}

/// Original immutable provider-list representation, including nullable list elements.
pub type Providers<T> = Arc<[Option<Arc<T>>]>;

/// Slog.e with the same caught Throwable and original shared Log.printlns boundary.
pub fn log_remote(tag: &str, message: &str, original: &CallbackFailure)
    -> Result<(), CallbackFailure> {
    let readout = native_framework::native_throwable_sdk::borrowed_readout(original)
        .ok_or_else(|| original.clone())?;
    unsafe { native_framework::native_log_output::write_exception_utf16(
        native_framework::native_log_output::SYSTEM, 6,
        &tag.to_utf16_vec(),
        &message.to_utf16_vec(), readout) }
        .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
    Ok(())
}

pub(crate) fn null_pointer() -> CallbackFailure {
    native_framework::native_throwable_sdk::null_pointer_failure()
}

pub(crate) fn illegal_state(message: &str) -> CallbackFailure {
    native_framework::native_throwable_sdk::illegal_state_message(Some(
        &message.to_utf16_vec()))
}

pub(crate) fn broadcast_failure(error: native_framework::native_remote_callback_list::BroadcastFailure)
    -> CallbackFailure {
    use native_framework::native_remote_callback_list::BroadcastFailure;
    match error {
        BroadcastFailure::AlreadyBroadcasting => illegal_state(
            "beginBroadcast() called while already in a broadcast"),
        BroadcastFailure::NotBroadcasting => illegal_state(
            "finishBroadcast() called outside of a broadcast"),
        BroadcastFailure::LockPoisoned => CallbackFailure::new(error),
    }
}

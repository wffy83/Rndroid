// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/SystemClock.java
// Copyright (C) 2006 The Android Open Source Project

//! Original SystemClock network-time behavior inside the single Framework product.
//! Scalar clock reads retain their existing libutils-backed language seam. The APP SDK
//! supplies no network-time implementation; same-platform consumers use this owner.
//! Holding table: each query owns its same ServiceManager Binder only through the call;
//! an escaping canonical failure owns its original cause until its last reference drops.
//! No new clock service, cache, thread, Binder identity or permission boundary is added.

#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[path = "client.rs"]
mod scalar;
pub use scalar::{
    current_thread_time_micro, current_thread_time_millis, current_time_micro,
    elapsed_realtime, elapsed_realtime_nanos, sleep, uptime_millis, uptime_nanos, SleepError,
};
pub mod simple_clock;
pub mod best_clock;
pub use simple_clock::{MillisSource, SimpleClock};

/// Original time-source failures. Only DateTime-category errors are catchable by BestClock;
/// ServiceManager and remote/DeadSystem failures must not become an apparent missing fix.
#[cfg(target_os = "android")]
#[derive(Debug)]
pub enum NetworkTimeFailure {
    /// Original ServiceManager.getService failed before ITimeDetectorService.asInterface.
    ServiceLookup(native_framework_service_manager::BinderFailure),
    /// Original ParcelableException(DateTimeException) from a present service.
    DateTime(native_handler_runtime::CallbackFailure),
    /// A different service-query failure, not eligible for BestClock fallback.
    Service(native_handler_runtime::CallbackFailure),
    /// Original BestClock DateTimeException after an empty / entirely unavailable list.
    NoClocksAvailable(String),
    /// Log.w failed while handling an unavailable source. The original producer-owned error
    /// is kept alive until its caller consumes it or the last failure reference drops.
    Log(native_handler_runtime::CallbackFailure),
}

#[cfg(target_os = "android")]
impl std::fmt::Display for NetworkTimeFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ServiceLookup(error) => write!(output, "{error}"),
            Self::DateTime(error) | Self::Service(error) => write!(output, "{error}"),
            Self::NoClocksAvailable(message) => write!(output, "java.time.DateTimeException: {message}"),
            Self::Log(error) => write!(output, "{error}"),
        }
    }
}
#[cfg(target_os = "android")]
impl std::error::Error for NetworkTimeFailure {}

#[cfg(target_os = "android")]
impl NetworkTimeFailure {
    /// Passes through the same canonical logging failure, including its classification,
    /// cause/readout and owning lifetime. Ordinary source errors retain their existing path.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::DateTime(error) | Self::Service(error) | Self::Log(error) => error,
            error => native_handler_runtime::CallbackFailure::new(error),
        }
    }
}

/// Original `SystemClock.currentNetworkTimeMillis()`: perform the shared ServiceManager lookup
/// for each read, use ITimeDetectorService.Stub.asInterface, then age its UnixEpochTime using
/// current elapsed realtime. No NTP request or local null-time shortcut occurs here.
#[cfg(target_os = "android")]
pub fn current_network_time_millis() -> Result<i64, NetworkTimeFailure> {
    use native_throwable_sdk as errors;
    let service = native_framework_service_manager::get_service(
        crate::native_timedetector_client::SERVICE_NAME).map_err(NetworkTimeFailure::ServiceLookup)?;
    let service = service.ok_or_else(|| {
        let original = match crate::native_os_exceptions::dead_system_exception::DeadSystemException::new() {
            Ok(cause) => {
                let cause = cause.into_failure();
                match errors::retained_cause(&cause) { Some(cause) => errors::runtime_exception_cause(cause), None => cause }
            }
            Err(failure) => failure,
        };
        NetworkTimeFailure::Service(original)
    })?;
    let time = crate::native_timedetector_client::TimeDetectorClient::from_binder(service)
        .latest_network_time().map_err(network_call_failure)?;
    let time = time.ok_or_else(|| {
        const MESSAGE: &[u16] = &[78,101,116,119,111,114,107,32,98,97,115,101,100,32,116,105,109,101,32,
            105,115,32,110,111,116,32,97,118,97,105,108,97,98,108,101,46];
        let result = unsafe { native_core_oj::native_throwable_sdk_owner::date_time_message(Some(MESSAGE)) };
        match unsafe { errors::from_constructor(result) } {
            Ok(value) => NetworkTimeFailure::DateTime(value.into_callback_failure()),
            Err(failure) => NetworkTimeFailure::Service(failure),
        }
    })?;
    Ok(time.unix_epoch_time_millis.wrapping_add(
        elapsed_realtime().wrapping_sub(time.elapsed_realtime_millis)))
}

// The original catches operate at this caller, after local invocation / remote decoding.
// PE's DateTime cause escapes unchanged. Unmatched PE is wrapped in RuntimeException;
// the real RemoteException owner handles only its own checked failures. Unknown/Error
// and constructor failures never become a missing network fix or BestClock fallback.
#[cfg(target_os = "android")]
fn network_call_failure(original: native_handler_runtime::CallbackFailure) -> NetworkTimeFailure {
    use native_throwable_sdk::{self as errors, CatchMembership};
    if let Some(wrapper) = crate::native_parcelable_exception::ParcelableException::from_failure(&original) {
        return match wrapper.maybe_rethrow(|cause| errors::has_catch_membership(cause, CatchMembership::DateTime)) {
            Err(cause) if errors::has_catch_membership(&cause, CatchMembership::DateTime) => NetworkTimeFailure::DateTime(cause),
            Err(failure) => NetworkTimeFailure::Service(failure),
            Ok(()) => NetworkTimeFailure::Service(match errors::retained_cause(&original) {
                Some(cause) => errors::runtime_exception_cause(cause), None => original,
            }),
        };
    }
    if native_binder_death::is_remote_callback_failure(&original) {
        return NetworkTimeFailure::Service(native_binder_death::remote_exception::
            rethrow_callback_failure_from_system_server(original));
    }
    NetworkTimeFailure::Service(original)
}

#[cfg(target_os = "android")]
impl best_clock::FallbackError for NetworkTimeFailure {
    fn is_date_time(&self) -> bool {
        match self {
            Self::DateTime(error) | Self::Service(error) | Self::Log(error) =>
                native_throwable_sdk::has_catch_membership(error, native_throwable_sdk::CatchMembership::DateTime),
            Self::NoClocksAvailable(_) => true,
            Self::ServiceLookup(_) => false,
        }
    }
    fn no_clocks_available(message: String) -> Self { Self::NoClocksAvailable(message) }
    fn log_failure(failure: native_handler_runtime::CallbackFailure) -> Self { Self::Log(failure) }
}

/// Real sources used by the existing NPMS and NetworkStatsService priority list. These values
/// retain no service: currentNetworkTimeMillis performs its original per-read Binder lookup.
#[cfg(target_os = "android")]
#[derive(Debug)]
pub enum AndroidTimeSource {
    /// Original SystemClock.currentNetworkTimeClock's per-read query.
    Network,
    /// Original Clock.systemUTC's System.currentTimeMillis read.
    SystemUtc,
}

#[cfg(target_os = "android")]
impl MillisSource for AndroidTimeSource {
    type Error = NetworkTimeFailure;
    fn millis(&self) -> Result<i64, NetworkTimeFailure> {
        match self {
            Self::Network => current_network_time_millis(),
            Self::SystemUtc => Ok(native_system_time::current_time_millis()),
        }
    }
}

/// Existing callers' fixed UTC configuration, now using the complete shared implementation.
#[cfg(target_os = "android")]
pub type BestClock = best_clock::BestClock<&'static str, AndroidTimeSource>;

#[cfg(target_os = "android")]
impl best_clock::BestClock<&'static str, AndroidTimeSource> {
    /// Constructs the original two-clock UTC priority list without reading either clock.
    pub fn network_then_system_utc() -> Self {
        Self::new("Z", [AndroidTimeSource::Network, AndroidTimeSource::SystemUtc])
    }
}


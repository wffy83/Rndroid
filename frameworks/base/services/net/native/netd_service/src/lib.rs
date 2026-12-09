// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/net/java/android/net/util/NetdService.java
// Copyright (C) 2016 The Android Open Source Project

//! Android 14 android.net.util.NetdService lookup/retry, without a second service cache.
#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(target_os = "android")]
use native_framework::native_log_output;

use binder::SpIBinder;
use native_framework::native_framework_service_manager::{get_service, BinderFailure};
use native_system_clock_client::elapsed_realtime;
use native_thread_client::{sleep, SleepError};

/// Original getInstance: Framework ServiceManager lookup and a warning on null.
/// No typed NDK association/descriptor transaction is added before the original RPC.
pub fn get_instance() -> Result<Option<SpIBinder>, BinderFailure> {
    let service = get_service("netd")?;
    if service.is_none() {
        native_log_output::warning_record(
            native_log_output::MAIN,
            "NetdService",
            "WARNING: returning null INetd instance.",
        );
    }
    Ok(service)
}

/// Zero makes one attempt; negative timeout retries indefinitely at the original delays.
/// Every attempt reads ServiceManager again. Death/reconnect remains the caller's policy.
pub fn get_with_timeout(max_timeout_ms: i64) -> Result<Option<SpIBinder>, BinderFailure> {
    if max_timeout_ms == 0 {
        return get_instance();
    }
    let stop = if max_timeout_ms > 0 {
        elapsed_realtime().wrapping_add(max_timeout_ms)
    } else {
        i64::MAX
    };
    let mut timeout_ms = 0i64;
    loop {
        if let Some(service) = get_instance()? {
            return Ok(Some(service));
        }
        let remaining = stop.wrapping_sub(elapsed_realtime());
        if remaining <= 0 {
            return Ok(None);
        }
        timeout_ms = (timeout_ms + 100).min(1000).min(remaining);
        // Original Thread.sleep consumes the interrupted status. Do not use SystemClock.sleep
        // (which restores it), std::thread::sleep, a new worker or waitForService instead.
        match sleep(timeout_ms, 0) {
            Ok(()) | Err(SleepError::Interrupted) => {}
            Err(_) => {
                unreachable!("NetdService sleep arguments are positive millis and zero nanos")
            }
        }
    }
}

/// Original no-argument get delegates to get(-1), retaining its nullable return semantics.
pub fn get() -> Result<Option<SpIBinder>, BinderFailure> {
    get_with_timeout(-1)
}

// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ActivityRecord's process-static ConstrainDisplayApisConfig value.
//!
//! DeviceConfig and BackgroundThread remain their shared owners. This value is
//! allocated only at ActivityRecord's original first-constructor check and the
//! listener remains registered for process life, just as the Java static field.

#[cfg(native_services_image)]
use native_framework::native_long as native_long_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_background_thread::BackgroundThread;
use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::CallbackFailure;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const NAMESPACE: &str = "constrain_display_apis";
const NEVER_ALL: &str = "never_constrain_display_apis_all_packages";
const NEVER: &str = "never_constrain_display_apis";
const ALWAYS: &str = "always_constrain_display_apis";

type VersionRange = (Box<str>, i64, i64);
type VersionRanges = Box<[VersionRange]>;

struct Cache {
    never_all: AtomicBool,
    never: Mutex<VersionRanges>,
    always: Mutex<VersionRanges>,
}

impl Cache {
    fn new() -> Self {
        Self { never_all: AtomicBool::new(false), never: Mutex::new(Box::default()),
            always: Mutex::new(Box::default()) }
    }

    fn update(&self, config: &SystemServerDeviceConfig) -> Result<(), CallbackFailure> {
        // Three independent Java field writes follow three DeviceConfig reads. Do not
        // hold a Rust state lock through the provider or collapse them into one snapshot.
        let never_all = config.get_boolean(NAMESPACE, NEVER_ALL, false)
            .map_err(CallbackFailure::new)?;
        self.never_all.store(never_all, Ordering::Release);
        let never = config.get_string(NAMESPACE, NEVER)
            .map_err(CallbackFailure::new)?.unwrap_or_default();
        *self.never.lock().map_err(|_| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "ConstrainDisplayApisConfig never map poisoned")))? =
            parse_config_map(&never);
        let always = config.get_string(NAMESPACE, ALWAYS)
            .map_err(CallbackFailure::new)?.unwrap_or_default();
        *self.always.lock().map_err(|_| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, "ConstrainDisplayApisConfig always map poisoned")))? =
            parse_config_map(&always);
        Ok(())
    }
}

/// Same ActivityRecord static instance, not a replacement DeviceConfig authority.
pub(in crate::window_manager) struct ConstrainDisplayApisConfig {
    cache: Arc<Cache>,
    _registration: native_device_config_read::NativeDeviceConfigListenerRegistration,
}

impl ConstrainDisplayApisConfig {
    /// Java constructor calls updateCache before registering its BackgroundThread listener.
    pub(in crate::window_manager) fn new(config: SystemServerDeviceConfig) -> Result<Self, CallbackFailure> {
        let cache = Arc::new(Cache::new());
        cache.update(&config)?;
        let executor = BackgroundThread::process_shared().map_err(CallbackFailure::new)?
            .executor();
        let callback_cache = Arc::clone(&cache);
        let callback_config = config.clone();
        let listener: Arc<dyn Fn(NativeDeviceConfigProperties)
            -> Result<(), CallbackFailure> + Send + Sync> = Arc::new(move |_| {
            callback_cache.update(&callback_config)
        });
        let registration = config.register_handler_namespace_listener(NAMESPACE, executor,
            listener).map_err(CallbackFailure::new)?;
        Ok(Self { cache, _registration: registration })
    }

    pub(in crate::window_manager) fn never_constrain(&self, package: &str, version_code: i64) -> bool {
        self.cache.never_all.load(Ordering::Acquire)
            || contains(&self.cache.never, package, version_code)
    }

    pub(in crate::window_manager) fn always_constrain(&self, package: &str, version_code: i64) -> bool {
        contains(&self.cache.always, package, version_code)
    }
}

fn contains(map: &Mutex<VersionRanges>, package: &str, version_code: i64) -> bool {
    let map = map.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Ok(index) = map.binary_search_by(|(name, _, _)| name.as_ref().cmp(package)) else {
        return false;
    };
    let (_, min, max) = &map[index];
    (*min..=*max).contains(&version_code)
}

fn parse_config_map(value: &str) -> VersionRanges {
    let mut result: Vec<VersionRange> = Vec::new();
    // String.split(",") drops trailing empty entries; its positive-limit colon
    // split retains them. A later duplicate package replaces the earlier range.
    let value = value.trim_end_matches(',');
    if value.is_empty() { return Box::default(); }
    for entry in value.split(',') {
        let mut parts = entry.splitn(3, ':');
        let (Some(package), Some(min), Some(max)) = (parts.next(), parts.next(), parts.next()) else {
            warn_invalid_range(entry, false);
            continue;
        };
        let min = if min.is_empty() { Some(i64::MIN) }
            else { native_long_client::parse_decimal(&min.to_utf16_vec()) };
        let max = if max.is_empty() { Some(i64::MAX) }
            else { native_long_client::parse_decimal(&max.to_utf16_vec()) };
        let (Some(min), Some(max)) = (min, max) else {
            warn_invalid_range(entry, true);
            continue;
        };
        match result.binary_search_by(|(name, _, _)| name.as_ref().cmp(package)) {
            Ok(index) => {
                result[index].1 = min;
                result[index].2 = max;
            }
            Err(index) => result.insert(index, (package.into(), min, max)),
        }
    }
    result.into_boxed_slice()
}

#[cold]
#[inline(never)]
fn warn_invalid_range(entry: &str, version: bool) {
    let message = if version {
        format!("Invalid APK version code in package entry: {entry}")
    } else {
        format!("Invalid package entry in flag 'never/always_constrain_display_apis': {entry}")
    };
    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
        "ConstrainDisplayApisConfig", &message);
}

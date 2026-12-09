// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/HighRefreshRateDenylist.java
// Copyright (C) 2019 The Android Open Source Project

//! Android 14 WindowManagerService's HighRefreshRateDenylist constructor and live updates.
//! The display-manager namespace remains in the shared DeviceConfig owner; this class stores
//! only its original per-WMS denylist and registers on the process-shared BackgroundThread.

use native_framework::native_background_thread::BackgroundThread;
use native_framework::native_context_impl::NativeApplicationContext;
use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::CallbackFailure;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

mod resources {
    include!(concat!(env!("OUT_DIR"), "/wm_high_refresh_rate_resource_ids.rs"));
}

const NAMESPACE: &str = "display_manager";
const KEY: &str = "high_refresh_rate_blacklist";

/// Original constructor failures remain distinct from a missing DeviceConfig property.
#[derive(Debug)]
pub(in crate::window_manager) enum ConstructionError {
    /// The WMS Context's resource array could not be read.
    Resource(String),
    /// The original shared android.bg executor could not be obtained.
    BackgroundThread(std::io::Error),
    /// DeviceConfig listener registration or initial property read failed.
    DeviceConfig(binder::Status),
}
impl fmt::Display for ConstructionError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Resource(error) => write!(out, "WMS denylist resource: {error}"),
            Self::BackgroundThread(error) => write!(out, "WMS denylist BackgroundThread: {error}"),
            Self::DeviceConfig(error) => write!(out, "WMS denylist DeviceConfig: {error}"),
        }
    }
}
impl std::error::Error for ConstructionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Resource(_) => None,
            Self::BackgroundThread(error) => Some(error),
            Self::DeviceConfig(error) => Some(error),
        }
    }
}

struct Entry {
    hash: i32,
    package: Option<String>,
}

struct State {
    defaults: Vec<Option<String>>,
    // ArraySet's index order is signed Java String.hashCode order. Equal hashes retain the
    // original insertion order; this is also the observable WMS dumpsys iteration order.
    packages: Mutex<Vec<Entry>>,
}
impl State {
    fn update(&self, property: Option<String>) {
        let mut packages = self.packages.lock().unwrap_or_else(|error| error.into_inner());
        packages.clear();
        if let Some(property) = property {
            for package in property.split(',') {
                // java.lang.String.trim removes code points <= U+0020, not Unicode whitespace.
                let package = package.trim_matches(|character| character <= '\u{20}');
                if !package.is_empty() {
                    insert_array_set(&mut packages, Some(package.to_owned()));
                }
            }
        } else {
            for package in &self.defaults {
                insert_array_set(&mut packages, package.clone());
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Entry>> {
        self.packages.lock().unwrap_or_else(|error| error.into_inner())
    }
}

fn java_hash(package: Option<&str>) -> i32 {
    package.map_or(0, |package| {
        package.encode_utf16().fold(0_i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
    })
}

fn insert_array_set(packages: &mut Vec<Entry>, package: Option<String>) {
    let hash = java_hash(package.as_deref());
    if packages.iter().any(|entry| entry.hash == hash && entry.package == package) {
        return;
    }
    let after_equal_hashes = packages.partition_point(|entry| entry.hash <= hash);
    packages.insert(after_equal_hashes, Entry { hash, package });
}

/// One WMS-owned denylist. The DeviceConfig static listener, like the original inner class,
/// retains this state for process life; dropping the WMS wrapper does not unregister it.
pub(in crate::window_manager) struct HighRefreshRateDenylist {
    state: Arc<State>,
}
impl HighRefreshRateDenylist {
    /// Original order: Resources.getStringArray, register android.bg listener, then getProperty.
    pub(in crate::window_manager) fn create(context: &NativeApplicationContext,
        config: SystemServerDeviceConfig) -> Result<Self, ConstructionError> {
        let defaults = context.system_context_string_array(
            resources::CONFIG_HIGHREFRESHRATEBLACKLIST).map_err(ConstructionError::Resource)?;
        let state = Arc::new(State { defaults, packages: Mutex::new(Vec::new()) });
        let executor = BackgroundThread::process_shared()
            .map_err(ConstructionError::BackgroundThread)?.executor();
        let listener_state = Arc::clone(&state);
        let listener: Arc<dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure> + Send + Sync> =
            Arc::new(move |properties| {
                if let Some(property) = properties.properties.get(KEY) {
                    // Original OnPropertiesChangedListener reads this Properties snapshot,
                    // not a second live DeviceConfig value that could race with another write.
                    listener_state.update(property.clone());
                }
                Ok(())
            });
        // The shared DeviceConfig table retains the original listener. This registration is
        // not an RAII subscription; WMS has no matching remove call in Android 14.
        config.register_handler_namespace_listener(NAMESPACE, executor, listener)
            .map_err(ConstructionError::DeviceConfig)?;
        let property = config.get_string(NAMESPACE, KEY)
            .map_err(ConstructionError::DeviceConfig)?;
        state.update(property);
        Ok(Self { state })
    }

    /// Java ArraySet.contains, including its nullable member case.
    pub(in crate::window_manager) fn is_denylisted(&self, package: Option<&str>) -> bool {
        let hash = java_hash(package);
        self.state.lock().iter().any(|entry| entry.hash == hash && entry.package.as_deref() == package)
    }
    /// WindowState carries the original nullable raw UTF-16 package. Compare it
    /// to the same denylist entries without replacing unpaired surrogates or null.
    pub(in crate::window_manager) fn is_denylisted_utf16(&self, package: Option<&[u16]>) -> bool {
        let hash = package.map_or(0, |package| package.iter().fold(0_i32,
            |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit))));
        self.state.lock().iter().any(|entry| {
            if entry.hash != hash { return false; }
            match (entry.package.as_deref(), package) {
                (None, None) => true,
                (Some(entry), Some(package)) => entry.encode_utf16().eq(package.iter().copied()),
                _ => false,
            }
        })
    }

    /// Original dumpsys iteration order while holding mLock across PrintWriter calls.
    pub(in crate::window_manager) fn dump(&self, writer: &mut impl fmt::Write) -> fmt::Result {
        writer.write_str("High Refresh Rate Denylist\n  Packages:\n")?;
        let packages = self.state.lock();
        for entry in packages.iter() {
            writeln!(writer, "    {}", entry.package.as_deref().unwrap_or("null"))?;
        }
        Ok(())
    }
}

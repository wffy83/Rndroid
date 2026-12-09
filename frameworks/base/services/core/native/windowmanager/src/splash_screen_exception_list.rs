// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Per-StartingSurfaceController splash-screen exception list. DeviceConfig's
//! provider/listener table and ActivityThread main executor remain shared.

use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_monitor_client::Monitor;
use native_framework::native_runtime_abi::boot_runtime_abi_facts;
use std::collections::HashSet;
use std::error::Error;
use std::sync::{Arc, Mutex};

const NAMESPACE: &str = "window_manager";
const KEY: &str = "splash_screen_exception_list";

struct State {
    excluded_packages: Mutex<HashSet<String>>,
    lock: Monitor,
}

impl State {
    fn update(&self, value: &str) {
        let _monitor = self.lock.enter();
        let mut packages = self
            .excluded_packages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        packages.clear();
        for package in value.split(',') {
            // java.lang.String.trim removes <= U+0020, not all Unicode whitespace.
            let package = package.trim_matches(|character| character <= '\u{20}');
            if !package.is_empty() {
                packages.insert(package.to_owned());
            }
        }
    }
}

/// One listener object retained by the original DeviceConfig namespace table.
#[allow(dead_code)]
pub(in crate::window_manager) struct SplashScreenExceptionList {
    state: Arc<State>,
    listener:
        Arc<dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure> + Send + Sync>,
    debug: bool,
}

impl SplashScreenExceptionList {
    /// Class initialization reads the shared Build flag; the constructor then
    /// reads the initial value, assigns the listener and registers it in order.
    pub(in crate::window_manager) fn new(
        config: SystemServerDeviceConfig,
        main_executor: HandlerExecutor,
    ) -> Result<Arc<Self>, Box<dyn Error + Send + Sync>> {
        let debug = boot_runtime_abi_facts()?.is_debuggable();
        let state = Arc::new(State {
            excluded_packages: Mutex::new(HashSet::new()),
            lock: Monitor::new(),
        });
        let initial = config.get_string(NAMESPACE, KEY)?.unwrap_or_default();
        state.update(&initial);
        let listener_state = Arc::clone(&state);
        let listener: Arc<
            dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure> + Send + Sync,
        > = Arc::new(move |properties| {
            let value = properties
                .properties
                .get(KEY)
                .and_then(Option::as_deref)
                .unwrap_or("");
            listener_state.update(value);
            Ok(())
        });
        let owner = Arc::new(Self {
            state,
            listener: Arc::clone(&listener),
            debug,
        });
        config.register_handler_namespace_listener(NAMESPACE, main_executor, listener)?;
        Ok(owner)
    }

    /// Original isException. DEBUG logging is the original Slog.v; the metadata
    /// opt-out reader runs only for a listed package and is not paired.
    pub(in crate::window_manager) fn is_exception(&self, package: &str, target_sdk: i32) -> Result<bool, CallbackFailure> {
        if target_sdk > 34 + 1 { return Ok(false); }
        let listed = {
            let _monitor = self.state.lock.enter();
            self.state.excluded_packages.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains(package)
        };
        if self.debug {
            use native_utf16::EncodeUtf16 as _;
            let tag = "SplashScreenExceptionList".to_utf16_vec();
            let message = format!("SplashScreen checking exception for package {package} (target sdk:{target_sdk}) -> {listed}")
                .to_utf16_vec();
            let mut output = 0;
            let error = unsafe { native_framework::native_log_output::native_slog_sdk_verbose(
                tag.as_ptr(), tag.len(), message.as_ptr(), message.len(), &mut output) };
            if !error.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(error) }); }
        }
        if !listed { return Ok(false); }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "SplashScreenExceptionList isOptedOut ApplicationInfo metadata reader is not paired")))
    }
}

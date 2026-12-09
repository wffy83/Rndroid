// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original AppCloningDeviceConfigHelper singleton, listener and volatile flag.
use crate::native_context_impl::NativeApplicationContext;
use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigProperties};
use native_device_config_system_server::SystemServerDeviceConfig;
use native_handler_runtime::{CallbackFailure, HandlerExecutor};
use native_monitor_client::Monitor;
use once_cell::sync::{Lazy, OnceCell};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};

const NAMESPACE: &str = "app_cloning";
/// Original DeviceConfig flag for the app-cloning building blocks.
pub const ENABLE_APP_CLONING_BUILDING_BLOCKS: &str = "enable_app_cloning_building_blocks";

type ChangeListener = dyn Fn(NativeDeviceConfigProperties) -> Result<(), CallbackFailure> + Send + Sync;

struct Helper {
    enabled: AtomicBool,
    listener: Mutex<Option<Arc<ChangeListener>>>,
}

static LOCK: Lazy<Monitor> = Lazy::new(Monitor::new);
static INSTANCE: OnceCell<Helper> = OnceCell::new();

impl Helper {
    fn config_changed(
        &self,
        properties: NativeDeviceConfigProperties,
        config: Option<&SystemServerDeviceConfig>,
    ) -> Result<(), CallbackFailure> {
        if properties.namespace == NAMESPACE
            && properties.properties.contains_key(ENABLE_APP_CLONING_BUILDING_BLOCKS)
        {
            let enabled = match config {
                Some(config) => config.get_boolean(NAMESPACE, ENABLE_APP_CLONING_BUILDING_BLOCKS, true)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)?,
                None => native_device_config_read::get_boolean(NAMESPACE, ENABLE_APP_CLONING_BUILDING_BLOCKS, true)
                    .map_err(native_device_config_read::AppError::into_callback_failure)?,
            };
            self.enabled.store(enabled, Ordering::SeqCst);
        }
        Ok(())
    }
}

fn register_listener(
    context: &NativeApplicationContext,
    config: Option<SystemServerDeviceConfig>,
    listener: Arc<ChangeListener>,
) -> Result<(), CallbackFailure> {
    let executor = HandlerExecutor::new(&context.main_thread_handler().map_err(CallbackFailure::new)?);
    match config {
        Some(config) => {
            config.register_handler_namespace_listener(NAMESPACE, executor, listener)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        }
        None => {
            let scheduled: Arc<ChangeListener> = Arc::new(move |properties| {
                let listener = listener.clone();
                executor.execute_fallible_original(move || listener(properties))
            });
            let source = unsafe { native_application_abi::Reference::from_raw_parts(
                std::ptr::null(), resident_reference, resident_reference,
            ) };
            native_device_config_read::register_current_namespace_listener(NAMESPACE, scheduled, &source)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        }
    }
    Ok(())
}

// The listener implementation stays loaded with Framework for the process lifetime.
// API: M:com.android.internal.config.appcloning.AppCloningDeviceConfigHelper#getInstance(Context)
unsafe extern "C" fn resident_reference(_: *const c_void) {}

/// Reference to the original process-static helper.
#[derive(Clone, Copy)]
pub struct AppCloningDeviceConfigHelper(&'static Helper);

impl AppCloningDeviceConfigHelper {
    /// Uses the original system-server DeviceConfig and this caller’s main executor.
    pub fn get_instance(
        context: &NativeApplicationContext,
        config: SystemServerDeviceConfig,
    ) -> Result<Self, CallbackFailure> {
        Self::get(context, Some(config))
    }

    pub(crate) fn get_instance_for_application(context: &NativeApplicationContext)
        -> Result<Self, CallbackFailure> {
        Self::get(context, None)
    }

    fn get(
        context: &NativeApplicationContext,
        config: Option<SystemServerDeviceConfig>,
    ) -> Result<Self, CallbackFailure> {
        let _lock = LOCK.enter();
        if let Some(helper) = INSTANCE.get() {
            return Ok(Self(helper));
        }
        // Android publishes sInstance and its listener before Context lookup.
        // A registration failure leaves both fields in the original state.
        let helper = INSTANCE.get_or_init(|| Helper {
            enabled: AtomicBool::new(true),
            listener: Mutex::new(None),
        });
        let listener_config = config.clone();
        let listener: Arc<ChangeListener> = Arc::new(move |properties| {
            helper.config_changed(properties, listener_config.as_ref())
        });
        *helper.listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(listener.clone());
        register_listener(context, config, listener)?;
        Ok(Self(helper))
    }

    /// Reads the original volatile flag.
    pub fn get_enable_app_cloning_building_blocks(&self) -> bool {
        self.0.enabled.load(Ordering::SeqCst)
    }

    pub(crate) fn as_static_owner(&self) -> *const c_void {
        std::ptr::from_ref(self.0).cast()
    }

    /// The pointer must reference this process’s original helper.
    pub(crate) unsafe fn from_static_owner(owner: *const c_void) -> Self {
        Self(owner.cast::<Helper>().as_ref().expect("original AppCloning helper"))
    }
}

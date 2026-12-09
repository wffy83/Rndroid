// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InputMethodDeviceConfigs constructor and live namespace listener.
use native_device_config_read::{HandlerListener, NativeDeviceConfigListenerRegistration};
use native_device_config_system_server::SystemServerDeviceConfig;
#[cfg(target_os = "android")]
use native_framework::native_handler_runtime;
use native_handler_runtime::{CallbackFailure, HandlerExecutor};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

const NAMESPACE: &str = "input_method_manager";
const KEY: &str = "hide_ime_when_no_editor_focus";

pub(super) struct InputMethodDeviceConfigs {
    // This is the class's one mHideImeWhenNoEditorFocus field. The listener retains this
    // field allocation, not a copied boolean/cache or a strong object→listener→object ring.
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    hide_when_no_editor_focus: Arc<AtomicBool>,
    _listener: Arc<HandlerListener>,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    registration: NativeDeviceConfigListenerRegistration,
}
impl InputMethodDeviceConfigs {
    pub(super) fn new<E>(config: &SystemServerDeviceConfig, application_main_executor: E)
        -> Result<Self, CallbackFailure>
    where E: FnOnce() -> Result<HandlerExecutor, CallbackFailure> {
        let field = Arc::new(AtomicBool::new(false));
        // Original listener is created before getBoolean, and owns precisely that field.
        let captured = field.clone();
        let listener: Arc<HandlerListener> = Arc::new(move |properties| {
            if properties.namespace != NAMESPACE { return Ok(()); }
            for name in properties.properties.keys() {
                if name == KEY {
                    let value = native_device_config_read::DeviceConfigPropertiesExt::get_boolean(
                        &properties, name, true);
                    captured.store(value, Ordering::Relaxed);
                }
            }
            Ok(())
        });
        let value = config.get_boolean_snapshot(NAMESPACE, KEY, true)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?.value;
        field.store(value, Ordering::Relaxed);
        // The actual currentApplication→getMainExecutor is evaluated here, after the read,
        // not by Main before constructing this class and not on the new IMMS ServiceThread.
        let executor = application_main_executor()?;
        let registration = config.register_handler_namespace_listener(NAMESPACE, executor,
            listener.clone()).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(Self { hide_when_no_editor_focus: field, _listener: listener, registration })
    }

    // Original non-startup consumer is not selected by this registration/selection prefix.
    #[allow(dead_code)]
    pub(super) fn should_hide_ime_when_no_editor_focus(&self) -> bool {
        self.hide_when_no_editor_focus.load(Ordering::Relaxed)
    }

    /// Original explicit test destroy, not an automatic final-release unregister.
    // Original non-startup consumer is not selected by this registration/selection prefix.
    #[allow(dead_code)]
    pub(super) fn destroy(&self) -> Result<(), CallbackFailure> {
        self.registration.unregister()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DMS.systemReady order and the directly selected settings/HDR/receiver observers.
//! No readiness or setting is synthesized for an unavailable original supply.
#[cfg(native_services_image)]
use native_framework::native_integer;
#[cfg(not(native_services_image))]
use native_integer_client as native_integer;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_framework::native_context_sdk::{Context, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, BroadcastDelivery, BroadcastPendingResult,
    ReceiverCallbackError, IntentFilter, ReceiverRegistrationSpec};
use native_framework::native_application_abi::Reference;
use native_framework::native_content_runtime::{NativeContentObserverTransport, ContentUri,
    allocate_content_observer_id};
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_display_mode::Mode;
mod overlay;

#[derive(Clone, Copy)]
pub(super) struct HdrMode { pub(super) mode: i32, pub(super) preferred: i32 }
pub(super) struct ReadyState {
    pub(super) safe_mode: bool, pub(super) system_ready: bool,
    pub(super) hdr_enabled: bool, pub(super) default_top_inset: i32,
    pub(super) user_disabled_allowed: bool, pub(super) user_disabled: Arc<Vec<i32>>,
    pub(super) user_preferred: Option<Arc<Mode>>, pub(super) hdr: Option<HdrMode>,
    pub(super) hdr_override: Option<HdrMode>, pub(super) system_hdr_type: i32,
    supported_hdr_types: Option<Arc<Vec<i32>>>,
    hdr_registration: Option<native_device_config_read::NativeDeviceConfigListenerRegistration>,
    settings_observer: Option<Arc<NativeContentObserverTransport>>,
    docked: bool, dreaming: bool,
}
impl Default for ReadyState {
    fn default() -> Self { Self { safe_mode: false, system_ready: false, hdr_enabled: false,
        default_top_inset: 0, user_disabled_allowed: true, user_disabled: Arc::new(Vec::new()),
        user_preferred: None, hdr: None, hdr_override: None, system_hdr_type: -1,
        supported_hdr_types: None, hdr_registration: None, settings_observer: None,
        docked: false, dreaming: false } }
}
fn callback(error: Box<dyn std::error::Error + Send + Sync>) -> CallbackFailure {
    crate::display_service::mode::callback_error(error)
}
struct SpecsObserver { owner: Weak<DisplayManagerService>, token: native_framework::native_handler_runtime::ObjectToken }
impl crate::display_service::mode::DesiredDisplayModeSpecsListener for SpecsObserver {
    fn message_identity(&self) -> native_framework::native_handler_runtime::ObjectToken { self.token }
    fn on_desired_display_mode_specs_changed(&self) -> std::result::Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().expect("same DMS LocalService retains its Director");
        let _root = owner.sync_root.enter();
        let mut changed = false;
        owner.fields().mapper.for_each(false, |display| {
            let requested = owner.fields().director.desired_display_mode_specs(display.id());
            if requested != display.desired_display_mode_specs() {
                display.set_desired_display_mode_specs(requested); changed = true;
            }
            Ok(())
        }).map_err(callback)?;
        if changed { owner.schedule_traversal_locked(false).map_err(callback)?; }
        Ok(())
    }
}
struct IdleReceiver(Weak<DisplayManagerService>);
pub(super) fn new_idle_receiver(owner: Weak<DisplayManagerService>) -> NativeBroadcastReceiverObject {
    // Actual constructor field issuer verified in the existing services.core.unboosted
    // combined jar: new DisplayManagerService$2 -> putfield mIdleModeReceiver.
    NativeBroadcastReceiverObject::new("com.android.server.display.DisplayManagerService$2",
        Box::new(IdleReceiver(owner)))
}
fn owner_reference(owner: Arc<DisplayManagerService>) -> Reference {
    // API: M:android.content.Context#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter)
    unsafe extern "C" fn retain(value: *const std::ffi::c_void) {
        Arc::increment_strong_count(value.cast::<DisplayManagerService>());
    }
    // API: M:android.content.Context#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter)
    unsafe extern "C" fn release(value: *const std::ffi::c_void) {
        drop(Arc::from_raw(value.cast::<DisplayManagerService>()));
    }
    unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(), retain, release) }
}
impl NativeBroadcastReceiver for IdleReceiver {
    fn outward_reference(&self) -> std::result::Result<Option<Reference>, CallbackFailure> {
        Ok(Some(owner_reference(self.0.upgrade().expect("DMS constructor's original receiver"))))
    }
    fn on_receive(&self, _receiver: &NativeBroadcastReceiverObject, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult, _outer: &Reference) -> std::result::Result<(), ReceiverCallbackError> {
        let owner = self.0.upgrade().expect("registered receiver's original DMS outer root");
        // Original lookup occurs even though this local variable is not otherwise consumed.
        let _internal = crate::display_service::local_service::DisplayManagerInternal::get();
        let enabled = {
            let mut state = lock(&owner.state);
            if delivery.intent.action.as_deref() == Some("android.intent.action.DOCK_EVENT") {
                state.ready.docked = matches!(delivery.intent.extra_dock_state.unwrap_or(0), 1 | 3 | 4);
            }
            match delivery.intent.action.as_deref() {
                Some("android.intent.action.DREAMING_STARTED") => state.ready.dreaming = true,
                Some("android.intent.action.DREAMING_STOPPED") => state.ready.dreaming = false,
                _ => {},
            }
            state.ready.docked && state.ready.dreaming
        };
        let _root = owner.sync_root.enter();
        let controller = lock(&owner.state).controllers.get(&0).cloned();
        if let Some(controller) = controller {
            controller.set_automatic_screen_brightness_mode(enabled)
                .map_err(ReceiverCallbackError::Original)?;
        }
        Ok(())
    }
}
impl DisplayManagerService {
    pub(super) fn register_additional_display_adapters(&self) -> Result<()> {
        let _root = self.sync_root.enter();
        if lock(&self.state).ready.safe_mode { return Ok(()); }
        let adapter = overlay::OverlayDisplayAdapter::new(self.sync_root.clone(), self.context.clone(),
            self.fields().handler.handler(), self.fields().repository.adapter_listener(), self.fields()._ui_handler.clone());
        self.register_adapter(adapter)?;
        if self.context.context_boolean_classified(r::CONFIG_ENABLEWIFIDISPLAY)
            .map_err(|original| Box::new(original.into_callback_failure()) as Box<dyn std::error::Error + Send + Sync>)?
            || native_framework::native_system_properties::get_int("persist.debug.wfd.enable", -1)? == 1 {
            return Err(failure("Unpaired Android path", "Configured WifiDisplayAdapter constructor is not paired"));
        }
        Ok(())
    }
    /// Original synchronous systemReady(safeMode), including partial effects on exception.
    pub fn system_ready(self: &Arc<Self>, safe_mode: bool) -> Result<()> {
        {
            let _root = self.sync_root.enter();
            { let mut state = lock(&self.state);
                state.ready.safe_mode = safe_mode; state.ready.system_ready = true; }
            self.update_hdr_flag()?;
            let weak = self.self_reference.clone();
            let listener: Arc<native_device_config_read::HandlerListener> = Arc::new(move |_properties| {
                weak.upgrade().expect("DMS process root").update_hdr_flag().map_err(callback)
            });
            let handler = native_framework::native_background_thread::BackgroundThread::process_shared()?.handler();
            let registration = self.device_config.register_handler_namespace_listener("display_manager",
                HandlerExecutor::new(&handler), listener).map_err(|original|
                    Box::new(native_framework::native_binder_failure_sdk::status_to_callback_failure(original)) as Box<dyn std::error::Error + Send + Sync>)?;
            lock(&self.state).ready.hdr_registration = Some(registration);
            self.record_top_inset(self.fields().mapper.display(0, true).as_ref())?;
            self.update_ready_settings()?;
            self.update_user_disabled_hdr()?;
            self.update_user_preferred()?;
            if lock(&self.state).ready.hdr_enabled { self.update_hdr_mode()?; }
        }
        self.fields().director.set_desired_display_mode_specs_listener(Some(Arc::new(SpecsObserver {
            owner: self.self_reference.clone(), token: native_framework::native_handler_runtime::ObjectToken::new() })));
        let sensors = lock(&self.state).sensor_manager.clone();
        self.fields().director.start(sensors)?;
        self.send(Message::RegisterAdditional, 2)?;
        self.register_ready_settings_observer()?;
        self.fields()._brightness_synchronizer.start_synchronizing()?;
        let mut filter = IntentFilter::default();
        filter.add_action("android.intent.action.DREAMING_STARTED");
        filter.add_action("android.intent.action.DREAMING_STOPPED");
        filter.add_action("android.intent.action.DOCK_EVENT");
        let context = Context::from_borrowed(&self.context.for_application_attach());
        let _ = context.register_receiver(&self.idle_receiver,
            ReceiverRegistrationSpec { filter, required_permission: None, flags: 0 }, None)?;
        Ok(())
    }
    fn scalar_settings(&self) -> Result<NativeSettingsIntClient> {
        Ok(NativeSettingsIntClient::from_resolver(self.context.content_resolver()?))
    }
    fn update_hdr_flag(&self) -> Result<()> {
        let enabled = self.device_config.get_boolean("display_manager", "enable_hdr_output_control", true)
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        lock(&self.state).ready.hdr_enabled = enabled;
        Ok(()) // Original volatile write does not acquire mSyncRoot.
    }
    fn update_ready_settings(&self) -> Result<()> {
        let allowed = self.scalar_settings()?.secure_for_user("minimal_post_processing_allowed", 1, -2)? != 0;
        lock(&self.state).minimal_post_processing_allowed = allowed;
        Ok(())
    }
    fn register_ready_settings_observer(self: &Arc<Self>) -> Result<()> {
        let resolver = self.context.content_resolver()?;
        let service = native_framework::native_content_adapter::framework_content_service()?;
        let weak = self.self_reference.clone();
        let factory = Arc::new(move || {
            let owner = weak.upgrade().expect("same DMS process root");
            Ok(Arc::new(move |_change| {
                let _root = owner.sync_root.enter();
                owner.update_ready_settings().and_then(|_| owner.schedule_traversal_locked(false)).map_err(callback)
            }) as Arc<native_framework::native_content_runtime::FallibleContentObserverCallback>)
        });
        let observer = NativeContentObserverTransport::new_fallible_handler_rooted(
            allocate_content_observer_id(), HandlerExecutor::new(self.fields().handler.handler()), factory)?;
        // Java assigns mSettingsObserver only after its registering constructor returns.
        let uri = ContentUri::parse("content://settings/secure/minimal_post_processing_allowed")?;
        let _ = resolver.register_retained_content_observer(&service, &uri, false, observer.clone(),
            resolver.context_user_id(), self.context.application_target_sdk()?)?;
        lock(&self.state).ready.settings_observer = Some(observer);
        Ok(())
    }
    pub(super) fn record_top_inset(&self, display: Option<&Arc<LogicalDisplay>>) -> Result<()> {
        if !lock(&self.state).ready.system_ready { return Ok(()); }
        let Some(display) = display else { return Ok(()); };
        let top = display.top_inset()?;
        if top == lock(&self.state).ready.default_top_inset { return Ok(()); }
        lock(&self.state).ready.default_top_inset = top;
        native_framework::native_system_properties_values_owner::SystemProperties::set_str("persist.sys.displayinset.top", &top.to_string())
            .map_err(|original| Box::new(native_framework::native_property_invalidated_cache::property_write_failure(original))
                as Box<dyn std::error::Error + Send + Sync>)
    }
    fn clear_user_disabled_hdr(&self) -> Result<()> {
        lock(&self.state).ready.user_disabled = Arc::new(Vec::new());
        let _ = self.scalar_settings()?.global_put_string("user_disabled_hdr_formats", "")?;
        Ok(())
    }
    fn update_user_disabled_hdr(&self) -> Result<()> {
        lock(&self.state).ready.user_disabled_allowed =
            self.scalar_settings()?.global("are_user_disabled_hdr_formats_allowed", 1)? != 0;
        let Some(value) = self.scalar_settings()?.global_string("user_disabled_hdr_formats")?
            else { return self.clear_user_disabled_hdr(); };
        let mut fields = if value.is_empty() { Vec::new() } else { value.split(',').collect::<Vec<_>>() };
        while fields.last() == Some(&"") { fields.pop(); }
        lock(&self.state).ready.user_disabled = Arc::new(vec![0; fields.len()]);
        for (index, field) in fields.iter().enumerate() {
            match native_integer::parse_int(Some(&field.to_utf16_vec())) {
                Ok(number) => Arc::make_mut(&mut lock(&self.state).ready.user_disabled)[index] = number,
                Err(original) => {
                    if native_framework::native_throwable_sdk::catch_membership(&original)
                        != Some(native_throwable_text_abi::CatchMembership::NumberFormat) { return Err(Box::new(original)); }
                    let readout = native_framework::native_throwable_sdk::borrowed_readout(&original)
                        .expect("original Integer NumberFormatException producer");
                    unsafe { native_framework::native_log_output::write_exception_utf16(
                        native_framework::native_log_output::SYSTEM, 6, &TAG.to_utf16_vec(),
                        &"Failed to parse USER_DISABLED_HDR_FORMATS. Clearing the setting.".to_utf16_vec(), readout) }
                        .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
                    return self.clear_user_disabled_hdr();
                }
            }
        }
        if !lock(&self.state).ready.user_disabled_allowed {
            let values = lock(&self.state).ready.user_disabled.clone();
            self.fields().mapper.for_each(true, |display| {
                display.set_user_disabled_hdr_types(values.clone())?; self.changed(&display)
            })?;
        }
        Ok(())
    }
    fn update_user_preferred(&self) -> Result<()> {
        let settings = self.scalar_settings()?;
        let rate = settings.global_float("user_preferred_refresh_rate", 0.0)?;
        let height = settings.global("user_preferred_resolution_height", -1)?;
        let width = settings.global("user_preferred_resolution_width", -1)?;
        let mode = Arc::new(Mode::preference(width, height, rate));
        let preferred = (width > 0 && height > 0 && rate > 0.0).then_some(mode);
        lock(&self.state).ready.user_preferred = preferred.clone();
        if let Some(mode) = preferred {
            self.fields().repository.for_each_locked(|device| device.set_user_preferred_mode(Some(mode.clone())))
        } else { self.fields().mapper.for_each(true, |display| self.configure_preferred_mode(&display)) }
    }
    fn update_hdr_mode(&self) -> Result<()> {
        let settings = self.scalar_settings()?;
        let mode = settings.global("hdr_conversion_mode", 2)?;
        let preferred = if mode == 3 { settings.global("hdr_force_conversion_type", 1)? } else { -1 };
        let mode = HdrMode { mode, preferred };
        lock(&self.state).ready.hdr = Some(mode);
        self.set_hdr_mode(mode)
    }
    pub(super) fn set_hdr_mode(&self, mode: HdrMode) -> Result<()> {
        if !crate::native_display_control::hdr_output_conversion_support() { return Ok(()); }
        let _root = self.sync_root.enter();
        if mode.mode == 2 && mode.preferred != -1 {
            return Err(Box::new(native_framework::native_throwable_sdk::illegal_argument_message(Some(
                &"preferredHdrOutputType must not be set if the conversion mode is HDR_CONVERSION_SYSTEM".to_utf16_vec()))));
        }
        lock(&self.state).ready.hdr = Some(mode);
        let settings = self.scalar_settings()?;
        let _ = settings.global_put_int("hdr_conversion_mode", mode.mode)?;
        let _ = settings.global_put_int("hdr_force_conversion_type", if mode.mode == 3 { mode.preferred } else { -1 })?;
        let mut automatic = None;
        if mode.mode == 2 {
            if lock(&self.state).ready.supported_hdr_types.is_none() {
                let types = Arc::new(crate::native_display_control::supported_hdr_output_types());
                lock(&self.state).ready.supported_hdr_types = Some(types);
            }
            let state = lock(&self.state);
            automatic = Some(state.ready.supported_hdr_types.as_ref().expect("original cache")
                .iter().filter(|value| !state.ready.user_disabled.contains(value)).copied().collect::<Vec<_>>());
        }
        let override_mode = lock(&self.state).ready.hdr_override;
        let output = override_mode.unwrap_or(if mode.mode == 3 && mode.preferred == -1 {
            HdrMode { mode: 1, preferred: -1 }
        } else { mode });
        if override_mode.is_some() { automatic = None; }
        let preferred = crate::native_display_control::set_hdr_conversion_mode(output.mode, output.preferred, automatic.as_deref());
        lock(&self.state).ready.system_hdr_type = preferred;
        Ok(())
    }
    pub(super) fn hdr_conversion_introduces_latency(&self) -> bool {
        let preferred = if !crate::native_display_control::hdr_output_conversion_support() { -1 }
            else { lock(&self.state).ready.hdr.map_or(-1, |mode| mode.preferred) };
        preferred != -1 && crate::native_display_control::hdr_output_types_with_latency().contains(&preferred)
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same Launcher DisplayController.Info data consumed by IDP and DeviceProfile.
//! Display/WindowManager, Resources and listener delivery remain original SDK owners.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{window::{cached_display_info::CachedDisplayInfo,
    window_manager_proxy::{DisplayBounds, WindowManagerProxy}}, window_bounds::WindowBounds};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_application_client::ComponentCallbacks;
use native_application_client::InwardApplicationContext;
use native_systemui_shared::listener_list::{ListenerError, ListenerList, Traversal};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const CHANGE_ACTIVE_SCREEN: i32 = 1;
pub const CHANGE_ROTATION: i32 = 1 << 1;
pub const CHANGE_DENSITY: i32 = 1 << 2;
pub const CHANGE_SUPPORTED_BOUNDS: i32 = 1 << 3;
pub const CHANGE_NAVIGATION_MODE: i32 = 1 << 4;
pub const CHANGE_ALL: i32 = CHANGE_ACTIVE_SCREEN | CHANGE_ROTATION | CHANGE_DENSITY
    | CHANGE_SUPPORTED_BOUNDS | CHANGE_NAVIGATION_MODE;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NavigationMode { ThreeButtons, TwoButtons, NoButton }
impl NavigationMode {
    pub fn has_gestures(self) -> bool { self != Self::ThreeButtons }
    pub fn resource_value(self) -> i32 {
        match self { Self::ThreeButtons => 0, Self::TwoButtons => 1, Self::NoButton => 2 }
    }
}

/// Original DisplayController instance. The private WindowContext is the same
/// object as the API result, stored inward only through its matched owner protocol.
pub struct DisplayController {
    original_identity: native_handler_runtime::ObjectToken,
    context: InwardApplicationContext,
    display_manager: Mutex<Option<native_context_sdk::DisplayManager>>,
    prefs: Mutex<Option<Arc<crate::launcher_prefs::LauncherPrefs>>>,
    window_context: Mutex<Option<Arc<native_context_sdk::InwardWindowContext>>>,
    priority_listener: Mutex<Option<Arc<dyn DisplayInfoChangeListener>>>,
    listeners: ListenerList<dyn DisplayInfoChangeListener>,
    receiver: super::simple_broadcast_receiver::SimpleBroadcastReceiver,
    info: Mutex<Option<Arc<Info>>>,
    destroyed: Mutex<bool>,
    same: Weak<Self>,
}
impl DisplayController {
    pub fn new(context: InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        // The original final ArrayList field is constructed before the
        // DisplayController constructor starts reading its incoming Context.
        let original_identity = native_handler_runtime::ObjectToken::new();
        let listeners = ListenerList::default();
        let controller = Arc::new_cyclic(|same| Self {
            original_identity, context: context.clone(), display_manager: Mutex::new(None), prefs: Mutex::new(None),
            window_context: Mutex::new(None), priority_listener: Mutex::new(None),
            listeners,
            receiver: super::simple_broadcast_receiver::SimpleBroadcastReceiver::new(
                same.clone(), Self::on_intent, context.source_binding()),
            info: Mutex::new(None), destroyed: Mutex::new(false), same: same.clone(),
        });
        controller.receiver.bind_source(context.source_binding())?;
        let application = context.rooted()?;
        let application_context = Context::from(&application);
        let manager = application_context.display_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        *lock(&controller.display_manager) = manager;
        let prefs = crate::image::class_fields()?.launcher_prefs(&context)?;
        *lock(&controller.prefs) = Some(prefs);
        let display = controller.manager()?.get_display(0)?;
        if crate::utilities::Utilities::get()?.atleast_s {
            let window = application_context.create_window_context(display.as_ref(), 2, None)?;
            let window = Arc::new(window.into_inward());
            *lock(&controller.window_context) = Some(window.clone());
            window.register_component_callbacks(controller.clone(), &context)?;
        } else {
            controller.receiver.register(&application_context,
                &["android.intent.action.CONFIGURATION_CHANGED"])?;
        }
        controller.receiver.register_pkg_actions(&application_context, Some("android"),
            &["android.intent.action.OVERLAY_CHANGED"])?;
        let proxy = crate::image::class_fields()?.window_manager_proxy(&context)?;
        let display_context = controller.display_info_context(display.as_ref())?;
        let cache = proxy.estimate_internal_display_bounds(&display_context)?;
        let info = Arc::new(Info::new(&display_context, &proxy, &cache)?);
        *lock(&controller.info) = Some(info.clone());
        log_bounds_info(&controller.context, &info.per_display_bounds, "(CTOR)")?;
        Ok(controller)
    }

    fn manager(&self) -> Result<native_context_sdk::DisplayManager, CallbackFailure> {
        let manager = { lock(&self.display_manager).clone() };
        manager.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn window(&self) -> Result<Arc<native_context_sdk::InwardWindowContext>, CallbackFailure> {
        let window = { lock(&self.window_context).clone() };
        window.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn display_info_context(&self, display: Option<&native_display_client::Display>) -> Result<Context, CallbackFailure> {
        if crate::utilities::Utilities::get()?.atleast_s { self.window()?.rooted() }
        else {
            let application = self.context.rooted()?;
            Context::from(&application).create_display_context(display)
                .map_err(native_context_sdk::Error::into_callback_failure)
        }
    }
    pub fn get_info(&self) -> Option<Arc<Info>> { lock(&self.info).clone() }
    fn required_info(&self) -> Result<Arc<Info>, CallbackFailure> {
        self.get_info().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub fn set_priority_listener(&self, listener: Option<Arc<dyn DisplayInfoChangeListener>>) {
        let old = std::mem::replace(&mut *lock(&self.priority_listener), listener);
        drop(old);
    }
    pub fn add_change_listener(&self, listener: Option<Arc<dyn DisplayInfoChangeListener>>)
        ->Result<(),CallbackFailure>{
        let entry = listener.map(|listener| (original_listener_identity(&listener), listener));
        self.listeners.add(entry).map_err(|_| native_throwable_sdk::out_of_memory_failure())
    }
    pub fn remove_change_listener(&self, listener: &Option<Arc<dyn DisplayInfoChangeListener>>)
        ->Result<(),CallbackFailure>{
        self.listeners.remove(listener.as_ref().map(original_listener_identity));
        Ok(())
    }
    pub fn close(&self) -> Result<(), CallbackFailure> {
        *lock(&self.destroyed) = true;
        // Original close does not unregister the separately registered overlay
        // receiver or call WindowContext.release/destroy.
        let window = lock(&self.window_context).clone();
        if let Some(window) = window {
            window.unregister_component_callbacks(self)?;
        }
        Ok(())
    }
    pub fn is_transient_taskbar(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        let application = context.rooted()?;
        let this = crate::image::class_fields()?.display_controller(context)?;
        let _source = application;
        this.transient_taskbar()
    }
    fn transient_taskbar(&self) -> Result<bool, CallbackFailure> {
        use crate::{config::feature_flags::FeatureFlags, utilities::Utilities};
        if !Utilities::is_running_in_test_harness()?
            && FeatureFlags::enable_taskbar_pinning(&self.context)? {
            let prefs = { lock(&self.prefs).clone() };
            if prefs.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .get(&crate::launcher_prefs::TASKBAR_PINNING)? {
                return Ok(false);
            }
        }
        Ok(self.required_info()?.navigation_mode == NavigationMode::NoButton
            && if Utilities::is_running_in_test_harness()? {
                crate::image::class_fields()?.transient_taskbar_for_tests()
            } else { FeatureFlags::enable_transient_taskbar(&self.context)? })
    }
    fn on_intent(&self, intent: &native_context_sdk::Intent) -> Result<(), CallbackFailure> {
        if *lock(&self.destroyed) { return Ok(()); }
        let reconfigure = match intent.action.as_deref() {
            Some("android.intent.action.OVERLAY_CHANGED") => true,
            Some("android.intent.action.CONFIGURATION_CHANGED") => {
                let application = self.context.rooted()?;
                let context = Context::from(&application);
                let config = context.context_resources()
                    .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.configuration()?;
                let info = self.required_info()?;
                info.font_scale != config.font_scale()? || info.density_dpi != config.density_dpi()?
            },
            _ => false,
        };
        if reconfigure {
            native_log_output::debug_record(native_log_output::MAIN, "DisplayController",
                "Configuration changed, notifying listeners");
            if let Some(display) = self.manager()?.get_display(0)? { self.handle_info_change(&display)?; }
        }
        Ok(())
    }
    fn on_configuration_changed(&self, config: &native_configuration_client::Configuration)
        -> Result<(), CallbackFailure> {
        let mut message = "DisplayController#onConfigurationChanged: ".to_utf16_vec();
        message.extend(config.diagnostic_text()?);
        native_log_output::debug_nullable(native_log_output::MAIN,
            Some(&"b/254119092".to_utf16_vec()), Some(&message))?;
        let context = self.window()?.rooted()?;
        let display = context.display()?;
        let density = config.density_dpi()?;
        let info = self.required_info()?;
        if density != info.density_dpi
            || config.font_scale()? != info.font_scale
            || display.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.rotation()? != info.rotation
            || {
                let height = config.screen_height_dp()?;
                let width = config.screen_width_dp()?;
                info.screen_size_dp != [height.min(width), height.max(width)]
            } {
            self.handle_info_change(display.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        }
        Ok(())
    }
    fn handle_info_change(&self, display: &native_display_client::Display) -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?;
        let proxy = crate::image::class_fields()?.window_manager_proxy(&self.context)?;
        let old = self.required_info()?;
        let context = self.display_info_context(Some(display))?;
        let mut new = Arc::new(Info::new(&context, &proxy, &old.per_display_bounds)?);
        if new.density_dpi != old.density_dpi || new.font_scale != old.font_scale
            || new.navigation_mode != old.navigation_mode {
            new = Arc::new(Info::new(&context, &proxy, &proxy.estimate_internal_display_bounds(&context)?)?);
        }
        let mut change = 0;
        if new.normalized_display_info != old.normalized_display_info { change |= CHANGE_ACTIVE_SCREEN; }
        if new.rotation != old.rotation { change |= CHANGE_ROTATION; }
        if new.density_dpi != old.density_dpi || new.font_scale != old.font_scale { change |= CHANGE_DENSITY; }
        if new.navigation_mode != old.navigation_mode { change |= CHANGE_NAVIGATION_MODE; }
        // Keep the original || short circuit: ArrayMap.equals is not evaluated
        // if the supported ArraySet already differs.
        if !new.supported_bounds.equals(&old.supported_bounds)
            || !new.per_display_bounds.equals(&old.per_display_bounds) {
            change |= CHANGE_SUPPORTED_BOUNDS;
            log_bounds(&self.context, &new.per_display_bounds, "(CHANGE_SUPPORTED_BOUNDS)", false)?;
        }
        if change != 0 {
            let retired = lock(&self.info).replace(new);
            drop(retired);
            let this = self.same.upgrade().expect("real callback/getter keeps the original controller");
            crate::image::class_fields()?.executors(&self.context)?.main.execute(
                crate::util::looper_executor::Runnable::new(move || this.notify_change(&context, change)), &application.shared_application_reference())?;
        }
        Ok(())
    }
    fn notify_change(&self, context: &Context, flags: i32) -> Result<(), CallbackFailure> {
        let priority = lock(&self.priority_listener).clone();
        if let Some(listener) = priority {
            listener.on_display_info_changed(context, self.required_info()?, flags)?;
        }
        // Only the count is captured. Each callback sees the current listener and mInfo.
        self.listeners.visit(Traversal::Forward, ListenerError::into_callback_failure, |listener| {
            listener.on_display_info_changed(context, self.required_info()?, flags)
        })
    }
}

impl ComponentCallbacks for DisplayController {
    fn identity(&self) -> native_handler_runtime::ObjectToken { self.original_identity }

    fn configuration_changed(&self, configuration: &native_configuration_client::Configuration)
        -> Result<(), CallbackFailure> {
        self.on_configuration_changed(configuration)
    }

    fn low_memory(&self) -> Result<(), CallbackFailure> { Ok(()) }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn log_bounds_info(context: &InwardApplicationContext, bounds: &DisplayBounds, prefix: &str) -> Result<(), CallbackFailure> {
    for (info, values) in bounds.entries() {
        let values = values.iter().map(|value|value.to_string()).collect::<Vec<_>>().join(", ");
        crate::logging::file_log::FileLog::i(context, "DisplayController", &format!(
            "{prefix} perDisplayBounds - {info}: [{values}]"))?;
    }
    Ok(())
}

pub struct Info {
    pub normalized_display_info: CachedDisplayInfo,
    pub rotation: i32,
    pub current_size: [i32; 2],
    pub cutout: [i32; 4],
    pub font_scale: f32,
    pub density_dpi: i32,
    pub navigation_mode: NavigationMode,
    pub real_bounds: WindowBounds,
    pub supported_bounds: SupportedBounds,
    // Java ArrayMap.equals compares its WindowBounds[] values by ARRAY identity,
    // not contents. Info's putAll keeps the same arrays until replacing a single
    // real-rotation slot through a fresh cloned array.
    pub(crate) per_display_bounds: DisplayBounds,
    pub(crate) screen_size_dp: [i32; 2],
}
impl Info {
    pub fn new(context: &Context, proxy: &WindowManagerProxy, cache: &DisplayBounds)
        -> Result<Self, CallbackFailure> {
        let mut supported_bounds = SupportedBounds::default();
        let display = proxy.display_info(context)?;
        let normalized_display_info = display.normalize()?;
        let config = context.context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.configuration()?;
        let font_scale = config.font_scale()?;
        let density_dpi = config.density_dpi()?;
        let height_dp = config.screen_height_dp()?;
        let width_dp = config.screen_width_dp()?;
        let screen_size_dp = [height_dp.min(width_dp), height_dp.max(width_dp)];
        let navigation_mode = proxy.navigation_mode(context)?;
        // ArrayMap.putAll retains each original WindowBounds[] object.
        let mut per_display_bounds = cache.shallow_copy()?;
        let mut cached = per_display_bounds.get(&normalized_display_info).cloned();
        let real_bounds = proxy.real_bounds(context, &display)?;
        if cached.is_none() {
            crate::logging::file_log::FileLog::e(proxy.application_context(), "DisplayController", &format!(
                "Unexpected normalizedDisplayInfo found, invalidating cache: {normalized_display_info}"))?;
            log_bounds(proxy.application_context(), &per_display_bounds, "(Invalid Cache)", true)?;
            // Clear before the new estimate is obtained, as in the original.
            per_display_bounds.clear();
            per_display_bounds = proxy.estimate_internal_display_bounds(context)?;
            cached = per_display_bounds.get(&normalized_display_info).cloned();
            if cached.is_none() {
                crate::logging::file_log::FileLog::e(proxy.application_context(), "DisplayController", &format!(
                    "normalizedDisplayInfo not found in estimation: {normalized_display_info}"))?;
                supported_bounds.add(real_bounds.clone())?;
            }
        }
        if let Some(cached) = cached {
            let expected = cached.get(display.rotation as usize).ok_or_else(||
                native_throwable_sdk::array_index_out_of_bounds(display.rotation))?;
            if real_bounds != expected {
                let bounds = cached.clone_array()?;
                bounds.set(display.rotation as usize,real_bounds.clone())?;
                per_display_bounds.put(normalized_display_info.clone(),bounds)?;
            }
        }
        for (_, bounds) in per_display_bounds.entries() {
            for bounds in bounds.iter() {
                supported_bounds.add(bounds)?;
            }
        }
        Ok(Self { normalized_display_info, rotation: display.rotation, current_size: display.size,
            cutout: display.cutout, font_scale, density_dpi, navigation_mode, real_bounds,
            supported_bounds, per_display_bounds, screen_size_dp })
    }
    pub fn smallest_size_dp(&self, bounds: &WindowBounds) -> f32 {
        bounds.width().min(bounds.height()) as f32 / (self.density_dpi as f32 / 160.0)
    }
    pub fn is_tablet(&self, bounds: &WindowBounds) -> bool { self.smallest_size_dp(bounds) >= 600.0 }
    pub fn density_dpi(&self) -> i32 { self.density_dpi }
    // Original getAllDisplays returns an unmodifiable live keySet view. There
    // is no reached consumer in this batch; do not publish a snapshot Vec as
    // an implementation of that distinct API contract.
}

/// The original supported window bounds in signed Java hash order.
#[derive(Default)]
pub struct SupportedBounds(Vec<WindowBounds>);

impl SupportedBounds {
    fn add(&mut self, value: WindowBounds) -> Result<(), CallbackFailure> {
        let hash = value.java_hash();
        let start = self.0.partition_point(|stored| stored.java_hash() < hash);
        let end = self.0.partition_point(|stored| stored.java_hash() <= hash);
        if !self.0[start..end].contains(&value) {
            self.0.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            self.0.insert(end, value);
        }
        Ok(())
    }

    fn equals(&self, other: &Self) -> bool {
        self.0.len() == other.0.len() && self.0.iter().all(|value| other.0.contains(value))
    }

    pub fn values(&self) -> &[WindowBounds] { &self.0 }
}

fn log_bounds(context: &InwardApplicationContext, bounds: &DisplayBounds, prefix: &str, error: bool) -> Result<(), CallbackFailure> {
    for (info, values) in bounds.entries() {
        let values = values.iter().map(|value|value.to_string()).collect::<Vec<_>>().join(", ");
        let message = format!("{prefix} perDisplayBounds - {info}: [{values}]");
        if error { crate::logging::file_log::FileLog::e(context, "DisplayController", &message)?; }
        else { crate::logging::file_log::FileLog::w(context, "DisplayController", &message)?; }
    }
    Ok(())
}
fn original_listener_identity(value: &Arc<dyn DisplayInfoChangeListener>) -> u64 {
    value.original_identity().unwrap_or_else(|| Arc::as_ptr(value) as *const () as usize as u64)
}
pub trait DisplayInfoChangeListener: Send + Sync {
    /// An interface facet of another original object (Launcher itself) returns
    /// that owner's immutable identity. Standalone listener objects use their
    /// actual Arc allocation, never a trait vtable or a temporary loan address.
    fn original_identity(&self)->Option<u64>{None}
    fn on_display_info_changed(&self, context: &native_context_sdk::Context, info: Arc<Info>, flags: i32)
        -> Result<(), native_handler_runtime::CallbackFailure>;
}

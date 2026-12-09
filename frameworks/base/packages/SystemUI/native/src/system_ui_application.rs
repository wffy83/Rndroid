// Copyright (C) 2014 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original SystemUIApplication constructor, fields and public callbacks.
//! Actual initializer/component implementations are required; this owner does
//! not fabricate an initialized graph, empty startables or successful binding.
use crate::{application_startables::{ApplicationStartables, ConfigurationController},
    boot_complete_cache::BootCompleteCacheImpl, core_startable::{put_provider, NamedProvider, Provider},
    dump_manager::DumpManager, init_controller::InitController};
use native_application_abi::SourceBinding;
use native_application_client::Application;
use native_context_sdk::{Context, NativeBroadcastReceiver, NativeBroadcastReceiverObject,
    BroadcastDelivery, BroadcastPendingResult, IntentFilter, ReceiverCallbackError,
    ReceiverRegistrationSpec};
use native_handler_runtime::{CallbackFailure, Looper};
use native_timings_trace_log_client::TimingsTraceLog;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const TAG: &str = "SystemUIService";
const TRACE_TAG_APP: u64 = 1 << 12;
const LOCKED_BOOT_COMPLETED: &str = "android.intent.action.LOCKED_BOOT_COMPLETED";
const LOCALE_CHANGED: &str = "android.intent.action.LOCALE_CHANGED";

/// Original SysUIComponent methods at their actual lazy evaluation points.
/// There are no success/default implementations for missing concrete providers.
pub trait SysUIComponent: Send + Sync {
    fn boot_cache(&self) -> Result<Arc<BootCompleteCacheImpl>, CallbackFailure>;
    fn startables(&self) -> Result<Vec<NamedProvider>, CallbackFailure>;
    fn per_user_startables(&self) -> Result<Vec<NamedProvider>, CallbackFailure>;
    fn dump_manager(&self) -> Result<Arc<DumpManager>, CallbackFailure>;
    fn init_controller(&self) -> Result<Arc<InitController>, CallbackFailure>;
    fn configuration_controller(&self) -> Result<Arc<dyn ConfigurationController>, CallbackFailure>;
}

/// Same original Initializer returned by the factory callback. Implementations
/// must complete actual WM/SysUI/Dependency construction before returning it.
pub trait SystemUIInitializer: Send + Sync {
    fn sys_ui_component(&self) -> Result<Arc<dyn SysUIComponent>, CallbackFailure>;
    fn vendor_component(&self, application: &Application) -> Result<Option<(String, Provider)>, CallbackFailure>;
}
/// An explicit authorized core-diagnostic result, never a successful original
/// Initializer/Root/WM/SysUI result or substituted test Optional bindings.
pub enum ContextInitialization {
    Original(Arc<dyn SystemUIInitializer>),
    WallpaperDiagnostic,
}
/// Factory-installed callback; unlike DI/classloading it carries the original
/// concrete initializer's real observable construction/failure work.
pub type ContextAvailableCallback = Arc<dyn Fn(&Arc<SystemUIApplication>, &SourceBinding)
    -> Result<ContextInitialization, CallbackFailure> + Send + Sync>;

struct Fields {
    context_available_callback: Option<ContextAvailableCallback>,
    initializer: Option<Arc<dyn SystemUIInitializer>>,
    sys_ui_component: Option<Arc<dyn SysUIComponent>>,
    wallpaper_diagnostic: bool,
}

pub struct SystemUIApplication {
    base: Application,
    fields: Mutex<Fields>,
    startables: ApplicationStartables,
}
impl SystemUIApplication {
    /// Called immediately after the same Framework Application constructor.
    pub fn new(base: Application) -> Result<Arc<Self>, CallbackFailure> {
        verbose("SystemUIApplication constructed.")?;
        native_protolog_client::set_require_protolog_tool(false);
        Ok(Arc::new(Self { base, fields: Mutex::new(Fields {
            context_available_callback: None, initializer: None, sys_ui_component: None,
            wallpaper_diagnostic: false }),
            startables: ApplicationStartables::new() }))
    }
    /// Original ContextInitializer setter, invoked by the actual component factory.
    pub fn set_context_available_callback(&self, callback: ContextAvailableCallback) {
        let retired = lock(&self.fields).context_available_callback.replace(callback);
        drop(retired);
    }
    pub fn base(&self) -> &Application { &self.base }
    pub fn base_context(&self) -> Result<Context, CallbackFailure> {
        self.base.base_context().map(|base| Context::from_borrowed(&base))
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    /// Original onCreate: no once-only gate, catch, rollback or finally is added.
    /// `source` was issued by the actual LoadedApk Application publication. It
    /// is inward weak metadata, not a stored strong root of this same component.
    pub fn on_create(self: &Arc<Self>, source: &SourceBinding) -> Result<(), CallbackFailure> {
        self.base.on_create();
        verbose("SystemUIApplication created.")?;
        let timing = TimingsTraceLog::new(Some(&"SystemUIBootTiming".encode_utf16().collect::<Vec<_>>()), TRACE_TAG_APP)?;
        timing.trace_begin(Some(&"DependencyInjection".encode_utf16().collect::<Vec<_>>()))?;
        let callback = lock(&self.fields).context_available_callback.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match callback(self, source)? {
            ContextInitialization::Original(initializer) => {
                let retired = lock(&self.fields).initializer.replace(initializer);
                drop(retired);
                let component = self.initializer()?.sys_ui_component()?;
                let retired = lock(&self.fields).sys_ui_component.replace(component);
                drop(retired);
                self.startables.set_boot_cache(self.component()?.boot_cache()?);
            }
            ContextInitialization::WallpaperDiagnostic => {
                // This is only the explicitly selected diagnostic provider
                // projection. Original initializer/component remain UNPUBLISHED.
                lock(&self.fields).wallpaper_diagnostic = true;
            }
        }
        timing.trace_end()?;

        Looper::main_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_trace_tag(TRACE_TAG_APP);
        self.base_context()?.set_theme(crate::application_resource_ids::THEME_SYSTEMUI)?;
        native_view_client::set_trace_layout_steps(
            native_system_properties_read_sdk::get_boolean("persist.debug.trace_layouts", false)?);
        // SystemProperties.get(key, null) still returns the original empty
        // String for absent/empty properties; it is not a client-local None.
        let request_class = native_system_properties_read_sdk::get("persist.debug.trace_request_layout_class")?;
        native_view_client::set_traced_request_layout_class(Some(
            &request_class.encode_utf16().collect::<Vec<_>>()));

        if lock(&self.fields).wallpaper_diagnostic {
            if process_user_id() == 0 { configure_gpu_priority()?; }
            diagnostic_warning("Core recovery diagnostic: SystemUI keeps ImageWallpaper only; original Initializer/WM/SysUI.init/Dependency/CoreStartables, BootCache, boot receiver and locale notification hooks are deferred, not ready")?;
            return Ok(());
        }

        if process_user_id() == 0 {
            let mut boot_filter = IntentFilter::default();
            boot_filter.actions.push(LOCKED_BOOT_COMPLETED.to_owned());
            boot_filter.set_priority(1000); // original SYSTEM_HIGH_PRIORITY
            let priority = native_surface_control_sdk::gpu_context_priority();
            info(&format!("Found SurfaceFlinger's GPU Priority: {priority}"))?;
            if priority == 0x3357 { // original ThreadedRenderer.EGL_CONTEXT_PRIORITY_REALTIME_NV
                info("Setting SysUI's GPU Context priority to: 12545")?;
                native_hardware_renderer_sdk::set_context_priority(0x3101); // EGL_CONTEXT_PRIORITY_HIGH_IMG
            }
            let context = self.base_context()?;
            let root = source.rooted().ok_or_else(retired_source)?;
            let boot_receiver = NativeBroadcastReceiverObject::new_with_source(
                "com.android.systemui.SystemUIApplication$1",
                Box::new(LockedBootReceiver(Arc::downgrade(self))), Some(&root));
            context.register_receiver(&boot_receiver, registration(boot_filter), None)
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            // No Application field strong-holds this receiver/source. LoadedApk
            // owns the real registration; accepted Args continue to hold it even
            // when onReceive(this) unregisters and drops the issuing SDK wrapper.

            let mut locale_filter = IntentFilter::default();
            locale_filter.actions.push(LOCALE_CHANGED.to_owned());
            let locale_receiver = NativeBroadcastReceiverObject::new_with_source(
                "com.android.systemui.SystemUIApplication$2",
                Box::new(LocaleReceiver(Arc::downgrade(self))), Some(&root));
            self.base_context()?.register_receiver(&locale_receiver, registration(locale_filter), None)
                .map_err(native_context_sdk::Error::into_callback_failure)?;
        } else {
            let process = native_activity_thread_current_abi::current_process_name();
            let info_process = self.base_context()?.application_info_process_name()
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            let mut prefix = info_process.unwrap_or_else(|| "null".encode_utf16().collect());
            prefix.push(b':' as u16);
            if process.as_ref().map_or(false, |process| process.starts_with(&prefix)) { return Ok(()); }
            self.start_secondary_user_services_if_needed()?;
        }
        Ok(())
    }

    pub fn start_services_if_needed(&self) -> Result<(), CallbackFailure> {
        // getVendorComponent/getResources precedes BOTH startable map getters,
        // even when the private started gate will subsequently return early.
        let vendor = self.initializer()?.vendor_component(&self.base)?;
        let mut sorted = self.component()?.startables()?;
        for (name, provider) in self.component()?.per_user_startables()? {
            put_provider(&mut sorted, name, provider);
        }
        self.startables.start_services_if_needed(&sorted, "StartServices",
            vendor.as_ref().map(|(name, provider)| (name.as_str(), provider)), process_user_id(),
            || self.component()?.dump_manager(), || self.component()?.init_controller())
    }
    pub fn start_secondary_user_services_if_needed(&self) -> Result<(), CallbackFailure> {
        let sorted = self.component()?.per_user_startables()?;
        self.startables.start_services_if_needed(&sorted, "StartSecondaryServices", None,
            process_user_id(), || self.component()?.dump_manager(),
            || self.component()?.init_controller())
    }
    pub fn on_configuration_changed(&self, configuration: &native_configuration_client::Configuration)
        -> Result<(), CallbackFailure> {
        self.startables.on_configuration_changed(configuration,
            || self.component()?.configuration_controller())
    }
    fn initializer(&self) -> Result<Arc<dyn SystemUIInitializer>, CallbackFailure> {
        let fields = lock(&self.fields);
        if fields.wallpaper_diagnostic { return Err(deferred_initialization()); }
        fields.initializer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn component(&self) -> Result<Arc<dyn SysUIComponent>, CallbackFailure> {
        let fields = lock(&self.fields);
        if fields.wallpaper_diagnostic { return Err(deferred_initialization()); }
        fields.sys_ui_component.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}

fn configure_gpu_priority() -> Result<(), CallbackFailure> {
    let priority = native_surface_control_sdk::gpu_context_priority();
    info(&format!("Found SurfaceFlinger's GPU Priority: {priority}"))?;
    if priority == 0x3357 {
        info("Setting SysUI's GPU Context priority to: 12545")?;
        native_hardware_renderer_sdk::set_context_priority(0x3101);
    }
    Ok(())
}
pub(crate) fn diagnostic_warning(message: &str) -> Result<(), CallbackFailure> {
    native_log_output::warning_nullable(native_log_output::MAIN,
        Some(&"SystemUIApplication".encode_utf16().collect::<Vec<_>>()),
        Some(&message.encode_utf16().collect::<Vec<_>>())).map(|_| ())
}
pub(crate) fn deferred_initialization() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        "NativeDiagnostic: original full SystemUI initialization is deferred/unimplemented, not ready"))
}

struct LockedBootReceiver(Weak<SystemUIApplication>);
impl NativeBroadcastReceiver for LockedBootReceiver {
    fn on_receive(&self, receiver: &NativeBroadcastReceiverObject, _delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult, _outer: &native_application_abi::Reference)
        -> Result<(), ReceiverCallbackError> {
        let application = self.0.upgrade().ok_or_else(|| ReceiverCallbackError::Original(retired_source()))?;
        application.startables.on_locked_boot_completed(|| {
            application.base_context()?.unregister_receiver(receiver)
                .map_err(native_context_sdk::Error::into_callback_failure)
        }).map_err(ReceiverCallbackError::Original)
    }
}
struct LocaleReceiver(Weak<SystemUIApplication>);
impl NativeBroadcastReceiver for LocaleReceiver {
    fn on_receive(&self, _receiver: &NativeBroadcastReceiverObject, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult, _outer: &native_application_abi::Reference)
        -> Result<(), ReceiverCallbackError> {
        if delivery.intent.action.as_deref() != Some(LOCALE_CHANGED) { return Ok(()); }
        let application = self.0.upgrade().ok_or_else(|| ReceiverCallbackError::Original(retired_source()))?;
        if !application.startables.boot_cache().map_err(ReceiverCallbackError::Original)?.is_boot_complete() {
            return Ok(());
        }
        // The Context supplied to the original callback is its SAME selected
        // registration Context, not ActivityThread.currentApplication().
        crate::notification_channels::create_all(&application.base_context()
            .map_err(ReceiverCallbackError::Original)?)
            .map_err(ReceiverCallbackError::Original)
    }
}
fn registration(filter: IntentFilter) -> ReceiverRegistrationSpec {
    ReceiverRegistrationSpec { filter, required_permission: None, flags: 0 }
}
fn process_user_id() -> i32 {
    // Process.myUserHandle -> UserHandle.getUserId(Process.myUid). Reuse the
    // existing libc process authority; there is no APP uid/user cache or daemon.
    unsafe { libc::getuid() as i32 / 100_000 }
}
fn retired_source() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
        "the same SystemUIApplication source was retired before callback issuance"))
}
fn verbose(message: &str) -> Result<(), CallbackFailure> {
    native_log_output::verbose_nullable(native_log_output::MAIN,
        Some(&TAG.encode_utf16().collect::<Vec<_>>()), Some(&message.encode_utf16().collect::<Vec<_>>()))
        .map(|_| ())
}
fn info(message: &str) -> Result<(), CallbackFailure> {
    native_log_output::info_nullable(native_log_output::MAIN,
        Some(&TAG.encode_utf16().collect::<Vec<_>>()), Some(&message.encode_utf16().collect::<Vec<_>>()))
        .map(|_| ())
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

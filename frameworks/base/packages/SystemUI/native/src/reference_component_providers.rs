// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Selected original ReferenceGlobalRootComponent/ReferenceSysUIComponent
//! provider fields. This is not a replacement Root/WM/SysUI initialization.
//! Those real components own these fields; constructors only install providers.
use crate::{concurrency::executor_impl::{provide_background_handler, provide_background_looper,
    provide_long_running_looper, ExecutorImpl},
    context_component_resolver::{ContextComponentResolver, ImageWallpaperDependencies,
        InjectedImageWallpaperProvider}, dump_manager::DumpManager,
    screen_lifecycle::ScreenLifecycle,
    wakefulness_lifecycle::WakefulnessLifecycle,
    flags::debug_reads::{ConditionalRestarterState, FeatureFlagsDebug, FlagManager,
        GlobalSettings, ServerFlagReader},
    unfold_latency_tracker::{ProgressProviderValue, ResourceUnfoldTransitionConfig,
        UnfoldLatencyTracker},
    settings::{user_tracker::UserTracker, user_tracker_impl::UserTrackerImpl}};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{ContentResolver, Context, DeviceStateManager, UserManager};
use native_handler_runtime::{CallbackFailure, HandlerThread, MessageQueue};
use native_latency_tracker_sdk::LatencyTracker;
use native_thread_pool_executor_client::SingleThreadExecutor;
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, sync::{Arc, OnceLock}};

/// Component-local representation of Dagger's existing DoubleCheck provider.
/// Only these reached provider fields use it; no global service/cache is added.
pub(crate) struct Scoped<T> { value: ReentrantMutex<RefCell<Option<Arc<T>>>> }
impl<T> Scoped<T> {
    pub(crate) fn new() -> Self { Self { value: ReentrantMutex::new(RefCell::new(None)) } }
    pub(crate) fn get(&self, construct: impl FnOnce() -> Result<Arc<T>, CallbackFailure>)
        -> Result<Arc<T>, CallbackFailure> {
        let monitor = self.value.lock();
        if let Some(value) = monitor.borrow().as_ref() { return Ok(value.clone()); }
        // The original provider's reentrant monitor, not a RefCell borrow, spans
        // construction/registration. A synchronous callback can reenter get.
        let created = construct()?;
        if let Some(reentrant) = monitor.borrow().as_ref() {
            if !Arc::ptr_eq(reentrant, &created) {
                // None of the selected constructors/registration callees calls
                // these provider fields recursively. Do not invent the original
                // DoubleCheck error's two virtual Object.toString results for
                // an as-yet-unselected recursive graph.
                return Err(CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "NativeBoundary: recursive scoped-provider error formatting is unpaired")));
            }
        }
        let retired = monitor.borrow_mut().replace(created.clone());
        drop(retired);
        Ok(created)
    }
}

/// Original @Singleton global providers, shared by the actual WM and SysUI
/// subcomponents. The Context's inverse published Application edge is weak.
pub struct ReferenceGlobalProviders {
    context: InwardApplicationContext,
    initialization_checker: Arc<crate::initialization_checker::InitializationChecker>,
    lock_pattern_utils: Scoped<native_lock_pattern_utils_constructor::LockPatternUtils>,
    user_manager: Scoped<UserManager>,
    activity_manager: Scoped<binder::SpIBinder>,
    activity_task_manager: Scoped<native_activity_task_manager_sdk::ActivityTaskManager>,
    window_manager: Scoped<native_window_manager_service_sdk::WindowManagerService>,
    dump_manager: Scoped<DumpManager>,
    content_resolver: Scoped<ContentResolver>,
    latency_tracker: Scoped<LatencyTracker>,
    device_state_manager: Scoped<DeviceStateManager>,
    unfold_config: Scoped<ResourceUnfoldTransitionConfig>,
    unfold_progress: Scoped<ProgressProviderValue>,
    ui_background_executor: Scoped<SingleThreadExecutor>,
    main_delayable_executor: Scoped<ExecutorImpl>,
    screen_lifecycle: Scoped<ScreenLifecycle>,
    wakefulness_lifecycle: Scoped<WakefulnessLifecycle>,
    status_bar: Scoped<binder::SpIBinder>,
    wallpaper_service: Scoped<Option<native_wallpaper_service_client::WallpaperService>>,
    display_manager: Scoped<native_context_sdk::DisplayManager>,
    pre_handler: Scoped<crate::dump_handler::UncaughtExceptionPreHandlerManager>,
    natural_rotation: Scoped<AbsentUnfoldValue>,
    fold_logging: Scoped<AbsentUnfoldValue>,
    fold_logger: Scoped<AbsentUnfoldValue>,
}
impl ReferenceGlobalProviders {
    pub(crate) fn inward_context(&self) -> InwardApplicationContext { self.context.clone() }
    /// Installing providers does not run getSystemService/getService or create
    /// threads. Their actual first dereference remains at the original caller.
    pub fn new(context: InwardApplicationContext) -> Arc<Self> {
        Self::new_with_instrumentation(context, false)
    }

    pub(crate) fn new_with_instrumentation(context: InwardApplicationContext,
        instrumentation: bool) -> Arc<Self> {
        let initialization_checker = Arc::new(
            crate::initialization_checker::InitializationChecker::new(instrumentation));
        Arc::new(Self { context, initialization_checker, lock_pattern_utils: Scoped::new(),
            user_manager: Scoped::new(),
            activity_manager: Scoped::new(), activity_task_manager: Scoped::new(),
            window_manager: Scoped::new(), dump_manager: Scoped::new(),
            content_resolver: Scoped::new(), latency_tracker: Scoped::new(),
            device_state_manager: Scoped::new(), unfold_config: Scoped::new(),
            unfold_progress: Scoped::new(), ui_background_executor: Scoped::new(),
            main_delayable_executor: Scoped::new(),
            screen_lifecycle: Scoped::new(), wakefulness_lifecycle: Scoped::new(),
            status_bar: Scoped::new(),
            wallpaper_service: Scoped::new(), display_manager: Scoped::new(),
            pre_handler: Scoped::new(), natural_rotation: Scoped::new(),
            fold_logging: Scoped::new(), fold_logger: Scoped::new() })
    }
    pub(crate) fn initialization_checker(&self)
        -> Arc<crate::initialization_checker::InitializationChecker> {
        self.initialization_checker.clone()
    }

    /// AndroidInternalsModule's @Singleton, shared by Mediator and KeyguardStateController.
    pub(crate) fn lock_pattern_utils(&self)
        -> Result<Arc<native_lock_pattern_utils_constructor::LockPatternUtils>, CallbackFailure> {
        self.lock_pattern_utils.get(|| {
            let application = self.context.rooted()?;
            let context = Context::from(&application);
            native_lock_pattern_utils_constructor::LockPatternUtils::new(context.as_abi().object.as_reference())
                .map(Arc::new)
        })
    }

    pub(crate) fn activity_task_manager(&self)
        -> Result<native_activity_task_manager_sdk::ActivityTaskManager, CallbackFailure> {
        self.activity_task_manager.get(|| {
            native_activity_task_manager_sdk::ActivityTaskManager::get_instance().map(Arc::new)
        }).map(|value| (*value).clone())
    }

    pub(crate) fn window_manager(&self)
        -> Result<native_window_manager_service_sdk::WindowManagerService, CallbackFailure> {
        self.window_manager.get(|| {
            native_window_manager_service_sdk::get_window_manager_service()?
                .map(Arc::new).ok_or_else(null_provides)
        }).map(|value| (*value).clone())
    }

    pub(crate) fn user_manager(&self) -> Result<UserManager, CallbackFailure> {
        let source = self.context.rooted()?;
        self.user_manager.get(|| {
            Context::from_borrowed(source.as_abi()).user_manager()
                .map_err(native_context_sdk::Error::into_callback_failure)?
                .map(Arc::new).ok_or_else(null_provides)
        }).map(|value| (*value).clone())
    }
    fn activity_manager(&self) -> Result<binder::SpIBinder, CallbackFailure> {
        self.activity_manager.get(|| native_activity_manager_user_sdk::get_service()?
            .map(Arc::new).ok_or_else(null_provides))
            .map(|value| (*value).clone())
    }
    /// Same no-argument DumpManager constructor and shared registration owner.
    pub fn dump_manager(&self) -> Result<Arc<DumpManager>, CallbackFailure> {
        self.dump_manager.get(|| Ok(DumpManager::new()))
    }
    fn display_manager(&self) -> Result<native_context_sdk::DisplayManager, CallbackFailure> {
        let source = self.context.rooted()?;
        self.display_manager.get(|| Context::from_borrowed(source.as_abi())
            .display_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .map(Arc::new).ok_or_else(null_provides)).map(|value| (*value).clone())
    }
    fn pre_handler(&self) -> Result<Arc<crate::dump_handler::UncaughtExceptionPreHandlerManager>, CallbackFailure> {
        self.pre_handler.get(crate::dump_handler::UncaughtExceptionPreHandlerManager::new)
    }
    fn content_resolver(&self) -> Result<ContentResolver, CallbackFailure> {
        let source = self.context.rooted()?;
        self.content_resolver.get(|| Context::from_borrowed(source.as_abi())
            .content_resolver().map(Arc::new)
            .map_err(native_context_sdk::Error::into_callback_failure))
            .map(|value| (*value).clone())
    }
    fn latency_tracker(&self) -> Result<LatencyTracker, CallbackFailure> {
        let source = self.context.rooted()?;
        self.latency_tracker.get(|| LatencyTracker::get_instance(source.as_abi()).map(Arc::new))
            .map(|value| (*value).clone())
    }
    fn device_state_manager(&self) -> Result<DeviceStateManager, CallbackFailure> {
        let source = self.context.rooted()?;
        self.device_state_manager.get(|| Context::from_borrowed(source.as_abi())
            .device_state_manager().map(Arc::new)
            .map_err(native_context_sdk::Error::into_callback_failure))
            .map(|value| (*value).clone())
    }
    pub(crate) fn unfold_progress(&self) -> Result<Arc<ProgressProviderValue>, CallbackFailure> {
        self.unfold_progress.get(|| {
            let config = self.unfold_config.get(|| Ok(ResourceUnfoldTransitionConfig::new()))?;
            ProgressProviderValue::from_config(&config)
        })
    }
    fn natural_rotation(&self) -> Result<Arc<AbsentUnfoldValue>, CallbackFailure> {
        self.natural_rotation.get(|| {
            // UnfoldTransitionModule evaluates Context and the UNSCOPED
            // RotationChangeProvider before its Optional progress argument.
            // RotationChangeProvider's real constructor is fields only: no
            // registerDisplayListener until addCallback, which None won't call.
            let context = self.context.clone();
            let manager = self.display_manager()?;
            let handler = self.main_handler()?; // @UnfoldMain aliases @Main.
            let rotation = RotationChangeProvider::new(manager, context, handler);
            let progress = self.unfold_progress()?;
            if progress.provider.is_some() { return Err(unpaired_unfold()); }
            drop(rotation); // Not retained by Optional.map on an actual None.
            Ok(Arc::new(AbsentUnfoldValue))
        })
    }
    fn fold_logging(&self) -> Result<Arc<AbsentUnfoldValue>, CallbackFailure> {
        self.fold_logging.get(|| {
            let config = self.unfold_config.get(|| Ok(ResourceUnfoldTransitionConfig::new()))?;
            if config.is_hinge_angle_enabled()? { return Err(unpaired_unfold()); }
            // The real Lazy<FoldStateProvider>.get and SystemClockImpl ctor
            // occur only inside the positive branch, not before this return.
            Ok(Arc::new(AbsentUnfoldValue))
        })
    }
    fn fold_logger(&self) -> Result<Arc<AbsentUnfoldValue>, CallbackFailure> {
        self.fold_logger.get(|| {
            self.fold_logging()?; // Original Optional.map; actual provider None.
            Ok(Arc::new(AbsentUnfoldValue))
        })
    }
    fn ui_background_executor(&self) -> Result<Arc<SingleThreadExecutor>, CallbackFailure> {
        self.ui_background_executor.get(|| {
            // Original zero-arg Executors.newSingleThreadExecutor. Root is being
            // evaluated on its attached Application/Initializer caller. No
            // worker or Handler substitute is started by the constructor.
            Ok(Arc::new(unsafe { SingleThreadExecutor::new() }))
        })
    }
    pub fn screen_lifecycle(&self) -> Result<Arc<ScreenLifecycle>, CallbackFailure> {
        self.screen_lifecycle.get(|| {
            let dump = self.dump_manager()?;
            ScreenLifecycle::new(dump.as_ref())
        })
    }
    pub fn main_handler(&self) -> Result<native_handler_runtime::Handler, CallbackFailure> {
        // GlobalConcurrencyModule.provideMainHandler has no Singleton scope:
        // each provider evaluation constructs a distinct Handler on the SAME
        // original main Looper. Do not introduce a provider cache here.
        native_handler_runtime::Looper::main_handler()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn main_delayable_executor(&self) -> Result<Arc<ExecutorImpl>, CallbackFailure> {
        self.main_delayable_executor.get(|| {
            let looper = native_handler_runtime::Looper::main_queue()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            Ok(ExecutorImpl::new(&looper, self.context.source_binding().clone()))
        })
    }
    pub(crate) fn status_bar(&self) -> Result<binder::SpIBinder, CallbackFailure> {
        self.status_bar.get(|| native_framework_service_manager_client::get_service_original("statusbar")?
            .map(Arc::new).ok_or_else(null_provides)).map(|value| (*value).clone())
    }
    pub fn wakefulness_lifecycle(&self) -> Result<Arc<WakefulnessLifecycle>, CallbackFailure> {
        let source = self.context.rooted()?;
        self.wakefulness_lifecycle.get(|| {
            let context = Context::from_borrowed(source.as_abi());
            let wallpaper = self.wallpaper_service.get(|| {
                native_framework_service_manager_client::get_service_original("wallpaper")
                    .map(|binder| Arc::new(binder.map(
                        native_wallpaper_service_client::WallpaperService::from_binder)))
            })?;
            // SystemClockImpl is an empty fieldless constructor; DumpManager
            // is evaluated at the fourth original argument before lifecycle.
            let dump = self.dump_manager()?;
            WakefulnessLifecycle::new(context, (*wallpaper).clone(), &dump)
        })
    }
}

struct LooperProviderValue {
    queue: MessageQueue,
    // This is the ORIGINAL thread, not a keepalive thread or cloned queue.
    _thread: Arc<HandlerThread>,
}
struct EchoTrackerValue { tracker: Arc<dyn crate::log::logcat_echo_tracker::EchoTracker> }
// Private representation of a configuration-queried Optional.empty. No
// enabled fold object/capability is manufactured by the selected product path.
struct AbsentUnfoldValue;
#[allow(dead_code)] // Actual RotationChangeProvider constructor fields only.
struct RotationChangeProvider {
    manager: native_context_sdk::DisplayManager, context: InwardApplicationContext,
    handler: native_handler_runtime::Handler, listeners: Vec<native_application_abi::Reference>,
    display_listener: Arc<RotationDisplayListener>, last_rotation: Option<i32>,
}
struct RotationDisplayListener { _provider: std::sync::Weak<RotationChangeProvider> }
impl RotationChangeProvider {
    fn new(manager: native_context_sdk::DisplayManager, context: InwardApplicationContext,
        handler: native_handler_runtime::Handler) -> Arc<Self> {
        Arc::new_cyclic(|weak| Self { manager, context, handler, listeners: Vec::new(),
            display_listener: Arc::new(RotationDisplayListener { _provider: weak.clone() }),
            last_rotation: None })
    }
}
/// Original @SysUISingleton provider fields in ReferenceSysUIComponent. Only
/// Image's actual required graph is selected; no missing Shell/Mediator getter
/// is implemented as a null/empty/no-op component here.
pub struct ReferenceSysUIProviders {
    root: Arc<ReferenceGlobalProviders>,
    basic_ui_validation: bool,
    startables: StartablesBinding,
    keyguard_mediator: Scoped<crate::keyguard_view_mediator::KeyguardViewMediator>,
    keyguard_service: OnceLock<crate::keyguard_service::KeyguardServiceProvider>,
    next_alarm: Scoped<crate::next_alarm_controller::NextAlarmController>,
    keyguard_clock: Scoped<crate::keyguard_update_monitor::ClockEvents>,
    keyguard_users: Scoped<crate::keyguard_update_monitor::KeyguardUsers>,
    keyguard_sim: Scoped<crate::keyguard_update_monitor::SimState>,
    doze_parameters: Scoped<crate::doze_parameters::DozeParameters>,
    zen_mode: Scoped<crate::zen_mode_controller::ZenModeController>,
    tuner: Scoped<crate::tuner_service::TunerService>,
    device_posture: Scoped<crate::device_posture_controller::DevicePostureController>,
    keyguard_bypass: Scoped<crate::keyguard_bypass_controller::KeyguardBypassController>,
    keyguard_security_model: Scoped<crate::keyguard_security_model::KeyguardSecurityModel>,
    keyguard_lifecycles: Scoped<crate::keyguard_lifecycles_dispatcher::KeyguardLifecyclesDispatcher>,
    screen_on: Scoped<crate::screen_on_coordinator::ScreenOnCoordinator>,
    keyguard_provisioning: Scoped<crate::keyguard_update_monitor::Provisioning>,
    keyguard_state: Scoped<crate::keyguard_state_controller::KeyguardStateController>,
    long_looper: Scoped<LooperProviderValue>,
    background_looper: Scoped<LooperProviderValue>,
    long_executor: Scoped<ExecutorImpl>,
    user_tracker: Scoped<UserTrackerImpl>,
    resolver: Scoped<ContextComponentResolver>,
    unfold_latency_tracker: Scoped<UnfoldLatencyTracker>,
    background_executor: Scoped<ExecutorImpl>,
    flag_manager: Scoped<FlagManager>,
    global_settings: Scoped<GlobalSettings>,
    server_flags: Scoped<ServerFlagReader>,
    feature_flags: Scoped<FeatureFlagsDebug>,
    command_registry: Scoped<crate::command_registry::CommandRegistry>,
    media_mute_await: Scoped<Option<Arc<crate::media_mute_await_connection_cli::MediaMuteAwaitConnectionCli>>>,
    echo_tracker: Scoped<EchoTrackerValue>,
    log_buffer_factory: Scoped<crate::log::log_buffer::LogBufferFactory>,
    nearby_log_buffer: Scoped<crate::log::log_buffer::LogBuffer>,
    nearby_logger: Scoped<crate::media_nearby_devices_logger::NearbyMediaDevicesLogger>,
    display_tracker: Scoped<crate::settings::display_tracker::DisplayTracker>,
    proto_tracer: Scoped<crate::proto_tracer::ProtoTracer>,
    files: Scoped<crate::log_buffer_eulogizer::Files>,
    system_clock: Scoped<crate::log_buffer_eulogizer::SystemClockImpl>,
    eulogizer: Scoped<crate::log_buffer_eulogizer::LogBufferEulogizer>,
    command_queue: Scoped<crate::command_queue::CommandQueue>,
    configuration_controller: Scoped<crate::configuration_controller::ConfigurationControllerImpl>,
    status_bar_content_insets: Scoped<crate::status_bar_content_insets_provider::StatusBarContentInsetsProvider>,
    status_bar_window: Scoped<crate::status_bar_window_controller::StatusBarWindowController>,
    status_bar_state: Scoped<crate::status_bar_state_controller::StatusBarStateController>,
    shade_expansion: Scoped<crate::shade_expansion_state_manager::ShadeExpansionStateManager>,
    status_bar_window_state: Scoped<crate::status_bar_window_state_controller::StatusBarWindowStateController>,
    bouncer_icons: Scoped<crate::status_bar_hide_icons_for_bouncer_manager::StatusBarHideIconsForBouncerManager>,
    wm_shell_callbacks: Scoped<crate::wm_shell_callbacks::WmShellCallbacks>,
    status_bar_icons: Scoped<crate::status_bar_icon_controller::StatusBarIconControllerImpl>,
    dark_icon_dispatcher: Scoped<crate::dark_icon_dispatcher::DarkIconDispatcher>,
    light_bar_controller: Scoped<crate::light_bar_controller::LightBarController>,
    letterbox_background: Scoped<crate::letterbox_background_provider::LetterboxBackgroundProvider>,
    letterbox_appearance: Scoped<crate::letterbox_appearance_calculator::LetterboxAppearanceCalculator>,
    sys_ui_state: Scoped<crate::sys_ui_state::SysUiState>,
    overview_proxy_service: Scoped<crate::overview_proxy_service::OverviewProxyService>,
    recents: Scoped<crate::overview_proxy_recents::Recents>,
    device_provisioned_controller: Scoped<crate::device_provisioned_controller::DeviceProvisionedController>,
    navigation_mode_controller: Scoped<crate::navigation_mode_controller::NavigationModeController>,
    broadcast_dispatcher: Scoped<crate::broadcast_dispatcher::BroadcastDispatcher>,
    battery_controller: Scoped<crate::battery_controller::BatteryController>,
    time_tick: Scoped<TimeTickHandler>,
    nearby_manager: Scoped<crate::nearby_media_devices_manager::NearbyMediaDevicesManager>,
    optional_nearby: Scoped<Option<Arc<crate::nearby_media_devices_manager::NearbyMediaDevicesManager>>>,
    sysui_unfold: Scoped<AbsentUnfoldValue>,
    boot_cache: Scoped<crate::boot_complete_cache::BootCompleteCacheImpl>,
    init_controller: Scoped<crate::init_controller::InitController>,
    dependency: Scoped<crate::dependency::Dependency>,
}
enum StartablesBinding {
    Original {
        providers: crate::dump_handler::StartableProviders,
        main_values: native_view_client::MainValueFactory,
    },
    WallpaperDiagnosticDeferred,
}

struct TimeTickHandler {
    _thread: Arc<HandlerThread>,
    executor: Arc<ExecutorImpl>,
}

struct SurfaceBehind(std::sync::Weak<ReferenceSysUIProviders>);
impl crate::keyguard_state_controller::SurfaceBehind for SurfaceBehind {
    fn is_animating_between_keyguard_and_surface_behind(&self) -> Result<bool, CallbackFailure> {
        let component = self.0.upgrade().ok_or_else(crate::context_component_resolver::retired_component)?;
        let mediator = component.keyguard_mediator.value.lock().borrow().clone();
        Ok(mediator.is_some_and(|mediator| mediator.animating_surface_behind()))
    }
}

impl ReferenceSysUIProviders {
    fn main_values(&self) -> Result<native_view_client::MainValueFactory, CallbackFailure> {
        match &self.startables {
            StartablesBinding::Original { main_values, .. } => Ok(*main_values),
            StartablesBinding::WallpaperDiagnosticDeferred =>
                Err(crate::system_ui_application::deferred_initialization()),
        }
    }

    /// Installs the original ClassKey entries and factory binding from the same primary UI graph.
    /// # Safety
    /// The view-controller factories and window owner live on SystemUI MAIN.
    pub(crate) unsafe fn bind_primary_ui(self: &Arc<Self>, wm: &crate::reference_wm_component::WmInterfaces)
        -> Result<(), CallbackFailure> {
        use crate::{central_surfaces_status_bar, core_startable::Startable, keyguard_service, keyguard_view_mediator};
        use crate::status_bar_keyguard_view_manager::{StatusBarKeyguardViewManager, ViewDependencies};
        let StartablesBinding::Original { providers, main_values } = &self.startables else {
            return Err(crate::system_ui_application::deferred_initialization());
        };
        if self.keyguard_service.get().is_some() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"SystemUI primary startables already bound".encode_utf16().collect::<Vec<_>>())));
        }
        if !self.basic_ui_validation || !wm.transitions.enabled()? {
            return Err(crate::system_ui_application::deferred_initialization());
        }
        let shell_exit = wm.keyguard.clone();
        let bind_overview = native_system_properties_read_sdk::get_boolean(
            "ro.boot.native_systemui_overview_validation", false)?;
        let shell_for_windows = Arc::downgrade(&wm.shell);
        let prepare_windows: Box<central_surfaces_status_bar::PrepareWindows> =
            Box::new(move |component, keyguard| {
                let shell = if bind_overview { Some(shell_for_windows.upgrade().ok_or_else(null_provides)?) }
                    else { None };
                unsafe { component.prepare_basic_windows(keyguard, shell) }
            });
        let application = self.root.inward_context();
        let handler = self.root.main_handler()?;
        let users = self.keyguard_users()?;
        let monitor = crate::keyguard_update_monitor::KeyguardUpdateMonitor::new_for_basic_keyguard(
            &handler, users.clone(), self.keyguard_sim_state()?)?;
        let keyguard_state = self.keyguard_state_controller(monitor.clone(),
            Arc::new(SurfaceBehind(Arc::downgrade(self))))?;
        let security = self.keyguard_security_model()?;
        let pin_callback = crate::keyguard_security_model::CredentialCallback::new(
            self, application.clone(), users.clone(), security.clone(), monitor.clone());
        let bouncer = crate::keyguard_primary_bouncer::PrimaryBouncer::new(Arc::downgrade(self),
            security.clone(), users.clone(), pin_callback, handler,
            application.source_binding().clone());
        let view = StatusBarKeyguardViewManager::new(*main_values, keyguard_state,
            self.status_bar_state_controller()?, self.shade_expansion_state_manager()?,
            security, users, bouncer.clone(), ViewDependencies::ShellKeyguard)?;
        bouncer.bind_view_manager(&view)?;
        let surfaces = central_surfaces_status_bar::CentralSurfaces::new(self, *main_values, view.clone(), prepare_windows)?;
        let component = Arc::downgrade(self);
        let mediator = Arc::new(move || {
            component.upgrade().ok_or_else(crate::context_component_resolver::retired_component)?
                .keyguard_view_mediator(monitor.clone(), view.clone(), shell_exit.clone())
        });
        let service_mediator = mediator.clone();
        let component = Arc::downgrade(self);
        let provider: keyguard_service::KeyguardServiceProvider = Arc::new(move || {
            let component = component.upgrade().ok_or_else(crate::context_component_resolver::retired_component)?;
            Ok(keyguard_service::KeyguardServiceDependencies {
                mediator: service_mediator()?,
                lifecycles: component.keyguard_lifecycles()?,
                screen_on: component.screen_on_coordinator()?,
            })
        });
        let startables = providers.lock();
        self.keyguard_service.set(provider).map_err(|_| native_throwable_sdk::illegal_state_message(Some(
            &"KeyguardService provider already bound".encode_utf16().collect::<Vec<_>>())))?;
        let mut startables = startables.borrow_mut();
        crate::core_startable::put_provider(&mut startables, central_surfaces_status_bar::STARTABLE_NAME,
            Arc::new(move || Ok(Startable::from_object(surfaces.clone()))));
        crate::core_startable::put_provider(&mut startables, keyguard_view_mediator::STARTABLE_NAME,
            Arc::new(move || Ok(Startable::from_object(mediator()?))));
        Ok(())
    }

    pub(crate) fn keyguard_lifecycles(&self) -> Result<
        Arc<crate::keyguard_lifecycles_dispatcher::KeyguardLifecyclesDispatcher>, CallbackFailure,
    > {
        self.keyguard_lifecycles.get(|| {
            let screen = self.root.screen_lifecycle()?;
            let wakefulness = self.root.wakefulness_lifecycle()?;
            crate::keyguard_lifecycles_dispatcher::KeyguardLifecyclesDispatcher::new(screen, wakefulness)
                .map(Arc::new)
        })
    }

    pub(crate) fn next_alarm_controller(&self) -> Result<
        Arc<crate::next_alarm_controller::NextAlarmController>, CallbackFailure,
    > {
        self.next_alarm.get(|| {
            let main = self.root.main_delayable_executor()?;
            let source = self.root.context.rooted()?;
            let context = Context::from_borrowed(source.as_abi());
            let alarm = context.alarm_manager()
                .map_err(native_context_sdk::Error::into_callback_failure)?
                .ok_or_else(null_provides)?;
            let broadcasts = self.broadcast_dispatcher()?;
            let dumps = self.root.dump_manager()?;
            let users = self.user_tracker_impl()?;
            crate::next_alarm_controller::NextAlarmController::new(main, alarm, &broadcasts, &dumps, users)
        })
    }

    pub(crate) fn keyguard_slice_dependencies(
        &self,
        media: Arc<dyn crate::keyguard_slice_provider::MediaManager>,
        keyguard: Arc<crate::keyguard_state_controller::KeyguardStateController>,
    ) -> Result<crate::keyguard_slice_provider::Dependencies, CallbackFailure> {
        let alarms = {
            let source = self.root.context.rooted()?;
            Context::from_borrowed(source.as_abi()).alarm_manager()
                .map_err(native_context_sdk::Error::into_callback_failure)?
                .ok_or_else(null_provides)?
        };
        let next_alarm = self.next_alarm_controller()?;
        let status = self.status_bar_state_controller()?;
        let clocks = self.keyguard_clock_events()?;
        let users = self.user_tracker_impl()?;
        let resolver = self.root.content_resolver()?;
        let zen = self.zen_mode.get(|| {
            use crate::settings::user_tracker::UserTracker;
            crate::zen_mode_controller::ZenModeController::new(
                self.root.inward_context(), resolver.clone(), self.root.main_handler()?,
                users.user_id()?)
        })?;
        let doze = self.doze_parameters()?;
        let bypass = self.keyguard_bypass.get(|| {
            let application = self.root.inward_context();
            let posture = self.device_posture.get(|| {
                crate::device_posture_controller::DevicePostureController::new(
                    &application, self.root.main_delayable_executor()?)
            })?;
            crate::keyguard_bypass_controller::KeyguardBypassController::new(
                &application, keyguard, posture, self.tuner_service()?)
        })?;
        Ok(crate::keyguard_slice_provider::Dependencies {
            clocks, alarms, next_alarm, media, status, zen, bypass, doze, users, resolver,
        })
    }

    fn keyguard_clock_events(&self) -> Result<Arc<crate::keyguard_update_monitor::ClockEvents>, CallbackFailure> {
        self.keyguard_clock.get(|| {
            let handler = self.root.main_handler()?;
            let broadcasts = self.broadcast_dispatcher()?;
            crate::keyguard_update_monitor::ClockEvents::new(self.root.inward_context(), handler, &broadcasts)
        })
    }

    pub(super) fn tuner_service(&self) -> Result<Arc<crate::tuner_service::TunerService>, CallbackFailure> {
        self.tuner.get(|| crate::tuner_service::TunerService::new(
            self.root.inward_context(), self.root.content_resolver()?, self.user_tracker_impl()?,
            self.root.main_handler()?))
    }

    fn keyguard_sim_state(&self) -> Result<Arc<crate::keyguard_update_monitor::SimState>, CallbackFailure> {
        self.keyguard_sim.get(|| crate::keyguard_update_monitor::SimState::new(
            self.root.inward_context(), self.root.main_handler()?, self.broadcast_dispatcher()?))
    }

    fn keyguard_users(&self) -> Result<Arc<crate::keyguard_update_monitor::KeyguardUsers>, CallbackFailure> {
        self.keyguard_users.get(|| crate::keyguard_update_monitor::KeyguardUsers::new(
            self.user_tracker_impl()?, self.root.main_delayable_executor()?))
    }

    pub(crate) fn keyguard_security_model(&self)
        -> Result<Arc<crate::keyguard_security_model::KeyguardSecurityModel>, CallbackFailure> {
        self.keyguard_security_model.get(|| {
            let source = self.root.context.rooted()?;
            let context = Context::from_borrowed(source.as_abi());
            crate::keyguard_security_model::KeyguardSecurityModel::new(
                &context, self.root.lock_pattern_utils()?, self.keyguard_sim_state()?)
        })
    }

    /// The PIN security view is inflated with the Bouncer's existing FrameLayout parent.
    /// The controller shares the same LockPatternUtils and monitor as the Mediator.
    #[cfg(target_os = "android")]
    pub(crate) fn create_pin_view(
        &self, parent: &native_view_client::View,
        session: crate::keyguard_update_monitor::UserSession,
        effects: Arc<dyn crate::keyguard_pin_view::PinViewEffects>,
    ) -> Result<Arc<crate::keyguard_pin_view::PinViewController>, CallbackFailure> {
        let context = parent.context()?;
        let inflater = native_layout_inflater_client::LayoutInflater::from_context(&context)?;
        let pin = inflater.inflate_with_attach(crate::resources::KEYGUARD_PIN_VIEW, Some(parent), false)?;
        let pin = crate::keyguard_pin_view::admit(pin)?;
        let application = self.root.inward_context();
        let controller = crate::keyguard_pin_view::PinViewController::attach(&pin, self.main_values()?,
            application.source_binding().clone(), self.root.main_delayable_executor()?,
            self.keyguard_users()?, session,
            self.root.lock_pattern_utils()?, effects)?;
        if let Err(failure) = parent.add_view_default(Some(pin.view())) {
            if let Err(cleanup) = controller.detach() {
                native_log_output::warning_record(native_log_output::MAIN, "KeyguardPinViewController",
                    &format!("Could not retire the PIN input after addView failed: {cleanup}"));
            }
            return Err(failure);
        }
        if let Err(failure) = controller.reset() {
            let detached = controller.detach();
            if let Err(cleanup) = detached.and(parent.remove_view(Some(pin.view()))) {
                native_log_output::warning_record(native_log_output::MAIN, "KeyguardPinViewController",
                    &format!("Could not remove the PIN view after reset failed: {cleanup}"));
            }
            return Err(failure);
        }
        Ok(controller)
    }

    pub(crate) fn keyguard_draw_mediator(&self)
        -> Result<std::sync::Weak<crate::keyguard_view_mediator::KeyguardViewMediator>, CallbackFailure> {
        self.keyguard_mediator.value.lock().borrow().as_ref().map(Arc::downgrade).ok_or_else(null_provides)
    }

    pub(crate) fn screen_on_coordinator(&self) -> Result<
        Arc<crate::screen_on_coordinator::ScreenOnCoordinator>, CallbackFailure,
    > {
        self.screen_on.get(|| {
            // Both animation providers come from the same optional SysUIUnfoldComponent.
            self.sysui_unfold_component()?;
            let main = self.root.main_handler()?;
            Ok(Arc::new(crate::screen_on_coordinator::ScreenOnCoordinator::new(None, None, &main)))
        })
    }
    /// Original component-scoped KeyguardViewMediator. Its view/monitor
    /// providers are shared with the bouncer, state controller and UI.
    fn keyguard_view_mediator(
        &self,
        monitor: Arc<crate::keyguard_update_monitor::KeyguardUpdateMonitor>,
        view: Arc<dyn crate::keyguard_view_mediator::KeyguardViewController>,
        shell_exit: Arc<native_wm_shell_sysui::keyguard_transition_handler::KeyguardTransitions>,
    ) -> Result<Arc<crate::keyguard_view_mediator::KeyguardViewMediator>, CallbackFailure> {
        use crate::keyguard_view_mediator::{Dependencies, KeyguardStatusBar, KeyguardViewMediator};
        self.keyguard_mediator.get(|| {
            let context = self.root.inward_context();
            let application = context.rooted()?;
            let attached = Context::from(&application);
            let lock_pattern = self.root.lock_pattern_utils()?;
            let power = attached.power_manager().map_err(native_context_sdk::Error::into_callback_failure)?
                .ok_or_else(null_provides)?;
            let users = self.user_tracker_impl()?;
            let status_bar = KeyguardStatusBar::new(
                self.root.status_bar()?, &attached.package_name(), users.clone(),
                self.navigation_mode_controller()?,
            )?;
            let dependencies = Dependencies {
                monitor, view, lock_pattern, status_bar, users, shell_exit,
                flags: self.feature_flags()?,
                keyguard_users: self.keyguard_users()?,
                sim: self.keyguard_sim_state()?,
                provisioning: self.keyguard_provisioning.get(|| {
                    crate::keyguard_update_monitor::Provisioning::new(self.root.content_resolver()?,
                        self.root.main_handler()?, context.source_binding().clone())
                })?,
                power: crate::keyguard_power::KeyguardPower::new(power),
                alarms: crate::keyguard_alarms::KeyguardAlarms::new(context.clone(),
                    self.broadcast_dispatcher()?, self.root.main_delayable_executor()?),
                background: self.root.ui_background_executor()?,
            };
            let queue = self.root.main_handler()?.queue();
            let handler = queue.create_handler(false, false);
            Ok(KeyguardViewMediator::new(dependencies, &handler, context))
        })
    }

    /// Both Shell and the status-bar/keyguard view manager observe this same component state.
    pub(crate) fn keyguard_state_controller(
        &self,
        monitor: Arc<crate::keyguard_update_monitor::KeyguardUpdateMonitor>,
        surface_behind: Arc<dyn crate::keyguard_state_controller::SurfaceBehind>,
    ) -> Result<Arc<crate::keyguard_state_controller::KeyguardStateController>, CallbackFailure> {
        self.keyguard_state.get(|| {
            let lock_pattern = self.root.lock_pattern_utils()?;
            let dumps = self.root.dump_manager()?;
            let keyguard = crate::keyguard_state_controller::KeyguardStateController::new(
                self.root.inward_context(), self.root.main_handler()?, monitor, lock_pattern,
                self.keyguard_users()?, surface_behind, &dumps)?;
            self.bouncer_icon_manager()?.bind_keyguard(&keyguard)?;
            Ok(keyguard)
        })
    }

    fn broadcast_dispatcher(&self) -> Result<Arc<crate::broadcast_dispatcher::BroadcastDispatcher>, CallbackFailure> {
        self.broadcast_dispatcher.get(||
            crate::broadcast_dispatcher::BroadcastDispatcher::new(self.root.inward_context()))
    }

    pub(crate) fn battery_controller(&self) -> Result<Arc<crate::battery_controller::BatteryController>, CallbackFailure> {
        self.battery_controller.get(|| {
            let broadcasts = self.broadcast_dispatcher()?;
            let main = ExecutorImpl::new(&self.root.main_handler()?.queue(), self.root.context.source_binding().clone());
            crate::battery_controller::BatteryController::new(self.root.inward_context(), &broadcasts, main)
        })
    }

    pub(super) fn battery_meter_resolver(&self) -> Result<ContentResolver, CallbackFailure> {
        self.root.content_resolver()
    }

    pub(super) fn battery_meter_observer_dependencies(&self)
        -> Result<(Arc<UserTrackerImpl>, native_handler_runtime::Handler, native_application_abi::SourceBinding),
            CallbackFailure> {
        Ok((self.user_tracker_impl()?, self.root.main_handler()?, self.root.context.source_binding().clone()))
    }

    pub(crate) fn clock_bindings(self: &Arc<Self>) -> Result<crate::status_bar_clock::Bindings, CallbackFailure> {
        let command_queue = self.command_queue()?;
        let broadcasts = self.broadcast_dispatcher()?;
        Ok(crate::status_bar_clock::Bindings {
            command_queue, broadcasts, user_tracker: self.user_tracker_impl()?,
            handler: self.root.main_handler()?,
            source: self.root.context.source_binding().clone(),
            component: Arc::downgrade(self),
        })
    }

    pub(crate) fn time_tick_executor(&self) -> Result<Arc<ExecutorImpl>, CallbackFailure> {
        let time_tick = self.time_tick.get(|| {
            let thread = Arc::new(HandlerThread::construct("TimeTick", 0)
                .map_err(native_handler_runtime::callback_failure_from_io)?);
            thread.start_constructed().map_err(native_handler_runtime::callback_failure_from_io)?;
            let queue = thread.looper_queue().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let executor = ExecutorImpl::new(&queue, self.root.context.source_binding().clone());
            Ok(Arc::new(TimeTickHandler { _thread: thread, executor }))
        })?;
        Ok(time_tick.executor.clone())
    }
    /// Original scoped ConfigurationControllerImpl binding, shared by every
    /// consumer. Merely constructing the component does not invoke this getter.
    pub fn configuration_controller(&self)
        -> Result<Arc<crate::configuration_controller::ConfigurationControllerImpl>, CallbackFailure> {
        self.configuration_controller.get(||
            crate::configuration_controller::ConfigurationControllerImpl::new(self.root.inward_context()))
    }
    /// Same original SysUISingleton mode controller for NavigationBar and Overview.
    pub fn navigation_mode_controller(&self)
        -> Result<Arc<crate::navigation_mode_controller::NavigationModeController>, CallbackFailure> {
        self.navigation_mode_controller.get(|| {
            let provisioning = self.device_provisioned_controller()?;
            let configuration = self.configuration_controller()?;
            let executor = self.root.ui_background_executor()?;
            let dump = self.root.dump_manager()?;
            let handler = self.root.main_handler()?;
            let context = self.root.inward_context();
            crate::navigation_mode_controller::NavigationModeController::new(
                context, provisioning, &configuration, executor, &dump, &handler)
        })
    }
    pub(crate) fn device_provisioned_controller(&self)
        -> Result<Arc<crate::device_provisioned_controller::DeviceProvisionedController>, CallbackFailure> {
        self.device_provisioned_controller.get(|| {
            let resolver = self.root.content_resolver()?;
            let tracker = self.user_tracker_impl()?;
            let dump = self.root.dump_manager()?;
            let background = provide_background_handler(&self.background_looper()?.queue);
            let controller = crate::device_provisioned_controller::DeviceProvisionedController::new(
                resolver, tracker, &dump, background, self.root.main_delayable_executor()?,
                self.root.context.source_binding().clone())?;
            if let Err(original) = controller.init() {
                if let Err(cleanup) = controller.destroy() {
                    native_log_output::warning(native_log_output::MAIN, "DeviceProvisionedControllerImpl",
                        &format!("Failed to release partial registration: {cleanup}"));
                }
                return Err(original);
            }
            Ok(controller)
        })
    }
    pub fn sys_ui_state(&self) -> Result<Arc<crate::sys_ui_state::SysUiState>, CallbackFailure> {
        self.sys_ui_state.get(|| Ok(crate::sys_ui_state::SysUiState::new(self.display_tracker()?)))
    }
    pub(crate) fn wm_shell_callbacks(&self, wm: &crate::reference_wm_component::ReferenceWmComponent)
        -> Result<Arc<crate::wm_shell_callbacks::WmShellCallbacks>, CallbackFailure> {
        self.wm_shell_callbacks.get(||
            Ok(Arc::new(crate::wm_shell_callbacks::WmShellCallbacks::new(wm.shell_controller()?))))
    }

    pub fn overview_proxy_service(&self, shell: Arc<native_wm_shell_sysui::shell_controller::ShellController>,
        dependencies: Arc<dyn crate::overview_proxy_service::OverviewDependencies>)
        -> Result<Arc<crate::overview_proxy_service::OverviewProxyService>, CallbackFailure> {
        self.overview_proxy_service.get(|| {
            let handler = self.root.main_handler()?;
            let context = self.root.inward_context();
            let executor = ExecutorImpl::new(&handler.queue(), context.source_binding().clone());
            crate::overview_proxy_service::OverviewProxyService::new(
                context, executor, &handler, self.main_values()?, shell,
                self.navigation_mode_controller()?, self.sys_ui_state()?,
                self.root.screen_lifecycle()?, self.root.wakefulness_lifecycle()?,
                self.user_tracker_impl()?, dependencies)
        })
    }

    /// Original Recents.start attaches to the existing per-display CommandQueue.
    pub fn start_recents(&self, overview: Arc<crate::overview_proxy_service::OverviewProxyService>,
        keyguard: Arc<dyn crate::overview_proxy_recents::RecentsKeyguard>)
        -> Result<Arc<crate::overview_proxy_recents::Recents>, CallbackFailure> {
        self.recents.get(|| {
            let context = self.root.inward_context();
            let handler = self.root.main_handler()?;
            let executor = ExecutorImpl::new(&handler.queue(), context.source_binding().clone());
            crate::overview_proxy_recents::Recents::start(context, &self.command_queue()?,
                overview, executor, keyguard)
        })
    }

    /// CentralSurfaces' registration uses its actual process-wide command
    /// queue and the service selected by the existing component.
    pub fn register_status_bar(&self)
        -> Result<Option<native_status_bar_icon_sdk::registration::RegisterStatusBarResult>, CallbackFailure> {
        self.status_bar_icon_controller()?;
        let service = self.root.status_bar()?;
        crate::central_surfaces_status_bar::register(&service, &self.command_queue()?)
    }

    /// Original NavigationBarController creation using the registration's IME
    /// state and this component's shared CommandQueue, users and navigation mode.
    /// # Safety
    /// Same display-specific policy/effects and the original SystemUI MAIN owner.
    pub(crate) unsafe fn create_navigation_bar(
        &self,
        display: crate::navigation_bar_lifecycle::DisplayBindings,
        result: Option<&native_status_bar_icon_sdk::registration::RegisterStatusBarResult>,
        saved: Option<crate::navigation_bar_view::ButtonState>,
        overview: Option<Arc<crate::overview_proxy_service::OverviewProxyService>>,
        values: native_view_client::MainValueFactory,
        metrics: native_metrics_logger_sdk::MetricsLogger,
        events: native_ui_event_logger_sdk::UiEventLogger,
    ) -> Result<crate::navigation_bar_lifecycle::NavigationBar, CallbackFailure> {
        let keyguard = self.keyguard_state.value.lock().borrow().clone().ok_or_else(null_provides)?;
        unsafe { crate::navigation_bar_lifecycle::NavigationBar::start(
            self.root.inward_context(), display, result, saved, values, self.command_queue()?,
            self.navigation_mode_controller()?, overview, keyguard, self.user_tracker_impl()?,
            self.background_executor()?, self.sys_ui_state()?,
            self.status_bar_state_controller()?, metrics, events,
        ) }
    }

    /// Original NavigationBarController with the same shared providers as CentralSurfaces.
    /// # Safety
    /// Call on SystemUI MAIN with the actual scoped NavigationBarComponent factory.
    pub(crate) unsafe fn create_navigation_bar_controller(
        self: &Arc<Self>,
        overview: Option<Arc<crate::overview_proxy_service::OverviewProxyService>>,
        factory: std::rc::Rc<dyn crate::navigation_bar_controller::NavigationBarComponentFactory>,
        taskbar: Option<std::rc::Rc<dyn crate::navigation_bar_controller::TaskbarDelegate>>,
        metrics: native_metrics_logger_sdk::MetricsLogger,
        events: native_ui_event_logger_sdk::UiEventLogger,
    ) -> Result<crate::navigation_bar_controller::NavigationBarController, CallbackFailure> {
        let providers = Arc::downgrade(self);
        let context = self.root.inward_context();
        let main = ExecutorImpl::from_handler(self.root.main_handler()?, context.source_binding().clone());
        let values = self.main_values()?;
        crate::navigation_bar_controller::NavigationBarController::new(
            context, self.display_tracker()?, self.command_queue()?,
            self.configuration_controller()?, self.navigation_mode_controller()?, main, values, factory, taskbar,
            Box::new(move |display, result, saved| {
                let providers = providers.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                // The controller invokes this factory inside its checked MAIN fields borrow.
                unsafe { providers.create_navigation_bar(display, result, saved, overview.clone(),
                    values, metrics.clone(), events.clone()) }
            }),
        )
    }

    /// # Safety
    /// Use the keyguard view manager from this component on SystemUI MAIN.
    pub(crate) unsafe fn create_basic_navigation_bar_controller(
        self: &Arc<Self>,
        keyguard: &Arc<crate::status_bar_keyguard_view_manager::StatusBarKeyguardViewManager>,
    ) -> Result<crate::navigation_bar_controller::NavigationBarController, CallbackFailure> {
        unsafe { self.create_phone_navigation_bar_controller(keyguard, None) }
    }

    unsafe fn create_phone_navigation_bar_controller(
        self: &Arc<Self>,
        keyguard: &Arc<crate::status_bar_keyguard_view_manager::StatusBarKeyguardViewManager>,
        overview: Option<Arc<crate::overview_proxy_service::OverviewProxyService>>,
    ) -> Result<crate::navigation_bar_controller::NavigationBarController, CallbackFailure> {
        if !self.basic_ui_validation {
            return Err(null_provides());
        }
        let factory = std::rc::Rc::new(crate::nav_bar_helper::BasicNavigationBarFactory {
            keyguard: Arc::downgrade(keyguard),
            modes: self.navigation_mode_controller()?,
            shade: self.shade_expansion_state_manager()?,
        });
        unsafe { self.create_navigation_bar_controller(overview, factory, None,
            native_metrics_logger_sdk::MetricsLogger::new(), native_ui_event_logger_sdk::UiEventLogger::new()) }
    }

    /// Original shared expansion state receives changes from the Shade panel.
    pub(crate) fn shade_expansion_state_manager(&self)
        -> Result<Arc<crate::shade_expansion_state_manager::ShadeExpansionStateManager>, CallbackFailure> {
        self.shade_expansion.get(|| Ok(Arc::new(
            crate::shade_expansion_state_manager::ShadeExpansionStateManager::default())))
    }

    /// Same scoped state controller for the shade window, bar attributes and navigation.
    pub(crate) fn status_bar_state_controller(&self)
        -> Result<Arc<crate::status_bar_state_controller::StatusBarStateController>, CallbackFailure> {
        self.status_bar_state.get(|| {
            let dump = self.root.dump_manager()?;
            let shade = self.shade_expansion_state_manager()?;
            crate::status_bar_state_controller::StatusBarStateController::new(
                &dump, native_ui_event_logger_sdk::UiEventLogger::new(), &shade)
        })
    }

    fn doze_parameters(&self) -> Result<Arc<crate::doze_parameters::DozeParameters>, CallbackFailure> {
        self.doze_parameters.get(|| {
            let battery = self.battery_controller()?;
            crate::doze_parameters::DozeParameters::new(self.root.inward_context(),
                self.root.main_handler()?, battery, self.user_tracker_impl()?, self.root.content_resolver()?)
        })
    }

    /// Inflates the scoped Shade root and installs its actual interaction controller.
    /// # Safety
    /// The view, policy dependencies and controller stay on SystemUI MAIN.
    pub(crate) fn create_notification_shade_window(
        self: &Arc<Self>,
        policy: std::rc::Rc<dyn crate::notification_shade_window_controller::Policy>,
        interaction: std::rc::Rc<dyn crate::notification_shade_window_view::InteractionEventHandler>,
        doze_brightness: f32, supported_refresh_rates: &[f32],
    ) -> Result<crate::notification_shade_window_controller::NotificationShadeWindowController, CallbackFailure> {
        let application = self.root.inward_context();
        let source = application.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let view = crate::notification_shade_window_view::inflate(&context, self.basic_ui_validation)?;
        let state = self.status_bar_state_controller()?;
        let configuration = self.configuration_controller()?;
        let contents = if self.basic_ui_validation {
            let keyguard = self.keyguard_state.value.lock().borrow().clone().ok_or_else(null_provides)?;
            Some(crate::keyguard_status_view::KeyguardStatusView::new(self, view.view(), self.keyguard_clock_events()?,
                self.user_tracker_impl()?, &keyguard, configuration.clone(), self.root.main_delayable_executor()?)?)
        } else { None };
        crate::notification_shade_window_controller::NotificationShadeWindowController::new(
            application, view, interaction, self.main_values()?, policy, configuration,
            state, self.shade_expansion_state_manager()?, doze_brightness, supported_refresh_rates, contents,
        )
    }

    unsafe fn prepare_basic_windows(self: &Arc<Self>,
        keyguard: &Arc<crate::status_bar_keyguard_view_manager::StatusBarKeyguardViewManager>,
        shell: Option<Arc<native_wm_shell_sysui::shell_controller::ShellController>>,
    ) -> Result<crate::central_surfaces_status_bar::SystemBarWindowSetup, CallbackFailure> {
        use crate::central_surfaces_status_bar::{StatusBarModeDependencies, SystemBarWindowSetup};
        use crate::primary_ui_windows::{CollapsedBarState, ShadeInput, ShadePolicy};
        use native_system_resources_client::ResourceReadError;
        use std::rc::Rc;

        let keyguard_state = self.keyguard_state.value.lock().borrow().clone().ok_or_else(null_provides)?;
        let status_bar = self.status_bar_state_controller()?;
        let expansion = self.shade_expansion_state_manager()?;
        let status_window = self.status_bar_window_controller()?;
        let window_state = self.status_bar_window_state_controller()?;
        let wakefulness = self.root.wakefulness_lifecycle()?;
        let source = self.root.inward_context().rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let wallpapers = context.wallpaper_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(null_provides)?;
        let resources = context.context_resources().map_err(ResourceReadError::into_callback_failure)?
            .ok_or_else(null_provides)?;
        let input = ShadeInput::new(keyguard, status_bar.clone(), expansion.clone(),
            &status_window, window_state.clone());
        let navigation = if let Some(shell) = shell {
            let dependencies = crate::primary_overview::PhoneOverview::new(
                self.root.inward_context(), self.sys_ui_state()?, keyguard_state.clone(),
                expansion.clone(), self.display_tracker()?, self.command_queue()?,
                self.main_values()?.create_typed(input.clone())?,
            )?;
            let overview = self.overview_proxy_service(shell, dependencies)?;
            self.start_recents(overview.clone(), keyguard.clone())?;
            Some(unsafe { self.create_phone_navigation_bar_controller(keyguard, Some(overview)) }?)
        } else { None };
        let doze_brightness_id = resources.named_identifier("config_screenBrightnessDoze", "integer", "android")
            .map_err(ResourceReadError::into_callback_failure)?;
        let doze_brightness = resources.integer(doze_brightness_id)
            .map_err(ResourceReadError::into_callback_failure)? as f32 / 255.0;
        let policy = Rc::new(ShadePolicy {
            keyguard: keyguard_state.clone(), wallpapers,
            debug_build: native_build_time::is_debuggable().map_err(CallbackFailure::new)?,
        });
        // The fixed CVD overlay leaves config_keyguardRefreshRate at -1.
        let shade = self.create_notification_shade_window(policy, input.clone(), doze_brightness, &[])?;
        let listener = (|| {
            let root = shade.view()?.acquire_on_owner()?;
            crate::notification_listener::NotificationListener::start(root.view(),
                &self.root.inward_context(), self.user_tracker_impl()?, &self.main_values()?)
        })();
        match listener {
            Ok(listener) => shade.set_notification_listener(listener),
            Err(error) => {
                if let Err(cleanup) = shade.destroy() {
                    native_log_output::warning_record(native_log_output::MAIN,
                        "CentralSurfaces", &format!("Shade listener cleanup failed: {cleanup}"));
                }
                return Err(error);
            }
        }
        let state = Arc::new(CollapsedBarState {
            keyguard: keyguard_state, bar: status_bar, expansion,
        });
        match unsafe { self.prepare_status_bar(state.clone(), state,
            StatusBarModeDependencies::Basic { wakefulness, window_state }, vec![input]) } {
            Ok((appearance, status)) => Ok(SystemBarWindowSetup {
                status, navigation, shade, appearance, full_shade: None,
            }),
            Err(failure) => {
                if let Err(cleanup) = shade.destroy() {
                    native_log_output::warning_record(native_log_output::MAIN,
                        "CentralSurfaces", &format!("Shade preparation cleanup failed: {cleanup}"));
                }
                Err(failure)
            }
        }
    }

    pub(crate) fn letterbox_background_provider(&self)
        -> Result<Arc<crate::letterbox_background_provider::LetterboxBackgroundProvider>, CallbackFailure> {
        self.letterbox_background.get(|| {
            let windows = self.root.window_manager()?;
            let background = self.background_executor()?;
            let main = self.root.main_handler()?;
            Ok(crate::letterbox_background_provider::LetterboxBackgroundProvider::new(
                self.root.inward_context(), windows, background, main))
        })
    }

    fn letterbox_appearance_calculator(&self, light_bar: &Arc<crate::light_bar_controller::LightBarController>)
        -> Result<Arc<crate::letterbox_appearance_calculator::LetterboxAppearanceCalculator>, CallbackFailure> {
        self.letterbox_appearance.get(|| {
            let dumps = self.root.dump_manager()?;
            let background = self.letterbox_background_provider()?;
            let calculator = crate::letterbox_appearance_calculator::LetterboxAppearanceCalculator::new(
                light_bar.clone(), background);
            dumps.register_dumpable("LetterboxAppearanceCalculator", calculator.clone())?;
            Ok(calculator)
        })
    }

    /// Supplies the original CentralSurfaces status-bar callback and its real FragmentHost.
    /// The caller registers with StatusBarManagerService and invokes makeStatusBarView
    /// and window attachment at the original points of its startup sequence.
    /// # Safety
    /// Actual component providers and Window callback code stay rooted on SystemUI MAIN.
    pub unsafe fn prepare_status_bar(self: &Arc<Self>,
        transition_state: Arc<dyn crate::light_bar_transitions::TransitionState>,
        visibility: Arc<dyn crate::collapsed_status_bar_visibility::CollapsedStatusBarInputs>,
        callbacks: crate::central_surfaces_status_bar::StatusBarModeDependencies,
        mut listeners: Vec<std::rc::Rc<dyn crate::status_bar_initializer::OnStatusBarViewInitializedListener>>,
    ) -> Result<(Arc<crate::central_surfaces_status_bar::CentralSurfacesStatusBar>,
        crate::status_bar_initializer::StatusBarInitializer), CallbackFailure> {
        let values = self.main_values()?;
        let context = self.root.inward_context();
        let source = context.rooted()?;
        let display = Context::from_borrowed(source.as_abi()).display_id()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let default_display = self.display_tracker()?.default_display_id();
        let command = self.command_queue()?;
        let handler = self.root.main_handler()?;
        let queue = handler.queue();
        let light_bar = self.light_bar_controller.get(|| {
            let dispatcher = self.dark_icon_dispatcher()?;
            let battery = self.battery_controller()?;
            let dump = self.root.dump_manager()?;
            crate::light_bar_controller::LightBarController::new(context, display, default_display,
                dispatcher, &battery, &dump, transition_state, &command, &queue)
        })?;
        let bouncer_icons = self.bouncer_icon_manager()?;
        bouncer_icons.set_display_id(display);
        let letterbox = self.letterbox_appearance_calculator(&light_bar)?;
        let surface = crate::central_surfaces_status_bar::CentralSurfacesStatusBar::new(
            display, light_bar, callbacks, self.status_bar_state_controller()?, bouncer_icons, letterbox, values);
        listeners.insert(0, surface.creation_listener());
        let window = self.status_bar_window_controller()?;
        let initializer = unsafe { crate::status_bar_initializer::StatusBarInitializer::new(window, self,
            &handler, values, display, visibility, listeners) }?;
        command.add_callback(surface.command_callback())?;
        self.status_bar_state_controller()?.add_callback(surface.clone(), 0);
        Ok((surface, initializer))
    }

    /// Same controller for status icon groups and incoming CommandQueue icon
    /// messages. The Resources arrays remain the original overlayable sources.
    pub fn status_bar_icon_controller(&self)
        -> Result<Arc<crate::status_bar_icon_controller::StatusBarIconControllerImpl>, CallbackFailure> {
        self.status_bar_icons.get(|| {
            use crate::status_bar_window_controller::ids::STATUS_BAR_ICON_SLOTS;
            let source = self.root.context.rooted()?;
            let resources = Context::from_borrowed(source.as_abi()).context_resources()
                .map_err(|error| error.into_callback_failure())?.ok_or_else(null_provides)?;
            let slots = resources.string_array_classified(STATUS_BAR_ICON_SLOTS)
                .map_err(|error| error.into_callback_failure())?.into_iter()
                .map(|name| name.map(|text| text.encode_utf16().collect())).collect();
            let configuration = self.configuration_controller()?;
            let queue = self.command_queue()?;
            let dump = self.root.dump_manager()?;
            crate::status_bar_icon_controller::StatusBarIconControllerImpl::new(
                slots, &queue, &configuration, &dump, |icons| {
                    crate::status_bar_icon_tuning::bind(icons, self.root.inward_context(),
                        &self.tuner_service()?)
                })
        })
    }

    /// The original shared tint receiver registry used by the collapsed bar and its icon manager.
    pub fn dark_icon_dispatcher(&self) -> Result<Arc<crate::dark_icon_dispatcher::DarkIconDispatcher>, CallbackFailure> {
        self.dark_icon_dispatcher.get(|| Ok(crate::dark_icon_dispatcher::DarkIconDispatcher::new()))
    }

    /// Binds the actual statusIcons container to the shared status-bar icon owner.
    pub fn attach_collapsed_status_icons(&self, bar: &native_view_client::View)
        -> Result<Arc<dyn crate::status_bar_icon_controller::IconManager>, CallbackFailure> {
        use crate::status_bar_content_insets_provider::ids::STATUS_ICONS;
        use native_handler_runtime::{Looper, LooperError};
        if !Looper::is_current_main_thread() {
            return Err(CallbackFailure::new(LooperError::WrongThread));
        }
        let group = bar.find_view_by_id(STATUS_ICONS as i32)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager: Arc<dyn crate::status_bar_icon_controller::IconManager> =
            crate::dark_icon_manager::DarkIconManager::new(group,
            self.root.inward_context(), self.root.main_handler()?, self.dark_icon_dispatcher()?)?;
        let controller = self.status_bar_icon_controller()?;
        if let Err(failure) = controller.add_icon_group(manager.clone()) {
            if let Err(cleanup) = controller.remove_icon_group(&manager) {
                native_log_output::warning_record(native_log_output::MAIN, "StatusBarIconController",
                    &format!("Could not retire the partially created icon group: {cleanup}"));
            }
            return Err(failure);
        }
        Ok(manager)
    }

    /// Deliver the registration reply after the original window and presenter
    /// setup, on the same CentralSurfaces/CommandQueue callbacks.
    pub fn restore_status_bar_initial_state(&self,
        result: Option<&native_status_bar_icon_sdk::registration::RegisterStatusBarResult>,
        display: i32,
        callbacks: &dyn crate::command_queue::CommandCallback,
        show_transient_unchecked: impl FnOnce() -> Result<(), CallbackFailure>,
    ) -> Result<(i32, i32), CallbackFailure> {
        let queue = self.command_queue()?;
        crate::central_surfaces_status_bar::restore_initial_state(
            result, display, callbacks, &queue, show_transient_unchecked)
    }

    /// CentralSurfaces schedules the original refresh after setting up Keyguard
    /// and before the component drains its post-init tasks.
    pub fn enqueue_initial_disable_refresh(&self,
        disabled: (i32, i32),
        set_up_disable_flags: Arc<dyn Fn(i32, i32) -> Result<(), CallbackFailure> + Send + Sync>,
    ) -> Result<(), CallbackFailure> {
        let init = self.init_controller()?;
        crate::central_surfaces_status_bar::enqueue_disable_refresh(
            &init, self.root.status_bar()?, self.root.inward_context(),
            disabled, set_up_disable_flags)
    }

    /// The original shared insets provider consumed by the status bar window and contents.
    pub fn status_bar_content_insets_provider(&self)
        -> Result<Arc<crate::status_bar_content_insets_provider::StatusBarContentInsetsProvider>, CallbackFailure> {
        self.status_bar_content_insets.get(|| {
            let configuration = self.configuration_controller()?;
            let dump = self.root.dump_manager()?;
            crate::status_bar_content_insets_provider::StatusBarContentInsetsProvider::new(
                self.root.inward_context(), &configuration, &dump)
        })
    }

    /// Actual status bar window, inflated from the original SystemUI resource.
    /// Original SystemUI MAIN owner with its complete Application through RETURN.
    pub fn status_bar_window_controller(&self)
        -> Result<Arc<crate::status_bar_window_controller::StatusBarWindowController>, CallbackFailure> {
        self.status_bar_window.get(|| {
            let service = native_window_manager_service_sdk::get_window_manager_service()?
                .ok_or_else(null_provides)?;
            let insets = self.status_bar_content_insets_provider()?;
            crate::status_bar_window_controller::StatusBarWindowController::new(
                self.root.inward_context(), insets, service)
        })
    }

    /// Same display-scoped constructor binding, with argument providers evaluated
    /// before constructor registration as in the original generated factory.
    pub fn status_bar_window_state_controller(&self)
        -> Result<Arc<crate::status_bar_window_state_controller::StatusBarWindowStateController>, CallbackFailure> {
        self.status_bar_window_state.get(|| {
            let application = self.root.context.rooted()?;
            let display = Context::from(&application).display_id()
                .map_err(native_context_sdk::Error::into_callback_failure)?;
            let queue = self.command_queue()?;
            crate::status_bar_window_state_controller::StatusBarWindowStateController::new(display, &queue)
        })
    }
    pub(crate) fn bouncer_icon_manager(&self) -> Result<Arc<
        crate::status_bar_hide_icons_for_bouncer_manager::StatusBarHideIconsForBouncerManager,
    >, CallbackFailure> {
        self.bouncer_icons.get(|| {
            let queue = self.command_queue()?;
            let executor = self.root.main_delayable_executor()?;
            let window = self.status_bar_window_state_controller()?;
            let shade = self.shade_expansion_state_manager()?;
            let dumps = self.root.dump_manager()?;
            crate::status_bar_hide_icons_for_bouncer_manager::StatusBarHideIconsForBouncerManager::new(
                &queue, executor, &window, &shade, &dumps)
        })
    }

    /// Actual DumpManager member injection into the freshly allocated Dependency.
    /// Its other injected Lazy fields are captured, never evaluated here.
    pub(crate) fn dependency_dump_manager(&self) -> Result<Arc<DumpManager>, CallbackFailure> {
        self.root.dump_manager()
    }
    /// The actual component supplies its original class/provider map; merely
    /// constructing providers neither empties it nor invokes any startable.
    pub fn new(root: Arc<ReferenceGlobalProviders>,
        providers: crate::dump_handler::StartableProviders,
        main_values: native_view_client::MainValueFactory, basic_ui_validation: bool) -> Arc<Self> {
        Self::with_startables(root, StartablesBinding::Original { providers, main_values }, basic_ui_validation)
    }
    /// The original provider fields/cache ownership only; this NEVER builds a
    /// SysUIComponent/WM/Initializer or fabricates an empty startable map. The
    /// selected Factory retains it for its one diagnostic Application cohort.
    pub(crate) fn for_wallpaper_diagnostic(root: Arc<ReferenceGlobalProviders>) -> Arc<Self> {
        Self::with_startables(root, StartablesBinding::WallpaperDiagnosticDeferred, false)
    }
    fn with_startables(root: Arc<ReferenceGlobalProviders>, startables: StartablesBinding,
        basic_ui_validation: bool) -> Arc<Self> {
        Arc::new(Self { root, startables, basic_ui_validation, keyguard_mediator: Scoped::new(), keyguard_service: OnceLock::new(),
            next_alarm: Scoped::new(),
            keyguard_clock: Scoped::new(), keyguard_users: Scoped::new(), keyguard_sim: Scoped::new(),
            doze_parameters: Scoped::new(), zen_mode: Scoped::new(),
            tuner: Scoped::new(), device_posture: Scoped::new(), keyguard_bypass: Scoped::new(),
            keyguard_security_model: Scoped::new(),
            keyguard_lifecycles: Scoped::new(), screen_on: Scoped::new(),
            keyguard_provisioning: Scoped::new(),
            keyguard_state: Scoped::new(), configuration_controller: Scoped::new(),
            status_bar_content_insets: Scoped::new(), status_bar_window: Scoped::new(), status_bar_window_state: Scoped::new(),
            status_bar_state: Scoped::new(), shade_expansion: Scoped::new(),
            bouncer_icons: Scoped::new(),
            wm_shell_callbacks: Scoped::new(),
            status_bar_icons: Scoped::new(), dark_icon_dispatcher: Scoped::new(),
            light_bar_controller: Scoped::new(),
            letterbox_background: Scoped::new(),
            letterbox_appearance: Scoped::new(),
            sys_ui_state: Scoped::new(),
            overview_proxy_service: Scoped::new(),
            recents: Scoped::new(),
            device_provisioned_controller: Scoped::new(),
            navigation_mode_controller: Scoped::new(),
            broadcast_dispatcher: Scoped::new(), battery_controller: Scoped::new(), time_tick: Scoped::new(),
            long_looper: Scoped::new(), background_looper: Scoped::new(),
            long_executor: Scoped::new(), user_tracker: Scoped::new(), resolver: Scoped::new(),
            unfold_latency_tracker: Scoped::new(), background_executor: Scoped::new(),
            flag_manager: Scoped::new(), global_settings: Scoped::new(),
            server_flags: Scoped::new(), feature_flags: Scoped::new(),
            command_registry: Scoped::new(), media_mute_await: Scoped::new(),
            echo_tracker: Scoped::new(), log_buffer_factory: Scoped::new(),
            nearby_log_buffer: Scoped::new(), nearby_logger: Scoped::new(),
            display_tracker: Scoped::new(), proto_tracer: Scoped::new(), files: Scoped::new(),
            system_clock: Scoped::new(), eulogizer: Scoped::new(), command_queue: Scoped::new(),
            nearby_manager: Scoped::new(), optional_nearby: Scoped::new(), sysui_unfold: Scoped::new(),
            boot_cache: Scoped::new(),
            init_controller: Scoped::new(),
            dependency: Scoped::new() })
    }
    pub(crate) fn boot_cache(&self)
        -> Result<Arc<crate::boot_complete_cache::BootCompleteCacheImpl>, CallbackFailure> {
        self.boot_cache.get(|| {
            let dump = self.root.dump_manager()?;
            crate::boot_complete_cache::BootCompleteCacheImpl::new(dump.as_ref())
        })
    }
    pub(crate) fn init_controller(&self)
        -> Result<Arc<crate::init_controller::InitController>, CallbackFailure> {
        self.init_controller.get(|| Ok(Arc::new(crate::init_controller::InitController::new())))
    }
    pub(crate) fn create_dependency(self: &Arc<Self>,
        class_fields: &Arc<crate::dependency::DependencyClassFields>)
        -> Result<Arc<crate::dependency::Dependency>, CallbackFailure> {
        self.dependency.get(|| crate::dependency::Dependency::construct_and_inject(
            self, self.root.context.source_binding().clone(), class_fields))
    }
    fn long_looper(&self) -> Result<Arc<LooperProviderValue>, CallbackFailure> {
        self.long_looper.get(|| {
            let (thread, queue) = provide_long_running_looper()?;
            Ok(Arc::new(LooperProviderValue { queue, _thread: thread }))
        })
    }
    fn background_looper(&self) -> Result<Arc<LooperProviderValue>, CallbackFailure> {
        self.background_looper.get(|| {
            let (thread, queue) = provide_background_looper()?;
            Ok(Arc::new(LooperProviderValue { queue, _thread: thread }))
        })
    }
    pub fn background_executor(&self) -> Result<Arc<ExecutorImpl>, CallbackFailure> {
        self.background_executor.get(|| {
            let looper = self.background_looper()?;
            Ok(ExecutorImpl::new(&looper.queue, self.root.context.source_binding().clone()))
        })
    }
    fn echo_tracker(&self) -> Result<Arc<dyn crate::log::logcat_echo_tracker::EchoTracker>, CallbackFailure> {
        let source = self.root.context.rooted()?;
        self.echo_tracker.get(|| {
            // Actual LogModule provider evaluates resolver and main Looper
            // before Build.isDebuggable, even on its non-debug branch.
            let resolver = self.root.content_resolver()?;
            let queue = native_handler_runtime::Looper::main_queue()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let tracker: Arc<dyn crate::log::logcat_echo_tracker::EchoTracker> =
                if native_build_time::is_debuggable().map_err(CallbackFailure::new)? {
                    crate::log::logcat_echo_tracker::LogcatEchoTrackerDebug::create(
                        resolver, Context::from_borrowed(source.as_abi()).registration_user_id(),
                        self.root.context.clone(), &queue)?
                } else { Arc::new(crate::log::logcat_echo_tracker::LogcatEchoTrackerProd) };
            Ok(Arc::new(EchoTrackerValue { tracker }))
        }).map(|value| value.tracker.clone())
    }
    fn log_buffer_factory(&self) -> Result<Arc<crate::log::log_buffer::LogBufferFactory>, CallbackFailure> {
        self.log_buffer_factory.get(|| {
            let dump = self.root.dump_manager()?;
            let tracker = self.echo_tracker()?;
            Ok(crate::log::log_buffer::LogBufferFactory::new(dump, tracker, self.root.context.clone()))
        })
    }
    pub fn nearby_media_devices_logger(&self)
        -> Result<Arc<crate::media_nearby_devices_logger::NearbyMediaDevicesLogger>, CallbackFailure> {
        self.nearby_logger.get(|| {
            let buffer = self.nearby_log_buffer.get(|| self.log_buffer_factory()?
                .create("NearbyMediaDevicesLog", 20))?;
            Ok(crate::media_nearby_devices_logger::NearbyMediaDevicesLogger::new(buffer))
        })
    }
    pub fn display_tracker(&self) -> Result<Arc<crate::settings::display_tracker::DisplayTracker>, CallbackFailure> {
        self.display_tracker.get(|| {
            let manager = self.root.display_manager()?;
            let looper = self.background_looper()?;
            let handler = provide_background_handler(&looper.queue);
            Ok(crate::settings::display_tracker::DisplayTracker::new(manager, handler,
                self.root.context.source_binding().clone()))
        })
    }
    fn proto_tracer(&self) -> Result<Arc<crate::proto_tracer::ProtoTracer>, CallbackFailure> {
        self.proto_tracer.get(|| {
            let context = self.root.context.clone();
            let dump = self.root.dump_manager()?;
            crate::proto_tracer::ProtoTracer::new(context, &dump)
        })
    }
    fn eulogizer(&self) -> Result<Arc<crate::log_buffer_eulogizer::LogBufferEulogizer>, CallbackFailure> {
        self.eulogizer.get(|| {
            let context = self.root.context.clone();
            let dump = self.root.dump_manager()?;
            let clock = self.system_clock.get(|| Ok(crate::log_buffer_eulogizer::SystemClockImpl::new()))?;
            let files = self.files.get(|| Ok(crate::log_buffer_eulogizer::Files::new()))?;
            crate::log_buffer_eulogizer::LogBufferEulogizer::new(context, dump, clock, files)
        })
    }
    fn dump_handler(&self) -> Result<Arc<crate::dump_handler::DumpHandler>, CallbackFailure> {
        // DumpHandler has no scope annotation: preserve a NEW constructor on
        // each provider evaluation, unlike its scoped Eulogizer and manager.
        let context = self.root.context.clone();
        let dump = self.root.dump_manager()?;
        let eulogizer = self.eulogizer()?;
        let startables = match &self.startables {
            StartablesBinding::Original { providers, .. } => providers.clone(),
            StartablesBinding::WallpaperDiagnosticDeferred => return Err(crate::system_ui_application::deferred_initialization()),
        };
        let pre_handler = self.root.pre_handler()?;
        Ok(crate::dump_handler::DumpHandler::new(context, dump, eulogizer, startables, pre_handler))
    }
    fn system_ui_service_dependencies(&self)
        -> Result<crate::system_ui_service::SystemUIServiceDependencies, CallbackFailure> {
        let main_handler = self.root.main_handler()?;
        let dump_handler = self.dump_handler()?;
        let broadcasts = self.broadcast_dispatcher()?;
        let log_buffer_freezer = crate::log_buffer_freezer::LogBufferFreezer::new(
            self.root.dump_manager()?, self.root.main_delayable_executor()?);
        Ok(crate::system_ui_service::SystemUIServiceDependencies {
            main_handler, dump_handler, broadcasts, log_buffer_freezer,
            basic_ui_validation: self.basic_ui_validation,
        })
    }
    pub fn command_queue(&self) -> Result<Arc<crate::command_queue::CommandQueue>, CallbackFailure> {
        self.command_queue.get(|| {
            let context = self.root.context.clone();
            let tracker = self.display_tracker()?;
            let tracer = self.proto_tracer()?;
            let registry = self.command_registry()?;
            let dump = self.dump_handler()?;
            crate::command_queue::CommandQueue::new(context, tracker, tracer, registry, dump,
                self.root.context.source_binding().clone())
        })
    }
    /// Original MediaModule flag check precedes the actual Nearby Lazy.get.
    pub fn nearby_media_devices_manager(&self)
        -> Result<Option<Arc<crate::nearby_media_devices_manager::NearbyMediaDevicesManager>>, CallbackFailure> {
        self.optional_nearby.get(|| {
            let flags = self.feature_flags()?;
            let enabled = flags.is_enabled(crate::flags::debug_reads::MEDIA_NEARBY_DEVICES)?;
            let value = if enabled { Some(self.nearby_manager.get(|| {
                let queue = self.command_queue()?;
                let logger = self.nearby_media_devices_logger()?;
                crate::nearby_media_devices_manager::NearbyMediaDevicesManager::new(queue, logger)
            })?) } else { None };
            Ok(Arc::new(value))
        }).map(|value| (*value).clone())
    }
    fn sysui_unfold_component(&self) -> Result<Arc<AbsentUnfoldValue>, CallbackFailure> {
        self.sysui_unfold.get(|| {
            let progress = self.root.unfold_progress()?;
            self.root.natural_rotation()?;
            self.root.natural_rotation()?;
            if progress.provider.is_some() { return Err(unpaired_unfold()); }
            Ok(Arc::new(AbsentUnfoldValue))
        })
    }

    /// Original SysUIComponent.init's configuration-selected sequence.
    pub fn init(&self) -> Result<(), CallbackFailure> {
        (|| {
            self.sysui_unfold_component()?;
            self.root.natural_rotation()?;
            if !self.basic_ui_validation {
                self.media_mute_await_connection_cli()?;
                self.nearby_media_devices_manager()?;
            }
            self.unfold_latency_tracker()?.init()?; // Original unconditional call.
            self.root.fold_logging()?;
            self.root.fold_logger()?;
            let progress = self.root.unfold_progress()?;
            if progress.provider.is_some() {
                // The forwarder getter is inside ifPresent, so it is not
                // evaluated on the actual resource-selected absent provider.
                return Err(unpaired_unfold());
            }
            Ok(())
        })()
    }
    /// Real reached Debug provider argument construction, not a default-only
    /// MediaFlags adapter. Empty SystemPropertiesHelper/DeviceConfigProxy and
    /// unobserved pure-VM fields have no Android side effects to reproduce.
    pub fn feature_flags(&self) -> Result<Arc<FeatureFlagsDebug>, CallbackFailure> {
        let source = self.root.context.rooted()?;
        self.feature_flags.get(|| {
            let flag_manager = self.flag_manager.get(|| FlagManager::new(
                self.root.context.clone(), self.root.main_handler()?))?;
            let context = self.root.context.clone();
            let global_settings = self.global_settings.get(|| {
                let resolver = self.root.content_resolver()?;
                let tracker = ImageWallpaperDependencies::user_tracker(self)?;
                Ok(GlobalSettings::new(resolver,
                    Context::from_borrowed(source.as_abi()).registration_user_id(), tracker))
            })?;
            let resources = Context::from_borrowed(source.as_abi()).context_resources()
                .map_err(|error| error.into_callback_failure())?
                .ok_or_else(null_provides)?;
            let server = self.server_flags.get(|| {
                let executor = self.background_executor()?;
                let is_test_harness = native_system_properties_read_sdk::get_boolean(
                    "ro.test_harness", false)?;
                Ok(ServerFlagReader::new(executor, is_test_harness))
            })?;
            // FlagsFactory.knownFlags is not empty. Its pure declaration map
            // is unconsumed until the separate debug-startable init/listening
            // branch. Only the two reached original ReleasedFlag declarations
            // are read here; no fake init/listener API is offered.
            let status_bar = self.root.status_bar()?;
            let wakefulness = self.root.wakefulness_lifecycle()?;
            let restarter = ConditionalRestarterState::new(
                status_bar, wakefulness, self.background_executor()?);
            Ok(FeatureFlagsDebug::new(flag_manager, context, global_settings,
                resources, server, restarter))
        })
    }
    pub fn command_registry(&self) -> Result<Arc<crate::command_registry::CommandRegistry>, CallbackFailure> {
        self.command_registry.get(|| Ok(crate::command_registry::CommandRegistry::new(
            self.root.context.clone(), self.root.main_handler()?)))
    }
    /// MediaModule evaluates MediaFlags first and the actual CLI Lazy only
    /// when the reached ReleasedFlag query is true. None is a real flag result.
    pub fn media_mute_await_connection_cli(&self)
        -> Result<Option<Arc<crate::media_mute_await_connection_cli::MediaMuteAwaitConnectionCli>>, CallbackFailure> {
        self.media_mute_await.get(|| {
            let flags = self.feature_flags()?;
            let enabled = flags.is_enabled(crate::flags::debug_reads::MEDIA_MUTE_AWAIT)?;
            let value = if enabled {
                let registry = self.command_registry()?;
                Some(crate::media_mute_await_connection_cli::MediaMuteAwaitConnectionCli::new(
                    &registry, self.root.context.clone())?)
            } else { None };
            Ok(Arc::new(value))
        }).map(|value| (*value).clone())
    }
    /// Original constructor map injection stores the Image Provider itself.
    /// It does not call ImageWallpaper_Factory.get at injection/build time.
    pub fn component_resolver(self: &Arc<Self>) -> Result<Arc<ContextComponentResolver>, CallbackFailure> {
        self.resolver.get(|| {
            let component = Arc::downgrade(self);
            let dump_handler = Arc::new(move || {
                component.upgrade().ok_or_else(crate::context_component_resolver::retired_component)?
                    .dump_handler()
            });
            let (system_ui_service, keyguard_service, doze_service) =
                if matches!(&self.startables, StartablesBinding::Original { .. }) {
                let component = Arc::downgrade(self);
                let provider: crate::system_ui_service::SystemUIServiceProvider = Arc::new(move || {
                    component.upgrade().ok_or_else(crate::context_component_resolver::retired_component)?
                        .system_ui_service_dependencies()
                });
                let component = Arc::downgrade(self);
                let keyguard: crate::keyguard_service::KeyguardServiceProvider = Arc::new(move || {
                    let component = component.upgrade().ok_or_else(crate::context_component_resolver::retired_component)?;
                    let provider = component.keyguard_service.get()
                        .ok_or_else(crate::system_ui_application::deferred_initialization)?;
                    provider()
                });
                let component = Arc::downgrade(self);
                let doze: crate::context_component_resolver::DozeServiceProvider = Arc::new(move || {
                    let component = component.upgrade()
                        .ok_or_else(crate::context_component_resolver::retired_component)?;
                    Ok(crate::doze_service::DozeService::new(component.root.main_handler()?,
                        component.doze_parameters()?, component.status_bar_state_controller()?))
                });
                (Some(provider), Some(keyguard), Some(doze))
            } else { (None, None, None) };
            Ok(ContextComponentResolver::new(
                InjectedImageWallpaperProvider::new(self), system_ui_service,
                keyguard_service, doze_service, dump_handler))
        })
    }
    /// Original getUnfoldLatencyTracker provider evaluates all seven arguments
    /// left-to-right, then constructor body. This getter itself does not init.
    pub fn unfold_latency_tracker(&self) -> Result<Arc<UnfoldLatencyTracker>, CallbackFailure> {
        self.unfold_latency_tracker.get(|| {
            let latency_tracker = self.root.latency_tracker()?;
            let device_state_manager = self.root.device_state_manager()?;
            let progress = self.root.unfold_progress()?;
            let executor = self.root.ui_background_executor()?;
            let context = self.root.context.clone();
            let resolver = self.root.content_resolver()?;
            let screen = self.root.screen_lifecycle()?;
            UnfoldLatencyTracker::new(latency_tracker, device_state_manager,
                progress.provider.clone(), executor, context, resolver, screen)
        })
    }
}
impl ImageWallpaperDependencies for ReferenceSysUIProviders {
    fn long_running_executor(&self) -> Result<Arc<ExecutorImpl>, CallbackFailure> {
        self.long_executor.get(|| {
            let looper = self.long_looper()?;
            Ok(ExecutorImpl::new(&looper.queue, self.root.context.source_binding().clone()))
        })
    }
    fn user_tracker(&self) -> Result<Arc<dyn UserTracker>, CallbackFailure> {
        Ok(self.user_tracker_impl()?)
    }
}

impl ReferenceSysUIProviders {
    fn user_tracker_impl(&self) -> Result<Arc<UserTrackerImpl>, CallbackFailure> {
        self.user_tracker.get(|| {
            // MultiUserUtilsModule_ProvideUserTrackerFactory evaluates the
            // original five provider arguments BEFORE provideUserTracker calls
            // getCurrentUser, constructs the actual tracker and initializes it.
            let context = self.root.context.clone();
            let user_manager = self.root.user_manager()?;
            let activity_manager = self.root.activity_manager()?;
            let dump_manager = self.root.dump_manager()?;
            let background_looper = self.background_looper()?;
            let handler = provide_background_handler(&background_looper.queue);
            UserTrackerImpl::provide(context, user_manager, activity_manager, &dump_manager, handler)
        })
    }
}
fn null_provides() -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(
        &"Cannot return null from a non-@Nullable @Provides method".encode_utf16().collect::<Vec<_>>()))
}
fn unpaired_unfold() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        "NativeBoundary: enabled fold component/provider is not paired"))
}

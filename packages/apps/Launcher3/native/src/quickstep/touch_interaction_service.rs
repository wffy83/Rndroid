// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Quickstep's original TouchInteractionService and its weak TISBinder receiver.
mod swipe_animation;
mod swipe_input;
use super::{
    cold_actions::Action,
    overview_command_helper::{Command, OverviewCommandHelper},
    overview_component_observer::OverviewComponentObserver,
    recents_animation_device_state::RecentsAnimationDeviceState,
    system_ui_proxy::SystemUiProxy,
    task_animation_manager::TaskAnimationManager,
};
use crate::util::looper_executor::{LooperExecutor, Runnable};
use binder::{binder_impl::BorrowedParcel, BinderFeatures, SpIBinder, StatusCode};
use native_application_abi::Reference;
use native_application_client::InwardApplicationContext;
use native_binder_constructor_sdk::{BinderImplementation, LogicalBinder, TransactionMetadata, new_attached_logical};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_systemui_overview_wire::{OVERVIEW_DESCRIPTOR, OVERVIEW_METHODS, OverviewEvent};
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak}};

pub const CLASS: &str = "com.android.quickstep.TouchInteractionService";
const STUB: &str = "com.android.quickstep.TouchInteractionService$TISBinder";
const SYSUI_STATE_TRACING_ENABLED: i32 = 1 << 12;
const SYSUI_STATE_FREEFORM_ACTIVE: i32 = 1 << 26;
const SYSUI_STATE_EXPANDED: i32 = (1 << 2) | (1 << 11);

#[derive(Clone, Copy)]
pub(super) enum EndTarget { LastTask, Home, Recents }

// Only Service keeps the strong DeviceState and unlocked graph. The Binder and
// deferred unlock callbacks keep weak TIS references. A posted Binder message
// keeps the Application code source and its same arguments through dispatch.
struct Attached {
    context: InwardApplicationContext,
    base: Context,
    main: LooperExecutor,
    device: Arc<RecentsAnimationDeviceState>,
    unlock: Arc<Action>,
}
struct Unlocked {
    observer: Arc<OverviewComponentObserver>,
    commands: Arc<OverviewCommandHelper>,
    animation: Arc<TaskAnimationManager>,
}

#[derive(Default)]
struct Fields {
    unlocked: Option<Arc<Unlocked>>,
    retired: bool,
    monitor: Option<Arc<swipe_input::GestureMonitor>>,
    swipe_animation: Option<Arc<swipe_animation::SwipeAnimation>>,
}

pub struct TouchInteractionService {
    same: Weak<Self>,
    attached: OnceLock<Attached>,
    binder: OnceLock<LogicalBinder>,
    fields: Mutex<Fields>,
}

struct TisBinder(Weak<TouchInteractionService>);
struct TisStub(Arc<TisBinder>);

impl TisBinder {
    fn declaration(this: &Arc<Self>) -> native_binder_constructor_abi::Declaration {
        native_binder_constructor_abi::Declaration {
            object: unsafe { Reference::from_class_parts(
                Arc::into_raw(this.clone()).cast(),
                retain_tis_binder,
                release_tis_binder, TIS_BINDER_REFERENCE_CLASS.identity()) },
            source_root: Some(root_tis_binder),
        }
    }

    fn service(interface: &Reference) -> Option<Arc<TouchInteractionService>> {
        if !interface.has_class(TIS_BINDER_REFERENCE_CLASS.identity()) {
            return None;
        }
        unsafe { (&*interface.as_ptr().cast::<Self>()).0.upgrade() }
    }
}

// API: M:android.os.Binder#queryLocalInterface(String)
unsafe extern "C" fn retain_tis_binder(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<TisBinder>()) };
}

// API: M:android.os.Binder#queryLocalInterface(String)
unsafe extern "C" fn release_tis_binder(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<TisBinder>()) });
}

// API: M:android.os.Binder#queryLocalInterface(String)
unsafe extern "C" fn root_tis_binder(data: *const c_void, output: *mut Reference) -> *mut c_void {
    crate::ffi::invoke(|| {
        let binder = unsafe { &*data.cast::<TisBinder>() };
        let service = binder.0.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { output.write(service.attached()?.context.rooted()?.application_reference()) };
        Ok(())
    })
}

impl TouchInteractionService {
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new_cyclic(|same| Self {
            same: same.clone(), attached: OnceLock::new(), binder: OnceLock::new(), fields: Mutex::new(Fields::default()),
        }))
    }

    fn fields(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn attached(&self) -> Result<&Attached, CallbackFailure> {
        self.attached.get().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub fn on_create(&self, context: InwardApplicationContext, base: Context)
        -> Result<(), CallbackFailure> {
        let main = crate::image::class_fields()?.executors(&context)?.main.clone();
        let same = self.same.clone();
        let unlock = Action::new(move || {
            if let Some(service) = same.upgrade() { service.on_user_unlocked()?; }
            Ok(())
        });
        let device = RecentsAnimationDeviceState::new(context.clone(), true)?;
        let attached = Attached { context, base, main, device, unlock };
        if let Err(attached) = self.attached.set(attached) {
            attached.device.destroy()?;
            return Err(crate::boundary("TouchInteractionService created twice"));
        }
        let attached = self.attached()?;
        let created = attached.device.run_on_user_unlocked(&attached.unlock).and_then(|()| {
            let service = self.same.clone();
            let action = Action::new(move || {
                service.upgrade().map_or(Ok(()), |service| service.init_input_monitor())
            });
            attached.device.set_navigation_mode_callback(action)
        });
        if created.is_err() {
            if let Err(cleanup) = self.on_destroy() {
                native_log_output::warning(native_log_output::MAIN, CLASS,
                    &format!("Failed to release partial TouchInteractionService: {cleanup}"));
            }
        }
        created
    }

    fn on_user_unlocked(&self) -> Result<(), CallbackFailure> {
        if self.fields().retired { return Ok(()); }
        let attached = self.attached()?;
        let observer = OverviewComponentObserver::new(attached.context.clone(), attached.device.clone())?;
        let animation = TaskAnimationManager::new(attached.context.clone(), attached.main.clone());
        let commands = OverviewCommandHelper::new(attached.context.clone(), attached.main.clone(), observer.clone(), animation.clone());
        self.fields().unlocked = Some(Arc::new(Unlocked { observer, commands, animation }));
        let flags = attached.device.system_ui_state_flags();
        self.on_system_ui_flags_changed(flags)?;
        self.on_assistant_visibility_changed()?;
        crate::image::class_fields()?.top_task_tracker(&attached.context)?;
        Ok(())
    }

    /// ActivityThread calls onBind on MAIN with the actual attached Service.
    /// Exported binding permission remains the manifest/AMS STATUS_BAR_SERVICE check.
    pub fn on_bind(&self) -> Result<SpIBinder, CallbackFailure> {
        self.attached()?;
        if self.fields().retired {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"TouchInteractionService already destroyed".encode_utf16().collect::<Vec<_>>())));
        }
        if self.binder.get().is_none() {
            let methods = OVERVIEW_METHODS.iter().map(|&(code, method_name, trace_name)|
                TransactionMetadata { code, method_name, trace_name }).collect::<Vec<_>>();
            let body = Arc::new(TisBinder(self.same.clone()));
            let declaration = TisBinder::declaration(&body);
            let binder = unsafe { new_attached_logical(TisStub(body), BinderFeatures::default(),
                &declaration, OVERVIEW_DESCRIPTOR, STUB, &methods)? };
            self.binder.set(binder).map_err(|_| crate::boundary("TouchInteractionService binder published twice"))?;
        }
        self.binder.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_binder()
    }

    pub(crate) fn from_local_binder(binder: &SpIBinder) -> Option<Arc<Self>> {
        native_binder_constructor_sdk::with_local_interface(binder, OVERVIEW_DESCRIPTOR,
            |interface| interface.and_then(TisBinder::service))
    }

    pub(crate) fn overview_command_helper(&self) -> Option<Arc<OverviewCommandHelper>> {
        self.fields().unlocked.as_ref().map(|unlocked| unlocked.commands.clone())
    }

    fn proxy(&self) -> Result<Arc<SystemUiProxy>, CallbackFailure> {
        crate::image::class_fields()?.system_ui_proxy(&self.attached()?.context)
    }

    fn initialize(&self, parameters: &native_bundle_object_client::Bundle) -> Result<(), CallbackFailure> {
        let proxy = self.proxy()?;
        proxy.set_overview_proxies(parameters)?;
        let unlocked = self.fields().unlocked.clone();
        let stopped = unlocked.map_or(Ok(()), |unlocked|
            unlocked.animation.cancel_for_replaced_shell(proxy.recents_animation_remote().as_ref()));
        stopped.and(self.init_input_monitor()).and(self.preload_overview(true))
    }

    fn init_input_monitor(&self) -> Result<(), CallbackFailure> {
        let attached = self.attached()?;
        let (old_monitor, old_animation, retired) = {
            let mut fields = self.fields();
            (fields.monitor.take(), fields.swipe_animation.take(), fields.retired)
        };
        let disposed = old_monitor.map_or(Ok(()), |monitor| monitor.dispose(attached));
        let canceled = old_animation.map_or(Ok(()), |animation| animation.cancel());
        disposed.and(canceled)?;
        if retired || attached.device.is_button_nav_mode() { return Ok(()); }
        let monitor = swipe_input::GestureMonitor::new(self, attached)?;
        if let Err(error) = attached.device.update_gesture_touch_regions() {
            let _ = monitor.dispose(attached);
            return Err(error);
        }
        self.fields().monitor = Some(monitor);
        Ok(())
    }

    fn start_swipe_animation(&self, axis: (bool, f32))
        -> Result<Option<Arc<swipe_animation::SwipeAnimation>>, CallbackFailure> {
        let (unlocked, previous) = {
            let fields = self.fields();
            (fields.unlocked.clone(), fields.swipe_animation.clone())
        };
        let Some(unlocked) = unlocked else { return Ok(None); };
        let animation = swipe_animation::SwipeAnimation::start(self, unlocked, previous.as_deref(), axis)?;
        self.fields().swipe_animation = animation.clone();
        Ok(animation)
    }

    fn preload_overview(&self, from_init: bool) -> Result<(), CallbackFailure> {
        let attached = self.attached()?;
        let unlocked = self.fields().unlocked.clone();
        let Some(unlocked) = unlocked else { return Ok(()); };
        if attached.device.is_button_nav_mode() && !unlocked.observer.is_home_and_overview_same() {
            return Ok(());
        }
        if crate::image::class_fields()?.launcher_prefs(&attached.context)?
            .has(&crate::launcher_prefs::RESTORE_DEVICE)? || !attached.device.is_user_setup_complete() {
            return Ok(());
        }
        if unlocked.observer.is_home_and_overview_same()
            && from_init && crate::launcher::Launcher::created_activity()?.is_some()
        {
            return Ok(());
        }
        unlocked.animation.preload(unlocked.observer.overview_intent_for_preload()?)
    }

    fn on_overview_command(&self, command: Command) -> Result<(), CallbackFailure> {
        let unlocked = self.fields().unlocked.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unlocked.commands.add_command(command)
    }

    fn on_system_ui_flags_changed(&self, previous: i32) -> Result<(), CallbackFailure> {
        let attached = self.attached()?;
        if attached.device.swipe_interrupted() { self.cancel_swipe(attached)?; }
        let unlocked = self.fields().unlocked.clone();
        let Some(unlocked) = unlocked else { return Ok(()); };
        let current = attached.device.system_ui_state_flags();
        self.proxy()?.set_last_system_ui_state_flags(current);
        unlocked.observer.on_system_ui_state_changed()?;
        let changed = previous ^ current;
        if changed & SYSUI_STATE_FREEFORM_ACTIVE != 0 {
            return Err(crate::boundary("Quickstep flags require the original DesktopVisibilityController"));
        }
        if previous & SYSUI_STATE_EXPANDED == 0 && current & SYSUI_STATE_EXPANDED != 0 {
            unlocked.commands.end_live_tile()?;
        }
        if changed & SYSUI_STATE_TRACING_ENABLED != 0 {
            return Err(crate::boundary("Quickstep flags require the original ProtoTracer"));
        }
        Ok(())
    }

    fn cancel_swipe(&self, attached: &Attached) -> Result<(), CallbackFailure> {
        let (monitor, animation) = {
            let mut fields = self.fields();
            (fields.monitor.clone(), fields.swipe_animation.take())
        };
        let input = monitor.map_or(Ok(()), |monitor| monitor.cancel_current(attached));
        let transition = animation.map_or(Ok(()), |animation| animation.cancel());
        input.and(transition)
    }

    fn on_screen_turning_off(&self, attached: &Attached) -> Result<(), CallbackFailure> {
        let input = self.cancel_swipe(attached);
        let commands = self.fields().unlocked.as_ref().map(|unlocked| unlocked.commands.clone());
        input.and(commands.map_or(Ok(()), |commands| commands.end_live_tile()))
    }

    fn on_assistant_visibility_changed(&self) -> Result<(), CallbackFailure> {
        let unlocked = self.fields().unlocked.clone();
        if let Some(unlocked) = unlocked {
            unlocked.observer.on_assistant_visibility_changed(self.attached()?.device.assistant_visibility())?;
        }
        Ok(())
    }

    pub(crate) unsafe fn on_configuration_changed(&self,
        configuration: &native_configuration_client::Configuration) -> Result<(), CallbackFailure> {
        if self.fields().retired { return Ok(()); }
        let attached = self.attached()?;
        let monitor = self.fields().monitor.clone();
        if let Some(monitor) = monitor {
            monitor.update_configuration(attached)?;
        }
        if !attached.device.is_user_unlocked() { return Ok(()); }
        let unlocked = self.fields().unlocked.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !unlocked.observer.is_home_and_overview_same() {
            return Err(crate::boundary("Quickstep requires the same background RecentsActivity for configuration changes"));
        }
        let Some(activity) = crate::launcher::Launcher::created_activity()? else { return Ok(()); };
        let result = unsafe { activity.with_activity(|activity| {
            if activity.is_started() { return Ok(None); }
            let component = activity.base.component_name()?;
            let resources = activity.base.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let diff = resources.configuration()?.diff_argument(configuration)?;
            Ok::<_, CallbackFailure>(Some(unlocked.observer.can_handle_config_changes(component.as_ref(), diff)?))
        }) }?;
        match result {
            None => Ok(()),
            Some(true) => {
                let application = attached.base.application_context()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let resources = native_context_sdk::Context::from(&application).context_resources()
                    .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                use crate::util::resource_utils::{NAVBAR_BOTTOM_GESTURE_SIZE, get_navbar_size};
                let height = get_navbar_size(NAVBAR_BOTTOM_GESTURE_SIZE, &resources)?;
                attached.device.on_one_handed_mode_changed(height)
            }
            Some(false) => self.preload_overview(false),
        }
    }

    pub fn on_destroy(&self) -> Result<(), CallbackFailure> {
        let (unlocked, monitor, swipe_animation) = {
            let mut fields = self.fields();
            if fields.retired { return Ok(()); }
            fields.retired = true;
            (fields.unlocked.take(), fields.monitor.take(), fields.swipe_animation.take())
        };
        let attached = self.attached()?;
        let mut failure = attached.device.remove_unlock_action(&attached.unlock).err();
        for result in [
            monitor.map_or(Ok(()), |monitor| monitor.dispose(attached)),
            swipe_animation.map_or(Ok(()), |animation| animation.cancel()),
        ] {
            if failure.is_none() { failure = result.err(); }
        }
        if let Some(unlocked) = unlocked {
            for result in [unlocked.commands.clear_pending_commands(),
                unlocked.animation.finish_running(false, false), unlocked.observer.on_destroy()] {
                if failure.is_none() { failure = result.err(); }
            }
        }
        for result in [
            attached.device.destroy(),
            crate::image::class_fields().and_then(|class| {
                if let Some(proxy) = class.system_ui_proxy_no_create() { proxy.clear_overview_proxies()?; }
                Ok(())
            }),
        ] {
            if failure.is_none() { failure = result.err(); }
        }
        failure.map_or(Ok(()), Err)
    }

    fn dispatch_main(&self, event: &OverviewEvent) -> Result<(), CallbackFailure> {
        if self.fields().retired { return Ok(()); }
        let attached = self.attached()?;
        match event {
            OverviewEvent::Initialize(parameters) =>
                self.initialize(parameters.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?),
            OverviewEvent::ActiveNavBarRegion(region) =>
                attached.device.set_deferred_gesture_region(region.as_ref()),
            OverviewEvent::Toggle if attached.device.is_screen_pinning_active() => Ok(()),
            OverviewEvent::Toggle => self.on_overview_command(Command::Toggle),
            OverviewEvent::Show { from_alt_tab } =>
                self.on_overview_command(if *from_alt_tab { Command::KeyboardInput } else { Command::Show }),
            OverviewEvent::Hide { from_alt_tab: true, from_home: false } => self.on_overview_command(Command::Hide),
            OverviewEvent::Hide { .. } => Ok(()),
            OverviewEvent::SystemUiState(flags) => {
                let previous = attached.device.set_system_ui_flags(*flags);
                self.on_system_ui_flags_changed(previous)
            }
            OverviewEvent::AssistantAvailable { available, .. } => {
                attached.device.set_assistant_available(*available);
                self.on_assistant_visibility_changed()
            }
            OverviewEvent::AssistantVisibility(visibility) => {
                attached.device.set_assistant_visibility(*visibility);
                self.on_assistant_visibility_changed()
            }
            OverviewEvent::ScreenTurningOff => self.on_screen_turning_off(attached),
            _ => unreachable!("TISBinder only queues the methods handled here"),
        }
    }

    fn post(&self, event: OverviewEvent) -> Result<(), CallbackFailure> {
        let attached = self.attached()?;
        let source = attached.context.rooted()?.shared_application_reference();
        let service = self.same.clone();
        attached.main.execute(Runnable::new(move || {
            if let Some(service) = service.upgrade() { service.dispatch_main(&event)?; }
            Ok(())
        }), &source)
    }
}

impl BinderImplementation for TisStub {
    fn on_transact(&self, code: u32, request: &BorrowedParcel<'_>, _reply: &mut BorrowedParcel<'_>)
        -> Result<Result<(), StatusCode>, CallbackFailure> {
        let Some(event) = OverviewEvent::read(code, request)? else {
            return Ok(Err(StatusCode::UNKNOWN_TRANSACTION));
        };
        match event {
            OverviewEvent::Initialize(_) | OverviewEvent::ActiveNavBarRegion(_)
            | OverviewEvent::Toggle | OverviewEvent::Show { .. }
            | OverviewEvent::Hide { .. } | OverviewEvent::SystemUiState(_)
            | OverviewEvent::AssistantAvailable { .. } | OverviewEvent::AssistantVisibility(_)
            | OverviewEvent::ScreenTurningOff => {
                if let Some(service) = self.0.0.upgrade() { service.post(event)?; }
                Ok(Ok(()))
            }
            _ => Ok(Err(StatusCode::UNKNOWN_TRANSACTION)),
        }
    }
}

static TIS_BINDER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

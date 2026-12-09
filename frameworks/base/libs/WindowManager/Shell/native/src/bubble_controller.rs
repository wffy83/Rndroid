// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original BubbleController constructor and ShellInit registration prefix.
//! The live initial Locus replay and original Framework LauncherApps are paired;
//! future Bubble/view/overflow producers are not substituted with empty objects.
use crate::{bubble_data::{BubbleData, BubbleMetadataFlagListener, Listener, PendingIntentCancelledListener, Update},
    bubble_data_repository::BubbleDataRepository, bubble_logger::BubbleLogger,
    bubble_positioner::{resources, BubblePositioner}, bubbles_impl::{BubblesImpl, CachedState},
    display_change_controller::OnDisplayChangingListener, display_controller::DisplayController,
    drag_and_drop_listener::{DragAndDropListenerRegistry, DragAndDropListener},
    floating_content_coordinator::FloatingContentCoordinator,
    handler_executor::{HandlerExecutor, Runnable}, one_handed_controller::OneHandedController,
    one_handed_transition_callback::{OneHandedTransitionCallback, TransitionBounds},
    pinned_stack_listener_forwarder::PinnedTaskListener,
    shell_command_handler::ShellCommandHandler,
    shell_controller::{ConfigurationChangeListener, ShellController}, shell_init::ShellInit,
    shell_task_organizer::{LocusListener, ShellTaskOrganizer},
    sync_transaction_queue::SyncTransactionQueue,
    task_stack_listener_impl::{TaskStackListenerCallback, TaskStackListenerImpl},
    task_view_factory_controller::TaskViewTransitions,
    window_manager_shell_wrapper::WindowManagerShellWrapper};
use native_application_abi::{Reference, SourceBinding};
use native_application_client::InwardApplicationContext;
use native_configuration_client::Configuration;
use native_context_sdk::{Context, LauncherApps, LauncherAppsCallback, LauncherCallback,
    LauncherPackageEventLoan, UserManager, UserProfile, WindowManager};
use native_display_change_sdk::{DisplayAreaInfo, WindowContainerTransaction};
use native_handler_runtime::{CallbackFailure, Handler};
use native_iconloader_base_sysui::bubble_icon_factory::BubbleIconFactory;
use native_task_organizer_sdk::Locus;
use native_window_manager_service_sdk::WindowManagerService;
use once_cell::sync::OnceCell;
use std::{any::Any, collections::BTreeMap, ffi::c_void,
    sync::{Arc, Mutex, MutexGuard, Weak}};

const TAG: &str = "BubbleController";
mod framework_resources { include!(concat!(env!("OUT_DIR"), "/bubble_framework_resource_ids.rs")); }

/// Original BubbleController class initializer, once in this loaded Shell cohort.
/// It is not a dynamic configuration read every time onInit selects its view.
pub struct ClassFields { bubble_bar: OnceCell<bool> }
impl ClassFields {
    /// Original unevaluated declaring class; the real generated provider triggers it.
    pub fn new() -> Arc<Self> { Arc::new(Self { bubble_bar: OnceCell::new() }) }
    /// Called before original new-expression argument evaluation (repository ctor).
    pub fn initialize(&self) -> Result<bool, CallbackFailure> {
        self.bubble_bar.get_or_try_init(|| native_system_properties_read_sdk::get_boolean(
            "persist.wm.debug.bubble_bar", false)).copied()
    }
}
struct ViewCallback { _owner: Weak<BubbleController>, _bar: bool }
struct DataListener;
struct MetadataListener;
struct CancelledListener;
struct Fields {
    current_user: i32,
    profiles: Option<BTreeMap<i32, UserProfile>>,
    _saved: BTreeMap<i32, Arc<dyn Any + Send + Sync>>,
    stack: Option<native_view_client::ViewMember>,
    _layer: Option<native_view_client::ViewMember>,
    _screen_bounds: [i32; 4],
    _density: i32,
    _font_scale: f32,
    _layout_direction: i32,
    _overflow_load_needed: bool,
    _added_to_window_manager: bool,
    _is_status_bar_shade: bool,
    view_callback: Option<Arc<ViewCallback>>,
}
/// Original inner Bubbles interface retained by the same APP's component cache.
pub struct BubblesResident { implementation: Arc<BubblesImpl>, _controller: Arc<BubbleController> }
impl BubblesResident {
    /// Same original mImpl identity, not a reconstructed public cache.
    pub fn identity(&self) -> usize { Arc::as_ptr(&self.implementation) as usize }
}
/// Actual escaped interface of the same controller with its enclosing APP root.
pub struct Bubbles {
    implementation: Arc<BubblesImpl>, _controller: Arc<BubbleController>,
    _source: native_application_abi::SharedReference,
}
impl Bubbles {
    /// Original final mImpl identity, shared with the resident getter.
    pub fn identity(&self) -> usize { Arc::as_ptr(&self.implementation) as usize }
}
/// Original controller, shared dependencies and same data/repository allocations.
/// Backedges to registered Shell peers are inward, not strong collection cycles.
pub struct BubbleController {
    context: InwardApplicationContext,
    command: Weak<ShellCommandHandler>, shell: Weak<ShellController>,
    launcher: LauncherApps, _bar: Option<binder::SpIBinder>,
    _window_manager: WindowManager, wrapper: Weak<WindowManagerShellWrapper>,
    users: UserManager, _floating: Arc<FloatingContentCoordinator>,
    repository: Arc<BubbleDataRepository>, _logger: Arc<BubbleLogger>,
    main: Arc<HandlerExecutor>, handler: Handler, _background: Arc<HandlerExecutor>,
    task_stack: Weak<TaskStackListenerImpl>, organizer: Weak<ShellTaskOrganizer>,
    _synchronizer: Option<Arc<dyn Any + Send + Sync>>,
    positioner: Arc<BubblePositioner>, data: Arc<BubbleData>,
    icon_factory: Mutex<Arc<BubbleIconFactory>>, display: Weak<DisplayController>,
    _task_views: Arc<TaskViewTransitions>, one_handed: Option<Weak<OneHandedController>>,
    drag_drop: Option<Weak<dyn DragAndDropListenerRegistry>>, _sync: Arc<SyncTransactionQueue>,
    _wm_service: Option<WindowManagerService>, classes: Arc<ClassFields>,
    implementation: Arc<BubblesImpl>, outward: Mutex<Weak<Bubbles>>,
    stack_callback: Arc<ViewCallback>, bar_callback: Arc<ViewCallback>,
    data_listener: Arc<DataListener>, launcher_callback: OnceCell<LauncherCallback>,
    fields: Mutex<Fields>, source: SourceBinding,
}
impl BubbleController {
    /// Original constructor business arguments, plus loaded-class/source capabilities.
    #[allow(clippy::too_many_arguments)] // Original mechanical provider, not a new manager/config facade.
    pub fn new(context: InwardApplicationContext, init: &ShellInit,
        command: &Arc<ShellCommandHandler>, shell: &Arc<ShellController>, data: Arc<BubbleData>,
        synchronizer: Option<Arc<dyn Any + Send + Sync>>, floating: Arc<FloatingContentCoordinator>,
        repository: Arc<BubbleDataRepository>, bar: Option<binder::SpIBinder>,
        window_manager: WindowManager, wrapper: &Arc<WindowManagerShellWrapper>, users: UserManager,
        launcher: LauncherApps, logger: Arc<BubbleLogger>, task_stack: &Arc<TaskStackListenerImpl>,
        organizer: &Arc<ShellTaskOrganizer>, positioner: Arc<BubblePositioner>,
        display: &Arc<DisplayController>, one_handed: Option<&Arc<OneHandedController>>,
        drag_drop: Option<&Arc<dyn DragAndDropListenerRegistry>>, main: Arc<HandlerExecutor>, handler: Handler,
        background: Arc<HandlerExecutor>, task_views: Arc<TaskViewTransitions>,
        sync: Arc<SyncTransactionQueue>, wm_service: Option<WindowManagerService>,
        classes: Arc<ClassFields>, source: SourceBinding) -> Result<Arc<Self>, CallbackFailure> {
        let _ = classes.initialize()?;
        // The repository argument was already evaluated by the provider.
        // Now the original final mImpl field initializer, before constructor body.
        let implementation = BubblesImpl::new()?;
        let bar = match bar {
            Some(bar) => Some(bar),
            // Retain the same IStatusBarService Binder for the Framework SDK
            // calls. Its service/Parcelable bodies remain in Framework.
            None => native_framework_service_manager_client::get_service_original("statusbar")?,
        };
        let current_user = native_activity_manager_user_sdk::current_user_id()?;
        // Original new empty SparseArray, then four resource expressions and factory.
        let saved = BTreeMap::new();
        let icon_factory = Self::new_icon_factory(&context)?;
        let owner = Arc::new_cyclic(|same| Self {
            context, command: Arc::downgrade(command), shell: Arc::downgrade(shell), launcher,
            _bar: bar, _window_manager: window_manager, wrapper: Arc::downgrade(wrapper), users,
            _floating: floating, repository, _logger: logger, main, handler, _background: background,
            task_stack: Arc::downgrade(task_stack), organizer: Arc::downgrade(organizer),
            _synchronizer: synchronizer, positioner, data, icon_factory: Mutex::new(icon_factory),
            display: Arc::downgrade(display), _task_views: task_views,
            one_handed: one_handed.map(Arc::downgrade), drag_drop: drag_drop.map(Arc::downgrade),
            _sync: sync, _wm_service: wm_service, classes, implementation,
            outward: Mutex::new(Weak::new()),
            stack_callback: Arc::new(ViewCallback { _owner: same.clone(), _bar: false }),
            bar_callback: Arc::new(ViewCallback { _owner: same.clone(), _bar: true }),
            data_listener: Arc::new(DataListener),
            launcher_callback: OnceCell::new(),
            fields: Mutex::new(Fields { current_user, profiles: None, _saved: saved,
                stack: None, _layer: None, _screen_bounds: [0; 4], _density: 0,
                _font_scale: 0.0, _layout_direction: -1, _overflow_load_needed: true,
                _added_to_window_manager: false, _is_status_bar_shade: true, view_callback: None }), source,
        });
        let initialized = owner.clone();
        init.add_init_callback(Runnable::new(move || initialized.on_init()), TAG)?;
        Ok(owner)
    }
    fn new_icon_factory(context: &InwardApplicationContext) -> Result<Arc<BubbleIconFactory>, CallbackFailure> {
        let root = context.rooted()?;
        let view = Context::from_borrowed(root.as_abi());
        // Keep original four getResources calls and left-to-right argument evaluation.
        let size = crate::display_layout::context_resources(&view)?.dimension(resources::BUBBLE_SIZE)
            .map_err(|original| original.into_callback_failure())?;
        let badge = crate::display_layout::context_resources(&view)?.dimension(resources::BUBBLE_BADGE_SIZE)
            .map_err(|original| original.into_callback_failure())?;
        let color = crate::display_layout::context_resources(&view)?.color_with_theme(resources::IMPORTANT_CONVERSATION, None)
            .map_err(|original| original.into_callback_failure())? as i32;
        let stroke = crate::display_layout::context_resources(&view)?.dimension(
            framework_resources::IMPORTANCE_RING_STROKE_WIDTH)
            .map_err(|original| original.into_callback_failure())?;
        BubbleIconFactory::new(context, size, badge, color, stroke)
    }
    /// Same inner interface for actual Root/WM cache; no Application strong backedge.
    pub fn as_resident(self: &Arc<Self>) -> Arc<BubblesResident> {
        Arc::new(BubblesResident { implementation: self.implementation.clone(), _controller: self.clone() })
    }
    /// Same final mImpl for an actual escaped getter, with the original APP source.
    pub fn as_bubbles(self: &Arc<Self>) -> Result<Arc<Bubbles>, CallbackFailure> {
        let source = self.source.rooted_shared().ok_or_else(retired_owner)?;
        let mut cache = lock(&self.outward);
        if let Some(view) = cache.upgrade() { return Ok(view); }
        let view = Arc::new(Bubbles { implementation: self.implementation.clone(),
            _controller: self.clone(), _source: source });
        *cache = Arc::downgrade(&view);
        Ok(view)
    }
    /// Original test/real cache getter returns the same mImpl CachedState allocation.
    pub fn cached_state(&self) -> &Arc<CachedState> { self.implementation.cached_state() }
    fn on_init(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let _app = self.rooted()?;
        let callback = if self.classes.initialize()? && self.positioner.is_large_screen() {
            self.bar_callback.clone() } else { self.stack_callback.clone() };
        let retired = lock(&self.fields).view_callback.replace(callback); drop(retired);
        self.data.set_listener(self.data_listener.clone());
        let metadata = Arc::new(MetadataListener);
        self.data.set_suppression_changed_listener(metadata.clone());
        self.repository.set_suppression_changed_listener(metadata);
        self.data.set_pending_intent_cancelled_listener(Arc::new(CancelledListener));

        // Same original Wrapper/Pinned producer from the fixed vYCRNY group.
        // The catch applies only to its real checked RemoteException carrier.
        let ime = Arc::new(RegisteredCallbacks { owner: self.clone() });
        match self.wrapper.upgrade().ok_or_else(retired_owner)?.add_pinned_stack_listener(ime) {
            Ok(()) => (),
            Err(failure) if failure.remote_exception => {
                native_throwable_sdk::print_callback_failure(&failure.original)?;
            }
            Err(failure) => return Err(failure.original),
        }
        self.data.set_current_user_id(lock(&self.fields).current_user);
        self.organizer.upgrade().ok_or_else(retired_owner)?
            .add_locus_listener(Arc::new(RegisteredCallbacks { owner: self.clone() }))?;

        let callback = self.launcher_callback.get_or_init(|| {
            let weak = Arc::downgrade(self);
            let root = Arc::downgrade(self);
            LauncherCallback::new(Arc::new(LauncherCallbacks { owner: weak }), Arc::new(move || {
                let owner = root.upgrade().ok_or_else(retired_owner)?;
                let app = owner.rooted()?;
                Ok(launcher_registration_reference(Arc::new(LauncherRegistrationRoot {
                    _controller: owner, _application: app })))
            }))
        });
        self.launcher.register_callback(Some(callback), Some(&self.handler), &self.source)?;
        self.task_stack.upgrade().ok_or_else(retired_owner)?
            .add_listener(Arc::new(RegisteredCallbacks { owner: self.clone() }))?;
        self.display.upgrade().ok_or_else(retired_owner)?
            .add_display_changing_controller(Arc::new(RegisteredCallbacks { owner: self.clone() }));
        if let Some(one_handed) = &self.one_handed {
            one_handed.upgrade().ok_or_else(retired_owner)?.register_transition_callback(
                Some(Arc::new(RegisteredCallbacks { owner: self.clone() })));
        }
        if let Some(drag_drop) = &self.drag_drop {
            drag_drop.upgrade().ok_or_else(retired_owner)?.add_listener(
                Arc::new(RegisteredCallbacks { owner: self.clone() }));
        }
        let users = self.users.get_alive_users().map_err(native_context_sdk::Error::into_callback_failure)?;
        self.repository.sanitize_bubbles(&users.iter().map(|user| user.id).collect::<Vec<_>>())?;
        let mut profiles = BTreeMap::new();
        for profile in self.users.profiles(lock(&self.fields).current_user)
            .map_err(native_context_sdk::Error::into_callback_failure)? {
            profiles.insert(profile.id, profile);
        }
        let retired = lock(&self.fields).profiles.replace(profiles); drop(retired);
        let shell = self.shell.upgrade().ok_or_else(retired_owner)?;
        shell.add_configuration_change_listener(self.clone());
        // Shell's original supplier/dump collections retain the method
        // reference/enclosing controller. Its peer edge to Shell is inward,
        // so these strong receiver edges create no component/APP ring.
        shell.add_external_interface("extra_shell_bubbles", Arc::new(move || {
            Err(unpaired("IBubbles future external-interface creation is not migrated"))
        }), TAG)?;
        self.command.upgrade().ok_or_else(retired_owner)?.add_dump_callback(Arc::new(move |_, _| {
            Err(unpaired("BubbleController future dump is not migrated"))
        }), TAG)
    }
    fn rooted(&self) -> Result<Reference, CallbackFailure> {
        self.source.rooted().ok_or_else(retired_owner)
    }
}
impl ConfigurationChangeListener for BubbleController {
    fn on_configuration_changed(&self, _configuration: &Configuration) -> Result<(), CallbackFailure> {
        self.positioner.update()?;
        if lock(&self.fields).stack.is_some() {
            return Err(unpaired("BubbleController existing StackView configuration is not migrated"));
        }
        Ok(())
    }
    fn on_theme_changed(&self) -> Result<(), CallbackFailure> {
        if lock(&self.fields).stack.is_some() {
            return Err(unpaired("BubbleController existing StackView theme is not migrated"));
        }
        let factory = Self::new_icon_factory(&self.context)?;
        let retired = std::mem::replace(&mut *lock(&self.icon_factory), factory); drop(retired);
        if self.data.has_bubbles() || self.data.has_overflow_bubbles() {
            return Err(unpaired("BubbleController produced Bubble theme inflation is not migrated"));
        }
        Ok(())
    }
}
impl Listener for DataListener {
    fn apply_update(&self, _update: &Update) -> Result<(), CallbackFailure> {
        Err(unpaired("BubbleController actual nonempty Data update/view producer is not migrated"))
    }
}
impl BubbleMetadataFlagListener for MetadataListener {
    fn on_bubble_metadata_flag_changed(&self, _bubble: &(dyn Any + Send + Sync))
        -> Result<(), CallbackFailure> {
        Err(unpaired("BubbleController produced Bubble metadata update is not migrated"))
    }
}
impl PendingIntentCancelledListener for CancelledListener {
    fn on_pending_intent_cancelled(&self, _bubble: &(dyn Any + Send + Sync))
        -> Result<(), CallbackFailure> {
        // No Bubble exists in this constructor/onInit prefix. Do not fabricate
        // its nullable PendingIntent, active bit or key to acknowledge a future cancellation.
        Err(unpaired("BubbleController produced Bubble PendingIntent cancellation is not migrated"))
    }
}
struct RegisteredCallbacks { owner: Arc<BubbleController> }
impl LocusListener for RegisteredCallbacks {
    fn on_visibility_changed(&self, task: i32, locus: Option<&Locus>, visible: bool)
        -> Result<(), CallbackFailure> {
        self.owner.data.on_locus_visibility_changed(task, locus.map(Vec::as_slice), visible)
    }
    fn identity_hash_code(&self) -> i32 { self as *const Self as usize as i32 }
}
impl PinnedTaskListener for RegisteredCallbacks {
    fn on_ime_visibility_changed(&self, visible: bool, height: i32) -> Result<(), CallbackFailure> {
        self.owner.positioner.set_ime_visible(visible, height);
        if lock(&self.owner.fields).stack.is_some() {
            return Err(unpaired("BubbleController existing StackView IME is not migrated"));
        }
        Ok(())
    }
}
impl TaskStackListenerCallback for RegisteredCallbacks {
    fn on_task_moved_to_front_id(&self, _task: i32) -> Result<(), CallbackFailure> {
        let owner = self.owner.clone();
        self.owner.main.execute(Runnable::new(move || {
            if lock(&owner.fields).stack.is_some() {
                return Err(unpaired("BubbleController existing StackView task-front is not migrated"));
            }
            Ok(())
        }))
    }
}
impl OnDisplayChangingListener for RegisteredCallbacks {
    fn on_display_change(&self, _id: i32, from: i32, to: i32, _info: Option<&DisplayAreaInfo>,
        _transaction: &WindowContainerTransaction) -> Result<(), CallbackFailure> {
        if from != to && lock(&self.owner.fields).stack.is_some() {
            return Err(unpaired("BubbleController existing StackView rotation is not migrated"));
        }
        Ok(())
    }
}
impl OneHandedTransitionCallback for RegisteredCallbacks {
    fn on_start_finished(&self, _bounds: TransitionBounds) -> Result<(), CallbackFailure> {
        if lock(&self.owner.fields).stack.is_some() {
            return Err(unpaired("BubbleController existing StackView vertical offset is not migrated"));
        }
        Ok(())
    }
    fn on_stop_finished(&self, bounds: TransitionBounds) -> Result<(), CallbackFailure> {
        self.on_start_finished(bounds)
    }
}
impl DragAndDropListener for RegisteredCallbacks {
    fn on_drag_started(&self) -> Result<(), CallbackFailure> { self.owner.data.collapse() }
}
struct LauncherCallbacks { owner: Weak<BubbleController> }
impl LauncherAppsCallback for LauncherCallbacks {
    fn on_package_event(&self, event: &LauncherPackageEventLoan) -> Result<(), CallbackFailure> {
        let owner = self.owner.upgrade().ok_or_else(retired_owner)?;
        match event.kind {
            2 => owner.data.remove_bubbles_with_package_name(unsafe { event.package_name.borrowed() }, 13),
            5 => {
                let names = if event.package_names_length == 0 { &[] }
                    else { unsafe { std::slice::from_raw_parts(event.package_names, event.package_names_length) } };
                for name in names { owner.data.remove_bubbles_with_package_name(unsafe { name.borrowed() }, 13)?; }
                Ok(())
            }
            8 => {
                let shortcuts = if event.shortcuts_length == 0 { &[] }
                    else { unsafe { std::slice::from_raw_parts(event.shortcuts, event.shortcuts_length) } };
                owner.data.remove_bubbles_with_invalid_shortcuts(unsafe { event.package_name.borrowed() }, shortcuts, 12)
            }
            // Original explicit empty overrides and Callback's default bodies.
            _ => Ok(()),
        }
    }
}
struct LauncherRegistrationRoot { _controller: Arc<BubbleController>, _application: Reference }
fn launcher_registration_reference(root: Arc<LauncherRegistrationRoot>) -> Reference {
    // API: M:android.content.pm.LauncherApps#registerCallback(android.content.pm.LauncherApps.Callback,android.os.Handler)
    unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<LauncherRegistrationRoot>()); }
    // API: M:android.content.pm.LauncherApps#registerCallback(android.content.pm.LauncherApps.Callback,android.os.Handler)
    unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<LauncherRegistrationRoot>())); }
    unsafe { Reference::from_raw_parts(Arc::into_raw(root).cast(), retain, release) }
}
fn retired_owner() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: Bubble original enclosing/dependency owner retired"))
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("NativeDiagnostic: {message}")))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

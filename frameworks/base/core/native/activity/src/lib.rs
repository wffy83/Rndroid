// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Framework Activity's constructor-owned base and original finished field.
//! The original constructor/base belongs to Framework; selected APP overrides and main-H
//! publication remain separate, paired by one same-component callback capability.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use crate::native_activity_manager_task_values::TaskDescription;
use crate::native_activity_transition_state::ActivityTransitionState;
use native_application_abi::Reference;
use crate::native_application::{ActivityApplication, ActivityLifecycleCallback};
use crate::native_context_theme_wrapper::ContextThemeWrapper;
use crate::native_configuration::{Configuration, ConfigurationReference};
use crate::native_fragment::FragmentController;
use native_handler_runtime::{CallbackFailure, Handler};
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

mod callbacks;
mod action_bar;
mod action_bar_sdk;
pub mod inflation_abi;
mod fragment_host;
mod autofill;
mod application;
mod lifecycle;
mod superclass;
mod touch;
mod key_dispatch;
mod title;
mod voice;
mod content_capture;
pub(crate) mod activity_launch;
pub use activity_launch::StartActivityError;
mod instrumentation;
mod perform;
mod sdk;
mod default_keys;
pub mod source_abi;
mod theme;
mod window_context;
mod attach;
mod window_controller;
mod back;
pub(crate) mod back_abi;
mod back_sdk;
pub use application::ActivityMainThread;
pub use attach::ActivityAttachData;
pub use instrumentation::{ActivityMonitor, Instrumentation};
pub use callbacks::{ActivityCallbackBinding, ActivityCallbackReference, ActivityPayloadPin, capture_payload, ActivityCallbacks,
    ActivityObjectReference, ActivityResourcesGetter, ActivityInflationCallbacks};

struct ActivityMonitorFields {
    // setResult synchronizes on the Activity, not on its callback ArrayList.
    result_code: i32,
    result_data: Option<native_application_abi::SharedReference>,
}

struct ActivityAttachmentFields {
    // These are the original Activity fields, not H's token/configuration projections.
    // No writer is exposed: the actual attach and Framework dispatch below own assignment.
    token: Option<binder::SpIBinder>,
    assist_token: Option<binder::SpIBinder>,
    shareable_activity_token: Option<binder::SpIBinder>,
    activity_info: Option<Arc<crate::native_package_manager_internal_client::ResolvedActivity>>,
    application: Option<Arc<dyn ActivityApplication>>,
    component: Option<crate::native_intent::ComponentName>,
    // Original mutable mIntent object, assigned only by the real attach/new-intent path.
    // Copies for transport are distinct from retaining this object for lifecycle calls.
    intent: Option<Arc<Mutex<crate::native_intent::ParcelledIntent>>>,
    // The App-visible Intent object for getIntent, created once from mIntent's transport value
    // and returned with the same identity until mIntent is replaced (local deviation, BACKLOG).
    sdk_intent: Option<native_application_abi::SharedReference>,
    ident: i32,
    // Inward edge to the same AT-owned main capability. The real dispatcher retains its
    // independent strong slot; Record -> Activity -> H must not become a permanent Rc cycle.
    main_thread: Option<crate::native_handler_runtime_owner::MainQueueLocalBinding<dyn ActivityMainThread>>,
    ui_thread: Option<native_thread_client::Thread>,
    referrer: Option<Vec<u16>>,
    title: Option<crate::native_spannable::TextRef>,
    embedded_id: Option<Vec<u16>>,
    window_manager: Option<Arc<crate::native_window_manager_impl::WindowManagerImpl>>,
    window_config_callback: Option<crate::native_view_root_impl::ActivityConfigCallbackBinding>,
    parent: Option<ActivityCallbackBinding>,
    voice_interactor: Option<native_application_abi::LocalFieldValue>,
    // Activity.java's lazy mVoiceInteractionManagerService, not a new service cache.
    voice_interaction_manager_service: Option<binder::SpIBinder>,
    current_configuration: Option<ConfigurationReference>,
    config_change_flags: i32,
    instrumentation: Option<Arc<Instrumentation>>,
    last_non_configuration_instances: Option<Arc<ActivityNonConfiguration>>,
    // Original mPendingOptions ownership: getActivityOptions takes this slot, even if
    // a subsequent Window/transition operation fails. It is not a Controller query.
    pending_options: Option<crate::native_activity_options::ActivityOptionsReference>,
}

struct ActivityBase {
    context: Arc<ContextThemeWrapper>,
    // This is the sole original mFinished storage. Relaxed access adds no Android lock,
    // queue hop, callback or readiness; the actual Activity lifecycle remains on main H.
    finished: AtomicBool,
    called: AtomicBool,
    resumed: AtomicBool,
    stopped: AtomicBool,
    destroyed: AtomicBool,
    visible_from_server: AtomicBool,
    visible_from_client: AtomicBool,
    window_added: AtomicBool,
    do_report_fully_drawn: AtomicBool,
    can_enter_picture_in_picture: AtomicBool,
    in_multi_window_mode: AtomicBool,
    in_picture_in_picture_mode: AtomicBool,
    should_dock_big_overlays: AtomicBool,
    changing_configurations: AtomicBool,
    enter_animation_complete: AtomicBool,
    restored_from_bundle: AtomicBool,
    enable_default_action_bar_up: AtomicBool,
    has_current_permissions_request: AtomicBool,
    title_ready: AtomicBool,
    title_color: std::sync::atomic::AtomicI32,
    default_key_mode: std::sync::atomic::AtomicI32,
    key_dispatch_identity: native_handler_runtime::ObjectToken,
    default_key_ssb: Mutex<Option<Arc<crate::native_spannable::SpannableStringBuilder>>>,
    started_activity: AtomicBool,
    launched_from_bubble: AtomicBool,
    handler: Handler,
    fragments: FragmentController<ActivityHostCallbacks>,
    monitor: Mutex<ActivityMonitorFields>,
    // The original callback ArrayList has its own monitor. Snapshots, including a removed
    // callback's object/code lease, outlive this lock and run synchronously on the caller.
    lifecycle_callbacks: Mutex<Vec<Arc<dyn ActivityLifecycleCallback>>>,
    task_description: Arc<TaskDescription>,
    transition_state: ActivityTransitionState,
    // Original final anonymous WindowControllerCallback, allocated once with this base.
    window_controller: Arc<window_controller::ActivityWindowController>,
    attachment: Mutex<ActivityAttachmentFields>,
    // This owner facet contains only the original inward weak edges. A Window/Inflater
    // escape independently retains the actual component through its callback interface.
    window_context: Mutex<Option<Arc<window_context::ActivityWindowContext>>>,
    // The factory's same-object interface projection, not another Android Activity field.
    // The once-created strong capability belongs to launch/Record; this inward edge cannot
    // keep a derived component alive by itself or close an Activity -> component cycle.
    callback: Mutex<Option<ActivityCallbackBinding>>,
    // Same constructor-owned PhoneWindow; its Rc may only be borrowed/released on the
    // original main owner. This opaque lease uses the existing queue retirement path.
    window: Mutex<Option<crate::native_handler_runtime_owner::MainQueueLocalLease<crate::native_phone_window::PhoneWindow>>>,
    // Activity.mDecor is separate from PhoneWindow.mDecor. It starts null and is assigned
    // by ActivityThread's real resume/addView path, not by an early Window setter.
    decor: Mutex<Option<crate::native_view::ViewBinding>>,
    // Original lazy getAutofillClientController allocation; no manager is constructed here.
    autofill_controller: Mutex<Option<Arc<autofill::AutofillClientController>>>,
    // Original mContentCaptureManager is lazy and starts null. Window attributes
    // read this field directly; they must not trigger its service lookup.
    content_capture_manager: Mutex<Option<native_application_abi::SharedReference>>,
    // Original ArrayList<ManagedCursor> and its own monitor. This selected APP never
    // registers a cursor; nonempty entries still require the real Cursor receiver.
    managed_cursors: native_monitor_client::Monitor,
    managed_cursor_objects: Mutex<Vec<native_application_abi::LocalFieldValue>>,
    // Original lazy ActionBar, not a Window/PhoneWindow field or a fabricated default bar.
    action_bar: Mutex<Option<action_bar::ActivityActionBar>>,
    // Original Activity cache. Only an outward inflater adds a component/Context root.
    menu_inflater: Mutex<Option<Arc<crate::native_menu::inflater::MenuInflater>>>,
    // These original lazy fields really start null. Reached non-null receivers must run
    // their explicit lifecycle, not be replaced by dropping an opaque object lease.
    destroy_fields: Mutex<ActivityDestroyFields>,
    translucent_callback: Mutex<Option<native_application_abi::LocalFieldValue>>,
}

struct ActivityDestroyFields {
    managed_dialogs: Option<Vec<native_application_abi::LocalFieldValue>>,
    search_manager: Option<native_application_abi::SharedReference>,
    ui_translation_controller: Option<native_application_abi::SharedReference>,
    default_back_callback: Option<Arc<dyn crate::native_phone_window::SystemBackCallback>>,
    callbacks_controller: Option<Arc<crate::native_component_callbacks_controller::Controller>>,
}

/// Activity's framework-defined host; its identity is not replaceable by an APP override.
pub struct ActivityHostCallbacks {
    // Internal GC self-cycle is a borrow. No unrooted host/controller/manager is exported:
    // all uses below borrow a live ActivityBaseReference, which keeps this same base alive.
    #[allow(dead_code)] // Retain the original host's inward Activity for its unported methods.
    activity: Weak<ActivityBase>,
}

/// Strong reference to the exact Framework base constructed for one actual APP Activity.
/// APP component/image lifetime remains a separate main-H phase, not a foreign Send/Sync cast.
#[derive(Clone)]
pub struct ActivityBaseReference(Arc<ActivityBase>);

/// Process-local Activity.NonConfigurationInstances; ActivityThread carries it across relaunch.
pub struct ActivityNonConfiguration {
    activity: Option<crate::native_handler_runtime_owner::MainQueueLocalLease<Reference>>,
    fragments: Option<Arc<crate::native_fragment::FragmentNonConfiguration>>,
}

impl ActivityBaseReference {
    /// Original implicit Activity(): default superclass, current Handler, Fragment host,
    /// TaskDescription and TransitionState in declaration order. No attach or APP lifecycle runs.
    fn new() -> Result<Self, CallbackFailure> {
        let context = ContextThemeWrapper::new_default();
        let handler = Handler::new_current()?;
        let activity = Arc::new_cyclic(move |activity| {
            let fragments = FragmentController::new_for_activity(
                ActivityHostCallbacks { activity: activity.clone() }, &handler);
            let monitor = Mutex::new(ActivityMonitorFields { result_code: 0,
                result_data: None });
            let task_description = TaskDescription::new_default();
            let transition_state = ActivityTransitionState::new();
            ActivityBase { context,
                finished: AtomicBool::new(false), called: AtomicBool::new(false),
                resumed: AtomicBool::new(false), stopped: AtomicBool::new(false),
                destroyed: AtomicBool::new(false), visible_from_server: AtomicBool::new(false),
                visible_from_client: AtomicBool::new(true), window_added: AtomicBool::new(false),
                do_report_fully_drawn: AtomicBool::new(true),
                can_enter_picture_in_picture: AtomicBool::new(false),
                in_multi_window_mode: AtomicBool::new(false),
                in_picture_in_picture_mode: AtomicBool::new(false),
                should_dock_big_overlays: AtomicBool::new(false),
                changing_configurations: AtomicBool::new(false),
                enter_animation_complete: AtomicBool::new(false),
                restored_from_bundle: AtomicBool::new(false),
                enable_default_action_bar_up: AtomicBool::new(false),
                has_current_permissions_request: AtomicBool::new(false),
                title_ready: AtomicBool::new(false), title_color: std::sync::atomic::AtomicI32::new(0),
                default_key_mode: std::sync::atomic::AtomicI32::new(0),
                key_dispatch_identity: native_handler_runtime::ObjectToken::new(),
                default_key_ssb: Mutex::new(None),
                started_activity: AtomicBool::new(false), launched_from_bubble: AtomicBool::new(false),
                handler, fragments, monitor, lifecycle_callbacks: Mutex::new(Vec::new()),
                task_description, transition_state,
                window_controller: window_controller::ActivityWindowController::new(activity.clone()),
                attachment: Mutex::new(ActivityAttachmentFields { token: None,
                    assist_token: None, shareable_activity_token: None, activity_info: None,
                    application: None, component: None, intent: None, sdk_intent: None, ident: 0,
                    main_thread: None, ui_thread: None, referrer: None, title: None,
                    embedded_id: None, window_manager: None, window_config_callback: None,
                    parent: None, voice_interactor: None,
                    voice_interaction_manager_service: None,
                    current_configuration: Some(ConfigurationReference::empty()),
                    config_change_flags: 0, instrumentation: None,
                    last_non_configuration_instances: None, pending_options: None }),
                window_context: Mutex::new(None), callback: Mutex::new(None), window: Mutex::new(None),
                decor: Mutex::new(None),
                autofill_controller: Mutex::new(None),
                content_capture_manager: Mutex::new(None),
                managed_cursors: native_monitor_client::Monitor::new(),
                managed_cursor_objects: Mutex::new(Vec::new()), action_bar: Mutex::new(None),
                menu_inflater: Mutex::new(None),
                destroy_fields: Mutex::new(ActivityDestroyFields { managed_dialogs: None,
                    search_manager: None, ui_translation_controller: None,
                    default_back_callback: None, callbacks_controller: None }),
                translucent_callback: Mutex::new(None) }
        });
        Ok(Self(activity))
    }

    /// AT Idler's direct original mFinished read. It cannot dispatch to an APP override.
    pub fn is_finished(&self) -> bool { self.0.finished.load(Ordering::Relaxed) }

    /// Original virtual Activity.isFinishing on this same paired component.
    /// # Safety
    /// Invoke on the original main callback owner with its component/image rooted.
    pub unsafe fn virtual_is_finishing(&self) -> Result<bool, CallbackFailure> {
        let binding = self.0.callback.lock().unwrap_or_else(|error| error.into_inner())
            .clone().ok_or_else(|| CallbackFailure::new(callbacks::UnpairedActivityCallback))?;
        binding.retain()?.is_finishing()
    }

    /// Original Object.toString, only for a reached owner diagnostic branch.
    /// # Safety
    /// Invoke on that same component's main callback owner with its image rooted.
    pub unsafe fn virtual_object_to_string(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let binding = self.0.callback.lock().unwrap_or_else(|error| error.into_inner())
            .clone().ok_or_else(|| CallbackFailure::new(callbacks::UnpairedActivityCallback))?;
        binding.retain()?.object_to_string()
    }

    /// ActivityThread's internal mFinished assignment during the real destroy path.
    /// This is not public finish(), so it performs no ActivityClient transaction.
    pub fn set_finished(&self, finished: bool) { self.0.finished.store(finished, Ordering::Relaxed); }

    /// Instrumentation/H read the same original lifecycle fields, not Record mirrors.
    pub fn is_resumed(&self) -> bool { self.0.resumed.load(Ordering::Relaxed) }
    /// Original mStopped state, independent of the transaction Record's stopped field.
    pub fn is_stopped(&self) -> bool { self.0.stopped.load(Ordering::Relaxed) }
    /// Original Activity.isDestroyed reads the performDestroy prefix on this same base.
    pub fn is_destroyed(&self) -> bool { self.0.destroyed.load(Ordering::Relaxed) }
    /// Direct mChangingConfigurations read, distinct from the virtual SDK query.
    pub fn is_changing_configurations(&self) -> bool {
        self.0.changing_configurations.load(Ordering::Relaxed)
    }
    /// ActivityThread sets this on the retiring instance before pause and stop.
    pub fn set_changing_configurations(&self) {
        self.0.changing_configurations.store(true, Ordering::Relaxed);
    }

    /// Auto-enter is observable on this Activity before its pause callback is dispatched.
    pub fn set_auto_entering_picture_in_picture(&self) {
        self.0.in_picture_in_picture_mode.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    /// Original Activity.isInMultiWindowMode, initialized by performCreate and
    /// updated at dispatchMultiWindowModeChanged's original field-store point.
    pub fn is_in_multi_window_mode(&self) -> bool {
        self.0.in_multi_window_mode.load(Ordering::Relaxed)
    }

    /// Original attached Context/LoadedApk targetSdkVersion for H's real API-level guards.
    pub fn application_target_sdk(&self) -> Result<i32, CallbackFailure> {
        self.0.context.application_target_sdk()
    }

    /// Same-object equality for H/component handoff; it does not compare copied state.
    pub fn same_instance(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }

    /// One additional SDK lease to this exact base. It retains no APP component or image;
    /// the original H record must independently retain those through its actual lifetime.
    pub fn as_reference(&self) -> Reference { self.clone().into_reference() }

    /// The original SDK API receiver uses the same base of the actual paired Activity.
    /// This projection never returns an APP override or creates a second Framework base.
    /// # Safety
    /// reference is live and issued by this exact constructor or its factory-completed
    /// ActivityCallbackReference. A foreign pointer with matching operations is not valid.
    pub unsafe fn from_borrowed_activity_reference(reference: &Reference) -> Option<Self> {
        if let Some(base) = callbacks::paired_base(reference) { return Some(base); }
        if !reference.has_class(native_application_abi::ReferenceClass::ACTIVITY_BASE) { return None; }
        Arc::increment_strong_count(reference.as_ptr().cast::<ActivityBase>());
        Some(Self(Arc::from_raw(reference.as_ptr().cast::<ActivityBase>())))
    }

    /// Transfers this one strong base lease without a second allocation or a state copy.
    pub fn into_reference(self) -> Reference {
        unsafe { Reference::from_class_parts( Arc::into_raw(self.0).cast(),
            retain_activity_base, release_activity_base, native_application_abi::ReferenceClass::ACTIVITY_BASE) }
    }

    /// Same-platform adoption of the factory's original owned SDK lease, not an APP getter.
    /// Rejection returns the same reference to its original releasing owner.
    ///
    /// # Safety
    /// A matching reference must be a live, uniquely owned lease produced by the original
    /// Activity() completion below. Matching callback addresses are not a proof of arbitrary
    /// foreign pointer validity. Its Framework code remains resident through final release.
    pub unsafe fn from_owned_reference(reference: Reference) -> Result<Self, Reference> {
        if !reference.has_class(native_application_abi::ReferenceClass::ACTIVITY_BASE) {
            return Err(reference);
        }
        let reference = ManuallyDrop::new(reference);
        Ok(Self(Arc::from_raw(reference.as_ptr().cast::<ActivityBase>())))
    }

    /// The constructor's original ordinary Handler, not the main H or a derived handler.
    pub fn handler(&self) -> &Handler { &self.0.handler }

    /// The same default ThemeWrapper receives original attachBaseContext, including null.
    pub fn attach_base_context(&self, base: Option<Reference>) -> Result<(), CallbackFailure> {
        self.0.context.attach_base_context(base)
    }

    /// Activity.attach's original FragmentController.attachHost(null), with the real Context
    /// target-SDK producer. Failure preserves host assignment and its original CallbackFailure.
    pub fn attach_fragment_host(&self, target_sdk: impl FnOnce() -> Result<i32, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        self.0.fragments.attach_activity_host(target_sdk)
    }

    /// Borrowing never transfers an unrooted host/controller out of this Activity owner.
    pub fn fragments(&self) -> &FragmentController<ActivityHostCallbacks> { &self.0.fragments }

    /// Before attach, getActivityToken legitimately returns null. The real cold-launch
    /// attach writes mToken at its original point, after early Window callbacks; H's r.token
    /// is not a replacement writer. Embedded-parent delegation is not supplied by this
    /// ordinary launch-only projection and must remain paired with its original parent path.
    pub fn activity_token(&self) -> Option<binder::SpIBinder> {
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).token.clone()
    }
    /// Original inherited setter reads only resident attach/token fields and
    /// calls ActivityClient synchronously. In particular it never borrows the
    /// APP's MAIN component when invoked on UI_HELPER.
    pub fn set_requested_orientation(&self,orientation:i32)->Result<(),CallbackFailure>{
        let parent=self.0.attachment.lock().unwrap_or_else(std::sync::PoisonError::into_inner).parent.clone();
        if parent.is_some(){
            // Embedded Activity's virtual parent delegation is not the selected
            // ordinary Home attach. Do not silently use the child's token.
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "NativeBoundary: embedded Activity.setRequestedOrientation parent override is not paired")));
        }
        crate::native_activity_task_manager_framework::activity_client::ActivityClient::get_instance()
            .set_requested_orientation(self.activity_token().as_ref(),orientation)
    }

    /// Activity.getComponentName reads this Activity's original attach field. The
    /// immutable ComponentName value is not derived from the factory's class name.
    pub fn component_name(&self) -> Option<crate::native_intent::ComponentName> {
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).component.clone()
    }

    /// Same original nullable mIntent allocation; callers keep its ownership while
    /// synchronously reading action. This does not copy or replace the mutable Intent.
    pub fn launch_intent(&self) -> Option<Arc<Mutex<crate::native_intent::ParcelledIntent>>> {
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).intent.clone()
    }

    /// Original Activity.isChild reads its actual mParent, not the launch record's
    /// embedding flag or a Window/organizer guess.
    pub fn is_child(&self) -> bool {
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).parent.is_some()
    }

    /// Reads the attached Context's actual display; it does not substitute H's launch ID.
    pub fn display_id(&self) -> Result<i32, CallbackFailure> { self.0.context.display_id() }

    /// Activity.getLocalClassName uses the attached ComponentName, not the factory
    /// instance's type name. The selected Home inherits ContextWrapper.getPackageName.
    pub fn local_class_name(&self) -> Result<String, CallbackFailure> {
        let package = self.0.context.package_name()?;
        let component = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .component.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let class = component.class_name();
        Ok(class.strip_prefix(&package).and_then(|suffix| suffix.strip_prefix('.'))
            .unwrap_or(class).to_owned())
    }

    /// Original inherited ContextThemeWrapper.getResources, for an actual APP super call.
    /// The virtual caller is separately dispatched to that component's real override.
    pub fn resources(&self) -> Result<Option<native_system_resources_client::Resources>, CallbackFailure> {
        self.0.context.resources()
    }

    /// Reads the actual component's virtual getResources result and its current Impl. No
    /// H/last-reported/default configuration or inherited getter replaces an APP override.
    /// # Safety
    /// The original ActivityThread/configuration call is running on this component's owner.
    pub unsafe fn resources_configuration(&self) -> Result<Configuration, CallbackFailure> {
        let binding = self.0.callback.lock().unwrap_or_else(|error| error.into_inner())
            .clone().ok_or_else(|| CallbackFailure::new(callbacks::UnpairedActivityCallback))?;
        let resources = binding.retain()?.resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Same-platform Resources owner call only: the SDK client/APP never reads a Rust
        // Resources layout or links SystemResources' static owner into its own image.
        crate::native_system_resources::reference_configuration(resources.borrowed_handle())
            .map_err(resource_failure)
    }

    /// Snapshot of this Activity's original ContextThemeWrapper override, if supplied.
    pub fn override_configuration(&self) -> Option<Configuration> {
        self.0.context.override_configuration().map(|configuration| configuration.snapshot())
    }

    /// Reads the Configuration allocation committed by this Activity's actual attach.
    pub fn current_configuration(&self) -> Option<Configuration> {
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .current_configuration.as_ref().map(ConfigurationReference::snapshot)
    }

    /// The actual ActivityInfo.getRealConfigChanged computation remains in the PM-owned
    /// resolved value. Calling this at a pre-attach point preserves its true null failure.
    pub fn real_configuration_changes(&self) -> Result<u32, CallbackFailure> {
        let info = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .activity_info.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(info.real_config_changes() as u32)
    }

    /// Reads the original accumulated Activity.mConfigChangeFlags without clearing it.
    pub fn configuration_change_flags(&self) -> i32 {
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).config_change_flags
    }

    /// ActivityThread's destroy/configuration receiver ORs into the original field.
    /// The field guard ends here before any lifecycle or remote callback is entered.
    pub fn add_configuration_change_flags(&self, flags: i32) {
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .config_change_flags |= flags;
    }

    /// H's separate mFragments.noteStateNotSaved call. Activity.onStateNotSaved itself
    /// has an empty original superclass body and must still dispatch virtually first.
    pub fn note_fragment_state_not_saved(&self)->Result<(),CallbackFailure> { self.0.fragments.note_state_not_saved() }

    /// ActivityThread's original configuration receiver clears this field after moved-to-
    /// display and before deciding whether to report the configuration callback.
    pub fn clear_configuration_change_flags(&self) {
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).config_change_flags = 0;
    }

    /// AT's mCalled=false followed by mCurrentConfig=new Configuration(newConfig). This is
    /// deliberately a distinct copy, not the report object passed to the APP/ViewRoot: APP
    /// mutation of configToReport must not mutate this original last-delivered snapshot.
    pub fn begin_configuration_callback(&self, configuration: &Configuration) {
        self.0.called.store(false, Ordering::Relaxed);
        self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .current_configuration = Some(ConfigurationReference::copy_of(configuration));
    }

    /// Only an actual Framework super callback may set mCalled. This read neither invokes
    /// an APP override nor infers completion from the APP table's successful transport.
    pub fn configuration_callback_called(&self) -> bool {
        self.0.called.load(Ordering::Relaxed)
    }

    /// Original Fragment -> nullable Window -> field -> virtual APP ordering.
    /// # Safety
    /// Same Activity/PhoneWindow main owner and actual component/image lease.
    pub unsafe fn dispatch_multi_window_mode_changed(&self, mode: bool,
        configuration: &ConfigurationReference,
        callback: impl FnOnce() -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        self.0.fragments.dispatch_multi_window_mode_changed(mode, configuration)?;
        let window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone();
        if let Some(window) = window { window.borrow_on_owner().on_multi_window_mode_changed()?; }
        self.0.in_multi_window_mode.store(mode, Ordering::Relaxed);
        callback()
    }
    /// Original picture-in-picture dispatch; a failure does not undo preceding writes.
    /// # Safety
    /// Same owner and rooted component as dispatch_multi_window_mode_changed.
    pub unsafe fn dispatch_picture_in_picture_mode_changed(&self, mode: bool,
        configuration: &ConfigurationReference,
        callback: impl FnOnce() -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        self.0.fragments.dispatch_picture_in_picture_mode_changed(mode, configuration)?;
        let window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone();
        if let Some(window) = window { window.borrow_on_owner().on_picture_in_picture_mode_changed(mode)?; }
        self.0.in_picture_in_picture_mode.store(mode, Ordering::Relaxed);
        callback()
    }

    /// ActivityThread's original mCalled=false writer before a virtual lifecycle method.
    /// Only a real superclass method writes true, never a successful table return.
    pub fn clear_called(&self) { self.0.called.store(false, Ordering::Relaxed); }

    /// Reads that same original super-call field for ActivityThread's independent check.
    pub fn was_super_called(&self) -> bool { self.0.called.load(Ordering::Relaxed) }

    /// Original ActivityThread launch/resume assignment of mStartedActivity=false.
    /// This is not lifecycle started state or a substitute for onStart.
    pub fn clear_started_activity(&self) { self.0.started_activity.store(false, Ordering::Relaxed); }

    /// Original ActivityThread customIntent assignment after attach. It keeps that
    /// actual Intent allocation and retires the old reference outside the field guard.
    pub fn set_launch_intent(&self, intent: Arc<Mutex<crate::native_intent::ParcelledIntent>>) {
        let (previous, previous_sdk) = {
            let mut fields = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner());
            (fields.intent.replace(intent), fields.sdk_intent.take())
        };
        drop(previous);
        drop(previous_sdk);
    }

    /// Original Activity.getIntent: the attached mIntent, as the App-visible Intent object.
    /// It is created once from the attached value and keeps its identity across calls.
    pub fn sdk_intent(&self) -> Result<Option<native_application_abi::Reference>, CallbackFailure> {
        let (intent, cached) = {
            let fields = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner());
            (fields.intent.clone(), fields.sdk_intent.clone())
        };
        if cached.is_some() { return Ok(cached.map(native_application_abi::SharedReference::into_reference)); }
        let Some(intent) = intent else { return Ok(None); };
        let value = intent.lock().unwrap_or_else(|error| error.into_inner()).clone();
        let created = unsafe { native_application_abi::SharedReference::from_owned(
            crate::native_intent_sdk_owner::copy_delivered_intent(&value)?,
        ) };
        let mut fields = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner());
        // A concurrent first getter on another thread keeps the first published object.
        Ok(Some(fields.sdk_intent.get_or_insert(created).as_reference().clone()))
    }

    /// Reads original mStartedActivity, independently of lifecycle mStarted.
    pub fn started_activity(&self) -> bool { self.0.started_activity.load(Ordering::Relaxed) }

    /// ActivityThread's same original mDecor slot; PhoneWindow's decor is distinct.
    pub fn decor(&self) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure> {
        let decor = self.0.decor.lock().unwrap_or_else(|error| error.into_inner()).clone();
        decor.as_ref().map(crate::native_view::ViewBinding::rooted).transpose()
    }

    /// Reads Activity.mDecor, not PhoneWindow.getDecorView, then that same View's
    /// actual AttachInfo Root. The resident SDK projection does not create or attach a View.
    /// # Safety
    /// Same Activity/View owner, with the original Record/component/image rooted.
    pub unsafe fn decor_view_root(&self)
        -> Result<Option<crate::native_view_root_impl::ViewRootReference>, CallbackFailure> {
        let Some(decor) = self.decor()? else { return Ok(None); };
        decor.view().view_root()
    }

    /// Stores the actual Decor member, retiring the previous one outside the field lock.
    pub fn set_decor(&self, decor: Option<&crate::native_view::ViewReference>) {
        let decor = decor.map(crate::native_view::ViewReference::inward_binding);
        let old = std::mem::replace(&mut *self.0.decor.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner), decor);
        drop(old);
    }

    /// Original ActivityThread visibility update reads the same nullable Activity.mDecor.
    /// # Safety
    /// Called on this Activity/View owner with its actual component and image rooted;
    /// callback names that same component and remains live through the virtual View call.
    pub unsafe fn set_decor_visibility(&self, _callback: &ActivityCallbackReference,
        visibility: i32) -> Result<(), CallbackFailure> {
        if let Some(decor) = self.decor()? {
            decor.view().set_visibility(visibility)?;
        }
        Ok(())
    }

    /// Original visibility field, written only at its actual ActivityThread points.
    pub fn visible_from_server(&self) -> bool { self.0.visible_from_server.load(Ordering::Relaxed) }
    /// Assigns original mVisibleFromServer; this does not make a Window visible.
    pub fn set_visible_from_server(&self, visible: bool) {
        self.0.visible_from_server.store(visible, Ordering::Relaxed);
    }
    /// Original client visibility, initially true and later set by performCreate/API.
    pub fn visible_from_client(&self) -> bool { self.0.visible_from_client.load(Ordering::Relaxed) }
    /// Direct internal assignment, not public setVisible's Window side effects.
    pub fn set_visible_from_client(&self, visible: bool) {
        self.0.visible_from_client.store(visible, Ordering::Relaxed);
    }
    /// Reads whether the actual WindowManager addView already completed.
    pub fn window_added(&self) -> bool { self.0.window_added.load(Ordering::Relaxed) }

    /// Activity.dispatchEnterAnimationComplete, on the same attached component.
    /// Completion and the Instrumentation notification precede the virtual APP callback.
    /// Each subsequent getWindow/getDecorView is a fresh original virtual evaluation.
    /// # Safety
    /// The callback is this base's same component on its original main owner. Its complete
    /// component/code lease remains rooted through all Window/View callbacks.
    pub unsafe fn dispatch_enter_animation_complete(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> {
        self.0.enter_animation_complete.store(true, Ordering::Relaxed);
        let instrumentation = self.0.attachment.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).instrumentation.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        instrumentation.on_enter_animation_complete();
        callback.on_enter_animation_complete()?;
        if callback.get_window()?.is_none() { return Ok(()); }
        let condition_window = callback.get_window()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let condition_phone = crate::native_phone_window::PhoneWindow::binding_from_sdk_reference(
            condition_window.as_reference())?;
        let condition_root = condition_phone.clone_on_owner().reference()?;
        if condition_root.window().window().get_decor_view()?.is_none() { return Ok(()); }

        let window = callback.get_window()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let phone = crate::native_phone_window::PhoneWindow::binding_from_sdk_reference(
            window.as_reference())?;
        let root = phone.clone_on_owner().reference()?;
        let decor = root.window().window().get_decor_view()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        decor.with_read(|read| {
            let observer = decor.view().observer_in_read(read)?;
            observer.read()?.dispatch_on_enter_animation_complete()
        })
    }
    /// Original writer after real addView succeeds; never a readiness substitute.
    pub fn set_window_added(&self, added: bool) { self.0.window_added.store(added, Ordering::Relaxed); }

    /// Original makeVisible uses the same actual virtual manager/window and mDecor.
    /// The add succeeds before mWindowAdded is committed; setVisibility is last.
    /// # Safety
    /// The callback and this base are the same rooted component on its main owner.
    /// Getter output leases, including the complete Window/Record/image, stay live
    /// across the shared manager call and any returned owned failure.
    pub unsafe fn make_visible(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> {
        if !self.window_added() {
            let manager = callback.get_window_manager()?;
            let decor = self.decor()?;
            let window = callback.get_window()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let phone = crate::native_phone_window::PhoneWindow::binding_from_sdk_reference(window.as_reference())?;
            let window_root = phone.clone_on_owner().reference()?;
            let attributes = phone.borrow_on_owner().window().attributes_reference();
            let manager = manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let manager = crate::native_window_manager_impl::WindowManagerImpl::from_sdk_reference(manager.as_reference())?;
            let manager = manager.reference(window_root.activity_config_callback())?;
            manager.add_view(decor.as_ref(), &attributes)?;
            self.set_window_added(true);
        }
        let decor = self.decor()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        decor.view().set_visibility(0 /* VISIBLE */)
    }

    /// Original launch assignment, from the LaunchActivityItem's actual bubble value.
    pub fn set_launched_from_bubble(&self, launched: bool) {
        self.0.launched_from_bubble.store(launched, Ordering::Relaxed);
    }

    /// Actual Record options assignment before performCreate/Start takes the same slot.
    /// Replacing it does not clone another ActivityOptions or undo its earlier take.
    pub fn set_pending_options(&self, options: Option<crate::native_activity_options::ActivityOptionsReference>) {
        let old = std::mem::replace(&mut self.0.attachment.lock()
            .unwrap_or_else(|error| error.into_inner()).pending_options, options);
        drop(old);
    }

    /// Original Activity.dispatchMovedToDisplay: update this attached Context first, then
    /// the actual APP override synchronously. Failure preserves the already-changed Display.
    pub fn dispatch_moved_to_display(&self, display_id: i32,
        _configuration: &ConfigurationReference,
        callback: impl FnOnce() -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        self.0.context.update_display(display_id)?;
        callback()
    }

    /// Original Activity.finish() prefix/transaction/suffix, not a synthetic finished writer.
    /// # Safety
    /// Execute on the same paired Activity's original callback owner with its image rooted.
    pub unsafe fn finish(&self) -> Result<(), CallbackFailure> {
        let ready = native_system_properties::get_boolean(
            "ro.boot.native_core_diagnostic_ams_ready", false).unwrap_or(false);
        let core = native_system_properties::get_boolean(
            "ro.boot.native_core_diagnostic", false).unwrap_or(false);
        let observe = |phase: &str, detail: std::fmt::Arguments<'_>, failure: Option<&CallbackFailure>| {
            if !(ready || core) { return; }
            let ident = self.0.attachment.lock().unwrap_or_else(|e| e.into_inner()).ident;
            let error = failure.map(|failure| {
                let readout = crate::native_handler_runtime_owner::borrowed_failure_exception_readout(
                    failure.borrowed_native_handle());
                format!("CF readout_available={} unknown_host={} runtime_exception={} java_error={} dead_system={} thread_death={} class=UNKNOWN",
                    !readout.context.is_null(), readout.operations.unknown_host,
                    readout.operations.runtime_exception, readout.operations.java_error,
                    readout.operations.dead_system, readout.operations.thread_death)
            });
            crate::native_log_output::info_record(crate::native_log_output::MAIN, "NativeWindowDiag",
                &format!("DIAG client=Activity phase={phase} ident={ident} finished={} {detail} failure={} payload=REDACTED",
                    self.is_finished(), error.as_deref().unwrap_or("none")));
        };
        observe("finish.enter", format_args!(""), None);
        let result = (|| {
        let parent = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .parent.clone();
        if parent.is_some() {
            return Err(finish_unpaired("parent Activity.finishFromChild virtual receiver"));
        }
        let (result_code, result_data) = {
            let fields = self.0.monitor.lock().unwrap_or_else(|error| error.into_inner());
            (fields.result_code, fields.result_data.clone())
        };
        if result_data.is_some() {
            // A present original Intent must be projected/prepareToLeaveProcess before IPC.
            // The actual cold constructor has null resultData; no present value is erased.
            return Err(finish_unpaired("result Intent.prepareToLeaveProcess receiver"));
        }
        let token = self.activity_token();
        observe("ActivityClient.finishActivity.enter", format_args!("token_present={}", token.is_some()), None);
        let result = crate::native_activity_task_manager_framework::activity_client::ActivityClient::get_instance()
            .finish_activity(token.as_ref(), result_code, None, 0);
        observe("ActivityClient.finishActivity.return", format_args!("accepted={:?}", result.as_ref().ok()), result.as_ref().err());
        if result? {
            self.0.finished.store(true, Ordering::Relaxed);
        }
        let intent = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .intent.clone();
        self.autofill_controller().on_activity_finish(intent.as_ref())
        })();
        observe("finish.return", format_args!("ok={}", result.is_ok()), result.as_ref().err());
        result
    }
}

#[derive(Debug)]
struct FinishUnpaired(&'static str);
impl std::fmt::Display for FinishUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Native Activity has not paired the original {} receiver", self.0)
    }
}
impl std::error::Error for FinishUnpaired {}
fn finish_unpaired(method: &'static str) -> CallbackFailure {
    CallbackFailure::new(FinishUnpaired(method))
}

fn resource_failure(mut error: native_system_resources_client::ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

// These two resident callbacks are the owned return lease of the same real constructor;
// neither is an independently exported factory/getter or a foreign Activity callback.
// API: C:android.app.Activity#<init>()
unsafe extern "C" fn retain_activity_base(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ActivityBase>());
}

// API: C:android.app.Activity#<init>()
unsafe extern "C" fn release_activity_base(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<ActivityBase>()));
}

/// Original public Activity() at the APP's actual superclass construction point.
/// Null is success and initializes the owned superclass object and its same-object
/// constructor Context projection; a non-null return transfers the
/// original CallbackFailure and leaves the output uninitialized. H must not call this to
/// manufacture a substitute base after the actual APP component was constructed.
///
/// # Safety
/// output addresses one writable, uninitialized constructor-result slot. On failure it must not be
/// read or released. On success its one base lease is retained/released by these resident
/// operations; APP component destruction is a separate original main-H lifetime.
// API: C:android.app.Activity#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_activity_sdk_new(
    output: *mut crate::native_view::object_abi::ConstructorContext,
    source: *mut source_abi::Source) -> *mut c_void {
    match ActivityBaseReference::new() {
        Ok(activity) => {
            let projection = crate::native_view::constructor_context::projection(Arc::new(
                ActivityConstructorContext { activity: Arc::downgrade(&activity.0) }));
            let binding=activity.inward_source_metadata();
            // The Activity base uses resident Arc operations. The attached APP
            // component still releases its fields on its original Handler.
            let object = native_application_abi::SharedReference::from_owned(activity.into_reference());
            output.write(crate::native_view::constructor_context::from_projection(projection, object));
            source.write(binding);
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
impl ActivityBaseReference{
    pub(in crate::native_activity) fn inward_source_metadata(&self)->source_abi::Source{
        source_abi::Source{
            allocation_identity:Arc::as_ptr(&self.0) as usize,
            object: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_class_parts(
                Arc::into_raw(Arc::new(Arc::downgrade(&self.0))).cast(),
                retain_activity_source, release_activity_source, native_application_abi::ReferenceClass::ACTIVITY_SOURCE)) },
            root:root_activity_source,
            field_source: unsafe { native_application_abi::SharedReference::from_owned(
                crate::native_view::object_owner::component_field_source(Arc::new(
                    ActivityFieldBackedge { activity: Arc::downgrade(&self.0) }))) },
        }
    }
}

// This is the same Activity() allocation, not a ViewRoot or another Android
// object. Its callback pairing is installed by the original factory before
// onCreate; IDP registration can therefore precede setupViews without moving it.
struct ActivityFieldBackedge { activity: Weak<ActivityBase> }
impl crate::native_view::ComponentFieldSource for ActivityFieldBackedge {
    fn root_independent(&self)
        -> Result<Option<Reference>, CallbackFailure> {
        let base = self.activity.upgrade().map(ActivityBaseReference)
            .ok_or_else(|| CallbackFailure::new(InvalidActivityConstructorContext))?;
        let binding = base.0.callback.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(|| CallbackFailure::new(InvalidActivityConstructorContext))?;
        binding.retain()
            .map(|capability| Some(capability.as_reference()))
    }
}

// API: C:android.app.Activity#<init>()
unsafe extern "C" fn retain_activity_source(data:*const c_void){
    Arc::increment_strong_count(data.cast::<Weak<ActivityBase>>());
}
// API: C:android.app.Activity#<init>()
unsafe extern "C" fn release_activity_source(data:*const c_void){
    drop(Arc::from_raw(data.cast::<Weak<ActivityBase>>()));
}
// API: C:android.app.Activity#<init>()
unsafe extern "C" fn root_activity_source(data:*const c_void,required:bool,present:*mut bool,output:*mut Reference)->*mut c_void{
    let result=(||{
        let base=(*data.cast::<Weak<ActivityBase>>()).upgrade().map(ActivityBaseReference);
        let Some(base)=base else{
            if required{return Err(CallbackFailure::new(InvalidActivityConstructorContext));}
            present.write(false);return Ok(());
        };
        let capability=if required{base.paired_callback().map(Some)}else{(||{
            let binding=base.0.callback.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
                .ok_or_else(||CallbackFailure::new(crate::native_activity::callbacks::UnpairedActivityCallback))?;
            binding.try_retain()
        })()}?;
        present.write(capability.is_some());
        if let Some(capability)=capability{output.write(capability.as_reference());}
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

// Original Activity's Context virtual facet. The constructor result owns the base;
// this inward edge is weak, and does not retain the APP component/image inside itself.
struct ActivityConstructorContext { activity: std::sync::Weak<ActivityBase> }


impl crate::native_view::constructor_context::ConstructorContextSource for ActivityConstructorContext {
    fn project(&self, argument: &Reference)
        -> Result<crate::native_view::constructor_context::ConstructorArguments, CallbackFailure> {
        let expected = self.activity.upgrade().map(ActivityBaseReference)
            .ok_or_else(|| CallbackFailure::new(InvalidActivityConstructorContext))?;
        let actual = unsafe { ActivityBaseReference::from_borrowed_activity_reference(argument) }
            .filter(|actual| actual.same_instance(&expected))
            .ok_or_else(|| CallbackFailure::new(InvalidActivityConstructorContext))?;
        let callback = actual.paired_callback()?;
        let active_owner = callback.as_reference();
        // setOuterContext/attach already issued this exact ActivityWindowContext. No
        // ContextImpl substitution, resource/theme copying or current-Activity lookup.
        let context = actual.0.window_context.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(|| CallbackFailure::new(InvalidActivityConstructorContext))?;
        Ok(crate::native_view::constructor_context::ConstructorArguments { context, active_owner })
    }
}
#[derive(Debug)]
struct InvalidActivityConstructorContext;
impl std::fmt::Display for InvalidActivityConstructorContext {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("Activity constructor Context facet is not paired with its original attached component")
    }
}
impl std::error::Error for InvalidActivityConstructorContext {}

// Original Activity constructor Source.object decoder for a SAME Frame API
// adapter. It performs only pure weak metadata promotion, never an APP call.
unsafe fn physical_base_pin(input: &Reference) -> Result<Option<ActivityBaseReference>, native_application_abi::fields::PayloadCaptureStatus> {
    if !input.has_class(native_application_abi::ReferenceClass::ACTIVITY_SOURCE) { return Err(native_application_abi::fields::PayloadCaptureStatus::InvalidIssuer); }
    Ok((*input.as_ptr().cast::<Weak<ActivityBase>>()).upgrade().map(ActivityBaseReference))
}

pub(crate) fn callback_for_context_source(input: &Reference) -> Result<ActivityCallbackBinding, CallbackFailure> {
    // Context metadata supplies the existing inward source for this original Activity.
    let base = unsafe { physical_base_pin(input) }.ok().flatten()
        .ok_or_else(|| CallbackFailure::new(InvalidActivityConstructorContext))?;
    Ok(base.paired_callback()?.inward_binding())
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Canonical InputMethodManagerService instance fields and startup reconciliation.
//! Lifecycle publishes this same constructor allocation and calls its registrations below.
//! Unpaired conditional binding, package-mutation and interaction suffixes remain explicit.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::input_method::{AdditionalSubtypeMap, DiscoveryCollections, MethodMap, MyPackageMonitor,
    boundary, locale_matching, query_input_method_services_into, resource_failure, selection};
use crate::input_method::settings::InputMethodSettings;
use crate::input_method::binding_controller::InputMethodBindingController;
use crate::input_method::menu_controller::InputMethodMenuController;
use crate::input_method::switching::{HardwareKeyboardShortcutController, SwitchingController};
use crate::input_method::{additional_subtypes, device_configs::InputMethodDeviceConfigs,
    platform_compat::ImePlatformCompatUtils, settings_observer::SettingsObserver, tracker::ImeTracker};
use crate::input_method::{autofill_controller::AutofillSuggestionsController,
    handwriting_controller::HandwritingModeController,
    visibility::ImeVisibilityStateComputer, visibility_applier::DefaultImeVisibilityApplier};
use crate::input_method::client_state::{ClientState, Clients, InputMethodClientInvoker, SessionState, SessionReference, AccessibilitySessionMap};
#[cfg(target_os = "android")]
use native_framework::{native_context_impl, native_handler_runtime, native_input_method_info,
    native_input_method_subtype, native_input_method_subtype_handle, native_intent,
    native_locale_list_client, native_log_output, native_log_wtf, native_package_client,
    native_package_manager_internal_client,
    native_activity_thread_package_manager,
    native_input_manager_global, native_input_manager_global_client,
    native_system_resources_client, native_content_runtime, native_content_settings_client};
use native_context_impl::NativeApplicationContext;
use native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_input_method_info::InputMethodInfo;
use native_framework::native_input_method_info_context::InputMethodInfoContextMethods;
use native_input_method_subtype::InputMethodSubtype;
use native_input_method_subtype_handle::InputMethodSubtypeHandle;
use native_system_resources_client::Resources;
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
#[path = "startup.rs"] mod startup;
#[path = "focus.rs"] mod focus;
#[path = "initialize.rs"] mod initialize;
#[path = "sessions.rs"] mod sessions;
#[path = "cleanup.rs"] mod cleanup;
#[path = "start_input_history.rs"] mod start_input_history;
use start_input_history::{StartInputHistory, ImeTargetWindowMap};

const TAG: &str = "InputMethodManagerService";
const LOCAL_SERVICE: &str = "com.android.server.inputmethod.InputMethodManagerInternal";

/// IMMS delivers updates on its Handler, retaining the original Info allocations.
pub(crate) trait InputMethodListListener: Send + Sync {
    fn on_input_method_list_updated(&self, methods: &[Arc<InputMethodInfo>], user: i32)
        -> Result<(), CallbackFailure>;
}

fn input_failure(error: native_input_manager_global_client::Error) -> CallbackFailure {
    use native_input_manager_global_client::Error;
    match error {
        Error::Binder(status) => native_binder_failure_sdk::status_to_callback_failure(status),
        Error::NullGlobal => native_throwable_sdk::null_pointer_message(None),
        Error::MissingLooper => native_throwable_sdk::runtime_exception_message(Some(
            &"Can't create handler inside thread that has not called Looper.prepare()"
                .to_utf16_vec())),
        error => CallbackFailure::new(error),
    }
}

fn is_stylus_device(device: &native_input_manager_global_client::InputDevice) -> bool {
    // The complete InputDevice allocation and its original sources belong to the Global's
    // same value owner. This platform call borrows its existing live SDK lease only.
    let sources = unsafe { native_input_manager_global::device_sources_for_platform(
        device.borrowed_owner_handle()) };
    (sources & 0x4002) == 0x4002 || (sources & 0xc002) == 0xc002
}

struct StylusListener {
    service: Arc<InputMethodManagerService>,
    manager: native_context_impl::NativeContextInputManager,
}
impl native_input_manager_global_client::InputDeviceListener for StylusListener {
    fn on_input_device_added(&self, id: i32) -> Result<(), CallbackFailure> {
        if let Some(device) = self.manager.input_device(id).map_err(input_failure)? {
            if is_stylus_device(&device) {
                let _monitor = IMF_LOCK.lock();
                self.service.add_stylus_device_id_locked(id)?;
            }
        }
        Ok(())
    }
    fn on_input_device_changed(&self, id: i32) -> Result<(), CallbackFailure> {
        let Some(device) = self.manager.input_device(id).map_err(input_failure)? else { return Ok(()); };
        let stylus = is_stylus_device(&device);
        let _monitor = IMF_LOCK.lock();
        if stylus { self.service.add_stylus_device_id_locked(id) }
        else { self.service.remove_stylus_device_id_locked(id) }
    }
    fn on_input_device_removed(&self, id: i32) -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        self.service.remove_stylus_device_id_locked(id)
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|error| error.into_inner())
}

// One original ImfLock.class monitor. The guard serializes all original *Locked operations;
// it is reentrant like the Java monitor. Individual field guards are always shorter and
// never survive a provider/XML call, Binder transaction, listener, or foreign final release.
pub(super) static IMF_LOCK: parking_lot::ReentrantMutex<()> = parking_lot::ReentrantMutex::new(());

enum Message {
    HardKeyboardSwitchChanged(bool),
    UnlockUser(i32),
    InputMethodListUpdated(i32, Vec<Arc<InputMethodInfo>>),
    NotifyImeUid(i32),
    ResetHandwriting,
    RemoveHandwritingWindow,
    RemoveImeSurface,
    RemoveImeSurfaceFromWindow(Option<binder::SpIBinder>),
    UpdateImeWindowStatus(bool),
    SetInteractive(bool),
}
struct PendingMessage { message: Message, service: Arc<InputMethodManagerService> }
struct Dispatcher;
impl TypedEventDispatcher<PendingMessage> for Dispatcher {
    fn dispatch(&self, _: PendingMessage) {
        unreachable!("IMMS uses the original Handler failure-returning dispatch path")
    }
    fn try_dispatch(&self, pending: PendingMessage) -> Result<(), CallbackFailure> {
        // The queue's actual payload retains the same service until dispatch/drop returns;
        // the member Handler has no strong callback→service ring when its queue is empty.
        let service = pending.service;
        match pending.message {
            Message::HardKeyboardSwitchChanged(available) => {
                service.menu.get().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
                    .handle_hard_keyboard_status_change(available)?;
                let _monitor = IMF_LOCK.lock();
                service.send_on_nav_button_flags_changed_locked()
            },
            Message::UnlockUser(user) => service.on_unlock_user(user),
            Message::NotifyImeUid(uid) => service.notify_ime_uid_to_audio_service_on_handler(uid),
            Message::RemoveImeSurfaceFromWindow(window) =>
                service.remove_ime_surface_from_window_on_handler(window.as_ref()),
            Message::RemoveImeSurface => service.remove_ime_surface_on_handler(),
            Message::SetInteractive(interactive) => service.handle_set_interactive(interactive),
            Message::UpdateImeWindowStatus(disable_icon) => {
                let _monitor = IMF_LOCK.lock();
                if disable_icon {
                    let back = lock(&service.fields).back_disposition;
                    service.update_system_ui_with_visibility_locked(0, back)
                } else {
                    service.update_system_ui_locked()
                }
            },
            Message::InputMethodListUpdated(user, methods) => {
                // CopyOnWriteArrayList.forEach reads one actual immutable array. A listener
                // may register another listener without changing this in-progress traversal.
                let listeners = lock(&service.input_method_list_listeners).clone();
                for listener in listeners.iter() {
                    listener.on_input_method_list_updated(&methods, user)?;
                }
                Ok(())
            },
            Message::ResetHandwriting => {
                let _monitor = IMF_LOCK.lock();
                if service.binding()?.supports_stylus_handwriting()
                    && service.binding()?.current_method().is_some()
                    && lock(&service.fields).stylus_ids.as_ref().map_or(false, |ids| !ids.is_empty()) {
                    native_log_output::debug(native_log_output::SYSTEM, TAG, "Initializing Handwriting Spy");
                    Err(boundary("HandwritingModeController non-null initializeHandwritingSpy is not yet paired"))
                } else {
                    service.handwriting()?.reset()
                }
            },
            Message::RemoveHandwritingWindow => {
                let _monitor = IMF_LOCK.lock();
                if service.binding()?.current_method().is_some() {
                    Err(boundary("IInputMethodInvoker.removeStylusHandwritingWindow is not yet paired"))
                } else { Ok(()) }
            },
        }
    }
}

pub(super) struct Fields {
    system_ready: bool,
    method_map_update_count: i32,
    current_subtype: Option<Arc<InputMethodSubtype>>,
    last_system_locales: Option<native_locale_list_client::LocaleList>,
    // Original retained member/initial state; its subsequent consumer remains unpaired.
    #[allow(dead_code)]
    last_switch_user_id: i32,
    show_ongoing_ime_switcher_for_phones: bool,
    prevent_ime_startup_unless_text_editor: bool,
    non_preemptible_input_methods: Option<Vec<Option<String>>>,
    stylus_ids: Option<Vec<i32>>,
    in_fullscreen_mode: bool,
    bound_to_method: bool,
    bound_to_accessibility: bool,
    current_perceptible: bool,
    interactive: bool,
    focused_window_soft_input_mode: i32,
    focused_window_editor: Option<Arc<native_framework::native_editor_info::EditorInfo>>,
    current_editor: Option<Arc<native_framework::native_editor_info::EditorInfo>>,
    current_input_connection: Option<binder::SpIBinder>,
    current_accessibility_connection: Option<binder::SpIBinder>,
    current_ime_dispatcher: Option<Arc<native_framework::ImeOnBackInvokedDispatcher>>,
    current_virtual_display_matrix: Option<native_framework::native_application_abi::SharedReference>,
    user_switch_task: Option<i32>,
    pub(super) display_to_show_ime: i32,
    pub(super) current_token_display: i32,
    pub(super) last_ime_target_window: Option<binder::SpIBinder>,
    current_stats_token: Option<Arc<native_framework::native_ime_tracker_token::Token>>,
    ime_window_visibility: i32,
    back_disposition: i32,
    current_host_input_token: Option<binder::SpIBinder>,
    virtual_display_to_parent: Vec<(i32, native_framework::native_application_abi::SharedReference)>,
    virtual_device_manager: Option<Arc<native_framework::native_local_services::LocalService>>,
}

/// Same original service allocation. Settings retains this exact MethodMap; queries commit
/// into these lists one item at a time, not into a new discovery snapshot/cache.
pub struct InputMethodManagerService {
    pub(super) context: NativeApplicationContext,
    // Original IInputMethodManager.Stub superclass mEnforcer, from the same
    // SystemServer SystemContext supplied by this original Lifecycle provider.
    permission_enforcer: native_context_impl::NativeContextPermissionEnforcer,
    // Same ActivityThread already retained by the original ContextImpl. This
    // explicit facet follows the existing SystemServer Context composition.
    pub(super) activity_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
    resources: Option<Resources>,
    _thread: crate::native_service_thread::ServiceThread,
    _tracker: ImeTracker,
    settings_observer: SettingsObserver,
    activity_manager: Option<ActivityManagerInternal>,
    _platform_compat: ImePlatformCompatUtils,
    pub(super) _device_configs: InputMethodDeviceConfigs,
    _display_manager: Option<crate::display_service::local_service::DisplayManagerInternal>,
    user_manager: Option<native_user_manager_internal_client::UserManagerInternal>,
    slot_ime: String,
    pub(super) method_map: Arc<Mutex<MethodMap>>,
    method_list: Mutex<Vec<Arc<InputMethodInfo>>>,
    additional_subtypes: Mutex<Arc<AdditionalSubtypeMap>>,
    package_monitor: Mutex<MyPackageMonitor>,
    pub(super) fields: Mutex<Fields>,
    status_bar: Mutex<Option<crate::native_statusbar::internal::StatusBarManagerInternal>>,
    ime_nav_future: Mutex<Option<Arc<crate::native_system_service::SystemServerInitFuture>>>,
    ime_nav_resource: Mutex<Option<Arc<crate::input_method::overlay_boolean::OverlayBoolean>>>,
    audio_manager_internal: Mutex<Option<Arc<native_framework::native_local_services::LocalService>>>,
    clients: Mutex<Clients>,
    current_client: Mutex<Option<Arc<ClientState>>>,
    focused_window_client: Mutex<Option<Arc<ClientState>>>,
    pub(super) current_focused_window: Mutex<Option<binder::SpIBinder>>,
    enabled_session: Mutex<Option<SessionReference>>,
    enabled_accessibility_sessions: Mutex<AccessibilitySessionMap>,
    start_input_history: StartInputHistory,
    ime_target_window_map: ImeTargetWindowMap,
    pub(super) settings: Arc<InputMethodSettings>,
    binding: OnceCell<InputMethodBindingController>,
    menu: OnceCell<InputMethodMenuController>,
    autofill: OnceCell<AutofillSuggestionsController>,
    visibility: OnceCell<Arc<ImeVisibilityStateComputer>>,
    visibility_applier: OnceCell<DefaultImeVisibilityApplier>,
    handwriting: OnceCell<HandwritingModeController>,
    pub(super) switching: Arc<SwitchingController>,
    hardware_shortcuts: HardwareKeyboardShortcutController,
    input_manager: Option<crate::native_input_configuration::InputManagerInternal>,
    pub(super) package_manager: Option<Arc<native_package_manager_internal_client::PackageManagerInternal>>,
    pub(super) window_manager: Option<crate::window_manager::window_manager_local_service::WindowManagerInternalBinding>,
    // Created once on the original ServiceThread, before any of the controller constructors.
    handler: TypedHandler<PendingMessage>,
    self_binding: Weak<InputMethodManagerService>,
    input_method_list_listeners: Mutex<Arc<Vec<Arc<dyn InputMethodListListener>>>>,
}

impl DiscoveryCollections for &InputMethodManagerService {
    fn clear(&mut self) {
        let previous = std::mem::take(&mut *lock(&self.method_list));
        drop(previous);
        let previous = lock(&self.method_map).take_entries();
        drop(previous);
    }
    fn reserve(&mut self, count: usize) {
        {
            let mut list = lock(&self.method_list);
            if list.capacity() < count { let length = list.len(); list.reserve(count - length); }
        }
        lock(&self.method_map).ensure_capacity(count);
    }
    fn parse(&self, context: &NativeApplicationContext,
        service: Arc<native_package_client::ServiceResolveInfo>, id: &str)
        -> Result<Arc<InputMethodInfo>, CallbackFailure> {
        // Read the additional-subtype map at each original new InputMethodInfo call point.
        // This immutable allocation lease keeps the same objects alive while XML is read;
        // no field Mutex, copied subtype values or whole-query snapshot enters the callee.
        let additional = lock(&self.additional_subtypes).clone();
        InputMethodInfo::new(context, service, additional.get(id).as_deref().map(Vec::as_slice))
    }
    fn add(&mut self, info: Arc<InputMethodInfo>) {
        lock(&self.method_list).push(info.clone());
        lock(&self.method_map).put(info.id().to_owned(), info);
    }
}

impl InputMethodManagerService {
    /// Canonical production constructor, in the original Java1697 order. The same instance
    /// escapes through the real constructor registrations and subsequent Lifecycle publish.
    pub fn new(context: NativeApplicationContext,
        device_config: &native_device_config_system_server::SystemServerDeviceConfig,
        activity_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>)
        -> Result<Arc<Self>, CallbackFailure> {
        let permission_enforcer = context.permission_enforcer()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        // Original field initializers, shared by Settings and every later controller.
        let method_map = Arc::new(Mutex::new(MethodMap::default()));
        let package_monitor = MyPackageMonitor::default();
        let hardware_shortcuts = HardwareKeyboardShortcutController::default();
        let ime_target_window_map = ImeTargetWindowMap::default();
        let start_input_history = StartInputHistory::new()?;
        let resources = context.context_resources().map_err(resource_failure)?;
        let thread = crate::native_service_thread::ServiceThread::start("android.imms",
            native_handler_runtime::THREAD_PRIORITY_FOREGROUND, true)
            .map_err(native_handler_runtime::callback_failure_from_io)?;
        // Handler.createAsync runs on this ServiceThread's same queue. Dispatcher owns no
        // service; each actual queued PendingMessage owns the original service allocation.
        let handler = thread.create_handler(true);
        let typed_handler = handler.typed(Arc::new(Dispatcher));
        let tracker = ImeTracker::new()?;
        let settings_observer = SettingsObserver::new(&handler);
        let window_manager = crate::window_manager::window_manager_local_service::WindowManagerInternal::get()
            .map(crate::window_manager::window_manager_local_service::WindowManagerInternal::into_binding);
        let activity_manager = ActivityManagerInternal::get();
        let package_manager = native_package_manager_internal_client::PackageManagerInternal::get().map(Arc::new);
        let input_manager = crate::native_input_configuration::get_input_manager_internal();
        let platform_compat = ImePlatformCompatUtils::new()?;
        let device_configs = InputMethodDeviceConfigs::new(device_config, || {
            let application = native_activity_thread_package_manager::current_application_lease()
                .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
            application.main_executor()
        })?;
        let display_manager = crate::display_service::local_service::DisplayManagerInternal::get();
        let user_manager = native_user_manager_internal_client::UserManagerInternal::get();
        let slot_ime = context.context_string_classified(r::STATUS_BAR_IME).map_err(resource_failure)?;
        let user = activity_manager.as_ref()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?.current_user_id();
        let settings = Arc::new(InputMethodSettings::new(&context, method_map.clone(), user, true)?);
        let profiles = user_manager.as_ref()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
            .get_profile_ids(user, false).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        settings.set_current_profile_ids(profiles);
        let mut additional = AdditionalSubtypeMap::new();
        additional_subtypes::load(&mut additional, user)?;
        let switching = Arc::new(SwitchingController::new(settings.clone(), &context)?);
        hardware_shortcuts.reset(&settings)?;

        // No service escaped the preceding prefix. Its original same-instance fields now
        // become the one Arc observed by all later controllers/listeners/publication.
        let service = Arc::new_cyclic(|binding| Self {
            context, permission_enforcer, activity_thread, resources, _thread: thread, _tracker: tracker, settings_observer,
            activity_manager, _platform_compat: platform_compat, _device_configs: device_configs,
            _display_manager: display_manager, user_manager, slot_ime,
            method_map, method_list: Mutex::new(Vec::new()),
            additional_subtypes: Mutex::new(Arc::new(additional)),
            package_monitor: Mutex::new(package_monitor),
            status_bar: Mutex::new(None), ime_nav_future: Mutex::new(None),
            ime_nav_resource: Mutex::new(None),
            audio_manager_internal: Mutex::new(None),
            clients: Mutex::new(Clients::default()),
            current_client: Mutex::new(None), focused_window_client: Mutex::new(None),
            current_focused_window: Mutex::new(None), enabled_session: Mutex::new(None),
            enabled_accessibility_sessions: Mutex::new(Arc::new(Mutex::new(Vec::new()))),
            start_input_history, ime_target_window_map,
            fields: Mutex::new(Fields { system_ready: false, method_map_update_count: 0,
                current_subtype: None, last_system_locales: None, last_switch_user_id: user,
                show_ongoing_ime_switcher_for_phones: false,
                prevent_ime_startup_unless_text_editor: false, non_preemptible_input_methods: None,
                stylus_ids: None, in_fullscreen_mode: false,
                bound_to_method: false, bound_to_accessibility: false, current_perceptible: false,
                interactive: true, focused_window_soft_input_mode: 0,
                focused_window_editor: None, current_editor: None,
                current_input_connection: None, current_accessibility_connection: None,
                current_ime_dispatcher: None, current_virtual_display_matrix: None,
                user_switch_task: None, display_to_show_ime: -1, current_token_display: -1,
                last_ime_target_window: None, current_stats_token: None,
                ime_window_visibility: 0, back_disposition: 0, current_host_input_token: None,
                virtual_display_to_parent: Vec::new(), virtual_device_manager: None }),
            settings, binding: OnceCell::new(), menu: OnceCell::new(),
            autofill: OnceCell::new(), visibility: OnceCell::new(),
            visibility_applier: OnceCell::new(), handwriting: OnceCell::new(), switching,
            hardware_shortcuts, input_manager, package_manager, window_manager,
            handler: typed_handler, self_binding: binding.clone(),
            input_method_list_listeners: Mutex::new(Arc::new(Vec::new())),
        });
        let menu = InputMethodMenuController::new(&service);
        assert!(service.menu.set(menu).is_ok(), "one original menu constructor");
        let binding = InputMethodBindingController::new(&service);
        assert!(service.binding.set(binding).is_ok(), "one original binding constructor");
        assert!(service.autofill.set(AutofillSuggestionsController::new(&service)).is_ok(),
            "one original Autofill constructor");
        let visibility = ImeVisibilityStateComputer::new(&service)?;
        assert!(service.visibility.set(visibility).is_ok(), "one original visibility constructor");
        assert!(service.visibility_applier.set(DefaultImeVisibilityApplier::new(&service)).is_ok(),
            "one original visibility-applier constructor");
        let prevent = service.resources()?.boolean(r::CONFIG_PREVENT_IME_STARTUP_UNLESS_TEXT_EDITOR)
            .map_err(resource_failure)?;
        lock(&service.fields).prevent_ime_startup_unless_text_editor = prevent;
        let non_preemptible = service.resources()?.string_array_classified(r::CONFIG_NON_PREEMPTIBLE_INPUT_METHODS)
            .map_err(resource_failure)?;
        lock(&service.fields).non_preemptible_input_methods = Some(non_preemptible);
        let handwriting = HandwritingModeController::new(service._thread.queue(), &service);
        assert!(service.handwriting.set(handwriting).is_ok(), "one original handwriting constructor");

        service.register_device_listener_and_check_stylus_support()?;
        Ok(service)
    }

    pub(super) fn binding(&self) -> Result<&InputMethodBindingController, CallbackFailure> {
        self.binding.get().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))
    }
    fn handwriting(&self) -> Result<&HandwritingModeController, CallbackFailure> {
        self.handwriting.get().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))
    }

    pub(super) fn reset_system_ui_locked(&self) -> Result<(), CallbackFailure> {
        lock(&self.fields).ime_window_visibility = 0;
        lock(&self.fields).back_disposition = 0;
        self.update_system_ui_locked()?;
        lock(&self.fields).current_token_display = -1;
        let retired = lock(&self.fields).current_host_input_token.take();
        drop(retired);
        Ok(())
    }

    pub(super) fn schedule_reset_stylus_handwriting(&self) -> Result<(), CallbackFailure> {
        self.send(Message::ResetHandwriting, 1090)
    }

    pub(super) fn invalidate_autofill_session_locked(&self) -> Result<(), CallbackFailure> {
        self.autofill.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.invalidate_session()
    }

    fn register_device_listener_and_check_stylus_support(self: &Arc<Self>)
        -> Result<(), CallbackFailure> {
        let manager = self.context.input_manager().map_err(input_failure)?;
        let mut stylus_ids = Vec::new();
        for id in manager.input_device_ids().map_err(input_failure)? {
            // Original enabled query precedes even the lazy InputDevice cache lookup.
            if !manager.is_input_device_enabled(id).map_err(input_failure)? { continue; }
            if let Some(device) = manager.input_device(id).map_err(input_failure)? {
                if is_stylus_device(&device) { stylus_ids.push(id); }
            }
        }
        if !stylus_ids.is_empty() {
            let _monitor = IMF_LOCK.lock();
            lock(&self.fields).stylus_ids = Some(stylus_ids);
        }
        // The Global's actual registered delegate is the escaping root for the original
        // anonymous listener and its same IMMS/manager. No inward member owns this callback;
        // queued delegate messages retain it through callback and final release return.
        manager.register_input_device_listener(Arc::new(StylusListener {
            service: self.clone(), manager: manager.clone(),
        }), Some(self.handler.handler())).map_err(input_failure)
    }

    fn add_stylus_device_id_locked(&self, id: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = lock(&self.fields);
            match &mut fields.stylus_ids {
                None => fields.stylus_ids = Some(Vec::new()),
                Some(ids) if ids.contains(&id) => return Ok(()),
                Some(_) => {},
            }
        }
        native_log_output::debug(native_log_output::SYSTEM, TAG,
            &format!("New Stylus deviceId{id} added."));
        lock(&self.fields).stylus_ids.as_mut().expect("original initialized IntArray").push(id);
        if self.handwriting()?.current_request_id().is_none()
            && self.binding()?.supports_stylus_handwriting() {
            self.send(Message::ResetHandwriting, 1090)?;
        }
        Ok(())
    }

    fn remove_stylus_device_id_locked(&self, id: i32) -> Result<(), CallbackFailure> {
        let removed = {
            let mut fields = lock(&self.fields);
            let Some(ids) = fields.stylus_ids.as_mut() else { return Ok(()); };
            if ids.is_empty() { return Ok(()); }
            match ids.iter().position(|candidate| *candidate == id) {
                Some(index) => { ids.remove(index); true },
                None => false,
            }
        };
        if removed {
            native_log_output::debug(native_log_output::SYSTEM, TAG,
                &format!("Stylus deviceId: {id} removed."));
        }
        if lock(&self.fields).stylus_ids.as_ref().expect("original non-null IntArray").is_empty() {
            self.handwriting()?.reset()?;
            self.send(Message::RemoveHandwritingWindow, 1120)?;
        }
        Ok(())
    }
    pub(super) fn on_apply_ime_visibility_from_computer(&self,
        token: Option<&binder::SpIBinder>) -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        self.visibility_applier.get()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?.hide_explicit(token)
    }
    pub(super) fn resources(&self) -> Result<&Resources, CallbackFailure> {
        self.resources.as_ref().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))
    }

    /// Original CopyOnWriteArrayList.addIfAbsent registration of this same listener.
    pub(crate) fn register_input_method_list_listener(&self, listener: Arc<dyn InputMethodListListener>) {
        let previous = {
            let mut array = lock(&self.input_method_list_listeners);
            if array.iter().any(|entry| std::ptr::eq(Arc::as_ptr(entry).cast::<()>(),
                Arc::as_ptr(&listener).cast::<()>())) { return; }
            let mut next = array.as_ref().clone();
            next.push(listener);
            std::mem::replace(&mut *array, Arc::new(next))
        };
        drop(previous);
    }

    /// Lifecycle.onStart's first original publication. The registry holds this exact IMMS
    /// allocation; the service does not retain a facade/root pointing back to this entry.
    pub(super) fn publish_local_service(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if native_framework::native_local_services::add_typed_service(LOCAL_SERVICE, self.clone()) != 0 {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Overriding service registration".to_utf16_vec(),
            )));
        }
        Ok(())
    }

    pub(crate) fn get_local_service() -> Option<Arc<Self>> {
        native_framework::native_local_services::get_typed_service(LOCAL_SERVICE)
            .map(|owner| owner.downcast::<Self>().expect("InputMethodManagerInternal provider type"))
    }

    pub(crate) fn post_remove_ime_surface(&self) -> Result<(), CallbackFailure> {
        self.send(Message::RemoveImeSurface, 1060)
    }

    pub(crate) fn update_ime_window_status(&self, disable_icon: bool) -> Result<(), CallbackFailure> {
        self.send(Message::UpdateImeWindowStatus(disable_icon), 1070)
    }

    pub(crate) fn set_interactive(&self, interactive: bool) -> Result<(), CallbackFailure> {
        self.send(Message::SetInteractive(interactive), 3030)
    }

    /// Original IInputMethodManager.addClient; capture caller before ImfLock/linkToDeath.
    /// There is deliberately no early display-access check or calling-identity clearance.
    pub(super) fn add_client(self: &Arc<Self>, mut client: Option<binder::SpIBinder>,
        fallback: Option<binder::SpIBinder>, display: i32) -> Result<(), CallbackFailure> {
        let uid = native_framework::native_binder_process::calling_uid() as i32;
        let pid = native_framework::native_binder_process::calling_pid();
        let _monitor = IMF_LOCK.lock();
        if lock(&self.clients).values().any(|state|
            state.uid == uid && state.pid == pid && state.display == display) {
            return Err(native_throwable_sdk::security_message(Some(
                &format!("uid={uid}/pid={pid}/displayId={display} is already registered.")
                    .to_utf16_vec())));
        }
        // Original nullable AIDL client is dereferenced at linkToDeath, after that scan.
        let client = client.as_mut().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        let binding = Arc::downgrade(self);
        let client_binding = client.downgrade();
        let death = native_framework::native_binder_death::BinderDeathRecipient::new_fallible(move |_| {
            // The member edge is weak to avoid BinderProxy→recipient→client/IMMS cycles.
            // A real obituary promotes both actual allocations for the entire remove call.
            let Some(service) = binding.upgrade() else { return Ok(()); };
            let Some(client) = client_binding.promote() else { return Ok(()); };
            service.remove_client(&client)
        });
        death.link(client).map_err(|error| {
            let original = native_binder_failure_sdk::status_to_callback_failure(
                error.original_link_exception_status());
            if error.is_remote_failure() {
                match native_throwable_sdk::retained_cause(&original) {
                    Some(cause) => native_throwable_sdk::illegal_state_cause(cause),
                    None => original,
                }
            } else { original }
        })?;
        let target = native_framework::native_input_method_client_interface::from_binder(client.clone())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let invoker = InputMethodClientInvoker::new(target, self.handler.handler());
        // ClientState's InputBinding(null, fallback.asBinder(), uid, pid) dereferences
        // fallback only after the successful death registration and invoker construction.
        let fallback = fallback.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        let state = ClientState::new(invoker, fallback, uid, pid, display, death);
        let previous = lock(&self.clients).put(client.clone(), state);
        drop(previous);
        Ok(())
    }

    fn remove_client(&self, client: &binder::SpIBinder) -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        let Some(state) = lock(&self.clients).remove(client) else { return Ok(()); };
        let _ = state.death.unlink(client).map_err(|error|
            native_binder_failure_sdk::status_to_callback_failure(error.unlink_exception_status()))?;
        self.clear_client_session_locked(&state)?;
        self.clear_client_accessibility_sessions_locked(&state)?;
        let virtual_display_count = lock(&self.fields).virtual_display_to_parent.len();
        if virtual_display_count != 0 {
            return Err(boundary("IMMS VirtualDisplayInfo parent-client projection is not yet paired"));
        }
        let is_current = lock(&self.current_client).as_ref()
            .map_or(false, |current| Arc::ptr_eq(current, &state));
        if is_current {
            let window = lock(&self.current_focused_window).clone();
            self.hide_current_input_locked(window.as_ref(), 0, 22)?;
            let bound = lock(&self.fields).bound_to_method;
            if bound {
                // Original commit precedes getCurMethod/unbindInput. A failed
                // real method call must not restore the previous bound state.
                lock(&self.fields).bound_to_method = false;
                if let Some(method) = self.binding()?.current_method() {
                    method.unbind_input()?;
                    crate::native_accessibility_manager_internal::get().unbind_input()?;
                }
            }
            // Same original unconditional write AFTER the method/a11y calls.
            lock(&self.fields).bound_to_accessibility = false;
            let retired = lock(&self.current_client).take(); drop(retired);
            let retired = lock(&self.fields).current_virtual_display_matrix.take(); drop(retired);
        }
        let is_focused = lock(&self.focused_window_client).as_ref()
            .map_or(false, |current| Arc::ptr_eq(current, &state));
        if is_focused {
            let retired = lock(&self.focused_window_client).take(); drop(retired);
            let retired = lock(&self.fields).focused_window_editor.take(); drop(retired);
        }
        Ok(())
    }


    /// Original public getInputMethodList: permission, ImfLock, live resolveUserId,
    /// caller UID, then clear/restore enclosing both discovery and visibility.
    pub(super) fn input_method_list(&self, user: i32, direct_boot: i32)
        -> Result<Vec<Arc<InputMethodInfo>>, CallbackFailure> {
        self.enforce_query_user(user)?;
        let _monitor = IMF_LOCK.lock();
        let users = self.resolve_query_user(user)?;
        if users.len() != 1 { return Ok(Vec::new()); }
        let caller = native_framework::native_binder_process::calling_uid() as i32;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        self.input_method_list_locked(users[0], direct_boot, caller)
    }

    /// Same public enabled-list boundary; LocalService remains SYSTEM_UID separately.
    pub(super) fn enabled_input_method_list(&self, user: i32)
        -> Result<Vec<Arc<InputMethodInfo>>, CallbackFailure> {
        self.enforce_query_user(user)?;
        let _monitor = IMF_LOCK.lock();
        let users = self.resolve_query_user(user)?;
        if users.len() != 1 { return Ok(Vec::new()); }
        let caller = native_framework::native_binder_process::calling_uid() as i32;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        self.enabled_input_method_list_locked(users[0], caller)
    }

    fn enforce_query_user(&self, user: i32) -> Result<(), CallbackFailure> {
        if (native_framework::native_binder_process::calling_uid() / 100_000) as i32 != user {
            self.context.enforce_calling_or_self_permission(
                "android.permission.INTERACT_ACROSS_USERS_FULL", None)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        }
        Ok(())
    }

    fn resolve_query_user(&self, user: i32) -> Result<Vec<i32>, CallbackFailure> {
        // InputMethodUtils.resolveUserId reads LocalServices at this exact call,
        // even for CURRENT/unsupported pseudo users which never dereference it.
        let manager = native_user_manager_internal_client::UserManagerInternal::get();
        match user {
            -1 => manager.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
                .user_ids().map(|users| users.into_iter().map(|user| user as i32).collect())
                .map_err(native_binder_failure_sdk::status_to_callback_failure),
            -2 => Ok(vec![self.settings.current_user_id()]),
            user if user < 0 => Ok(Vec::new()),
            user => Ok(if manager.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
                .exists(user).map_err(native_binder_failure_sdk::status_to_callback_failure)?
                { vec![user] } else { Vec::new() }),
        }
    }

    fn input_method_list_locked(&self, user: i32, direct_boot: i32, caller: i32)
        -> Result<Vec<Arc<InputMethodInfo>>, CallbackFailure> {
        let methods;
        let settings;
        if user == self.settings.current_user_id() && direct_boot == 0 {
            methods = lock(&self.method_list).clone();
            settings = self.settings.clone();
        } else {
            let mut map = MethodMap::default();
            let mut list = Vec::new();
            let mut additional = AdditionalSubtypeMap::new();
            additional_subtypes::load(&mut additional, user)?;
            let enabled = self.settings.enabled_input_method_names()?;
            crate::input_method::query_input_method_services_internal(&self.context, user, &additional,
                &mut map, &mut list, direct_boot, &enabled)?;
            methods = list;
            settings = Arc::new(InputMethodSettings::new(&self.context,
                Arc::new(Mutex::new(map)), user, true)?);
        }
        self.filter_query_methods(methods, caller, user, &settings)
    }

    fn enabled_input_method_list_locked(&self, user: i32, caller: i32)
        -> Result<Vec<Arc<InputMethodInfo>>, CallbackFailure> {
        let settings = if user == self.settings.current_user_id() {
            self.settings.clone()
        } else {
            let map = Arc::new(Mutex::new(self.query_method_map_for_user(user)?));
            Arc::new(InputMethodSettings::new(&self.context, map, user, true)?)
        };
        self.filter_query_methods(settings.enabled_input_method_list()?, caller, user, &settings)
    }

    fn filter_query_methods(&self, methods: Vec<Arc<InputMethodInfo>>, caller: i32,
        user: i32, settings: &InputMethodSettings)
        -> Result<Vec<Arc<InputMethodInfo>>, CallbackFailure> {
        let mut visible = Vec::with_capacity(methods.len());
        for info in methods {
            if self.can_caller_access_input_method(info.package_name(), caller, user, settings)? {
                visible.push(info);
            }
        }
        Ok(visible)
    }

    /// Original current-subtype public getter does not clear identity/resolve pseudo users.
    pub(super) fn current_input_method_subtype(&self, user: i32)
        -> Result<Option<Arc<InputMethodSubtype>>, CallbackFailure> {
        self.enforce_query_user(user)?;
        let _monitor = IMF_LOCK.lock();
        if user == self.settings.current_user_id() {
            return self.current_input_method_subtype_locked();
        }
        let map = Arc::new(Mutex::new(self.query_method_map_for_user(user)?));
        InputMethodSettings::new(&self.context, map, user, false)?
            .current_input_method_subtype_for_non_current_user()
    }

    /// Original nullable public setter. De-duplication/duplicate diagnostics precede
    /// ImfLock and systemReady, retaining null subtype entries until their actual dereference.
    pub(super) fn set_additional_input_method_subtypes(&self, id: Option<&[u16]>,
        values: Option<&[Option<Arc<InputMethodSubtype>>]>, user: i32)
        -> Result<(), CallbackFailure> {
        self.enforce_query_user(user)?;
        let caller = native_framework::native_binder_process::calling_uid() as i32;
        let (Some(id), Some(values)) = (id.filter(|id| !id.is_empty()), values)
            else { return Ok(()); };
        let mut added: Vec<Option<Arc<InputMethodSubtype>>> = Vec::new();
        for value in values {
            let mut duplicate = false;
            for existing in &added {
                if match value { None => existing.is_none(),
                    Some(value) => value.equals(existing.as_deref())? } {
                    duplicate = true; break;
                }
            }
            if !duplicate { added.push(value.clone()); }
            else {
                let value = value.as_ref().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
                let mut message: Vec<_> = "Duplicated subtype definition found: ".to_utf16_vec();
                message.extend(value.nullable_locale().map_or_else(|| "null".to_utf16_vec(), <[u16]>::to_vec));
                message.extend(", ".encode_utf16());
                message.extend(value.nullable_mode().map_or_else(|| "null".to_utf16_vec(), <[u16]>::to_vec));
                native_framework::native_log_println::println_buffer(native_log_output::SYSTEM, 5,
                    &TAG.to_utf16_vec(), &message);
            }
        }
        let _monitor = IMF_LOCK.lock();
        if !lock(&self.fields).system_ready { return Ok(()); }
        if user == self.settings.current_user_id() {
            let additional = lock(&self.additional_subtypes).clone();
            if !self.settings.set_additional_input_method_subtypes(id, added,
                &additional, self.package_manager.as_deref(), caller)? { return Ok(()); }
            let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
            return self.build_input_method_list_locked(false);
        }
        let mut map = MethodMap::default();
        let mut list = Vec::new();
        let mut additional = AdditionalSubtypeMap::new();
        additional_subtypes::load(&mut additional, user)?;
        let enabled = self.settings.enabled_input_method_names()?;
        crate::input_method::query_input_method_services_internal(&self.context, user, &additional,
            &mut map, &mut list, 0, &enabled)?;
        let settings = InputMethodSettings::new(&self.context,
            Arc::new(Mutex::new(map)), user, false)?;
        settings.set_additional_input_method_subtypes(id, added, &additional,
            self.package_manager.as_deref(), caller).map(|_| ())
    }

    /// Original public Binder getter: cross-user permission is checked before ImfLock,
    /// then caller UID is retained across the original clear/restore identity interval.
    pub(super) fn enabled_input_method_subtypes(&self, id: Option<&[u16]>, implicit: bool, user: i32)
        -> Result<Vec<Arc<InputMethodSubtype>>, CallbackFailure> {
        if (native_framework::native_binder_process::calling_uid() / 100_000) as i32 != user {
            self.context.enforce_calling_or_self_permission(
                "android.permission.INTERACT_ACROSS_USERS_FULL", None)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        }
        let _monitor = IMF_LOCK.lock();
        let caller = native_framework::native_binder_process::calling_uid() as i32;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let settings;
        let info;
        if user == self.settings.current_user_id() {
            let selected = self.binding()?.selected_id();
            info = if id.is_none() && selected.is_some() {
                selected.as_deref().and_then(|key| lock(&self.method_map).get(key).cloned())
            } else { id.and_then(|key| lock(&self.method_map).get_utf16(key).cloned()) };
            settings = self.settings.clone();
        } else {
            let map = Arc::new(Mutex::new(self.query_method_map_for_user(user)?));
            info = id.and_then(|key| lock(&map).get_utf16(key).cloned());
            if info.is_none() { return Ok(Vec::new()); }
            settings = Arc::new(InputMethodSettings::new(&self.context, map, user, true)?);
        }
        let Some(info) = info else { return Ok(Vec::new()); };
        if !self.can_caller_access_input_method(info.package_name(), caller, user, &settings)? {
            return Ok(Vec::new());
        }
        settings.enabled_subtypes(&info, implicit)
    }

    fn send(&self, message: Message, what: i32) -> Result<(), CallbackFailure> {
        let service = self.self_binding.upgrade()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        match self.handler.send(PendingMessage { message, service },
            MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            // Original sendToTarget ignores Handler.sendMessage's genuine false result.
            // The owner queue logs/refuses/discards and releases this same payload normally.
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn handle_set_interactive(&self, interactive: bool) -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        let (visibility, disposition) = {
            let mut fields = lock(&self.fields);
            fields.interactive = interactive;
            (if interactive { fields.ime_window_visibility } else { 0 },
                fields.back_disposition)
        };
        self.update_system_ui_with_visibility_locked(visibility, disposition)?;
        let Some(client) = lock(&self.current_client).clone() else { return Ok(()); };
        let ime_uid = lock(&self.binding()?.fields).current_method_uid;
        if self._platform_compat.is_change_enabled_by_uid(156215187, ime_uid)? {
            let target = lock(&self.current_focused_window).clone();
            let computer = self.visibility.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(operation) = computer.on_interactive_changed(target.as_ref(), interactive) {
                let display_id = lock(&self.fields).display_to_show_ime;
                self.visibility_applier.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .apply_interactive_visibility(operation, target.as_ref(), display_id)?;
            }
            let fullscreen = lock(&self.fields).in_fullscreen_mode;
            return client.client.set_interactive(interactive, fullscreen);
        }
        let fullscreen = lock(&self.fields).in_fullscreen_mode;
        client.client.set_active(interactive, fullscreen)
    }

    pub(super) fn ime_tracker_service(&self) -> binder::Strong<dyn
        native_framework::native_ime_tracker_interface::IImeTracker> {
        self._tracker.binder.clone()
    }

    /// Original Binder report keeps clean identity across validation and the
    /// reentrant ImfLock body. Only the actual same focused window changes state.
    pub(super) fn report_perceptible_async(&self, window: Option<binder::SpIBinder>,
        perceptible: bool) -> Result<(), CallbackFailure> {
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let window = window.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
            &"windowToken must not be null".to_utf16_vec())))?;
        let _monitor = IMF_LOCK.lock();
        if lock(&self.current_focused_window).as_ref() != Some(&window)
            || lock(&self.fields).current_perceptible == perceptible {
            return Ok(());
        }
        lock(&self.fields).current_perceptible = perceptible;
        self.update_system_ui_locked()
    }

    /// No permission/identity precheck is inserted at this original oneway
    /// endpoint; the queued message roots the same service and nullable token.
    pub(super) fn remove_ime_surface_from_window_async(&self,
        window: Option<binder::SpIBinder>) -> Result<(), CallbackFailure> {
        self.send(Message::RemoveImeSurfaceFromWindow(window), 1061)
    }

    /// Original generated enforcePermission precedes the same Handler send,
    /// without clearing identity or moving work onto the Binder caller thread.
    pub(super) fn remove_ime_surface(&self) -> Result<(), CallbackFailure> {
        self.permission_enforcer.enforce_permission("android.permission.INTERNAL_SYSTEM_WINDOW",
            native_framework::native_binder_process::calling_pid(),
            native_framework::native_binder_process::calling_uid() as i32)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        self.post_remove_ime_surface()
    }

    fn remove_ime_surface_on_handler(&self) -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        let enabled = lock(&self.enabled_session).clone();
        let Some(enabled) = enabled else { return Ok(()); };
        let Some(session) = lock(&enabled.state.session).clone() else { return Ok(()); };
        let visibility = self.visibility.get()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if visibility.current_window_show_requested()? { return Ok(()); }
        match session.remove_ime_surface() {
            Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => Ok(()),
            result => result,
        }
    }

    fn remove_ime_surface_from_window_on_handler(&self, window: Option<&binder::SpIBinder>)
        -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        if window != lock(&self.current_focused_window).as_ref() { return Ok(()); }
        let enabled = lock(&self.enabled_session).clone();
        let Some(enabled) = enabled else { return Ok(()); };
        let Some(session) = lock(&enabled.state.session).clone() else { return Ok(()); };
        match session.remove_ime_surface() {
            Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(&failure) => Ok(()),
            result => result,
        }
    }

    /// Original LocalService unlock-user message on this service's existing Handler.
    pub fn schedule_unlock_user(&self, user: i32) -> Result<(), CallbackFailure> {
        self.send(Message::UnlockUser(user), 5000)
    }

    fn on_unlock_user(&self, user: i32) -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        let current = self.settings.current_user_id();
        if user != current { return Ok(()); }
        let ready = lock(&self.fields).system_ready;
        self.settings.switch_current_user(current, !ready)?;
        if ready {
            self.build_input_method_list_locked(false)?;
            self.update_input_methods_from_settings_locked(true)?;
        }
        Ok(())
    }

    /// Original LocalServiceImpl uses SYSTEM_UID but still performs the per-item settings
    /// read and PackageManagerInternal visibility policy under the same ImfLock.
    pub(crate) fn enabled_input_method_list_as_user(&self, user: i32)
        -> Result<Vec<Arc<InputMethodInfo>>, CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        let settings = if self.settings.current_user_id() == user {
            self.settings.clone()
        } else {
            let map = Arc::new(Mutex::new(self.query_method_map_for_user(user)?));
            // Original query uses current mSettings enabled names; only this subsequent
            // settings object belongs to the requested user and is copy-on-write=true.
            Arc::new(InputMethodSettings::new(&self.context, map, user, true)?)
        };
        let methods = settings.enabled_input_method_list()?;
        let mut visible = Vec::with_capacity(methods.len());
        for info in methods {
            if self.can_caller_access_input_method(info.package_name(), 1000, user, &settings)? {
                visible.push(info);
            }
        }
        Ok(visible)
    }

    fn can_caller_access_input_method(&self, package: &str, caller: i32, user: i32,
        settings: &InputMethodSettings) -> Result<bool, CallbackFailure> {
        // Original removeIf calls this separately for every Info; do not hoist the provider
        // read, bypass SYSTEM_UID, or derive a selected package from a malformed IME ID.
        let selected = settings.selected_input_method()?
            .as_deref().and_then(native_intent::ComponentName::unflatten);
        if selected.as_ref().map_or(false, |selected| selected.package_name() == package) {
            return Ok(true);
        }
        let manager = self.package_manager.as_ref()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        manager.filter_app_access(package, caller, user).map(|filtered| !filtered)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    fn query_method_map_for_user(&self, user: i32) -> Result<MethodMap, CallbackFailure> {
        let mut map = MethodMap::default();
        let mut list = Vec::new();
        let mut additional = AdditionalSubtypeMap::new();
        additional_subtypes::load(&mut additional, user)?;
        let enabled = self.settings.enabled_input_method_names()?;
        crate::input_method::query_input_method_services_internal(&self.context, user, &additional,
            &mut map, &mut list, 0, &enabled)?;
        Ok(map)
    }

    pub(super) fn on_settings_changed(&self, uri: &native_content_runtime::ContentUri)
        -> Result<(), CallbackFailure> {
        // Original two Secure.getUriFor calls precede ImfLock; these immutable non-moved
        // names produce the same Uri values, not a second Settings cache/authority.
        let hard = native_content_runtime::ContentUri::parse(
            "content://settings/secure/show_ime_with_hard_keyboard".to_owned())
            .map_err(native_content_runtime::ContentError::into_callback_failure)?;
        let a11y = native_content_runtime::ContentUri::parse(
            "content://settings/secure/accessibility_soft_keyboard_mode".to_owned())
            .map_err(native_content_runtime::ContentError::into_callback_failure)?;
        let _monitor = IMF_LOCK.lock();
        if &hard == uri {
            return self.menu.get().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
                .update_keyboard_from_settings_locked();
        }
        if &a11y == uri {
            let user = lock(&self.settings_observer.fields).user_id;
            let resolver = self.context.content_resolver().map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported, error)))?;
            let settings = native_content_settings_client::attach_d01_d03_settings_consumers(resolver)
                .map_err(|error| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, error)))?.integers();
            let mode = settings.secure_for_user("accessibility_soft_keyboard_mode", 0, user)?;
            let visibility = self.visibility.get()
                .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
            if visibility.set_a11y_request_no_soft_keyboard(mode) {
                return Err(boundary("IMMS SettingsObserver hideCurrentInputLocked is not yet paired"));
            }
            if visibility.current_window_show_requested()? {
                return Err(boundary("IMMS SettingsObserver showCurrentInputImplicitLocked is not yet paired"));
            }
            return Ok(());
        }
        let enabled = self.settings.enabled_input_methods_string()?;
        let changed = {
            let mut fields = lock(&self.settings_observer.fields);
            if fields.last_enabled == enabled { false }
            else { fields.last_enabled = enabled; true }
        };
        self.update_input_methods_from_settings_locked(changed)
    }

    fn set_input_method_enabled_locked(&self, id: &str, enabled: bool)
        -> Result<bool, CallbackFailure> {
        let list = self.settings.enabled_methods_and_subtypes()?;
        if enabled {
            if list.iter().any(|(existing, _)| existing == id) { return Ok(true); }
            self.settings.append_and_put_enabled_input_method(id, false)?;
            return Ok(false);
        }
        let found = list.iter().any(|(existing, _)| existing == id);
        if !found { return Ok(false); }
        let mut value = String::new();
        for (existing, subtypes) in list {
            if existing == id { continue; }
            if !value.is_empty() { value.push(':'); }
            value.push_str(&existing);
            for subtype in subtypes { value.push(';'); value.push_str(&subtype); }
        }
        self.settings.put_enabled_input_methods_string(Some(&value))?;
        if self.settings.selected_input_method()?.as_deref() == Some(id)
            && !self.choose_new_default_ime_locked()? {
            native_log_output::info_record(native_log_output::SYSTEM, TAG,
                "Can't find new IME, unsetting the current input method.");
            self.reset_selected_input_method_and_subtype_locked("")?;
        }
        Ok(true)
    }

    fn notify_input_method_subtype_changed_locked(&self, user: i32,
        info: Option<&Arc<InputMethodInfo>>, subtype: Option<&Arc<InputMethodSubtype>>)
        -> Result<(), CallbackFailure> {
        // Original normalization precedes the IMS call. The resulting null handle is
        // distinct from KLM's non-null-handle/null-subtype state; don't broaden its guard.
        let subtype = subtype.filter(|value| value.is_suitable_for_physical_keyboard_layout_mapping());
        let handle = match subtype {
            Some(subtype) => {
                let info = info.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
                Some(InputMethodSubtypeHandle::of(info.id(), Some(subtype.hash_code())))
            },
            None => None,
        };
        let input = self.input_manager.as_ref()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        input.on_input_method_subtype_changed_for_keyboard_layout_mapping(
            user, handle.as_ref(), subtype)
    }

    fn set_selected_input_method_and_subtype_locked(&self,
        info: Option<&Arc<InputMethodInfo>>, subtype_id: i32, subtype_only: bool)
        -> Result<(), CallbackFailure> {
        let selected = self.binding()?.selected_id();
        let subtype = lock(&self.fields).current_subtype.clone();
        self.settings.save_current_input_method_and_subtype_to_history(selected.as_deref(),
            subtype.as_deref())?;
        let next = match info.filter(|_| subtype_id >= 0) {
            None => { self.settings.put_selected_subtype(-1)?; None },
            Some(info) if subtype_id < info.subtype_count() => {
                let subtype = info.required_subtype(subtype_id)?;
                self.settings.put_selected_subtype(subtype.hash_code())?;
                Some(subtype)
            },
            Some(_) => {
                self.settings.put_selected_subtype(-1)?;
                self.current_input_method_subtype_locked()?
            },
        };
        let previous = std::mem::replace(&mut lock(&self.fields).current_subtype, next);
        drop(previous);
        let subtype = lock(&self.fields).current_subtype.clone();
        self.notify_input_method_subtype_changed_locked(self.settings.current_user_id(),
            info, subtype.as_ref())?;
        if !subtype_only {
            self.settings.put_selected_input_method(Some(info.map_or("", |info| info.id())))?;
        }
        Ok(())
    }

    fn reset_selected_input_method_and_subtype_locked(&self, id: &str)
        -> Result<(), CallbackFailure> {
        let info = lock(&self.method_map).get(id).cloned();
        let mut subtype_id = -1;
        if let Some(info) = info.as_ref().filter(|_| !id.is_empty()) {
            if let Some(hash) = self.settings.last_subtype_for_input_method(Some(id))? {
                let units: Vec<_> = hash.to_utf16_vec();
                match native_decimal_parse::i32_from_utf16(&units) {
                    Some(hash) => subtype_id = info.subtype_index_for_hash(hash)?,
                    None => {
                        let message: Vec<_> = format!("For input string: \"{hash}\"").to_utf16_vec();
                        let failure = native_throwable_sdk::number_format_message(Some(&message));
                        log_warning_exception(&format!("HashCode for subtype looks broken: {hash}"),
                            &failure)?;
                    },
                }
            }
        }
        self.set_selected_input_method_and_subtype_locked(info.as_ref(), subtype_id, false)
    }

    fn choose_new_default_ime_locked(&self) -> Result<bool, CallbackFailure> {
        let enabled = self.settings.enabled_input_method_list()?;
        let Some(info) = selection::most_applicable(&enabled)? else { return Ok(false); };
        self.reset_selected_input_method_and_subtype_locked(info.id())?;
        Ok(true)
    }

    fn current_input_method_subtype_locked(&self)
        -> Result<Option<Arc<InputMethodSubtype>>, CallbackFailure> {
        let Some(selected) = self.binding()?.selected_id() else { return Ok(None); };
        let subtype_selected = self.settings.selected_subtype_hash()? != -1;
        let info = lock(&self.method_map).get(&selected).cloned();
        let Some(info) = info.filter(|info| info.subtype_count() != 0) else { return Ok(None); };
        let current = lock(&self.fields).current_subtype.clone();
        if !subtype_selected || match current.as_ref() {
            None => true, Some(current) => info.subtype_index_for_hash(current.hash_code())? < 0,
        } {
            let id = self.settings.selected_subtype_id(&selected)?;
            if id == -1 {
                let enabled = self.settings.enabled_subtypes(&info, true)?;
                let next = match enabled.len().cmp(&1) {
                    std::cmp::Ordering::Equal => Some(enabled[0].clone()),
                    std::cmp::Ordering::Greater => {
                        let mode: Vec<_> = "keyboard".to_utf16_vec();
                        let first = locale_matching::last_resort(self.resources()?, &enabled,
                            Some(&mode), None, true)?;
                        match first { Some(subtype) => Some(subtype), None =>
                            locale_matching::last_resort(self.resources()?, &enabled, None, None, true)? }
                    }
                    std::cmp::Ordering::Less => return Ok(lock(&self.fields).current_subtype.clone()),
                };
                let previous = std::mem::replace(&mut lock(&self.fields).current_subtype, next);
                drop(previous);
            } else {
                let previous = std::mem::replace(&mut lock(&self.fields).current_subtype, info.subtype_at(id)?);
                drop(previous);
            }
        }
        Ok(lock(&self.fields).current_subtype.clone())
    }

    /// Original 5221–5331 discovery and enabled/default reconciliation, on this service.
    fn build_input_method_list_locked(&self, mut reset_default: bool)
        -> Result<(), CallbackFailure> {
        if !lock(&self.fields).system_ready {
            native_log_output::error_record(native_log_output::SYSTEM, TAG,
                "buildInputMethodListLocked is not allowed until system is ready");
            return Ok(());
        }
        {
            let mut fields = lock(&self.fields);
            fields.method_map_update_count = fields.method_map_update_count.wrapping_add(1);
        }
        lock(&self.package_monitor).clear_known_ime_package_names_locked();
        let user = self.settings.current_user_id();
        let enabled = self.settings.enabled_input_method_names()?;
        query_input_method_services_into(&self.context, user, &mut &*self, 0, &enabled)?;
        let pm = self.context.package_manager()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let intent = native_intent::Intent::with_action("android.view.InputMethod");
        let all = pm.as_ref().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
            .query_intent_services_as_user(&intent, 0x200, self.settings.current_user_id())?;
        for service in all {
            if service.service.permission.as_deref() == Some("android.permission.BIND_INPUT_METHOD") {
                lock(&self.package_monitor).add_known_ime_package_name_locked(service.service.packageName);
            }
        }
        let mut minimum = false;
        if !reset_default {
            let mut found = false;
            let mut non_auxiliary_found = false;
            for info in self.settings.enabled_input_method_list()? {
                if lock(&self.method_list).iter().any(|item| item.as_ref() == info.as_ref()) {
                    found = true;
                    if !info.is_auxiliary() { non_auxiliary_found = true; break; }
                }
            }
            if !found {
                reset_default = true;
                self.reset_selected_input_method_and_subtype_locked("")?;
            } else if !non_auxiliary_found { minimum = true; }
        }
        if reset_default || minimum {
            // This is Java's actual list argument copied only as an allocation lease for the
            // external selection calls. Info equality and all returned objects remain original.
            let list = lock(&self.method_list).clone();
            for info in selection::default_enabled(&self.context, &list, minimum)? {
                self.set_input_method_enabled_locked(info.id(), true)?;
            }
        }
        if let Some(default) = self.settings.selected_input_method()?.filter(|id| !id.is_empty()) {
            let found = lock(&self.method_map).get(&default).is_some();
            if !found {
                native_log_output::warning_record(native_log_output::SYSTEM, TAG,
                    "Default IME is uninstalled. Choose new default IME.");
                if self.choose_new_default_ime_locked()? {
                    self.update_input_methods_from_settings_locked(true)?;
                }
            } else { self.set_input_method_enabled_locked(&default, true)?; }
        }
        self.update_default_voice_ime_if_needed_locked()?;
        self.switching.reset(&self.context)?;
        self.hardware_shortcuts.reset(&self.settings)?;
        self.send_on_nav_button_flags_changed_locked()?;
        // Original MSG5010 uses a new ArrayList containing the same Info allocations.
        let list = lock(&self.method_list).clone();
        self.dispatch_input_method_list_updated(self.settings.current_user_id(), list)
    }

    fn update_default_voice_ime_if_needed_locked(&self) -> Result<(), CallbackFailure> {
        let package = self.resources()?.string(r::CONFIG_SYSTEM_SPEECH_RECOGNIZER)
            .map_err(resource_failure)?;
        let current = self.settings.default_voice_input_method()?;
        let chosen = selection::system_voice(&lock(&self.method_map), Some(&package), current.as_deref());
        let Some(chosen) = chosen else {
            if current.as_ref().map_or(false, |value| !value.is_empty()) {
                self.settings.put_default_voice_input_method("")?;
            }
            return Ok(());
        };
        if current.as_deref() == Some(chosen.id()) { return Ok(()); }
        self.set_input_method_enabled_locked(chosen.id(), true)?;
        self.settings.put_default_voice_input_method(chosen.id())
    }

    fn send_on_nav_button_flags_changed_locked(&self) -> Result<(), CallbackFailure> {
        let Some(method) = self.binding()?.current_method() else { return Ok(()); };
        let flags = self.input_method_nav_button_flags_locked()?;
        method.on_nav_button_flags_changed(flags)
    }

    fn dispatch_input_method_list_updated(&self, user: i32, list: Vec<Arc<InputMethodInfo>>)
        -> Result<(), CallbackFailure> {
        self.send(Message::InputMethodListUpdated(user, list), 5010)
    }
}

fn log_warning_exception(message: &str, error: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::borrowed_readout(error)
        .ok_or_else(|| boundary("IMMS Slog.w original Throwable readout is unavailable"))?;
    unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM, 5,
        &TAG.to_utf16_vec(), &message.to_utf16_vec(),
        readout) }.map_err(|result| native_log_wtf::LogPrintFailure::from(result)
            .into_callback_failure())?;
    Ok(())
}

pub(super) mod r {
    mod generated { include!(concat!(env!("OUT_DIR"), "/input_method_service_resources.rs")); }
    pub use generated::{
        STATUS_BAR_IME, SHOW_ONGOING_IME_SWITCHER, INPUT_METHOD_BINDING_LABEL,
        CONFIG_PREVENTIMESTARTUPUNLESSTEXTEDITOR as CONFIG_PREVENT_IME_STARTUP_UNLESS_TEXT_EDITOR,
        CONFIG_NONPREEMPTIBLEINPUTMETHODS as CONFIG_NON_PREEMPTIBLE_INPUT_METHODS,
        CONFIG_SYSTEMSPEECHRECOGNIZER as CONFIG_SYSTEM_SPEECH_RECOGNIZER,
        CONFIG_IMEDRAWSIMENAVBAR as CONFIG_IME_DRAWS_IME_NAV_BAR,
        CONFIG_DISABLEDUNTILUSEDPREINSTALLEDIMES as CONFIG_DISABLED_UNTIL_USED_PREINSTALLED_IMES,
    };
}

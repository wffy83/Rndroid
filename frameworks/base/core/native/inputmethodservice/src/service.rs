// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InputMethodService concrete superclass fields and inner InputMethod.
//! Its APP subclass keeps the constructor-issued SDK reference; callbacks and
//! Context projections always refer to that same actual Service allocation.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_abstract_input_method_service::{AbstractInputMethodService, AbstractInputMethodServiceCallbacks};
use crate::native_abstract_input_method_service::configuration_tracker::ImsConfigurationTracker;
use crate::native_abstract_input_method_service::input_method::{InputMethod, SessionCallback};
use crate::native_abstract_input_method_service::internal::{InputMethodServiceInternal, RemoteInputConnection, ServiceContext};
use crate::native_abstract_input_method_service::references::{InputMethodReference, InputMethodServiceInternalReference};
use crate::native_abstract_input_method_service::session::{AbstractInputMethodSession, EventCallback, InputMethodSession};
use crate::native_abstract_input_method_service::soft_input_window::SoftInputWindowReference;
use binder::SpIBinder;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError,
    MessageOptions, TypedEventDispatcher};
use crate::native_input_method_interface::{InitParams, SoftInputRequest, StartInputParams};
use crate::native_input_method_interface::privileged_wrapper::InputMethodPrivilegedOperations;
use crate::native_key_event::{Callback as KeyCallback, KeyEvent};
use std::sync::{Arc, Mutex, Weak};

// Original Trace.TRACE_TAG_WINDOW_MANAGER; this is the original compile-time tag,
// not another tracing owner or a VM-tag cache.
const TRACE_TAG_WINDOW_MANAGER: u64 = 1 << 5;
const TIMEOUT_SURFACE_REMOVAL_MILLIS: u64 = 500;

// The stored Runnable is inward; only an escaping queued invocation retains the
// whole original Service and APP image. No Service -> Runnable -> Service cycle.
struct ImeSurfaceRemover {
    service: Weak<InputMethodService>,
    token: CallbackToken,
}
struct QueuedImeSurfaceRemover {
    runnable: Arc<ImeSurfaceRemover>,
    _service: Arc<InputMethodService>,
    source: SharedReference,
}
impl TypedEventDispatcher<()> for QueuedImeSurfaceRemover {
    fn dispatch(&self, _: ()) { unreachable!("original fallible IME surface Runnable") }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        self.runnable.service.upgrade().ok_or_else(||
            unpaired("same queued IME surface Service lifetime"))
            .and_then(|service| service.remove_ime_surface())
    }
}

/// Original Service Context and actual subclass virtual hooks. Implementations
/// are resident Framework adapters to the original APP image, never APP Rust ABI.
/// The inward implementation holds only weak edges; active_reference promotes the
/// whole original Service/Context/component/image at its original callback point.
pub trait InputMethodServiceCallbacks: ServiceContext {
    /// Original ContextThemeWrapper constructor with this actual Service base.
    /// # Safety
    /// Called on the original Service main owner with its complete source live.
    unsafe fn theme_context(&self, resource: u32)
        -> Result<crate::native_context_theme_wrapper_sdk::ContextThemeWrapper, CallbackFailure>;
    /// Compile-time fact of the allocating APP subclass's original method table.
    /// This replaces only reflection, not the original override/compatibility gate.
    fn input_method_session_factory_overridden(&self) -> Result<bool, CallbackFailure>;
    /// Same complete allocating Service, not its Application or inherited base.
    fn active_service(&self) -> Result<Arc<dyn ServiceContext>, CallbackFailure>;
    /// Original synchronous source reference for callback/failure/queue lifetime.
    fn active_reference(&self) -> Result<SharedReference, CallbackFailure>;
    /// Original virtual getResources result at the reached call point.
    fn resources(&self) -> Result<Option<native_system_resources_client::Resources>, CallbackFailure>;
    /// Original UserManager.isUserUnlocked on this Service's attached Context.
    fn user_unlocked(&self) -> Result<Option<bool>, CallbackFailure>;
    /// PreferenceManager's MODE_PRIVATE lookup on this Service's same mBase;
    /// name comes from its inherited getPackageName at the original call point.
    fn default_shared_preferences(&self)
        -> Result<native_shared_preferences_client::NativeSharedPreferences, CallbackFailure>;
    /// Original inherited Context.getSharedPreferences(name, mode), from this
    /// same Service's attached base and original process-shared cache.
    fn shared_preferences(&self, name: &str, mode: u32)
        -> Result<native_shared_preferences_client::NativeSharedPreferences, CallbackFailure>;
    /// Original inherited Context cached AudioManager query, without eager IAudioService.
    fn audio_manager(&self) -> Result<Option<crate::native_audio_manager_client::AudioManagerReference>, CallbackFailure>;
    /// Original inherited Context cached SystemVibrator query.
    fn vibrator(&self) -> Result<Option<native_vibrator_reference::VibratorReference>, CallbackFailure>;
    /// Original inherited Context AccessibilityManager singleton query.
    fn accessibility_manager(&self)
        -> Result<Option<native_accessibility_manager_client::AccessibilityManager>, CallbackFailure>;
    /// Original Service.getPackageName and actual allocating class constructor fact.
    fn ime_component(&self) -> Result<crate::native_intent::ComponentName, CallbackFailure>;
    /// Inherited ContextWrapper.getPackageName, without evaluating getClass().
    fn package_name(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Original getFilesDir's immutable path consumed by File(parent, child).
    fn files_directory_path(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Original checkSelfPermission using Process.myPid/myUid, not Binder identity.
    fn check_self_permission(&self, permission: &str) -> Result<i32, CallbackFailure>;
    /// Same inherited Service Context's cached ApplicationPackageManager.
    fn package_manager(&self) -> Result<Option<crate::native_context_impl::NativeContextPackageManager>, CallbackFailure>;
    /// Context.getApplicationInfo().flags from this same attached LoadedApk.
    fn application_flags(&self) -> Result<u32, CallbackFailure>;
    /// Same attached Context's original nullable ApplicationInfo.sourceDir field.
    fn application_source_directory(&self) -> Result<Option<Vec<u16>>, CallbackFailure>;
    /// Same inherited Service Context's resolver, not its Application's resolver.
    fn content_resolver(&self) -> Result<crate::native_content_runtime::NativeContentResolver, CallbackFailure>;
    /// Original ContextWrapper registration on this Service's same attached base.
    /// # Safety
    /// Receiver is a live constructor-issued SDK object on this Service's original
    /// main owner; keep its whole component/image through registration.
    unsafe fn register_receiver(&self, receiver: &Reference,
        registration: native_context_sdk_abi::ReceiverRegistrationSpec,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<Option<native_context_sdk_abi::Intent>, CallbackFailure>;
    /// Original explicit unregister; local forget precedes AMS and queued Args
    /// keep the original outer component until their terminal release.
    /// # Safety
    /// Borrow the same receiver and Service on its original main owner.
    unsafe fn unregister_receiver(&self, receiver: &Reference) -> Result<(), CallbackFailure>;
    /// Original getMainLooper projected by the same Context's existing Handler.
    fn main_handler(&self) -> Result<native_handler_runtime::Handler, CallbackFailure>;
    /// Original super.setTheme on this Service's attached ContextWrapper base.
    fn set_theme(&self, resource: u32) -> Result<(), CallbackFailure>;
    /// Original Service.getSystemService(INPUT_METHOD_SERVICE), at this call point.
    fn input_method_manager(&self) -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>, CallbackFailure>;
    /// Original Service LayoutInflater lookup, retaining its actual outer Context.
    /// # Safety
    /// Invoke on the original attached Service main owner with the whole Service,
    /// outer Context and APP image retained through lookup and virtual callbacks.
    unsafe fn layout_inflater(&self) -> Result<Arc<crate::native_layout_inflater::LayoutInflater>, CallbackFailure>;
    /// Original Service.obtainStyledAttributes(InputMethodService).
    /// # Safety
    /// Same attached Service/Theme on its original main owner, with its complete
    /// component/image root live through the synchronous null-AttributeSet obtain.
    unsafe fn theme_attributes(&self) -> Result<native_system_resources_client::NullAttributeSetTypedArray, CallbackFailure>;
    /// Original virtual Context.getWindowManager result for Dialog construction.
    fn window_manager(&self) -> Result<Option<Arc<crate::native_window_manager_impl::WindowManagerImpl>>, CallbackFailure>;
    /// Inward Window interface to the SAME original Service Context.
    fn window_context(&self) -> Result<Arc<dyn crate::native_window::WindowContext>, CallbackFailure>;
    /// Original onInitializeInterface subclass override (LatinIME), not a dummy successful hook.
    fn on_initialize_interface(&self) -> Result<(), CallbackFailure>;
    /// Original onBindInput subclass virtual.
    fn on_bind_input(&self) -> Result<(), CallbackFailure>;
    /// Original onUnbindInput subclass virtual.
    fn on_unbind_input(&self) -> Result<(), CallbackFailure>;
    /// Original concrete APP onFinishInput virtual, not the Framework default guessed for it.
    fn on_finish_input(&self) -> Result<(), CallbackFailure>;
    /// Actual subclass virtual, borrowing the SAME mutable EditorInfo allocation.
    fn on_start_input(&self, info: Option<&Arc<crate::native_editor_info::EditorInfo>>, restarting: bool)
        -> Result<(), CallbackFailure>;
    /// Actual subclass input-view callback; no successful substitute for Latin's UI.
    fn on_start_input_view(&self, info: Option<&Arc<crate::native_editor_info::EditorInfo>>, restarting: bool)
        -> Result<(), CallbackFailure>;
    /// Real input view returned by this IME subclass on its original main owner.
    fn on_create_input_view(&self) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure>;
    /// Calls the original IME subclass's fullscreen policy for the current editor.
    fn on_evaluate_fullscreen_mode(&self) -> Result<bool, CallbackFailure>;
    /// Runs the original subclass updateFullscreenMode, including its super call.
    fn update_fullscreen_mode(&self) -> Result<(), CallbackFailure>;
    /// Original subclass setInputView virtual, once onCreateInputView returns a real View.
    fn set_input_view(&self, view: &crate::native_view::ViewReference) -> Result<(), CallbackFailure>;
    /// The actual subclass callbacks from showWindow and hideWindow.
    fn on_window_shown(&self) -> Result<(), CallbackFailure>;
    /// The actual subclass callback after the decor is no longer visible.
    fn on_window_hidden(&self) -> Result<(), CallbackFailure>;
    /// Original subclass callback with the editor's actual selection and composing range.
    fn on_update_selection(&self, old: [i32; 2], new: [i32; 2], composing: [i32; 2])
        -> Result<(), CallbackFailure>;
    /// Actual candidates callback; Latin inherits the original empty implementation.
    fn on_start_candidates_view(&self, info: Option<&Arc<crate::native_editor_info::EditorInfo>>, restarting: bool)
        -> Result<(), CallbackFailure>;
    /// Original concrete APP view-lifecycle hooks, preserving the finishing argument.
    fn on_finish_input_view(&self, finishing: bool) -> Result<(), CallbackFailure>;
    /// Original concrete APP candidates hook.
    fn on_finish_candidates_view(&self, finishing: bool) -> Result<(), CallbackFailure>;
    /// Runs the concrete IME's part of onKeyDown/onKeyUp before its superclass call.
    fn on_key_before_super(&self, arguments: crate::native_abstract_input_method_service::service_abi::KeyArguments)
        -> Result<(), CallbackFailure>;
    /// Actual APP virtual onComputeInsets, receiving the same mutable SDK object.
    /// # Safety
    /// Same Service/APP image and original main hierarchy owner, retaining the
    /// live Insets object through the virtual callback and any failure release.
    /// No mutable Service/image storage borrow may span the reentrant APP call.
    unsafe fn on_compute_insets(&self, insets: &Arc<crate::native_abstract_input_method_service::insets::Insets>) -> Result<(), CallbackFailure>;
}
struct Fields {
    callbacks: Option<Weak<dyn InputMethodServiceCallbacks>>,
    window: Option<SoftInputWindowReference>,
    // Original lazy mHandler is distinct from HandlerCaller and ActivityThread.H.
    surface_handler: Option<Handler>,
    ime_surface_remover: Option<Arc<ImeSurfaceRemover>>,
    window_visible: bool,
    last_was_in_fullscreen_mode: bool,
    token: Option<SpIBinder>,
    input_binding: Option<Arc<crate::native_input_binding::InputBinding>>,
    input_connection: Option<Arc<dyn crate::native_input_binding::InputConnection>>,
    initialized: bool,
    destroyed: bool,
    is_fullscreen: bool,
    ink_window: Option<native_application_abi::LocalFieldValue>,
    settings_observer: Option<Arc<crate::native_abstract_input_method_service::settings_observer::SettingsObserver>>,
    theme: u32,
    imm: Option<crate::native_input_method_manager_reference::InputMethodManagerReference>,
    hide_nav_bar_for_keyboard: bool,
    inflater: Option<Arc<crate::native_layout_inflater::LayoutInflater>>,
    // Original obtainStyledAttributes(InputMethodService) uses a null AttributeSet.
    // Preserve its Theme/source/rows, but do not admit an unrelated live XML cursor
    // into this Service's Binder/Window callback fields or relax parser confinement.
    theme_attributes: Option<native_system_resources_client::NullAttributeSetTypedArray>,
    root_view: Option<crate::native_view::ViewBinding>,
    fullscreen_area: Option<Arc<dyn crate::native_view::ViewObject>>,
    extract_frame: Option<Arc<dyn crate::native_view::ViewObject>>,
    candidates_frame: Option<Arc<dyn crate::native_view::ViewObject>>,
    input_frame: Option<Arc<dyn crate::native_view::ViewObject>>,
    extract_view_hidden: bool,
    fullscreen_applied: bool,
    last_show_input_requested: bool,
    candidates_visibility: i32,
    views_created: bool,
    decor_view_visible: bool,
    decor_view_was_visible: bool,
    in_show_window: bool,
    show_input_requested: bool,
    show_input_flags: i32,
    input_frame_visible: bool,
    input_view: Option<Arc<dyn crate::native_view::ViewObject>>,
    extract_view: Option<Arc<dyn crate::native_view::ViewObject>>,
    extract_edit_text: Option<Arc<dyn crate::native_view::ViewObject>>,
    extract_accessories: Option<Arc<dyn crate::native_view::ViewObject>>,
    extract_action: Option<Arc<dyn crate::native_view::ViewObject>>,
    inline_suggestions: Option<Arc<crate::native_abstract_input_method_service::inline_suggestion_session_controller::InlineSuggestionSessionController>>,
    input_started: bool,
    input_editor_info: Option<Arc<crate::native_editor_info::EditorInfo>>,
    input_view_started: bool,
    candidates_view_started: bool,
    started_input_connection: Option<Arc<dyn crate::native_input_binding::InputConnection>>,
    completions: Option<Vec<Option<SharedReference>>>,
    /// Original mCurStatsToken: the latest show/hide request's tracker token. The show and
    /// hide window tokens are cleared after each request, so later window changes pass null.
    cur_stats: Option<Arc<crate::native_ime_tracker_token::Token>>,
    back_callback_registered: bool,
    ime_dispatcher: Option<Arc<crate::native_ime_on_back_invoked_dispatcher::ImeOnBackInvokedDispatcher>>,
}
/// Original Framework InputMethodService fields, not another Service authority.
/// Abstract fields are its constructor's SAME superclass; the native child
/// descriptor in that superclass is weak and carries no separate Android state.
pub struct InputMethodService {
    base: Arc<AbstractInputMethodService>,
    fields: Mutex<Fields>,
    // Declarations of the original mRootView strong field, without an outward
    // Service or View support holder stored back into the resident allocation.
    priv_ops: Arc<InputMethodPrivilegedOperations>,
    config_tracker: ImsConfigurationTracker,
    navigation: Arc<crate::native_abstract_input_method_service::navigation_bar_controller::NavigationBarController>,
    insets_computer: Arc<dyn crate::native_view_tree_observer::OnComputeInternalInsetsListener>,
    compat_back_callback: Arc<dyn crate::native_phone_window::SystemBackCallback>,
    tmp_insets: Arc<crate::native_abstract_input_method_service::insets::Insets>,
    tmp_location: Mutex<[i32; 2]>,
}
impl InputMethodService {
    /// Constructor prefix. The real APP factory stores the returned SDK reference;
    /// no Context/ServiceRecord is fabricated or queried before attachBaseContext.
    pub fn new() -> Result<Arc<Self>, CallbackFailure> {
        let base = Arc::new(AbstractInputMethodService::new()?);
        let navigation_enabled = crate::native_abstract_input_method_service::navigation_bar_controller::NavigationBarController::constructor_prefix()?;
        let service = Arc::new_cyclic(|weak| Self { base: base.clone(), fields: Mutex::new(Fields {
            callbacks: None, window: None, token: None, input_binding: None,
            surface_handler: None, ime_surface_remover: None,
            window_visible: false, last_was_in_fullscreen_mode: false,
            input_connection: None, initialized: false, destroyed: false,
            is_fullscreen: false, ink_window: None, settings_observer: None,
            theme: 0, imm: None, hide_nav_bar_for_keyboard: false, inflater: None,
            theme_attributes: None, root_view: None, fullscreen_area: None,
            extract_frame: None, candidates_frame: None, input_frame: None,
            extract_view_hidden: false, fullscreen_applied: false, last_show_input_requested: false,
            candidates_visibility: 0, views_created: false, decor_view_visible: false,
            decor_view_was_visible: false, in_show_window: false, show_input_requested: false,
            show_input_flags: 0, input_frame_visible: false, input_view: None,
            extract_view: None, extract_edit_text: None, extract_accessories: None,
            extract_action: None, inline_suggestions: None,
            input_started: false, input_editor_info: None,
            input_view_started: false, candidates_view_started: false,
            started_input_connection: None, completions: None, cur_stats: None, back_callback_registered: false,
            ime_dispatcher: None,
        }),
            priv_ops: Arc::new(InputMethodPrivilegedOperations::new()),
            config_tracker: ImsConfigurationTracker::new(),
            navigation: crate::native_abstract_input_method_service::navigation_bar_controller::NavigationBarController::new(weak.clone(), navigation_enabled),
            insets_computer: Arc::new(InsetsComputer(weak.clone())),
            compat_back_callback: Arc::new(CompatBackCallback(weak.clone())),
            tmp_insets: crate::native_abstract_input_method_service::insets::Insets::new(), tmp_location: Mutex::new([0, 0]) });
        base.bind_concrete_input_method_service(Arc::downgrade(&service));
        Ok(service)
    }
    /// Actual superclass constructor fact for the existing Service V4 result.
    pub fn abstract_service(&self) -> &Arc<AbstractInputMethodService> { &self.base }
    /// Original pre-onCreate API. Actual framework properties/resources are read;
    /// Native construction does not force hardware acceleration on or off.
    pub fn enable_hardware_acceleration(&self) -> Result<bool, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.is_some() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Must be called before onCreate()".to_utf16_vec())));
        }
        crate::native_activity_manager_framework::is_high_end_gfx()
    }
    /// Same original allocating Service's Context/virtual capability, bound by
    /// ActivityThread once after its real constructor result and before onCreate.
    pub fn bind_callbacks(&self, callbacks: &Arc<dyn InputMethodServiceCallbacks>) {
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).callbacks,
            Some(Arc::downgrade(callbacks)));
        drop(previous);
    }
    pub(crate) fn callbacks(&self) -> Result<Arc<dyn InputMethodServiceCallbacks>, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).callbacks
            .as_ref().and_then(Weak::upgrade).ok_or_else(|| unpaired("InputMethodService actual attached Service capability"))
    }
    pub(crate) fn active(&self) -> Result<(Arc<dyn InputMethodServiceCallbacks>, Reference), CallbackFailure> {
        let callbacks = self.callbacks()?;
        let source = callbacks.active_reference()?;
        Ok((callbacks, source.into_reference()))
    }
    /// Original superclass onCreate, called by the actual APP override at its
    /// super call, not independently by ActivityThread. The Framework constructor
    /// queries the actual subclass override fact before the original compat gate;
    /// no class-name/reflection approximation or cached IMMS class is used.
    /// # Safety
    /// The actual attached Service/component/image and its Views are live on the
    /// original APP main owner. Every callback uses that same allocating object.
    pub unsafe fn on_create(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let (callbacks, _source) = self.active()?;
        let result = (|| {
            if callbacks.input_method_session_factory_overridden()?
                && native_compatibility_client::is_change_enabled(148_086_656) {
                return Err(native_throwable_sdk::linkage_error_message(Some(
                    &"InputMethodService#onCreateInputMethodSessionInterface() can no longer be overridden!"
                        .to_utf16_vec())));
            }
            native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER, Some("IMS.onCreate"));
            let old_theme = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).theme;
            let theme = native_system_resources_client::select_system_theme(old_theme,
                callbacks.target_sdk_version()?,
                native_system_resources_client::styleables::THEME_INPUTMETHOD,
                native_system_resources_client::styleables::THEME_HOLO_INPUTMETHOD,
                native_system_resources_client::styleables::THEME_DEVICEDEFAULT_INPUTMETHOD,
                native_system_resources_client::styleables::THEME_DEVICEDEFAULT_INPUTMETHOD);
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).theme = theme;
            callbacks.set_theme(theme)?;
            // Service/WindowProviderService super.onCreate is genuinely empty.
            let imm = callbacks.input_method_manager()?;
            let retired = std::mem::replace(&mut self.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).imm, imm);
            drop(retired);
            self.init_settings_observer()?;
            let application = callbacks.application_context()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let resources = application.inherited_base.resources()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let hide_nav = resources.boolean(native_system_resources_client::styleables::CONFIG_HIDENAVBARFORKEYBOARD)
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hide_nav_bar_for_keyboard = hide_nav;
            self.init_configuration_tracker()?;
            let inflater = callbacks.layout_inflater()?;
            let retired = std::mem::replace(&mut self.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).inflater, Some(inflater));
            drop(retired);
            native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER, Some("IMS.initSoftInputWindow"));
            let ids = crate::native_window::DefaultFeatureResources {
                options_panel: native_system_resources_client::styleables::CONFIG_DEFAULTWINDOWFEATUREOPTIONSPANEL,
                context_menu: native_system_resources_client::styleables::CONFIG_DEFAULTWINDOWFEATURECONTEXTMENU,
            };
            let window = crate::native_abstract_input_method_service::soft_input_window::SoftInputWindow::new(callbacks.window_context()?,
                theme, self.base.dispatcher_state(), &ids, || callbacks.window_manager())?;
            let retired = std::mem::replace(&mut self.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).window, Some(window.clone()));
            drop(retired);
            let ime = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_dispatcher.clone();
            window.borrow_on_owner().dialog().set_ime_on_back_invoked_dispatcher(ime);
            self.navigation.on_soft_input_window_created(&window)?;
            let original = window.borrow_on_owner();
            let actual_window = original.window();
            let attributes = actual_window.attributes_reference();
            let lp = attributes.attributes();
            let retired = std::mem::replace(&mut *lp.title.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
                Some(Arc::from("InputMethod".to_utf16_vec())));
            drop(retired);
            use std::sync::atomic::Ordering::Relaxed;
            lp.window_type.store(2011, Relaxed);
            lp.width.store(-1, Relaxed);
            lp.height.store(-2, Relaxed);
            lp.gravity.store(80, Relaxed);
            lp.fit_insets_types.store(3, Relaxed);
            lp.fit_insets_sides.store(7, Relaxed);
            lp.receive_insets_ignoring_z_order.store(true, Relaxed);
            actual_window.set_attributes(&attributes)?;
            let flags = 0x100 | 0x8 | i32::MIN;
            actual_window.set_flags(flags, flags | 0x2)?;
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hide_nav_bar_for_keyboard {
                original.dialog().set_decor_fits_system_windows(false)?;
            }
            self.init_views()?;
            native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
            let controller = Arc::new(crate::native_abstract_input_method_service::inline_suggestion_session_controller::InlineSuggestionSessionController::new(
                Arc::downgrade(self))?);
            let retired = std::mem::replace(&mut self.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).inline_suggestions, Some(controller));
            drop(retired);
            native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
            Ok(())
        })();
        crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeStartupDiag",
            &format!("DIAG tail phase=ime.super_on_create.return service_local={:p} ok={} payload=REDACTED",
                Arc::as_ptr(self), result.is_ok()));
        result
    }
    fn store_root_view(&self, root: crate::native_view::ViewBinding) -> Result<(), CallbackFailure> {
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).root_view.replace(root);
        drop(old);
        Ok(())
    }
    unsafe fn init_views(&self) -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER, Some("IMS.initViews"));
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.initialized = false;
            fields.views_created = false;
            fields.show_input_requested = false;
            fields.show_input_flags = 0;
        }
        let attributes = self.callbacks()?.theme_attributes()?;
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).theme_attributes, Some(attributes));
        drop(retired);
        let inflater = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).inflater.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root_source = inflater.inflate(native_system_resources_client::styleables::INPUT_METHOD_LAYOUT,
            None, false, &crate::native_view::ConstructorResources::framework())?;
        let source = &root_source;
        let root = source.allocation()?;
        self.store_root_view(crate::native_view::ViewBinding::from_allocation(&root))?;
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        window.borrow_on_owner().dialog().set_content_view(Some(root.clone()))?;
        source.with_read(|read| source.view().observer_in_read(read)?
            .add_on_compute_internal_insets_listener(Some(self.insets_computer.clone())))?;
        let fullscreen = crate::native_view::View::find_view_by_id(&root,
            native_system_resources_client::styleables::FULLSCREEN_AREA as i32)?;
        let fullscreen_allocation = fullscreen.as_ref()
            .map(crate::native_view::ViewReference::allocation).transpose()?;
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).fullscreen_area,
            fullscreen_allocation);
        drop(retired);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extract_view_hidden = false;
        let extract = crate::native_view::View::find_view_by_id(&root,
            native_system_resources_client::styleables::EXTRACT_AREA as i32)?;
        let extract_allocation = extract.as_ref().map(crate::native_view::ViewReference::allocation).transpose()?;
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let frame = std::mem::replace(&mut fields.extract_frame, extract_allocation);
            let retired = (frame, fields.extract_view.take(), fields.extract_edit_text.take(),
                fields.extract_accessories.take(), fields.extract_action.take());
            fields.fullscreen_applied = false;
            retired
        };
        drop(retired);
        let candidates = crate::native_view::View::find_view_by_id(&root,
            native_system_resources_client::styleables::CANDIDATES_AREA as i32)?;
        let candidates_allocation = candidates.as_ref()
            .map(crate::native_view::ViewReference::allocation).transpose()?;
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).candidates_frame,
            candidates_allocation);
        drop(retired);
        let input = crate::native_view::View::find_view_by_id(&root,
            native_system_resources_client::styleables::INPUT_AREA as i32)?;
        let input_allocation = input.as_ref().map(crate::native_view::ViewReference::allocation).transpose()?;
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let retired = (std::mem::replace(&mut fields.input_frame, input_allocation), fields.input_view.take());
            fields.input_frame_visible = false;
            retired
        };
        drop(retired);
        extract.ok_or_else(native_throwable_sdk::null_pointer_failure)?.view().set_visibility(8)?;
        let hidden = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.is_fullscreen && !fields.extract_view_hidden { 8 } else { 4 }
        };
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).candidates_visibility = hidden;
        candidates.ok_or_else(native_throwable_sdk::null_pointer_failure)?.view().set_visibility(hidden)?;
        input.ok_or_else(native_throwable_sdk::null_pointer_failure)?.view().set_visibility(8)?;
        self.navigation.on_view_initialized()?;
        native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        Ok(())
    }
    /// Original destruction order. There is deliberately no RAII unregister:
    /// a failure before the original unregister point keeps its committed prefix.
    /// # Safety
    /// Same actual Service/component/image on its original main owner; its Window
    /// and all synchronous/queued callbacks retain their independent original roots.
    pub unsafe fn on_destroy(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let (_, _source) = self.active()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).destroyed = true;
        // AbstractInputMethodService inherits WindowProviderService.onDestroy:
        // detach the SAME constructor token, then clear its callbacks before IMS cleanup.
        self.base.window_provider().on_destroy()?;
        let root = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .root_view.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        root.rooted()?.with_read(|read| root.inherited_view().observer_in_read(read)?
            .remove_on_compute_internal_insets_listener(Some(&self.insets_computer)))?;
        self.do_finish_input()?;
        self.navigation.on_destroy()?;
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        window.dismiss_for_destroy_if_necessary()?;
        let observer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).settings_observer.clone();
        if let Some(observer) = observer {
            observer.unregister()?;
            let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).settings_observer.take();
            drop(retired);
        }
        let token = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).token.clone();
        if let Some(token) = token { crate::native_input_method_interface::privileged_wrapper::registry::remove(Some(&token)); }
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_dispatcher.take();
        drop(retired);
        Ok(())
    }
    fn do_finish_input(&self) -> Result<(), CallbackFailure> {
        crate::native_ime_tracing::get_instance()?.trigger_service_dump(
            Some(&"InputMethodService#doFinishInput".to_utf16_vec()), Some(self), None)?;
        self.finish_views(true)?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_started {
            let inline = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .inline_suggestions.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            inline.notify_on_finish_input()?;
            self.callbacks()?.on_finish_input()?;
        }
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.input_started = false;
            (fields.started_input_connection.take(), fields.completions.take())
        };
        drop(retired);
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ink_window.is_some() {
            return Err(unpaired("InputMethodService original finishStylusHandwriting"));
        }
        self.unregister_compat_back_callback()
    }
    fn finish_views(&self, finishing: bool) -> Result<(), CallbackFailure> {
        let input_view_started = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_view_started;
        if input_view_started {
            let inline = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .inline_suggestions.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            inline.notify_on_finish_input_view()?;
            self.callbacks()?.on_finish_input_view(finishing)?;
        } else if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).candidates_view_started {
            self.callbacks()?.on_finish_candidates_view(finishing)?;
        }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.input_view_started = false;
        fields.candidates_view_started = false;
        Ok(())
    }
    fn unregister_compat_back_callback(&self) -> Result<(), CallbackFailure> {
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).back_callback_registered { return Ok(()); }
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone();
        if let Some(window) = window {
            unsafe { window.borrow_on_owner().dialog().unregister_on_back_invoked_callback(&self.compat_back_callback)?; }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).back_callback_registered = false;
        }
        Ok(())
    }
    fn initialize(&self) -> Result<(), CallbackFailure> {
        let initialized = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).initialized;
        if !initialized {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).initialized = true;
            // Exact normal/throw prefix: true is visible to reentry and retained after failure.
            self.callbacks()?.on_initialize_interface()?;
        }
        Ok(())
    }
    fn init_configuration_tracker(&self) -> Result<(), CallbackFailure> {
        self.config_tracker.initialize_from_service(self.callbacks()?.as_ref())
    }
    fn init_settings_observer(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        // Assignment happens only after the original factory's register call
        // returns normally. An accepted Binder before a later failure keeps its
        // separate same-observer state and whole Service root.
        let observer = crate::native_abstract_input_method_service::settings_observer::SettingsObserver::create_and_register(self)?;
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).settings_observer, Some(observer.clone()));
        drop(retired);
        observer.should_show_ime_with_hard_keyboard()?;
        Ok(())
    }
    /// Original onConfigurationChanged: WindowProviderService dispatch, then the tracker.
    pub fn on_configuration_changed(&self, configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<(), CallbackFailure> {
        self.base.window_provider().on_configuration_changed(configuration)?;
        self.config_tracker.on_configuration_changed(Some(configuration),
            || self.reset_state_for_configuration())
    }
    /// Original resetStateForNewConfiguration: rebuild the views, restart input and restore
    /// the previous window visibility.
    pub(crate) fn reset_state_for_configuration(&self) -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER, Some("IMS.resetStateForNewConfiguration"));
        let result = (|| {
            let (visible, show_flags, showing_input, completions, root) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.decor_view_visible, fields.show_input_flags, fields.show_input_requested,
                    fields.completions.is_some(), fields.root_view.clone())
            };
            let root = root.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // SAFETY: same main-owner Service root and listener as onDestroy's removal.
            root.rooted()?.with_read(|read| unsafe { root.inherited_view().observer_in_read(read) }?
                .remove_on_compute_internal_insets_listener(Some(&self.insets_computer)))?;
            unsafe { self.init_views()?; }
            let input_started = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.input_view_started = false;
                fields.candidates_view_started = false;
                fields.input_started
            };
            if input_started {
                self.do_start_input(self.current_input_connection(), self.current_input_editor_info(), true)?;
            }
            if !visible { return Ok(()); }
            let request = SoftInputRequest { window: None, flags: show_flags, receiver: None,
                stats: self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cur_stats.clone() };
            if showing_input {
                if self.dispatch_on_show_input_requested(show_flags, true)? {
                    self.show_window(true, &request)?;
                    if completions {
                        return Err(unpaired("InputMethodService reset onDisplayCompletions"));
                    }
                } else {
                    self.hide_window(&request)?;
                }
            } else if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).candidates_visibility == 0 {
                self.show_window(false, &request)?;
            } else {
                self.hide_window(&request)?;
            }
            // If user uses hard keyboard, IME button should always be shown.
            let showing = self.on_evaluate_input_view_shown()?;
            self.priv_ops.set_ime_window_status_async(1 | if showing { 2 } else { 0 }, 0)
        })();
        native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        result
    }
    fn attach_token(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).token.is_some() {
            // Original diagnostic evaluates the NEW argument's real Object.toString.
            // Native local Binder diagnostics are not inferred from routing or a class name.
            return Err(unpaired("InputMethodService duplicate attachToken Object.toString"));
        }
        self.base.window_provider().attach_to_window_token(token)?;
        let old = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).token, token.cloned());
        drop(old);
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { window.set_token(token) }
    }
    /// Original final AbstractInputMethodService.onBind with the concrete class factories.
    pub fn on_bind(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        let (_, _source) = self.active()?;
        self.base.on_bind(&ConcreteFactories(Arc::downgrade(self)))
    }
    /// Same constructor-issued SDK object, retaining only original superclass/subclass state.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain_service, release_service, SERVICE_REFERENCE_CLASS.identity()) }
    }
    /// Allocating-owner validation for the concrete constructor, not class-name membership.
    /// # Safety
    /// reference is live from the same Framework InputMethodService constructor; callers
    /// retain its original Service/image during any use of the resulting superclass/state.
    pub unsafe fn from_borrowed_reference(reference: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !reference.has_class(SERVICE_REFERENCE_CLASS.identity()) {
            return Err(unpaired("InputMethodService constructor reference operations"));
        }
        Arc::increment_strong_count(reference.as_ptr().cast::<Self>());
        Ok(Arc::from_raw(reference.as_ptr().cast::<Self>()))
    }
    pub(crate) fn is_concrete_reference(reference: &Reference) -> bool {
        reference.has_class(SERVICE_REFERENCE_CLASS.identity())
    }
}
struct ConcreteFactories(Weak<InputMethodService>);
struct CompatBackCallback(Weak<InputMethodService>);
impl crate::native_phone_window::SystemBackCallback for CompatBackCallback {
    fn is_animation_callback(&self) -> bool { false }
    fn retain_activity(&self) -> Result<native_application_abi::SourceLease, CallbackFailure> {
        self.0.upgrade().ok_or_else(|| unpaired("same IMS compat-back callback enclosing Service"))?
            .callbacks()?.active_reference().map(native_application_abi::SourceLease::Foreign)
    }
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let _source = self.retain_activity()?;
        Ok(format!("{}@{:x}", std::any::type_name::<Self>(), self as *const Self as usize)
            .to_utf16_vec())
    }
    unsafe fn on_back_invoked(&self) -> Result<(), CallbackFailure> {
        let service = self.0.upgrade().ok_or_else(|| unpaired("same IMS compat-back callback enclosing Service"))?;
        let (_, _source) = service.active()?;
        service.compat_handle_back()
    }
}
impl crate::native_ime_tracing::ServiceDumper for InputMethodService {
    fn dump_to_proto(&self, _proto: &mut crate::native_proto_output::Output,
        _ic_proto: Option<&[u8]>) -> Result<(), CallbackFailure> {
        let (_, _source) = self.active()?;
        // This original enabled-only branch reads Window, live Configuration,
        // token and EditorInfo. Do not replace it with an empty successful dump.
        Err(unpaired("original IMS enabled dumpToProto Window/state/EditorInfo body"))
    }
}
struct InsetsComputer(Weak<InputMethodService>);
impl crate::native_view_tree_observer::OnComputeInternalInsetsListener for InsetsComputer {
    fn capture_callback(&self)
        -> Result<Option<native_application_abi::fields::CallbackSource>, CallbackFailure> {
        let service = self.0.upgrade().ok_or_else(|| unpaired("same IMS insets listener enclosing Service"))?;
        let source = service.callbacks()?.active_reference()?;
        Ok(Some(unsafe { native_application_abi::fields::CallbackSource::new(
            native_application_abi::SourceLease::Rust(Arc::new((service, source))), Vec::new()) }))
    }
    unsafe fn on_compute_internal_insets(&self, info: &crate::native_view_tree_observer::InternalInsetsInfo)
        -> Result<(), CallbackFailure> {
        let service = self.0.upgrade().ok_or_else(|| unpaired("same IMS insets listener enclosing Service"))?;
        let (_, _source) = service.active()?;
        service.compute_internal_insets(info)
    }
}
impl AbstractInputMethodServiceCallbacks for ConcreteFactories {
    fn on_create_input_method_interface(&self) -> Result<Option<InputMethodReference>, CallbackFailure> {
        let service = self.0.upgrade().ok_or_else(|| unpaired("same InputMethodService factory root"))?;
        let whole = service.callbacks()?.active_service()?;
        let original: Arc<dyn InputMethod> = Arc::new(InputMethodImpl(Arc::downgrade(&service)));
        Ok(Some(unsafe { InputMethodReference::new(original, whole) }))
    }
    fn create_input_method_service_internal(&self) -> Result<Option<InputMethodServiceInternalReference>, CallbackFailure> {
        let service = self.0.upgrade().ok_or_else(|| unpaired("same InputMethodService internal factory root"))?;
        let whole = service.callbacks()?.active_service()?;
        let original: Arc<dyn InputMethodServiceInternal> = Arc::new(InternalImpl(Arc::downgrade(&service)));
        Ok(Some(unsafe { InputMethodServiceInternalReference::new(original, whole) }))
    }
}
struct InternalImpl(Weak<InputMethodService>);
impl InputMethodServiceInternal for InternalImpl {
    fn context(&self) -> Result<Arc<dyn ServiceContext>, CallbackFailure> {
        self.0.upgrade().ok_or_else(|| unpaired("same InputMethodService internal referent"))?
            .callbacks()?.active_service()
    }
    fn is_service_destroyed(&self) -> bool {
        // Each active wrapper owns the complete enclosing Service before this field read.
        self.0.upgrade().expect("active inner reference roots original InputMethodService")
            .fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).destroyed
    }
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let service = self.0.upgrade().ok_or_else(|| unpaired("same InputMethodService internal referent"))?;
        let (_callbacks, _source) = service.active()?;
        // Native implementation identity: no guessed anonymous Java class index.
        Ok(format!("{}@{:x}", std::any::type_name::<Self>(), self as *const Self as usize as u32)
            .to_utf16_vec())
    }
}
struct InputMethodImpl(Weak<InputMethodService>);
impl InputMethodImpl {
    fn service(&self) -> Result<Arc<InputMethodService>, CallbackFailure> {
        self.0.upgrade().ok_or_else(|| unpaired("original InputMethodImpl lost its complete enclosing Service"))
    }
}
impl InputMethod for InputMethodImpl {
    fn set_soft_input_visibility(&self, show: bool, request: &SoftInputRequest)
        -> Result<(), CallbackFailure> {
        let service = self.service()?;
        let (_, _source) = service.active()?;
        service.set_soft_input_visibility(show, request)
    }
    fn update_editor_tool_type(&self, _tool_type: i32) -> Result<(), CallbackFailure> {
        let service = self.service()?;
        let (_, _source) = service.active()?;
        // LatinIME inherits InputMethodService.onUpdateEditorToolType.
        Ok(())
    }
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let service = self.service()?;
        let (_callbacks, _source) = service.active()?;
        Ok(format!("android.inputmethodservice.InputMethodService$InputMethodImpl@{:x}",
            self as *const Self as usize as u32).to_utf16_vec())
    }
    fn initialize_internal(&self, params: Option<Arc<InitParams>>) -> Result<(), CallbackFailure> {
        let service = self.service()?;
        let (_, _source) = service.active()?;
        native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER, Some("IMS.initializeInternal"));
        let params = params.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.priv_ops.set(params.privileged_operations.clone())?;
        crate::native_input_method_interface::privileged_wrapper::registry::put(params.token.clone(), &service.priv_ops);
        // Nav flags must run before attachToken; the actual controller is still being paired.
        service.navigation_flags_changed(params.navigation_bar_flags)?;
        service.attach_token(params.token.as_ref())?;
        native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        Ok(())
    }
    fn on_nav_button_flags_changed(&self, flags: i32) -> Result<(), CallbackFailure> {
        let service = self.service()?;
        let (_callbacks, _source) = service.active()?;
        service.navigation_flags_changed(flags)
    }
    fn bind_input(&self, binding: Arc<crate::native_input_binding::InputBinding>) -> Result<(), CallbackFailure> {
        let service = self.service()?;
        let (callbacks, _source) = service.active()?;
        native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER, Some("IMS.bindInput"));
        let old = std::mem::replace(&mut service.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).input_binding, Some(binding.clone()));
        drop(old);
        let old = std::mem::replace(&mut service.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).input_connection, binding.connection());
        drop(old);
        let fullscreen = service.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_fullscreen;
        service.priv_ops.report_fullscreen_mode_async(fullscreen)?;
        service.initialize()?;
        callbacks.on_bind_input()?;
        // The getResources argument is evaluated even when the tracker is not initialized.
        service.config_tracker.on_bind_input(callbacks.resources()?.as_ref())?;
        native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        Ok(())
    }
    fn unbind_input(&self) -> Result<(), CallbackFailure> {
        let service = self.service()?;
        let (callbacks, _source) = service.active()?;
        callbacks.on_unbind_input()?;
        let binding = service.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_binding.take();
        drop(binding);
        let connection = service.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_connection.take();
        drop(connection);
        if service.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ink_window.is_some() {
            return Err(unpaired("InputMethodService same InkWindow removal"));
        }
        Ok(())
    }
    fn dispatch_start_input(&self, connection: Option<Arc<RemoteInputConnection>>, params: Arc<StartInputParams>)
        -> Result<(), CallbackFailure> {
        self.service()?.dispatch_start_input(connection, params)
    }
    fn create_session(&self, callback: Arc<dyn SessionCallback>) -> Result<(), CallbackFailure> {
        let service = self.service()?;
        let (_, source) = service.active()?;
        let session: Arc<dyn InputMethodSession> = Arc::new(InputMethodSessionImpl {
            identity: native_handler_runtime::ObjectToken::new(), identity_hash: once_cell::sync::OnceCell::new(),
            abstract_session: AbstractInputMethodSession::new(), service,
            source: unsafe { SharedReference::from_owned(source.clone()) },
        });
        callback.session_created(Some(session))
    }
    fn set_session_enabled(&self, session: Arc<dyn InputMethodSession>, enabled: bool) -> Result<(), CallbackFailure> {
        // Original AbstractInputMethodService base sets its actual AbstractInputMethodSessionImpl.
        session.abstract_session().set_enabled(enabled);
        Ok(())
    }
}
struct SessionKeyCallbacks<'a> {
    service: &'a InputMethodService,
    callbacks: Arc<dyn InputMethodServiceCallbacks>,
}

impl SessionKeyCallbacks<'_> {
    fn call_concrete_ime(&self, event: &KeyEvent, down: bool) -> Result<(), CallbackFailure> {
        self.callbacks.on_key_before_super(crate::native_abstract_input_method_service::service_abi::KeyArguments {
            code: event.key_code(), meta_state: event.meta_state(),
            canceled: event.is_canceled(), down,
        })
    }
}

impl KeyCallback for SessionKeyCallbacks<'_> {
    unsafe fn on_key_down(&self, _: i32, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        self.call_concrete_ime(event, true)?;
        if event.key_code() == 4 {
            self.service.check_extract_back()?;
            let handled = self.service.handle_back(false)?;
            if handled { event.start_tracking(); }
            return Ok(handled);
        }
        self.service.dispatch_extracted_movement()
    }

    unsafe fn on_key_up(&self, _: i32, event: &KeyEvent) -> Result<bool, CallbackFailure> {
        self.call_concrete_ime(event, false)?;
        if event.key_code() == 4 {
            self.service.check_extract_back()?;
            return if event.is_tracking() && !event.is_canceled() {
                self.service.handle_back(true)
            } else { Ok(false) };
        }
        self.service.dispatch_extracted_movement()
    }

    unsafe fn on_key_long_press(&self, _: i32, _: &KeyEvent) -> Result<bool, CallbackFailure> {
        Ok(false)
    }

    unsafe fn on_key_multiple(&self, _: i32, _: i32, _: &KeyEvent) -> Result<bool, CallbackFailure> {
        self.service.dispatch_extracted_movement()
    }
}

struct InputMethodSessionImpl {
    identity: native_handler_runtime::ObjectToken,
    identity_hash: once_cell::sync::OnceCell<i32>,
    abstract_session: AbstractInputMethodSession,
    // Original non-static Session retains its SAME complete enclosing Service.
    // No Service member stores this Session; there is no strong inward cycle.
    service: Arc<InputMethodService>,
    // Retires after the service, including the actual APP destructor RETURN.
    source: SharedReference,
}
impl InputMethodSession for InputMethodSessionImpl {
    fn update_extracted_text(&self, _token: i32,
        text: Option<Arc<crate::native_editor_info::extracted_text::ExtractedText>>) -> Result<(), CallbackFailure> {
        if !self.abstract_session.is_enabled() { return Ok(()); }
        let _active = self.service.active()?;
        if text.is_some() && self.service.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .extract_edit_text.is_some() {
            return Err(unpaired("InputMethodService extracted-editor apply update"));
        }
        Ok(())
    }
    fn update_selection(&self, old: [i32; 2], new: [i32; 2], composing: [i32; 2])
        -> Result<(), CallbackFailure> {
        if !self.abstract_session.is_enabled() { return Ok(()); }
        let (callbacks, _source) = self.service.active()?;
        let extracted = {
            let fields = self.service.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.extract_edit_text.is_some() && fields.is_fullscreen
        };
        if extracted {
            return Err(unpaired("InputMethodService extracted-editor selection callback"));
        }
        callbacks.on_update_selection(old, new, composing)
    }
    fn view_clicked(&self, _focus_changed: bool) -> Result<(), CallbackFailure> {
        if !self.abstract_session.is_enabled() { return Ok(()); }
        // The running LatinIME inherits InputMethodService.onViewClicked,
        // whose base implementation is empty.
        let _active = self.service.active()?;
        Ok(())
    }
    fn object_token(&self) -> native_handler_runtime::ObjectToken { self.identity }
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        let hash = *self.identity_hash.get_or_init(|| {
            extern "C" { fn arc4random() -> u32; }
            (unsafe { arc4random() } & 0x7fff_ffff).max(1) as i32
        });
        native_object_sdk::default_to_string("android.inputmethodservice.InputMethodService$InputMethodSessionImpl", hash)
    }
    fn abstract_session(&self) -> &AbstractInputMethodSession { &self.abstract_session }
    fn dispatch_key_event(&self, sequence: i32, event: &crate::native_input_event::InputEventReference,
        callback: &Arc<dyn EventCallback>) -> Result<(), CallbackFailure> {
        let key = event.event().as_any().downcast_ref::<KeyEvent>()
            .ok_or_else(|| unpaired("non-KeyEvent sent to InputMethodSession.dispatchKeyEvent"))?;
        let (callbacks, _source) = self.service.active()?;
        let state = self.service.base.dispatcher_state();
        let receiver = SessionKeyCallbacks { service: self.service.as_ref(), callbacks };
        // This is the same HandlerCaller and pending event that delivered the key.
        let handled = unsafe { key.dispatch(&receiver, Some(&state), Some(self.identity))? };
        unsafe { callback.finished_event(sequence, handled) }
    }
    fn dispatch_trackball_event(&self, sequence: i32, event: &crate::native_input_event::InputEventReference,
        callback: &Arc<dyn EventCallback>) -> Result<(), CallbackFailure> {
        self.service.dispatch_trackball_event(sequence, event, callback)
    }
    fn dispatch_generic_motion_event(&self, sequence: i32, event: &crate::native_input_event::InputEventReference,
        callback: &Arc<dyn EventCallback>) -> Result<(), CallbackFailure> {
        self.service.dispatch_generic_motion_event(sequence, event, callback)
    }
    fn remove_ime_surface(&self) -> Result<(), CallbackFailure> {
        self.service.schedule_ime_surface_removal()
    }
    fn finish_input(&self) -> Result<(), CallbackFailure> {
        if self.abstract_session.is_enabled() { self.service.do_finish_input()?; }
        Ok(())
    }
}
// These are not successful stand-ins. The actual Window/navigation/start/event
// consumers are being implemented in this same isolated component group.
impl InputMethodService {
    pub(crate) fn is_input_view_shown(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_view_visible
    }

    fn set_soft_input_visibility(&self, show: bool, request: &SoftInputRequest)
        -> Result<(), CallbackFailure> {
        let tracker = crate::native_ime_tracker::for_logging()?;
        let stats = request.stats.as_deref();
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).cur_stats, request.stats.clone());
        drop(retired);
        let result = tracker.on_progress(stats, if show { 13 } else { 14 }).and_then(|()| {
            let was_visible = self.is_input_view_shown();
            let operation = if show { "showSoftInput" } else { "hideSoftInput" };
            native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER,
                Some(if show { "IMS.showSoftInput" } else { "IMS.hideSoftInput" }));
            let result = (|| {
                crate::native_ime_tracing::get_instance()?.trigger_service_dump(
                    Some(&format!("InputMethodService.InputMethodImpl#{operation}").to_utf16_vec()), Some(self), None)?;
                if show {
                    self.show_soft_input(request)?;
                } else {
                    self.hide_soft_input(request)?;
                }
                let visible = self.is_input_view_shown();
                let code = if visible == was_visible { i32::from(!visible) }
                    else if visible { 2 } else { 3 };
                if let Some(receiver) = request.receiver.as_ref().and_then(Option::as_ref) {
                    let receiver = crate::native_result_receiver::result_interface_from_binder(receiver.clone())
                        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
                    if let Err(failure) = receiver.send(code, None) {
                        if !native_binder_death::is_remote_callback_failure(&failure) { return Err(failure); }
                    }
                }
                Ok(())
            })();
            native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
            result
        });
        // Only a configuration reset inside this request may reuse its tracking token.
        let completed = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .cur_stats.take();
        drop(completed);
        result
    }

    /// Original dispatchOnShowInputRequested.
    fn dispatch_on_show_input_requested(&self, flags: i32, config_change: bool) -> Result<bool, CallbackFailure> {
        let can_show = self.on_show_input_requested(flags, config_change)?;
        self.inline_suggestions()?.notify_on_show_input_requested()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).show_input_flags =
            if can_show { flags } else { 0 };
        Ok(can_show)
    }

    fn show_soft_input(&self, request: &SoftInputRequest) -> Result<(), CallbackFailure> {
        let can_show = self.dispatch_on_show_input_requested(request.flags, false)?;
        let tracker = crate::native_ime_tracker::for_logging()?;
        let stats = request.stats.as_deref();
        if !can_show {
            tracker.on_failed(stats, 15)?;
            return self.priv_ops.set_ime_window_status_async(self.ime_window_status(), 0);
        }
        tracker.on_progress(stats, 15)?;
        self.show_window(true, request)?;
        self.priv_ops.set_ime_window_status_async(self.ime_window_status(), 0)
    }

    fn inline_suggestions(&self) -> Result<Arc<crate::native_abstract_input_method_service::inline_suggestion_session_controller::InlineSuggestionSessionController>,
        CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).inline_suggestions.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn on_evaluate_input_view_shown(&self) -> Result<bool, CallbackFailure> {
        let observer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .settings_observer.clone();
        let Some(observer) = observer else {
            crate::native_log_output::warning(crate::native_log_output::MAIN, "InputMethodService",
                "onEvaluateInputViewShown: mSettingsObserver must not be null here.");
            return Ok(false);
        };
        if observer.should_show_ime_with_hard_keyboard()? { return Ok(true); }
        let resources = self.callbacks()?.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = resources.configuration()?;
        Ok(configuration.keyboard() == 1 || configuration.hard_keyboard_hidden() == 2)
    }

    /// Original superclass implementation, also called by the APP override.
    pub fn on_evaluate_fullscreen_mode(&self) -> Result<bool, CallbackFailure> {
        let resources = self.callbacks()?.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if resources.configuration()?.orientation() != 2 { return Ok(false); }
        if let Some(editor) = self.current_input_editor_info() {
            let fields = editor.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.ime_options & 0x0200_0000 != 0 || fields.internal_ime_options & 1 != 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn on_show_input_requested(&self, flags: i32, config_change: bool) -> Result<bool, CallbackFailure> {
        if !self.on_evaluate_input_view_shown()? { return Ok(false); }
        if flags & 1 != 0 { return Ok(true); }
        if !config_change && self.callbacks()?.on_evaluate_fullscreen_mode()? && !self.is_input_view_shown() {
            return Ok(false);
        }
        let observer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .settings_observer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if observer.should_show_ime_with_hard_keyboard()? { return Ok(true); }
        let resources = self.callbacks()?.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(resources.configuration()?.keyboard() == 1)
    }

    fn show_window(&self, show_input: bool, request: &SoftInputRequest) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_show_window {
            crate::native_log_output::warning(crate::native_log_output::MAIN, "InputMethodService",
                "Re-entrance in to showWindow");
            return Ok(());
        }
        crate::native_ime_tracing::get_instance()?.trigger_service_dump(
            Some(&"InputMethodService#showWindow".to_utf16_vec()), Some(self), None)?;
        native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER, Some("IMS.showWindow"));
        let (previous, start_extracting) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.in_show_window = true;
            fields.decor_view_was_visible = fields.decor_view_visible;
            let previous = if fields.decor_view_visible {
                1 | if fields.window_visible { 2 } else { 4 }
            } else { 0 };
            fields.decor_view_visible = true;
            let start_extracting = !fields.show_input_requested && fields.input_started && show_input;
            if start_extracting { fields.show_input_requested = true; }
            (previous, start_extracting)
        };
        self.initialize()?;
        self.callbacks()?.update_fullscreen_mode()?;
        self.update_input_view_shown()?;
        let create_views = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let create = !fields.views_created;
            fields.views_created = true;
            create
        };
        // LatinIME inherits the original onCreateCandidatesView returning null.
        if create_views { self.initialize()?; }
        self.start_visible_view(false)?;
        if start_extracting { self.start_extracting_text_if_needed()?; }
        let status = self.ime_window_status();
        if previous != status { self.priv_ops.set_ime_window_status_async(status, 0)?; }
        self.navigation.on_window_shown()?;
        self.callbacks()?.on_window_shown()?;
        let window = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.window_visible = true;
            fields.window.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        };
        unsafe { window.show()?; }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_view_was_visible = true;
        self.apply_ime_insets_visibility(request, true)?;
        self.cancel_ime_surface_removal();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_show_window = false;
        native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        self.register_compat_back_callback(&window)
    }

    fn ime_window_status(&self) -> i32 {
        1 | if self.is_input_view_shown() { 2 } else { 0 }
    }
    pub(crate) unsafe fn set_navigation_bar_color(&self, color: i32) -> Result<(), CallbackFailure> {
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        window.borrow_on_owner().dialog().set_navigation_bar_color(color)
    }

    pub(crate) unsafe fn set_window_height(&self, height: i32)
        -> Result<(), CallbackFailure> {
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let owner = window.borrow_on_owner();
        let window = owner.window();
        let attributes = window.attributes();
        let previous = attributes.height.load(std::sync::atomic::Ordering::Relaxed);
        if previous != height {
            let width = attributes.width.load(std::sync::atomic::Ordering::Relaxed);
            window.set_layout(width, height)?;
        }
        Ok(())
    }

    fn register_compat_back_callback(&self, window: &SoftInputWindowReference) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).back_callback_registered {
            return Ok(());
        }
        unsafe { window.borrow_on_owner().dialog().register_default_back_callback(self.compat_back_callback.clone())?; }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).back_callback_registered = true;
        Ok(())
    }

    fn update_input_view_shown(&self) -> Result<(), CallbackFailure> {
        let requested = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).show_input_requested;
        let shown = requested && self.on_evaluate_input_view_shown()?;
        let (frame, needs_view) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.input_frame_visible == shown || !fields.decor_view_visible { return Ok(()); }
            fields.input_frame_visible = shown;
            (fields.input_frame.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?, fields.input_view.is_none())
        };
        unsafe { frame.inherited_view().set_visibility(if shown { 0 } else { 8 })?; }
        if !needs_view { return Ok(()); }
        self.initialize()?;
        let Some(view) = self.callbacks()?.on_create_input_view()? else { return Ok(()); };
        self.callbacks()?.set_input_view(&view)
    }

    pub(crate) unsafe fn set_input_view(&self, view: &crate::native_view::ViewReference)
        -> Result<(), CallbackFailure> {
        let (_callbacks, _source) = self.active()?;
        let frame = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_frame.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let allocation = view.allocation()?;
        let group = frame.inherited_group().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let frame_source = frame.inherited_view().reference()?;
        group.remove_all_views(Some(&frame_source))?;
        group.add_view_in_source(Some(allocation.clone()), -1, crate::native_frame_layout::LayoutParams::new(-1, -2),
            Some(view), Some(&frame_source))?;
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_view.replace(allocation);
        drop(retired);
        Ok(())
    }

    /// Original superclass updateFullscreenMode. The evaluation dispatches to the concrete IME.
    pub fn update_fullscreen_mode(&self) -> Result<(), CallbackFailure> {
        let requested = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).show_input_requested;
        let fullscreen = requested && self.callbacks()?.on_evaluate_fullscreen_mode()?;
        let (changed_request, apply) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let apply = fields.is_fullscreen != fullscreen || !fields.fullscreen_applied;
            fields.is_fullscreen = fullscreen;
            (requested != fields.last_show_input_requested, apply)
        };
        if apply {
            self.priv_ops.report_fullscreen_mode_async(fullscreen)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fullscreen_applied = true;
            self.initialize()?;
            let (area, extract, candidates) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.fullscreen_area.clone(), fields.extract_frame.clone(), fields.candidates_visibility)
            };
            if fullscreen { return Err(unpaired("InputMethodService fullscreen extract view and theme background")); }
            let area = area.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let extract = extract.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let params = area.inherited_view().layout_params()
                .and_then(|params| params.group_parameters().cloned())
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { area.inherited_view().set_background_drawable(None)?; }
            params.base().set_height(-2);
            params.set_linear_weight(0.0)?;
            area.inherited_view().set_layout_params(Some(params))?;
            unsafe {
                extract.inherited_view().set_visibility(8)?;
                area.inherited_view().set_visibility(candidates)?;
            }
        }
        if changed_request || apply {
            let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .window.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { window.borrow_on_owner().window().set_layout(-1, if fullscreen { -1 } else { -2 })?; }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_show_input_requested = requested;
        }
        Ok(())
    }

    fn start_visible_view(&self, restarting: bool) -> Result<(), CallbackFailure> {
        let input = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.show_input_requested {
                if !restarting && fields.input_view_started { return Ok(()); }
                fields.input_view_started = true;
                true
            } else {
                if !restarting && fields.candidates_view_started { return Ok(()); }
                fields.candidates_view_started = true;
                false
            }
        };
        let editor = self.current_input_editor_info();
        if input {
            self.inline_suggestions()?.notify_on_start_input_view()?;
            self.callbacks()?.on_start_input_view(editor.as_ref(), restarting)
        } else {
            self.callbacks()?.on_start_candidates_view(editor.as_ref(), restarting)
        }
    }

    fn start_extracting_text_if_needed(&self) -> Result<(), CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.extract_edit_text.is_some() && fields.input_started && fields.is_fullscreen {
            return Err(unpaired("InputMethodService fullscreen startExtractingText editor request"));
        }
        Ok(())
    }

    fn apply_ime_insets_visibility(&self, request: &SoftInputRequest, visible: bool)
        -> Result<(), CallbackFailure> {
        crate::native_ime_tracing::get_instance()?.trigger_service_dump(
            Some(&"InputMethodService#applyVisibilityInInsetsConsumerIfNecessary".to_utf16_vec()),
            Some(self), None)?;
        crate::native_ime_tracker::for_logging()?.on_progress(request.stats.as_deref(), 16)?;
        self.priv_ops.apply_ime_visibility_async(request.window.clone(), visible, request.stats.clone())
    }

    fn hide_soft_input(&self, request: &SoftInputRequest) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.show_input_flags = 0;
            fields.show_input_requested = false;
        }
        self.hide_window(request)
    }
    /// Original hideWindow/hideWindowWithToken body.
    fn hide_window(&self, request: &SoftInputRequest) -> Result<(), CallbackFailure> {
        crate::native_ime_tracing::get_instance()?.trigger_service_dump(
            Some(&"InputMethodService#hideWindow".to_utf16_vec()), Some(self), None)?;
        self.priv_ops.set_ime_window_status_async(0, 0)?;
        self.apply_ime_insets_visibility(request, false)?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.window_visible = false;
        }
        self.finish_views(false)?;
        let (decor_visible, fullscreen, input) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.decor_view_visible, fields.is_fullscreen, fields.input_view.clone())
        };
        if decor_visible {
            if let Some(input) = input {
                let rooted = input.inherited_view().reference()?;
                rooted.with_read(|read| unsafe { input.dispatch_window_visibility_changed(8, Some(read)) })?;
            }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_view_visible = false;
            self.callbacks()?.on_window_hidden()?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_view_was_visible = false;
        }
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.last_was_in_fullscreen_mode = fullscreen;
        }
        self.callbacks()?.update_fullscreen_mode()?;
        self.unregister_compat_back_callback()
    }

    /// Original mInputEditorInfo, not the incoming request, last binding or a
    /// manufactured non-editor. doStartInput is its sole original assignment.
    pub(crate) fn current_input_editor_info(&self) -> Option<Arc<crate::native_editor_info::EditorInfo>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_editor_info.clone()
    }
    /// Original isFullscreenMode field read, without running evaluate/update.
    pub(crate) fn is_fullscreen_mode(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_fullscreen
    }
    unsafe fn compute_internal_insets(&self, info: &crate::native_view_tree_observer::InternalInsetsInfo)
        -> Result<(), CallbackFailure> {
        self.callbacks()?.on_compute_insets(&self.tmp_insets)?;
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).views_created {
            self.tmp_insets.set_visible_top(0);
        }
        if self.is_extract_view_shown() {
            let height = self.decor_view()?.view().height();
            info.set_content_top(height);
            info.set_visible_top(height);
            info.touchable_region().lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_empty();
            info.set_touchable_insets(0);
        } else {
            info.set_content_top(self.tmp_insets.content_top());
            info.set_visible_top(self.tmp_insets.visible_top());
            self.tmp_insets.copy_region_to(&mut info.touchable_region().lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner));
            info.set_touchable_insets(self.tmp_insets.touchable_insets());
        }
        self.navigation.update_touchable_insets(&self.tmp_insets, info)?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_frame.is_some() {
            self.set_ime_exclusion_rect(self.tmp_insets.visible_top())?;
        }
        Ok(())
    }
    pub(crate) fn is_extract_view_shown(&self) -> bool {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.is_fullscreen && !fields.extract_view_hidden
    }
    fn has_visible_extract_editor(&self) -> bool {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.is_fullscreen && !fields.extract_view_hidden && fields.decor_view_visible
            && fields.extract_edit_text.is_some()
    }

    fn dispatch_extracted_movement(&self) -> Result<bool, CallbackFailure> {
        if self.has_visible_extract_editor() {
            return Err(unpaired("InputMethodService extract editor MovementMethod dispatch"));
        }
        Ok(false)
    }

    fn check_extract_back(&self) -> Result<(), CallbackFailure> {
        if self.has_visible_extract_editor() {
            return Err(unpaired("InputMethodService extract editor Back text action mode"));
        }
        Ok(())
    }

    unsafe fn compat_handle_back(&self) -> Result<(), CallbackFailure> {
        const KEYCODE_BACK: i32 = 4;
        const FLAG_FROM_SYSTEM: i32 = 0x8;
        const FLAG_VIRTUAL_HARD_KEY: i32 = 0x40;
        const FLAG_TRACKING: i32 = 0x200;
        const FLAG_START_TRACKING: i32 = 0x4000_0000;
        const SOURCE_KEYBOARD: i32 = 0x101;
        let visible = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .decor_view_visible;
        if !visible {
            crate::native_log_output::error(crate::native_log_output::MAIN, "InputMethodService",
                "Back callback invoked on a hidden IME. Removing the callback...");
            return self.unregister_compat_back_callback();
        }
        let callbacks = SessionKeyCallbacks { service: self, callbacks: self.callbacks()? };
        let create_back_key = |action, tracking| {
            let now = native_handler_runtime::uptime_millis() as i64;
            let flags = FLAG_FROM_SYSTEM | FLAG_VIRTUAL_HARD_KEY
                | if tracking { FLAG_TRACKING } else { 0 };
            KeyEvent::new(now, now, action, KEYCODE_BACK, 0, 0, -1, 0, flags, SOURCE_KEYBOARD)
        };
        let down = create_back_key(0, false);
        callbacks.on_key_down(KEYCODE_BACK, &down)?;
        let up = create_back_key(1, down.flags() & FLAG_START_TRACKING != 0);
        callbacks.on_key_up(KEYCODE_BACK, &up)?;
        Ok(())
    }

    fn hide_candidates_for_back(&self) -> Result<(), CallbackFailure> {
        let visibility = if self.is_extract_view_shown() { 8 } else { 4 };
        let frame = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.candidates_visibility == visibility {
                return Ok(());
            }
            fields.candidates_frame.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?
        };
        // Key callbacks run on the IME's original MAIN owner and retain its current frame.
        unsafe { frame.inherited_view().set_visibility(visibility)?; }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .candidates_visibility = visibility;
        Ok(())
    }

    fn handle_back(&self, execute: bool) -> Result<bool, CallbackFailure> {
        let (show_input, decor_visible, candidates_visible) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.show_input_requested, fields.decor_view_visible, fields.candidates_visibility == 0)
        };
        if !execute { return Ok(show_input || decor_visible); }
        if show_input {
            const HIDE_SOFT_INPUT_BY_BACK_KEY: i32 = 29;
            crate::native_ime_tracing::get_instance()?.trigger_service_dump(
                Some(&"InputMethodService#requestHideSelf".to_utf16_vec()), Some(self), None)?;
            self.priv_ops.hide_my_soft_input(0, HIDE_SOFT_INPUT_BY_BACK_KEY)?;
            return Ok(true);
        }
        if !decor_visible { return Ok(false); }
        if candidates_visible {
            self.hide_candidates_for_back()?;
        }
        // Back enters from the IME's own callback without a Binder visibility request.
        self.hide_window(&SoftInputRequest { window: None, stats: None, flags: 0, receiver: None })?;
        Ok(true)
    }
    pub(crate) unsafe fn decor_view(&self) -> Result<crate::native_view::ViewReference, CallbackFailure> {
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        window.borrow_on_owner().window().get_decor_view()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn navigation_inflater(&self) -> Result<crate::native_layout_inflater::LayoutInflaterReference, CallbackFailure> {
        let inflater = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .inflater.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        inflater.reference()
    }

    pub(crate) fn navigation_input_frame(&self) -> Option<Arc<crate::native_view::View>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_frame.clone()
            .map(|frame| frame.inherited_view())
    }

    pub(crate) fn show_nav_ime_picker(&self) -> Result<(), CallbackFailure> {
        let manager = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).imm.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_input_method_manager::InputMethodManager::from_reference(&manager)
            .show_input_method_picker_locked()
    }

    pub(crate) unsafe fn dispatch_nav_back(&self, action: i32, down_time: i64, now: i64, flags: i32)
        -> Result<bool, CallbackFailure> {
        use crate::native_input_event::InputEvent;
        let repeat = i32::from(flags & 0x80 != 0);
        let event = KeyEvent::new(down_time, now, action, 4, repeat, 0, -1, 0, flags | 0x2 | 0x40, 0x101);
        let decor = self.decor_view()?;
        if let Some(context) = decor.view().context() {
            if let Some(display) = context.display()? { event.set_display_id(display.id()); }
        }
        let receiver = SessionKeyCallbacks { service: self, callbacks: self.callbacks()? };
        let handled = if action == 0 { receiver.on_key_down(4, &event)? }
            else { receiver.on_key_up(4, &event)? };
        let tracking = action == 0 && repeat == 0 && handled && event.flags() & 0x4000_0000 != 0;
        if !handled {
            if let Some(connection) = self.current_input_connection() {
                connection.send_key_event(Some(event))?;
            }
        }
        Ok(tracking)
    }
    /// Original superclass implementation. The actual LatinIME override invokes
    /// this at its super call, not before or instead of its own callback.
    /// # Safety
    /// Original Service main owner and complete Service/Window/image source.
    pub unsafe fn on_compute_insets(&self, out: &crate::native_abstract_input_method_service::insets::Insets) -> Result<(), CallbackFailure> {
        native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER, Some("IMS.onComputeInsets"));
        let input = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_frame.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if input.inherited_view().visibility() == 0 {
            // getLocationInWindow performs only same hierarchy/native geometry
            // reads, not APP virtual callbacks. This guards the SAME mTmpLocation.
            input.inherited_view().location_in_window(Some(&mut *self.tmp_location.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)))?;
        } else {
            let height = self.decor_view()?.view().height();
            self.tmp_location.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[1] = height;
        }
        let fullscreen = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_fullscreen;
        if fullscreen { out.set_content_top(self.decor_view()?.view().height()); }
        else { out.set_content_top(self.tmp_location.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[1]); }
        let candidates = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .candidates_frame.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if candidates.inherited_view().visibility() == 0 {
            candidates.inherited_view().location_in_window(Some(&mut *self.tmp_location.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)))?;
        }
        out.set_visible_top(self.tmp_location.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[1]);
        out.set_touchable_insets(2);
        out.clear_region();
        native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        Ok(())
    }
    unsafe fn set_ime_exclusion_rect(&self, visible_top: i32) -> Result<(), CallbackFailure> {
        let input = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_frame.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root = input.inherited_view().root_view()?;
        let system = root.view().get_root_window_insets()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.get_insets(16);
        let rects = crate::native_window_session_client::KeepClearRectList::from_elements(vec![
            Some(Arc::new(Mutex::new(crate::native_rect::Rect { left: 0, top: visible_top,
                right: system.left, bottom: root.view().height() }))),
            Some(Arc::new(Mutex::new(crate::native_rect::Rect { left: root.view().width().wrapping_sub(system.right),
                top: visible_top, right: root.view().width(), bottom: root.view().height() }))),
        ]);
        root.view().set_system_gesture_exclusion_rects(Some(&rects))
    }
    fn navigation_flags_changed(&self, flags: i32) -> Result<(), CallbackFailure> {
        self.navigation.on_nav_button_flags_changed(flags)
    }
    fn dispatch_start_input(&self, connection: Option<Arc<RemoteInputConnection>>, params: Arc<StartInputParams>)
        -> Result<(), CallbackFailure> {
        let (_, _source) = self.active()?;
        self.priv_ops.report_start_input_async(params.start_input_token.clone())?;
        self.navigation.on_nav_button_flags_changed(params.navigation_bar_flags)?;
        native_trace_client::trace_begin(TRACE_TAG_WINDOW_MANAGER,
            Some(if params.restarting { "IMS.restartInput" } else { "IMS.startInput" }));
        self.do_start_input(connection.map(|connection|
            connection as Arc<dyn crate::native_input_binding::InputConnection>),
            params.editor_info.clone(), params.restarting)?;
        native_trace_client::trace_end(TRACE_TAG_WINDOW_MANAGER);
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).ime_dispatcher,
            params.ime_dispatcher.clone());
        drop(retired);
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone();
        if let Some(window) = window {
            unsafe { window.borrow_on_owner().dialog()
                .set_ime_on_back_invoked_dispatcher(params.ime_dispatcher.clone()); }
        }
        Ok(())
    }
    fn do_start_input(&self, connection: Option<Arc<dyn crate::native_input_binding::InputConnection>>,
        info: Option<Arc<crate::native_editor_info::EditorInfo>>, restarting: bool) -> Result<(), CallbackFailure> {
        if !restarting && self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_started {
            self.do_finish_input()?;
        }
        crate::native_ime_tracing::get_instance()?.trigger_service_dump(
            Some(&"InputMethodService#doStartInput".to_utf16_vec()), Some(self), None)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_started = true;
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).started_input_connection, connection);
        drop(retired);
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).input_editor_info, info.clone());
        drop(retired);
        self.initialize()?;
        let package = info.as_ref().and_then(|info| info.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).package_name.clone());
        let field = info.as_ref().and_then(|info| info.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).autofill_id.clone());
        let inline = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .inline_suggestions.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        inline.notify_on_start_input(package, field)?;
        self.callbacks()?.on_start_input(info.as_ref(), restarting)?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_view_visible {
            if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).show_input_requested {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_view_started = true;
                inline.notify_on_start_input_view()?;
                let editor = self.current_input_editor_info();
                self.callbacks()?.on_start_input_view(editor.as_ref(), restarting)?;
                self.start_extracting_text_if_needed()?;
            } else if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).candidates_visibility == 0 {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).candidates_view_started = true;
                let editor = self.current_input_editor_info();
                self.callbacks()?.on_start_candidates_view(editor.as_ref(), restarting)?;
            }
        }
        Ok(())
    }
    /// Original superclass onFinishInput, with started connection preferred to
    /// the binding fallback. The bool return of finishComposingText is ignored.
    pub fn on_finish_input(&self) -> Result<(), CallbackFailure> {
        let (_, _source) = self.active()?;
        if let Some(connection) = self.current_input_connection() {
            let _ = connection.finish_composing_text()?;
        }
        Ok(())
    }

    pub(crate) fn current_input_connection(&self) -> Option<Arc<dyn crate::native_input_binding::InputConnection>> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.started_input_connection.clone().or_else(|| fields.input_connection.clone())
    }
    /// Original superclass onFinishInputView finishes composition on a view-only hide.
    pub(crate) fn on_finish_input_view(&self, finishing: bool) -> Result<(), CallbackFailure> {
        if !finishing {
            self.on_finish_input()?;
        }
        Ok(())
    }
    fn dispatch_trackball_event(&self, _sequence: i32, _event: &crate::native_input_event::InputEventReference,
        _callback: &Arc<dyn EventCallback>) -> Result<(), CallbackFailure> { Err(unpaired("original InputMethodService.onTrackballEvent")) }
    fn dispatch_generic_motion_event(&self, _sequence: i32, _event: &crate::native_input_event::InputEventReference,
        _callback: &Arc<dyn EventCallback>) -> Result<(), CallbackFailure> { Err(unpaired("original InputMethodService.onGenericMotionEvent")) }
    fn schedule_ime_surface_removal(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.show_input_requested || fields.window_visible || fields.window.is_none()
                || fields.ime_surface_remover.is_some() { return Ok(()); }
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface_handler.is_none() {
            let handler = self.callbacks()?.main_handler()?.create_handler(false, false);
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).surface_handler = Some(handler);
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_was_in_fullscreen_mode {
            return self.remove_ime_surface();
        }
        let runnable = Arc::new(ImeSurfaceRemover { service: Arc::downgrade(self), token: CallbackToken::new() });
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_surface_remover = Some(runnable.clone());
        let handler = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .surface_handler.clone().expect("same original lazy mHandler assigned above");
        let (_, source) = self.active()?;
        let dispatch = Arc::new(QueuedImeSurfaceRemover { runnable: runnable.clone(),
            _service: self.clone(), source: unsafe { SharedReference::from_owned(source.clone()) } });
        // Mature queue source admission separately pins the outer APP through
        // dispatch, cancellation, refusal/discard and Message.recycle, after event.take().
        match handler.typed(dispatch).send_delayed_with_source((), TIMEOUT_SURFACE_REMOVAL_MILLIS,
            MessageOptions { callback_token: Some(runnable.token), ..MessageOptions::default() }, &source) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Original ignored postDelayed(false).
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn cancel_ime_surface_removal(&self) {
        let (handler, runnable) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.surface_handler.clone(), fields.ime_surface_remover.clone())
        };
        if let (Some(handler), Some(runnable)) = (handler, runnable) {
            handler.remove_callbacks(runnable.token, None);
        }
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_surface_remover.take();
        drop(retired);
    }

    fn remove_ime_surface(&self) -> Result<(), CallbackFailure> {
        self.cancel_ime_surface_removal();
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone();
        if let Some(window) = window {
            // Session HandlerCaller / the same-main-Looper Runnable owns this call.
            unsafe { window.hide()?; }
        }
        Ok(())
    }
}
#[derive(Debug)]
struct Unpaired(&'static str);
impl std::fmt::Display for Unpaired {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { out.write_str(self.0) }
}
impl std::error::Error for Unpaired {}
pub(crate) fn unpaired(message: &'static str) -> CallbackFailure { CallbackFailure::new(Unpaired(message)) }
// API: C:android.inputmethodservice.InputMethodService#<init>()
unsafe extern "C" fn retain_service(data: *const std::ffi::c_void) { Arc::increment_strong_count(data.cast::<InputMethodService>()); }
// API: C:android.inputmethodservice.InputMethodService#<init>()
unsafe extern "C" fn release_service(data: *const std::ffi::c_void) { Arc::decrement_strong_count(data.cast::<InputMethodService>()); }

static SERVICE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

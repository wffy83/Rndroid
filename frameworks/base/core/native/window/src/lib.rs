// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Window.java
// Copyright (C) 2006 The Android Open Source Project

//! Window's actual constructor, attributes and Activity-attach state.
//! Decor/ViewRoot drawing and WMS remain their original independently owned paths.
#[cfg(native_framework_libcore)]
use crate::native_graphics_drawable::DrawableInstanceHandle;
#[cfg(not(native_framework_libcore))]
use native_drawable_factory_client::DrawableInstanceHandle;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_layout_inflater::LayoutInflater;
use native_system_resources_client::{Resources, ThemedTypedArray};
use crate::native_view_root_impl::ActivityConfigCallbackReference;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::Ordering;
pub mod sdk_abi;

/// Generated framework-res IDs, not caller-chosen feature defaults.
pub struct DefaultFeatureResources {
    /// R.bool.config_defaultWindowFeatureOptionsPanel.
    pub options_panel: u32,
    /// R.bool.config_defaultWindowFeatureContextMenu.
    pub context_menu: u32,
}

/// Concrete Activity Context operations consumed at the original Window call sites.
/// All methods have real implementations; there is no fallback success/default Context.
pub trait WindowContext: crate::native_view::ViewContext {
    /// The same allocating Context facet, not trait-object transmute/upcasting or a new Context.
    fn view_context(&self) -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure>;
    /// Clone the actual constructor-issued Context lease, without a foreign layout cast.
    fn context_reference(&self) -> Result<native_application_abi::Reference, CallbackFailure>;
    /// The allocating Context's original package identity at the Window call point.
    fn package_name(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Same nullable Application used as DecorContext's constructor parameter.
    fn application_context(&self)
        -> Result<Option<crate::native_context_theme_wrapper::ApplicationContextReference>, CallbackFailure>;
    /// Original getDisplayNoVerify object, not getDisplayId's null fallback.
    fn display_no_verify(&self)
        -> Result<Option<native_display_client::Display>, CallbackFailure>;
    /// ContextWrapper's original nullable-base UI predicate; configuration and
    /// AccessibilityManager delegates are the same inherited ViewContext methods.
    fn is_ui_context(&self) -> Result<bool, CallbackFailure>;
    /// # Safety
    /// A virtual APP getResources runs synchronously on its original component owner.
    unsafe fn resources(&self) -> Result<Option<Resources>, CallbackFailure>;
    /// # Safety
    /// This original synchronous Context call is on its actual APP callback owner.
    /// Return the final Context.obtainStyledAttributes(Window) result: its original
    /// XML argument is null. A parser-bearing XML array is not this method's result.
    unsafe fn window_style(&self) -> Result<ThemedTypedArray, CallbackFailure>;
    /// # Safety
    /// This original synchronous Context call is on its actual APP callback owner.
    unsafe fn layout_inflater(&self) -> Result<Arc<LayoutInflater>, CallbackFailure>;
    /// Same Context resolver's original Settings.Global.getInt with a default.
    fn global_setting(&self, name: &str, fallback: i32) -> Result<i32, CallbackFailure>;
    /// Original PackageManager FEATURE_PICTURE_IN_PICTURE query.
    fn has_picture_in_picture_feature(&self) -> Result<bool, CallbackFailure>;
    /// Original Context.getColor evaluates this Context's Resources and actual Theme.
    /// # Safety
    /// Any virtual Context getter runs on its actual component owner.
    unsafe fn context_color(&self, id: u32) -> Result<i32, CallbackFailure>;
    /// Original Context.getDrawable with this Context's actual Theme, density zero.
    /// # Safety
    /// Virtual getters and drawable loading run on the actual component owner.
    unsafe fn context_drawable(&self, id: u32)
        -> Result<Option<DrawableInstanceHandle>, CallbackFailure>;
    /// Required only by the original indeterminate-progress requestFeature branch.
    fn has_watch_feature(&self) -> Result<bool, CallbackFailure>;
}

/// The same original LayoutParams class shared by Window, WindowManager and ViewRoot.
pub use crate::native_window_manager_layout_params::{WindowAttributes, WindowAttributesReference};

/// Original Window virtuals implemented by its concrete PhoneWindow allocation.
/// The internal link holds only a weak concrete owner; an escaping manager already
/// roots the whole Activity/Window before invoking this link on that main owner.
pub trait WindowSubclassLink {
    /// Original getDecorView, including the concrete Window's conditional
    /// installation before returning its same nullable View/component lease.
    fn get_decor_view(&self) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure>;
    /// Original nullable peekDecorView; it must not install or create DecorView.
    fn peek_decor_view(&self) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure>;
    /// Decor's actual PhoneWindow.onViewRootImplSet, not an alternate Root owner.
    /// # Safety
    /// Same PhoneWindow/component/main owner and retained attached Root.
    unsafe fn on_view_root_impl_set(&self, root: &crate::native_view_root_impl::ViewRootReference)
        -> Result<(), CallbackFailure>;
    /// # Safety
    /// Use the same Window/subclass on its original main/component owner. Retain
    /// the actual callback allocation and component/code sources through invocation
    /// and failure release; no field guard is held across virtual callbacks.
    unsafe fn open_panels_after_restore(&self) -> Result<(), CallbackFailure>;
    /// Original abstract Window hierarchy Parcelable operations on the same
    /// concrete PhoneWindow, not a separate hierarchy owner or encoded copy.
    /// # Safety
    /// Same complete Window/component/source on its original main owner.
    unsafe fn save_hierarchy_state(&self)
        -> Result<crate::native_bundle_object::BundleReference, CallbackFailure>;
    /// Original matching restore into the existing actual content hierarchy.
    /// # Safety
    /// Same owner, live input Bundle and actual subclass/source roots.
    unsafe fn restore_hierarchy_state(&self, state: &crate::native_bundle_object::BundleReference)
        -> Result<(), CallbackFailure>;
}

/// Resident dispatch identity. The portable member roots the weak link object,
/// not PhoneWindow or its component; final release uses its original owner Looper.
#[derive(Clone)]
pub struct WindowSubclassBinding {
    link: crate::native_handler_runtime_owner::LooperLocalLease<dyn WindowSubclassLink>,
}
impl WindowSubclassBinding {
    /// Installs the concrete class's actual inward virtual link.
    /// # Safety
    /// Construct and invoke on the concrete Window's actual current Looper. Other
    /// threads may only clone/drop this opaque capability, never access its Rc.
    pub unsafe fn new(link: std::rc::Rc<dyn WindowSubclassLink>) -> Self {
        Self { link: crate::native_handler_runtime_owner::LooperLocalLease::from_current_rc(link) }
    }
    unsafe fn peek_decor_view(&self)
        -> Result<Option<crate::native_view::ViewReference>, CallbackFailure> {
        self.link.borrow_on_owner().peek_decor_view()
    }
    unsafe fn get_decor_view(&self)
        -> Result<Option<crate::native_view::ViewReference>, CallbackFailure> {
        self.link.borrow_on_owner().get_decor_view()
    }
}

/// Borrowed actual APP callback during an original synchronous setter. It is not an empty
/// framework port and cannot replace the APP's virtual onWindowAttributesChanged method.
pub trait WindowCallback: Send + Sync {
    /// Enclosing component fields while this same callback escapes or runs.
    fn retain_source(self: Arc<Self>) -> Result<Option<Reference>, CallbackFailure> { Ok(None) }
    /// Original Window.Callback.dispatchKeyEvent, on this actual component.
    /// # Safety
    /// Same UI/component caller, retaining callback, event and original sources
    /// through virtual dispatch, failure readout and final release RETURN.
    unsafe fn dispatch_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure>;
    /// Original Window.Callback.dispatchKeyShortcutEvent on this callback owner.
    /// # Safety
    /// The callback and borrowed key event remain live on their UI owner.
    unsafe fn dispatch_key_shortcut_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure>;
    /// Original synchronous touch virtual, with the same event and component through RETURN.
    /// # Safety
    /// Invoke on the original UI/component owner, retaining the callback,
    /// event and actual sources through dispatch, failure and final RETURN.
    unsafe fn dispatch_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure>;
    /// Original Window.Callback.onWindowFocusChanged, not an inherited no-op.
    /// # Safety
    /// Same retained Activity/APP callback allocation and original main owner.
    unsafe fn on_window_focus_changed(&self, has_focus: bool) -> Result<(), CallbackFailure>;
    /// Original Window.Callback.onAttachedToWindow.
    /// # Safety
    /// Same retained Activity/APP callback allocation on its original main owner.
    unsafe fn on_attached_to_window(&self) -> Result<(), CallbackFailure>;
    /// Original Window.Callback.onDetachedFromWindow.
    /// # Safety
    /// Same retained Activity/APP callback allocation on its original main owner.
    unsafe fn on_detached_from_window(&self) -> Result<(), CallbackFailure>;
    /// Original virtual content notification after PhoneWindow requested insets.
    /// # Safety
    /// Invoke synchronously on this same rooted callback's original owner.
    unsafe fn on_content_changed(&self) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Runs synchronously on the actual callback's calling owner. Transporting its
    /// reference across threads does not grant access to a foreign owner-local component.
    unsafe fn on_window_attributes_changed(&self, attributes: &WindowAttributesReference)
        -> Result<(), CallbackFailure>;
    /// Original Window.Callback.onCreatePanelMenu for the selected Window feature.
    #[allow(private_interfaces, reason = "MenuBuilder is internal to Framework")]
    fn create_panel_menu(&self, _feature: i32, _menu: &crate::native_menu::MenuBuilder)
        -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original Window.Callback.onPreparePanel for the selected Window feature.
    #[allow(private_interfaces, reason = "MenuBuilder is internal to Framework")]
    fn prepare_panel(&self, _feature: i32, _view: Option<&crate::native_view::ViewReference>,
        _menu: &crate::native_menu::MenuBuilder) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original Window.Callback.onCreatePanelView.
    fn create_panel_view(&self, _feature: i32)
        -> Result<Option<crate::native_view::ViewReference>, CallbackFailure> { Ok(None) }
    /// Original Window.Callback.onMenuItemSelected for the selected Window feature.
    #[allow(private_interfaces, reason = "MenuItem is internal to Framework")]
    fn menu_item_selected(&self, _feature: i32, _item: &Arc<crate::native_menu::MenuItem>)
        -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original Window.Callback.onMenuOpened, including the nullable ActionBar notification.
    #[allow(private_interfaces, reason = "MenuBuilder is internal to Framework")]
    fn menu_opened(&self, _feature: i32, _menu: Option<&crate::native_menu::MenuBuilder>)
        -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original Window.Callback.onPanelClosed, including custom panels with no Menu.
    #[allow(private_interfaces, reason = "MenuBuilder is internal to Framework")]
    fn panel_closed(&self, _feature: i32, _menu: Option<&crate::native_menu::MenuBuilder>)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original Window.Callback.onWindowStartingActionMode for TYPE_PRIMARY.
    #[allow(private_interfaces, reason = "The mode and callback owners stay within Framework")]
    fn start_primary_action_mode(&self, _callback: Arc<dyn crate::native_toolbar::action_mode::Callback>)
        -> Result<Option<Arc<crate::native_toolbar::action_mode::StandaloneActionMode>>, CallbackFailure> { Ok(None) }
    /// Original Window.Callback notification after the mode is installed.
    #[allow(private_interfaces, reason = "The mode owner stays within Framework")]
    fn action_mode_started(&self, _mode: &Arc<crate::native_toolbar::action_mode::StandaloneActionMode>)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original Window.Callback notification after the mode is destroyed.
    #[allow(private_interfaces, reason = "The mode owner stays within Framework")]
    fn action_mode_finished(&self, _mode: &Arc<crate::native_toolbar::action_mode::StandaloneActionMode>)
        -> Result<(), CallbackFailure> { Ok(()) }
}

/// Original Window.WindowControllerCallback. Installing it only assigns the reference;
/// each reached callback still calls its real Activity/Controller body synchronously.
pub trait WindowControllerCallback: Send + Sync {
    /// Original Activity callback for toggling freeform mode.
    fn toggle_freeform_windowing_mode(&self) -> Result<(), CallbackFailure>;
    /// Original Activity callback with its actual picture-in-picture eligibility guard.
    fn enter_picture_in_picture_mode_if_possible(&self) -> Result<(), CallbackFailure>;
    /// Original task-root query through the same Activity token.
    fn is_task_root(&self) -> Result<bool, CallbackFailure>;
    /// Original mutation and submission of the Activity's same TaskDescription.
    fn update_status_bar_color(&self, color: i32) -> Result<(), CallbackFailure>;
    /// Original navigation color mutation of that same TaskDescription.
    fn update_navigation_bar_color(&self, color: i32) -> Result<(), CallbackFailure>;
}

/// The original Activity-owned Window dismissal callback.
pub trait WindowDismissedCallback: Send + Sync {
    /// Enclosing component fields while this same callback escapes or runs.
    fn retain_source(self: Arc<Self>) -> Result<Option<Reference>, CallbackFailure> { Ok(None) }
    /// # Safety
    /// The actual Window dismissal invokes this component on its original caller thread.
    unsafe fn on_window_dismissed(&self, finish_task: bool, suppress_window_transition: bool)
        -> Result<(), CallbackFailure>;
}

/// Original Window.OnWindowSwipeDismissedCallback, distinct from dismissal.
pub trait WindowSwipeDismissedCallback: Send + Sync {
    /// # Safety
    /// Invoke on the callback's original main owner with its complete object and source rooted.
    unsafe fn on_window_swipe_dismissed(&self) -> Result<(), CallbackFailure>;
}
#[derive(Clone)]
/// Active or escaping lease to this original Window dismissal callback.
pub struct WindowDismissedCallbackReference {
    callback: Arc<dyn WindowDismissedCallback>, _source: Option<Reference>,
}
#[derive(Clone)]
/// Only the Window's inward member edge to that same dismissal callback.
pub struct WindowDismissedCallbackBinding(Weak<dyn WindowDismissedCallback>);
impl WindowDismissedCallbackReference {
    /// Capture the original actual callback allocation, without invoking it.
    pub fn new(callback: Arc<dyn WindowDismissedCallback>, source: Option<Reference>) -> Self {
        Self { callback, _source: source }
    }
    /// Downgrade only the Window's internal member edge.
    pub fn inward_binding(&self) -> WindowDismissedCallbackBinding {
        WindowDismissedCallbackBinding(Arc::downgrade(&self.callback))
    }
}

/// An active/outward lease to the same Window.Callback object. Activity supplies an
/// interface to its one existing component capability, not a second Rc or callback object.
#[derive(Clone)]
pub struct WindowCallbackReference { callback: Arc<dyn WindowCallback>, _source: Option<Reference> }
impl WindowCallbackReference {
    pub(crate) fn owner(&self) -> &dyn WindowCallback { self.callback.as_ref() }
    pub(crate) fn retain_component_source(&self) -> Option<Reference> { self._source.clone() }
    /// # Safety
    /// Same UI owner and borrowed event through callback and failure RETURN.
    pub unsafe fn dispatch_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        self.callback.dispatch_touch_event(event)
    }
    /// Original key virtual on the same rooted component callback.
    /// # Safety
    /// Actual callback UI owner with this complete callback/source until RETURN.
    pub unsafe fn dispatch_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.callback.dispatch_key_event(event)
    }
    /// Original focus notification on the same rooted Activity callback.
    /// # Safety
    /// Invoke on the actual APP/component main owner with this strong callback
    /// lease and its component/code source live through invocation.
    pub unsafe fn on_window_focus_changed(&self, has_focus: bool) -> Result<(), CallbackFailure> {
        self.callback.on_window_focus_changed(has_focus)
    }
    /// # Safety
    /// Same actual APP/component main owner with this strong callback lease live.
    pub unsafe fn on_attached_to_window(&self) -> Result<(), CallbackFailure> {
        self.callback.on_attached_to_window()
    }
    /// # Safety
    /// Same actual APP/component main owner with this strong callback lease live.
    pub unsafe fn on_detached_from_window(&self) -> Result<(), CallbackFailure> {
        self.callback.on_detached_from_window()
    }

    /// Retain this actual callback allocation for an outward or active use.
    pub fn new(callback: Arc<dyn WindowCallback>, source: Option<Reference>) -> Self {
        Self { callback, _source: source }
    }
    /// Original internal Window-to-callback member binding.
    pub fn inward_binding(&self) -> WindowCallbackBinding {
        WindowCallbackBinding(Arc::downgrade(&self.callback))
    }
}

/// Only Window's internal GC backedge is weak. Escaping Window references and an in-flight
/// callback retain its actual receiver; an expired non-null receiver is not a null callback.
#[derive(Clone)]
pub struct WindowCallbackBinding(Weak<dyn WindowCallback>);
impl WindowCallbackBinding {
    pub(crate) fn retain(&self) -> Result<WindowCallbackReference, CallbackFailure> {
        let callback = self.0.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedWindowCallback))?;
        let source = callback.clone().retain_source()?;
        Ok(WindowCallbackReference { callback, _source: source })
    }
}

/// Original internal Window.DecorCallback, distinct from Window.Callback.
pub trait WindowDecorCallback: Send + Sync {
    /// # Safety
    /// Use the same Window/subclass on its original main/component owner. Retain
    /// the actual callback allocation and component/code sources through invocation
    /// and failure release; no field guard is held across virtual callbacks.
    unsafe fn on_system_bar_appearance_changed(&self, appearance: i32) -> Result<(), CallbackFailure>;
    /// Dispatches the original navigation-background change to the same Window subclass.
    /// # Safety
    /// Use the same Window/subclass on its original main/component owner. Retain
    /// the actual callback allocation and component/code sources through invocation
    /// and failure release; no field guard is held across virtual callbacks.
    unsafe fn on_draw_legacy_navigation_bar_background_changed(&self, draw: bool) -> Result<bool, CallbackFailure>;
}
struct Fields {
    features: i32,
    local_features: i32,
    forced_window_flags: i32,
    has_soft_input_mode: bool,
    have_dim_amount: bool,
    have_window_format: bool,
    default_window_format: i32,
    close_on_touch_outside: bool,
    set_close_on_touch_outside: bool,
    destroyed: bool,
    active: bool,
    has_children: bool,
    container: Option<Weak<Window>>,
    active_child: Option<Weak<Window>>,
    attributes: Arc<WindowAttributes>,
    style: Option<Arc<WindowStyle>>,
    window_manager: Option<Arc<crate::native_window_manager_impl::WindowManagerImpl>>,
    app_token: Option<SpIBinder>,
    app_name: Option<String>,
    hardware_accelerated: bool,
    callback: Option<WindowCallbackBinding>,
    decor_callback: Option<Arc<dyn WindowDecorCallback>>,
    system_bar_appearance: i32,
    overlay_with_decor_caption_enabled: bool,
    controller_callback: Option<Arc<dyn WindowControllerCallback>>,
    dismissed_callback: Option<WindowDismissedCallbackBinding>,
    swipe_dismissed_callback: Option<Weak<dyn WindowSwipeDismissedCallback>>,
    subclass: Option<WindowSubclassBinding>,
}

// This private cache has precisely one producer: WindowContext.window_style,
// whose final Context.obtainStyledAttributes(Window) call uses null XML. The
// actual ActivityWindowContext producer calls obtain_styled_attributes_null.
// Consequently its non-Send XML cursor member is always None. Do not grant the
// public TypedArray/XML types Send or permit XML obtain results into this cache.
// Reads still occur on the original Window/component owner, outside field locks.
struct WindowStyle(ThemedTypedArray);
unsafe impl Send for WindowStyle {}
unsafe impl Sync for WindowStyle {}

/// Original Window state. Only internal GC back-edges are weak; outward references root
/// the actual Activity Context and therefore this same constructor-owned Window.
pub struct Window {
    context: Weak<dyn WindowContext>,
    // Window.getWindowStyle's original reentrant object monitor. Rust field borrowing
    // must not hold a non-reentrant Mutex while the real Context invokes APP theme code.
    monitor: native_monitor_client::Monitor,
    fields: Mutex<Fields>,
}
impl Window {
    /// Reads the original Window decor-caption overlay flag.
    pub fn is_overlay_with_decor_caption_enabled(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).overlay_with_decor_caption_enabled
    }
    /// Window(context): same Resources, then options-panel Boolean, then context-menu Boolean.
    /// # Safety
    /// The actual Context's synchronous Resources getter runs on its component owner
    /// thread, with that Context and its callback code retained through the constructor.
    pub unsafe fn new(context: &Arc<dyn WindowContext>, ids: &DefaultFeatureResources)
        -> Result<Arc<Self>, CallbackFailure> {
        let resources = context.resources()?;
        let mut features = 0;
        if resources.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .boolean(ids.options_panel).map_err(resource_failure)? { features |= 1; }
        if resources.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .boolean(ids.context_menu).map_err(resource_failure)? { features |= 1 << 6; }
        Ok(Arc::new(Self { context: Arc::downgrade(context),
            monitor: native_monitor_client::Monitor::new(), fields: Mutex::new(Fields {
            features, local_features: features, forced_window_flags: 0, has_soft_input_mode: false,
            have_dim_amount: false, have_window_format: false, default_window_format: -1,
            close_on_touch_outside: false, set_close_on_touch_outside: false,
            destroyed: false, active: false, has_children: false, container: None,
            active_child: None,
            attributes: Arc::new(WindowAttributes::default()), style: None, window_manager: None,
            app_token: None, app_name: None, hardware_accelerated: false, callback: None, decor_callback: None,
            system_bar_appearance: 0, overlay_with_decor_caption_enabled: true,
            controller_callback: None, dismissed_callback: None, swipe_dismissed_callback: None, subclass: None,
        }) }))
    }

    /// Original Window.requestFeature; Java masks int shift distances to five bits.
    /// A container's feature field is read from that same Window, not a copied mask.
    pub fn request_feature(&self, feature_id: i32) -> Result<bool, CallbackFailure> {
        let flag = 1_i32.wrapping_shl(feature_id as u32);
        let container = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.features |= flag;
            fields.container.clone()
        };
        let local_flag = match container {
            Some(container) => {
                let container = container.upgrade()
                    .ok_or_else(|| CallbackFailure::new(ReleasedContainerWindow))?;
                flag & !container.features()
            }
            None => flag,
        };
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        fields.local_features |= local_flag;
        Ok(fields.features & flag != 0)
    }

    /// Original removeFeature keeps a container-provided feature out of the local mask.
    pub fn remove_feature(&self, feature_id: i32) -> Result<(), CallbackFailure> {
        let flag = 1_i32.wrapping_shl(feature_id as u32);
        let container = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.features &= !flag;
            fields.container.clone()
        };
        let local_flag = match container {
            Some(container) => {
                let container = container.upgrade()
                    .ok_or_else(|| CallbackFailure::new(ReleasedContainerWindow))?;
                flag & !container.features()
            }
            None => flag,
        };
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).local_features &= !local_flag;
        Ok(())
    }

    /// Same original mFeatures, including features inherited from a container.
    pub fn features(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).features
    }

    /// Same original mLocalFeatures, excluding the container's implemented features.
    pub fn local_features(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).local_features
    }

    /// Original Window.hasFeature on its actual feature field.
    pub fn has_feature(&self, feature_id: i32) -> bool {
        self.features() & 1_i32.wrapping_shl(feature_id as u32) != 0
    }

    /// Lifetime of Window.setCallback(this)'s original APP receiver. Only the inward edge is
    /// stored here; outward Window/manager references retain that very component capability.
    /// Installing this binding neither calls the APP nor publishes ActivityThread.r.activity.
    pub fn set_callback(&self, callback: Option<WindowCallbackBinding>) {
        // Replace before releasing the old edge. Already-retained callbacks are unaffected.
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).callback = callback;
    }
    /// Original getSystemBarAppearance, on this allocating Window's same slot.
    pub fn system_bar_appearance(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .system_bar_appearance
    }
    /// Original setDecorCallback. The callback's inward implementation must not
    /// turn the resident Window/Service inheritance edge into a strong owner ring.
    /// Active dispatch retains its complete enclosing object before virtual code.
    pub fn set_decor_callback(&self, callback: Option<Arc<dyn WindowDecorCallback>>) {
        let old = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).decor_callback, callback);
        drop(old);
    }
    /// Dispatches the original navigation-background change to the same Window subclass.
    /// # Safety
    /// Use the same Window/subclass on its original main/component owner. Retain
    /// the actual callback allocation and component/code sources through invocation
    /// and failure release; no field guard is held across virtual callbacks.
    pub unsafe fn on_draw_legacy_navigation_bar_background_changed(&self, draw: bool) -> Result<bool, CallbackFailure> {
        let callback = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_callback.clone();
        match callback { None => Ok(false), Some(callback) => callback.on_draw_legacy_navigation_bar_background_changed(draw) }
    }
    /// Dispatches the original system-bar appearance change to the same Window subclass.
    /// # Safety
    /// Use the same Window/subclass on its original main/component owner. Retain
    /// the actual callback allocation and component/code sources through invocation
    /// and failure release; no field guard is held across virtual callbacks.
    pub unsafe fn dispatch_on_system_bar_appearance_changed(&self, appearance: i32) -> Result<(), CallbackFailure> {
        let callback = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.system_bar_appearance = appearance;
            fields.decor_callback.clone()
        };
        if let Some(callback) = callback { callback.on_system_bar_appearance_changed(appearance)?; }
        Ok(())
    }
    /// Original nullable getCallback, promoting that same inward callback after
    /// the field read. A lost non-null receiver is not a legitimate null callback.
    pub fn callback(&self) -> Result<Option<WindowCallbackReference>, CallbackFailure> {
        let callback = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .callback.clone();
        callback.map(|callback| callback.retain()).transpose()
    }
    /// Calls the actual constructor-bound PhoneWindow class allocation.
    /// # Safety
    /// This same Window/PhoneWindow/Activity and Root survive on their main owner.
    pub unsafe fn on_view_root_impl_set(&self, root: &crate::native_view_root_impl::ViewRootReference)
        -> Result<(), CallbackFailure> {
        let subclass = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .subclass.clone().ok_or_else(|| CallbackFailure::new(UnboundWindowSubclass))?;
        subclass.link.borrow_on_owner().on_view_root_impl_set(root)
    }
    /// # Safety
    /// Original concrete PhoneWindow/component is retained on its main owner.
    pub unsafe fn open_panels_after_restore(&self) -> Result<(), CallbackFailure> {
        let subclass = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .subclass.clone().ok_or_else(|| CallbackFailure::new(UnboundWindowSubclass))?;
        subclass.link.borrow_on_owner().open_panels_after_restore()
    }

    /// Original abstract save dispatch to this Window's concrete class.
    /// # Safety
    /// Original main owner retains the complete Window/component/source.
    pub unsafe fn save_hierarchy_state(&self)
        -> Result<crate::native_bundle_object::BundleReference, CallbackFailure> {
        let subclass = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .subclass.clone().ok_or_else(|| CallbackFailure::new(UnboundWindowSubclass))?;
        subclass.link.borrow_on_owner().save_hierarchy_state()
    }

    /// Original abstract restore dispatch; the supplied Bundle stays the same object.
    /// # Safety
    /// Same Window/component, hierarchy and input source on the original main owner.
    pub unsafe fn restore_hierarchy_state(&self, state: &crate::native_bundle_object::BundleReference)
        -> Result<(), CallbackFailure> {
        let subclass = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .subclass.clone().ok_or_else(|| CallbackFailure::new(UnboundWindowSubclass))?;
        subclass.link.borrow_on_owner().restore_hierarchy_state(state)
    }

    /// Original setter is only a field assignment; it does not invoke a task query or
    /// infer callback completion from the fact that a Native implementation is missing.
    pub fn set_window_controller_callback(&self, callback: Option<Arc<dyn WindowControllerCallback>>) {
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(|error| error.into_inner()).controller_callback, callback);
        drop(previous);
    }
    /// The same original nullable controller, retained after the field guard ends.
    pub fn window_controller_callback(&self) -> Option<Arc<dyn WindowControllerCallback>> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).controller_callback.clone()
    }
    /// Assign only the original inward dismissal callback member.
    pub fn set_on_window_dismissed_callback(&self, callback: Option<WindowDismissedCallbackBinding>) {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).dismissed_callback = callback;
    }

    /// Original dispatch takes the installed same-object callback. A snapshot retains it
    /// across explicit replacement; no field borrow or extra Handler hop spans APP code.
    /// # Safety
    /// The original dismissal call runs on this callback's actual synchronous owner.
    pub unsafe fn dispatch_on_window_dismissed(&self, finish_task: bool,
        suppress_window_transition: bool) -> Result<(), CallbackFailure> {
        let callback = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .dismissed_callback.clone();
        if let Some(callback) = callback {
            let callback = callback.0.upgrade()
                .ok_or_else(|| CallbackFailure::new(ReleasedWindowCallback))?;
            let source = callback.clone().retain_source()?;
            let callback = WindowDismissedCallbackReference::new(callback, source);
            callback.callback.on_window_dismissed(finish_task, suppress_window_transition)?;
        }
        Ok(())
    }

    /// Window.destroy sets mDestroyed before dispatching the concrete Window's original
    /// onDestroy. The concrete PhoneWindow supplies its real body, not component release.
    pub fn destroy_with(&self, on_destroy: impl FnOnce() -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).destroyed = true;
        on_destroy()
    }

    /// Original Window.isDestroyed field read; this is not Activity.isDestroyed.
    pub fn is_destroyed(&self) -> bool {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).destroyed
    }

    /// Original getCallback followed by !isDestroyed and onContentChanged. The
    /// selected callback and receiver survive a reentrant replacement/destruction.
    /// # Safety
    /// The actual content setter is executing on this callback's synchronous owner.
    pub unsafe fn dispatch_content_changed(&self) -> Result<(), CallbackFailure> {
        let binding = self.fields.lock().unwrap_or_else(|error| error.into_inner()).callback.clone();
        if let Some(binding) = binding {
            let callback = binding.retain()?;
            if !self.is_destroyed() {
                callback.callback.on_content_changed()?;
            }
        }
        Ok(())
    }

    /// Same Window monitor; only successful obtain publishes mWindowStyle.
    /// # Safety
    /// The supplied Context is this Window's original allocating Context. Its styled
    /// attribute lookup and the read closure run on the actual component owner thread;
    /// the caller keeps that Context and its callback roots alive through both calls.
    pub unsafe fn with_window_style<T>(&self, context: &Arc<dyn WindowContext>,
        read: impl FnOnce(&ThemedTypedArray) -> Result<T, CallbackFailure>)
        -> Result<T, CallbackFailure> {
        assert!(std::ptr::eq(self.context.as_ptr().cast::<()>(), Arc::as_ptr(context).cast::<()>()));
        let style = {
            let _monitor = self.monitor.enter();
            let existing = self.fields.lock().unwrap_or_else(|error| error.into_inner()).style.clone();
            match existing {
                Some(style) => style,
                None => {
                    let style = Arc::new(WindowStyle(context.window_style()?));
                    self.fields.lock().unwrap_or_else(|error| error.into_inner()).style = Some(style.clone());
                    style
                }
            }
        };
        // Java returns the retained TypedArray after leaving its object monitor. Caller
        // reads must not keep that monitor or the field borrow across other real owners.
        read(&style.0)
    }

    /// Original Window.setWindowManager: assign its three fields before resolving an absent
    /// supplied manager. Any failure therefore leaves precisely that assignment prefix intact.
    pub fn set_window_manager(self: &Arc<Self>, manager: Option<Arc<crate::native_window_manager_impl::WindowManagerImpl>>,
        token: Option<SpIBinder>, name: Option<String>, hardware_accelerated: bool,
        context_manager: impl FnOnce() -> Result<Arc<crate::native_window_manager_impl::WindowManagerImpl>, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.app_token = token;
            fields.app_name = name;
            fields.hardware_accelerated = hardware_accelerated;
        }
        let manager = match manager { Some(manager) => manager, None => context_manager()? };
        let parent: Arc<dyn crate::native_window_manager_impl::ParentWindow> = self.clone();
        let local = manager.create_local_window_manager(Arc::downgrade(&parent));
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).window_manager = Some(local);
        Ok(())
    }

    /// Same concrete class link; replacing it retires the old link outside the field guard.
    /// # Safety
    /// This Window and its actual subclass are on the link's original main owner.
    pub unsafe fn set_subclass_binding(&self, subclass: WindowSubclassBinding) {
        let previous = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .subclass.replace(subclass);
        drop(previous);
    }

    /// Original concrete Window.getDecorView virtual. Unlike peekDecorView,
    /// this can install Decor; every call selects the current subclass binding.
    /// # Safety
    /// Invoke on this same Window's main owner with its concrete component and
    /// image retained through installation, virtual callbacks and returned-View adoption.
    pub unsafe fn get_decor_view(&self)
        -> Result<Option<crate::native_view::ViewReference>, CallbackFailure> {
        let subclass = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .subclass.clone().ok_or_else(|| CallbackFailure::new(UnboundWindowSubclass))?;
        subclass.get_decor_view()
    }

    /// Original Window.adjustLayoutParamsForSubWindow over the same mutable params.
    /// # Safety
    /// The outward manager roots this parent and its concrete component on their main
    /// owner. Any nullable DecorView is the subclass's actual member, not getDecorView.
    pub unsafe fn adjust_layout_params_for_sub_window(&self,
        attributes: &WindowAttributesReference) -> Result<(), CallbackFailure> {
        let params = attributes.attributes();
        let cur_title = params.get_title();
        let sub_window = params.window_type.load(Ordering::Relaxed) >= 1000
            && params.window_type.load(Ordering::Relaxed) <= 1999;
        if sub_window {
            let missing_token = params.token.lock().unwrap_or_else(|error| error.into_inner()).is_none();
            if missing_token {
                let subclass = self.fields.lock().unwrap_or_else(|error| error.into_inner())
                    .subclass.clone().ok_or_else(|| CallbackFailure::new(ReleasedContainerWindow))?;
                if let Some(decor) = subclass.peek_decor_view()? {
                    let token = decor.view().get_window_token()?;
                    let previous = std::mem::replace(&mut *params.token.lock()
                        .unwrap_or_else(|error| error.into_inner()), token);
                    drop(previous);
                }
            }
            if cur_title.is_empty() {
                let window_type = params.window_type.load(Ordering::Relaxed);
                let prefix = match window_type { 1001 => "Media".to_owned(),
                    1004 => "MediaOvr".to_owned(), 1000 => "Panel".to_owned(),
                    1002 => "SubPanel".to_owned(), 1005 => "AboveSubPanel".to_owned(),
                    1003 => "AtchDlg".to_owned(), other => other.to_string() };
                let mut title: Vec<u16> = prefix.to_utf16_vec();
                if let Some(name) = self.fields.lock().unwrap_or_else(|error| error.into_inner()).app_name.clone() {
                    title.push(u16::from(b':')); title.extend(name.encode_utf16());
                }
                *params.title.lock().unwrap_or_else(|error| error.into_inner()) = Some(Arc::from(title));
            }
        } else if params.window_type.load(Ordering::Relaxed) >= 2000
            && params.window_type.load(Ordering::Relaxed) <= 2999 {
            if cur_title.is_empty() {
                let mut title: Vec<u16> = format!("Sys{}", params.window_type.load(Ordering::Relaxed))
                    .to_utf16_vec();
                if let Some(name) = self.fields.lock().unwrap_or_else(|error| error.into_inner()).app_name.clone() {
                    title.push(u16::from(b':')); title.extend(name.encode_utf16());
                }
                *params.title.lock().unwrap_or_else(|error| error.into_inner()) = Some(Arc::from(title));
            }
        } else {
            let missing_token = params.token.lock().unwrap_or_else(|error| error.into_inner()).is_none();
            if missing_token {
                let container = self.fields.lock().unwrap_or_else(|error| error.into_inner()).container.clone();
                let token = match container {
                    None => self.fields.lock().unwrap_or_else(|error| error.into_inner()).app_token.clone(),
                    Some(container) => container.upgrade()
                        .ok_or_else(|| CallbackFailure::new(ReleasedContainerWindow))?
                        .fields.lock().unwrap_or_else(|error| error.into_inner()).app_token.clone(),
                };
                let previous = std::mem::replace(&mut *params.token.lock()
                    .unwrap_or_else(|error| error.into_inner()), token);
                drop(previous);
            }
            if cur_title.is_empty() {
                if let Some(name) = self.fields.lock().unwrap_or_else(|error| error.into_inner()).app_name.clone() {
                    *params.title.lock().unwrap_or_else(|error| error.into_inner()) =
                        Some(Arc::from(name.to_utf16_vec()));
                }
            }
        }
        let missing_package = params.package_name.lock().unwrap_or_else(|error| error.into_inner()).is_none();
        if missing_package {
            let context = self.context.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedContainerWindow))?;
            let package_name = WindowContext::package_name(context.as_ref())?;
            *params.package_name.lock().unwrap_or_else(|error| error.into_inner()) = Some(Arc::from(package_name));
        }
        let accelerated = self.fields.lock().unwrap_or_else(|error| error.into_inner()).hardware_accelerated;
        if accelerated || self.attributes().flags.load(Ordering::Relaxed) & 0x0100_0000 != 0 {
            params.flags.fetch_or(0x0100_0000, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Same parent Window, with the original no-title feature and parent-child assignment.
    pub fn set_container(&self, container: Option<&Arc<Window>>) {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.container = container.map(Arc::downgrade);
            if container.is_some() {
                fields.features |= 1 << 1;
                fields.local_features |= 1 << 1;
            }
        }
        if let Some(container) = container {
            container.fields.lock().unwrap_or_else(|error| error.into_inner()).has_children = true;
        }
    }

    /// Original final Window.makeActive. Each field borrow ends before touching another
    /// Window, so the original container/old-child assignment order is not a nested Mutex
    /// lock graph. PhoneWindow's concrete onActive body is genuinely empty in AOSP.
    pub fn make_active(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let container = self.fields.lock().unwrap_or_else(|error| error.into_inner()).container.clone();
        if let Some(container) = container {
            let container = container.upgrade().ok_or_else(|| CallbackFailure::new(
                ReleasedContainerWindow))?;
            let old_child = container.fields.lock().unwrap_or_else(|error| error.into_inner())
                .active_child.clone();
            if let Some(old_child) = old_child {
                let old_child = old_child.upgrade().ok_or_else(|| CallbackFailure::new(
                    ReleasedContainerWindow))?;
                old_child.fields.lock().unwrap_or_else(|error| error.into_inner()).active = false;
            }
            container.fields.lock().unwrap_or_else(|error| error.into_inner())
                .active_child = Some(Arc::downgrade(self));
        }
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).active = true;
        Ok(())
    }

    /// Original cached local manager; no second service query or window token is introduced.
    pub fn window_manager_owner(&self) -> Option<Arc<crate::native_window_manager_impl::WindowManagerImpl>> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .window_manager.clone()
    }

    /// Rooted outward Window lease. Internal Activity/Window/cache back-edges stay weak.
    pub fn reference(self: &Arc<Self>, activity_config_callback: Option<ActivityConfigCallbackReference>)
        -> Result<WindowReference, CallbackFailure> {
        let binding = self.fields.lock().unwrap_or_else(|error| error.into_inner()).callback.clone();
        let callback = binding.map(|binding| binding.retain()).transpose()?;
        let context = self.context.upgrade()
            .ok_or_else(|| CallbackFailure::new(ReleasedWindowCallback))?;
        // Even a Window without an assigned callback still retains its original Context
        // object/code when it escapes, not merely a facade with an inward Weak<Activity>.
        let context_object = context.context_reference()?;
        Ok(WindowReference { window: self.clone(), context, context_object,
            activity_config_callback, callback })
    }

    /// Original Window.setLayout writes the same final LayoutParams before notifying APP.
    /// # Safety
    /// Its installed callback runs synchronously on the original calling owner.
    pub unsafe fn set_layout(&self, width: i32, height: i32) -> Result<(), CallbackFailure> {
        let attributes = self.attributes();
        attributes.width.store(width, Ordering::Relaxed);
        attributes.height.store(height, Ordering::Relaxed);
        self.dispatch_attributes_changed()
    }

    /// Original setFlags assigns both attrs.flags and the forced-mask prefix before callback.
    /// # Safety
    /// The real installed Window.Callback is retained on its original invocation owner.
    pub unsafe fn set_flags(&self, flags: i32, mask: i32) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            let old = fields.attributes.flags.load(Ordering::Relaxed);
            fields.attributes.flags.store((old & !mask) | (flags & mask), Ordering::Relaxed);
            fields.forced_window_flags |= mask;
        }
        self.dispatch_attributes_changed()
    }

    /// Original addFlags is exactly setFlags(flags, flags), not a second flag store.
    /// # Safety
    /// The original synchronous callback runs on its actual owner.
    pub unsafe fn add_flags(&self, flags: i32) -> Result<(), CallbackFailure> {
        self.set_flags(flags, flags)
    }

    /// Original clearFlags retains its mask in mForcedWindowFlags even when flags are cleared.
    /// # Safety
    /// The original synchronous callback runs on its actual owner.
    pub unsafe fn clear_flags(&self, flags: i32) -> Result<(), CallbackFailure> {
        self.set_flags(0, flags)
    }

    /// generateLayout's original forced-mask read, not an inferred current flag value.
    pub fn forced_window_flags(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).forced_window_flags
    }

    /// Window.hasSoftInputMode reads its original explicit-assignment flag.
    pub fn has_soft_input_mode(&self) -> bool {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).has_soft_input_mode
    }

    /// Window.haveDimAmount reads its original explicit-assignment flag.
    pub fn have_dim_amount(&self) -> bool {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).have_dim_amount
    }

    /// The actual nullable enclosing Window; no child/root inference is performed.
    pub fn container(&self) -> Option<Arc<Window>> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).container
            .as_ref().and_then(Weak::upgrade)
    }

    /// Original explicit outside-touch policy, which takes precedence over theme defaults.
    pub(crate) fn set_close_on_touch_outside(&self, close: bool) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.close_on_touch_outside = close;
        fields.set_close_on_touch_outside = true;
    }

    /// Original conditional two-field commit; it dispatches no Window callback.
    pub fn set_close_on_touch_outside_if_not_set(&self, close: bool) {
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        if !fields.set_close_on_touch_outside {
            fields.close_on_touch_outside = close;
            fields.set_close_on_touch_outside = true;
        }
    }

    /// Original Window.shouldCloseOnTouch: compute outside first, even when close is disabled.
    /// # Safety
    /// Same actual Context, concrete Window and event on their UI owner.
    pub unsafe fn should_close_on_touch<C: crate::native_view_configuration::ConfigurationContext + ?Sized>(
        &self, context: &C, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        let outside = if event.action() == 1 && self.touch_out_of_bounds(context, event)? {
            true
        } else { event.action() == 4 };
        let close = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).close_on_touch_outside;
        if close {
            let subclass = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .subclass.clone().ok_or_else(|| CallbackFailure::new(UnboundWindowSubclass))?;
            if subclass.peek_decor_view()?.is_some() && outside { return Ok(true); }
        }
        Ok(false)
    }
    unsafe fn touch_out_of_bounds<C: crate::native_view_configuration::ConfigurationContext + ?Sized>(
        &self, context: &C, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        let x = event.point(0)?.x as i32;
        let y = event.point(0)?.y as i32;
        let slop = crate::native_view_configuration::ViewConfiguration::get(context,
            &crate::native_view::ConstructorResources::framework().configuration)?.scaled_window_touch_slop();
        let decor = self.get_decor_view()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(x < slop.wrapping_neg() || y < slop.wrapping_neg()
            || x > decor.view().width().wrapping_add(slop) || y > decor.view().height().wrapping_add(slop))
    }

    /// The default-format commit precedes the same LayoutParams write and callback.
    /// # Safety
    /// The original Window callback runs on this object's synchronous caller.
    pub unsafe fn set_default_window_format(&self, format: i32) -> Result<(), CallbackFailure> {
        let dispatch = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.default_window_format = format;
            if !fields.have_window_format {
                fields.attributes.format.store(format, Ordering::Relaxed);
                true
            } else { false }
        };
        if dispatch { self.dispatch_attributes_changed()?; }
        Ok(())
    }

    /// Original soft-input assignment precedes callback, and remains after callback failure.
    /// # Safety
    /// The installed Window callback runs synchronously on its actual component owner.
    pub unsafe fn set_soft_input_mode(&self, mode: i32)
        -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            if mode != 0 {
                fields.attributes.soft_input_mode.store(mode, Ordering::Relaxed);
                fields.has_soft_input_mode = true;
            }
            else { fields.has_soft_input_mode = false; }
        }
        self.dispatch_attributes_changed()
    }

    /// Original addPrivateFlags -> setPrivateFlags. This mutates the SAME
    /// LayoutParams before the synchronous Window callback, even for no change.
    /// # Safety
    /// The original Window/callback source remains live through return.
    pub unsafe fn add_private_flags(&self, flags:i32)->Result<(),CallbackFailure>{
        let attributes=self.attributes();
        let old=attributes.private_flags.load(Ordering::Relaxed);
        attributes.private_flags.store((old&!flags)|flags,Ordering::Relaxed);
        self.dispatch_attributes_changed()
    }

    /// Same original attribute object, callback outside the Rust borrowing lock.
    /// # Safety
    /// The installed Window callback runs synchronously on its actual component owner.
    pub unsafe fn set_color_mode(&self, color_mode: i32)
        -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .attributes.color_mode.store(color_mode, Ordering::Relaxed);
        self.dispatch_attributes_changed()
    }

    /// Writes the original LayoutParams preference before dispatching its real callback.
    /// # Safety
    /// The installed Window callback runs synchronously on its actual component owner.
    pub unsafe fn set_prefer_minimal_post_processing(&self, preferred: bool)
        -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .attributes.prefer_minimal_post_processing.store(preferred, Ordering::Relaxed);
        self.dispatch_attributes_changed()
    }

    /// Borrow the same object without a lock/RefCell borrow across virtual APP code. Fields
    // are separate memory-safety primitives, not an added Android monitor; reentrant setters
    // and callback changes therefore operate on this very LayoutParams, never a snapshot.
    /// # Safety
    /// The installed original APP callback is invoked synchronously on its actual owner.
    pub unsafe fn dispatch_attributes_changed(&self)
        -> Result<(), CallbackFailure> {
        let binding = self.fields.lock().unwrap_or_else(|error| error.into_inner()).callback.clone();
        let Some(binding) = binding else { return Ok(()); };
        let callback = binding.retain()?;
        let attributes = self.attributes_reference();
        // The receiver and same LayoutParams remain strong across reentrant APP code.
        callback.callback.on_window_attributes_changed(&attributes)
    }

    /// Original final LayoutParams object identity, retained for H's subsequent real addView.
    pub fn attributes(&self) -> Arc<WindowAttributes> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).attributes.clone()
    }

    /// Original Window.setType writes the same LayoutParams before notification.
    /// # Safety
    /// Same original Window/APP UI owner and callback/source through RETURN.
    pub unsafe fn set_type(&self, window_type: i32) -> Result<(), CallbackFailure> {
        self.attributes().window_type.store(window_type, Ordering::Relaxed);
        self.dispatch_attributes_changed()
    }
    /// Original setGravity updates these same attributes then notifies the current callback.
    /// # Safety
    /// Same Window and callback on their original owner; no field borrow crosses dispatch.
    pub unsafe fn set_gravity(&self, gravity: i32) -> Result<(), CallbackFailure> {
        self.attributes().gravity.store(gravity, Ordering::Relaxed);
        self.dispatch_attributes_changed()
    }
    /// Original animation setter retains assignment even if the callback fails.
    /// # Safety
    /// Same serialized Window/callback owner and complete source root.
    pub unsafe fn set_window_animations(&self, resource: i32) -> Result<(), CallbackFailure> {
        self.attributes().window_animations.store(resource, Ordering::Relaxed);
        self.dispatch_attributes_changed()
    }
    /// Original setAttributes copies into the final member, then dispatches even for no change.
    /// # Safety
    /// Both actual attributes and Window/callback are live on their original owner.
    pub unsafe fn set_attributes(&self, attributes: &WindowAttributesReference)
        -> Result<(), CallbackFailure> {
        self.attributes().copy_from(attributes.attributes())?;
        self.dispatch_attributes_changed()
    }
    /// The original resident callback edge is weak; outward callback/Window use roots it.
    pub fn set_on_window_swipe_dismissed_callback(
        &self, callback: Weak<dyn WindowSwipeDismissedCallback>) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .swipe_dismissed_callback = Some(callback);
    }
    /// Original dispatchOnWindowSwipeDismissed, with no fabricated null for a lost non-null edge.
    /// # Safety
    /// Invoke on the same retained callback's original main owner.
    pub unsafe fn dispatch_on_window_swipe_dismissed(&self) -> Result<(), CallbackFailure> {
        let callback = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .swipe_dismissed_callback.clone();
        if let Some(callback) = callback {
            callback.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedWindowCallback))?
                .on_window_swipe_dismissed()?;
        }
        Ok(())
    }
    /// Retains this same mutable LayoutParams object as its outward SDK lease.
    pub fn attributes_reference(&self) -> WindowAttributesReference {
        WindowAttributesReference::from_attributes(self.attributes())
    }
}

#[derive(Debug)]
struct ReleasedContainerWindow;
impl std::fmt::Display for ReleasedContainerWindow {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Window container/active child has no rooted original object lease")
    }
}
impl std::error::Error for ReleasedContainerWindow {}

impl crate::native_window_manager_impl::ParentWindow for Window {
    fn context_reference(&self) -> Result<Option<native_application_abi::Reference>, CallbackFailure> {
        self.context.upgrade().map(|context| context.context_reference()).transpose()
    }
    unsafe fn adjust_layout_params_for_sub_window(&self,
        attributes: &WindowAttributesReference) -> Result<(), CallbackFailure> {
        Window::adjust_layout_params_for_sub_window(self, attributes)
    }
}

/// The exact constructor-owned Window together with its original Context lease.
#[derive(Clone)]
pub struct WindowReference {
    window: Arc<Window>,
    context: Arc<dyn WindowContext>,
    // This outward lease roots the actual Context object even when only window/context
    // are dereferenced. It is not a second Context or a redundant field to remove.
    #[allow(dead_code)]
    context_object: native_application_abi::Reference,
    // Main Activity windows retain the callback's whole Record, not only the base Context.
    // This outward lease never enters the Window/Context's internal cache back-edges.
    activity_config_callback: Option<ActivityConfigCallbackReference>,
    // Before original r.activity publication the whole Record does not yet own this component.
    // This independent interface lease keeps the same component/image alive throughout escape.
    #[allow(dead_code)] // Root-only outward component/image lease until this reference drops.
    callback: Option<WindowCallbackReference>,
}
impl WindowReference {
    /// Borrows this lease's same constructor-owned Window.
    pub fn window(&self) -> &Window { &self.window }
    /// Borrows this Window's actual allocating Context while its outward roots remain live.
    pub fn context(&self) -> &dyn WindowContext { self.context.as_ref() }
    pub(crate) fn context_owner(&self) -> Arc<dyn WindowContext> { self.context.clone() }

    /// The same local manager escapes only together with this Window's whole-record lease.
    pub fn window_manager(&self)
        -> Result<Option<crate::native_window_manager_impl::WindowManagerReference>, CallbackFailure> {
        let Some(manager) = self.window.window_manager_owner() else { return Ok(None); };
        manager.reference(self.activity_config_callback.clone()).map(Some)
    }

    /// ViewRoot receives an independent strong root before replacing its previous callback.
    pub fn activity_config_callback(&self) -> Option<ActivityConfigCallbackReference> {
        self.activity_config_callback.clone()
    }
}

#[derive(Debug)]
struct ReleasedWindowCallback;
impl std::fmt::Display for ReleasedWindowCallback {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Native Window callback lost its original component capability")
    }
}
impl std::error::Error for ReleasedWindowCallback {}

#[derive(Debug)]
struct UnboundWindowSubclass;
impl std::fmt::Display for UnboundWindowSubclass {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("original abstract Window virtual has no concrete subclass binding")
    }
}
impl std::error::Error for UnboundWindowSubclass {}

fn resource_failure(mut error: native_system_resources_client::ResourceReadError)
    -> CallbackFailure {
    if let Some(original) = error.original.take() {
        return native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original));
    }
    CallbackFailure::new(error)
}

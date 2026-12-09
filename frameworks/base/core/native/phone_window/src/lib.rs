// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/PhoneWindow.java
// Copyright (C) 2006 The Android Open Source Project

//! Original PhoneWindow construction over its same Context and Window.
//! Decor/ViewRoot preservation remains a separate real View consumer, never a synthetic View.
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::{MainQueueLocalBinding, LooperLocalBinding};
use once_cell::sync::OnceCell;
use crate::native_layout_inflater::LayoutInflater;
use crate::native_window::{DefaultFeatureResources, Window, WindowContext, WindowReference};
use crate::native_view_root_impl::{ActivityConfigCallbackBinding, ActivityConfigCallbackReference};
use std::rc::Rc;
use std::sync::{Arc, Mutex, Weak};

mod decor;
mod content_insets;
mod decor_context;
mod layout;
mod transitions;
mod sdk;
mod hierarchy_state;
mod panel_saved_state;
mod panel;
pub use decor::{DecorResources, DecorView};

fn material_decor_toolbar(parent: Option<crate::native_view::ViewBinding>)
    -> Result<Option<Arc<crate::native_toolbar::widget_wrapper::ToolbarWidgetWrapper>>, CallbackFailure> {
    let Some(parent) = parent else { return Ok(None); };
    let source = parent.rooted()?;
    let view = source.allocation()?;
    view.native_action_bar_overlay_layout().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?
        .decor_toolbar().map(Some)
}

// Same original callback declaration, not an adapter or a second identity.
pub use crate::native_window_on_back_invoked_dispatcher::BackCallback as SystemBackCallback;

#[derive(Clone)]
/// Same original back callback with its actual Activity root held through final release.
pub struct SystemBackCallbackReference {
    callback: Arc<dyn SystemBackCallback>,
    _activity: native_application_abi::SourceLease,
}
impl SystemBackCallbackReference {
    fn new(callback: Arc<dyn SystemBackCallback>) -> Result<Self, CallbackFailure> {
        let activity = callback.retain_activity()?;
        Ok(Self { callback, _activity: activity })
    }
    /// # Safety
    /// This is the original callback owner, not a thread implied by retaining the lease.
    pub unsafe fn on_back_invoked(&self) -> Result<(), CallbackFailure> {
        self.callback.on_back_invoked()
    }
}

struct BackProxyFields {
    callbacks: Vec<(Arc<dyn SystemBackCallback>, i32)>,
    callbacks_mod_count: i32,
    actual_dispatcher: Option<Arc<crate::native_window_on_back_invoked_dispatcher::WindowOnBackInvokedDispatcher>>,
    ime_dispatcher: Option<Arc<crate::native_ime_on_back_invoked_dispatcher::ImeOnBackInvokedDispatcher>>,
}

struct ProxyOnBackInvokedDispatcher {
    // Checker(context) retains the actual Context, not a PackageManager snapshot. The
    // enclosing outward PhoneWindow lease roots it; no callback registration runs in ctor.
    checker_context: Weak<dyn WindowContext>,
    monitor: native_monitor_client::Monitor,
    fields: Mutex<BackProxyFields>,
}
impl ProxyOnBackInvokedDispatcher {
    fn new(context: &Arc<dyn WindowContext>) -> Self {
        Self { checker_context: Arc::downgrade(context),
            monitor: native_monitor_client::Monitor::new(), fields: Mutex::new(BackProxyFields {
            callbacks: Vec::new(), callbacks_mod_count: 0, actual_dispatcher: None, ime_dispatcher: None,
        }) }
    }

    fn register_application_callback(&self, priority: i32, callback: Option<Arc<dyn SystemBackCallback>>)
        -> Result<(), CallbackFailure> {
        let context = self.checker_context.upgrade();
        let view = context.as_ref().map(|context| context.view_context()).transpose()?;
        if crate::native_window_on_back_invoked_dispatcher::check_application_callback_registration(
            view.as_deref(), priority, callback.is_some(), false)? {
            self.register_unchecked(callback.ok_or_else(native_throwable_sdk::null_pointer_failure)?, priority)?;
        }
        Ok(())
    }

    fn register_system_callback(&self, callback: Arc<dyn SystemBackCallback>)
        -> Result<(), CallbackFailure> {
        self.register_unchecked(callback, -1)
    }

    fn register_unchecked(&self, callback: Arc<dyn SystemBackCallback>, priority: i32)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let actual = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            // Original registerUnchecked appends before calling a present dispatcher.
            fields.callbacks.push((callback.clone(), priority));
            fields.callbacks_mod_count = fields.callbacks_mod_count.wrapping_add(1);
            fields.actual_dispatcher.clone()
        };
        if let Some(actual) = actual {
            if priority < 0 { actual.register_system_callback(callback)?; }
            else { actual.register_application_callback(priority, Some(callback))?; }
        }
        Ok(())
    }

    fn unregister_callback(&self, callback: &Arc<dyn SystemBackCallback>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let (removed, actual) = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            let mut removed = Vec::new();
            let mut index = 0;
            while index < fields.callbacks.len() {
                // Native method references and SDK declarations retain their original instance identity.
                if fields.callbacks[index].0.callback_identity() == callback.callback_identity() {
                    removed.push(fields.callbacks.remove(index));
                } else { index += 1; }
            }
            if !removed.is_empty() { fields.callbacks_mod_count = fields.callbacks_mod_count.wrapping_add(1); }
            (removed, fields.actual_dispatcher.clone())
        };
        drop(removed);
        if let Some(actual) = actual { actual.unregister_callback(callback)?; }
        Ok(())
    }

    fn set_actual_dispatcher(&self,
        dispatcher: Option<Arc<crate::native_window_on_back_invoked_dispatcher::WindowOnBackInvokedDispatcher>>)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .actual_dispatcher.clone();
        if match (&previous, &dispatcher) {
            (None, None) => true,
            (Some(previous), Some(next)) => Arc::ptr_eq(previous, next),
            _ => false,
        } { return Ok(()); }
        if let Some(previous) = previous {
            self.for_each_callback(|callback, _| previous.unregister_callback(&callback))?;
        }
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).actual_dispatcher, dispatcher);
        drop(retired);
        let actual = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .actual_dispatcher.clone();
        let Some(actual) = actual else { return Ok(()); };
        let ime = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ime_dispatcher.clone();
        actual.set_ime_dispatcher(ime);
        self.for_each_callback(|callback, priority| {
            if priority >= 0 { actual.register_application_callback(priority, Some(callback)) }
            else { actual.register_system_callback(callback) }
        })?;
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.callbacks_mod_count = fields.callbacks_mod_count.wrapping_add(1);
            (std::mem::take(&mut fields.callbacks), fields.ime_dispatcher.take())
        };
        drop(retired);
        Ok(())
    }

    fn set_ime_dispatcher(&self,
        ime: Option<Arc<crate::native_ime_on_back_invoked_dispatcher::ImeOnBackInvokedDispatcher>>) {
        // Original setter is not synchronized by mLock. The short Native storage
        // borrow ends before calling the actual dispatcher or releasing old code.
        let actual = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .actual_dispatcher.clone();
        if let Some(actual) = actual { actual.set_ime_dispatcher(ime); }
        else {
            let retired = std::mem::replace(&mut self.fields.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).ime_dispatcher, ime);
            drop(retired);
        }
    }

    fn for_each_callback(&self, mut visit: impl FnMut(Arc<dyn SystemBackCallback>, i32)
        -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        // Original ArrayList iterator: hasNext compares the current size before
        // next checks modCount, including reentry under the original mLock.
        let expected = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .callbacks_mod_count;
        let mut index = 0;
        loop {
            let entry = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if index == fields.callbacks.len() { break; }
                if fields.callbacks_mod_count != expected {
                    return Err(native_throwable_sdk::concurrent_modification_failure());
                }
                fields.callbacks[index].clone()
            };
            index += 1;
            visit(entry.0, entry.1)?;
        }
        Ok(())
    }

    fn retained_callbacks(&self) -> Result<Vec<SystemBackCallbackReference>, CallbackFailure> {
        let callbacks = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .callbacks.iter().map(|(callback, _)| callback.clone()).collect::<Vec<_>>();
        callbacks.into_iter().map(SystemBackCallbackReference::new).collect()
    }
}

#[allow(dead_code)]
struct Fields {
    take_surface_callback: Option<crate::native_view::SurfaceTakerCallbackReference>,
    take_input_queue_callback: Option<crate::native_view::InputQueueCallbackReference>,
    decor_fits_system_windows: bool,
    use_decor_context: bool,
    theme: i32,
    supports_picture_in_picture: bool,
    ui_options: i32,
    // The original internal callback edge keeps its once-created identity. Only outward
    // references retain the whole Record; storing that strong root here would close a cycle.
    activity_config_callback: Option<ActivityConfigCallbackBinding>,
    // Original nullable mOnModeChangedListener, initialized by setMediaController only.
    // Its non-null AudioManager unregister body is not simulated by dropping this lease.
    audio_mode_listener: Option<native_application_abi::LocalFieldValue>,
    panels: Option<Vec<Option<Arc<panel::PanelFeatureState>>>>,
    panel_menu_events: Option<Arc<dyn crate::native_menu::PresenterCallback>>,
    invalidate_panel_features: i32,
    invalidate_panel_posted: bool,
    panel_invalidation: Option<Arc<panel::PanelInvalidation>>,
    prepared_panel: Option<Arc<panel::PanelFeatureState>>,
    panel_chording_key: i32,
    context_menu: Option<Arc<crate::native_menu::MenuBuilder>>,
    /// Active ContextMenu / strong / Window-owned presentation / dismissal or replacement.
    context_menu_helper: Option<decor::ContextMenuPresentation>,
    /// Shared PhoneWindow menu callbacks / strong / main menu and submenus / PhoneWindow drop.
    context_menu_callback: Option<Arc<decor::ContextMenuCallback>>,
    context_menu_submenu: Option<crate::native_dialog::DialogReference>,
    show_context_submenu_dialog: bool,
    render_shadows_in_compositor: bool,
    decor: Option<Arc<DecorView>>,
    content_parent: Option<Arc<crate::native_view::ViewGroup>>,
    force_decor_install: bool,
    background_drawable: Option<crate::native_view::DrawableReference>,
    background_fallback_drawable: Option<crate::native_view::DrawableReference>,
    frame_resource: u32,
    is_floating: bool,
    is_translucent: bool,
    elevation: f32,
    load_elevation: bool,
    clip_to_outline: bool,
    text_color: i32,
    title: Option<Vec<u16>>,
    title_color: i32,
    title_view: Option<Arc<dyn crate::native_view::ViewObject>>,
    decor_content_parent: Option<crate::native_view::ViewBinding>,
    decor_icon_fallback: bool,
    closing_action_menu: bool,
    action_menu_presenter_callback: Option<Arc<dyn crate::native_menu::PresenterCallback>>,
    decor_menu_restore: Option<Arc<panel::DecorMenuRestore>>,
    content_parent_explicitly_set: bool,
    always_read_close_on_touch: bool,
    forced_status_bar_color: bool,
    forced_navigation_bar_color: bool,
    status_bar_color: i32,
    navigation_bar_color: i32,
    navigation_bar_divider_color: i32,
    ensure_status_bar_contrast: bool,
    ensure_navigation_bar_contrast: bool,
    background_blur_radius: i32,
    min_width_major: Arc<Mutex<crate::native_typed_value_owner::TypedValue>>,
    min_width_minor: Arc<Mutex<crate::native_typed_value_owner::TypedValue>>,
    fixed_width_major: Option<Arc<Mutex<crate::native_typed_value_owner::TypedValue>>>,
    fixed_width_minor: Option<Arc<Mutex<crate::native_typed_value_owner::TypedValue>>>,
    fixed_height_major: Option<Arc<Mutex<crate::native_typed_value_owner::TypedValue>>>,
    fixed_height_minor: Option<Arc<Mutex<crate::native_typed_value_owner::TypedValue>>>,
    transition_manager: Option<Arc<crate::native_transition::TransitionManager>>,
    enter_transition: Option<Arc<crate::native_transition::Transition>>,
    return_transition: Option<Arc<crate::native_transition::Transition>>,
    exit_transition: Option<Arc<crate::native_transition::Transition>>,
    reenter_transition: Option<Arc<crate::native_transition::Transition>>,
    shared_element_enter_transition: Option<Arc<crate::native_transition::Transition>>,
    shared_element_return_transition: Option<Arc<crate::native_transition::Transition>>,
    shared_element_exit_transition: Option<Arc<crate::native_transition::Transition>>,
    shared_element_reenter_transition: Option<Arc<crate::native_transition::Transition>>,
    allow_enter_transition_overlap: Option<bool>,
    allow_return_transition_overlap: Option<bool>,
    background_fade_duration_millis: i64,
    shared_elements_use_overlay: Option<bool>,
}

/// Constructor-issued weak transport and field descriptor for the same Phone.
/// Resident Decor/Context values may clone this metadata; no payload or source
/// is held until a real outward capture promotes the original capability.
#[derive(Clone)]
pub struct PhonePayloadBinding { fields: Arc<PhoneOwnerFields> }
impl PhonePayloadBinding {
    fn payload_pin(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> { self.fields.binding.payload_pin() }
    fn capture(&self) -> Result<crate::native_view::ContextOwnerPayloadPin,
        native_application_abi::fields::PayloadCaptureStatus> {
        let payload = self.payload_pin()
            .ok_or(native_application_abi::fields::PayloadCaptureStatus::RequiredContextRetired)?;
        // No allocation, Fields/source acquisition or callback at this point.
        Ok(unsafe { crate::native_view::ContextOwnerPayloadPin::new(payload, self.fields.clone()) })
    }
}
struct PhoneOwnerFields {
    identity: usize, component: usize,
    binding: PhoneOwnerBinding,
}
enum PhoneOwnerBinding {
    Main(MainQueueLocalBinding<PhoneWindow>),
    Looper(LooperLocalBinding<PhoneWindow>),
}
impl PhoneOwnerBinding {
    fn payload_pin(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        match self { Self::Main(binding) => binding.payload_pin(), Self::Looper(binding) => binding.payload_pin() }
    }
    unsafe fn validate(&self, phone: &PhoneWindow) -> Result<(), CallbackFailure> {
        let same = match self {
            Self::Main(binding) => {
                let local = binding.rooted().ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?;
                std::ptr::eq(local.borrow_on_owner(), phone)
            },
            Self::Looper(binding) => {
                let local = binding.rooted().ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?;
                std::ptr::eq(local.borrow_on_owner(), phone)
            },
        };
        if same { Ok(()) } else { Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "PhoneWindow physical binding names another allocation"))) }
    }
    fn keep_through_owner_return(&self, value: Arc<dyn std::any::Any + Send + Sync>) -> Box<dyn Send + Sync> {
        match self {
            Self::Main(binding) => {
                let window = binding.rooted().expect("same Window payload is pinned before pairing");
                Box::new(unsafe { window.with_release_rust_source(value) })
            },
            Self::Looper(binding) => {
                let window = binding.rooted().expect("same Window payload is pinned before pairing");
                Box::new(unsafe { window.with_release_rust_source(value) })
            },
        }
    }
}
impl crate::native_view::ContextOwnerDescriptor for PhoneOwnerFields {
    fn identity(&self) -> usize { self.identity }
    fn component_identity(&self) -> usize { self.component }
    fn capture_transport(&self) -> Result<Arc<dyn std::any::Any + Send + Sync>,
        native_application_abi::fields::PayloadCaptureStatus> {
        self.binding.payload_pin()
            .ok_or(native_application_abi::fields::PayloadCaptureStatus::RequiredContextRetired)
    }
    fn keep_through_owner_return(&self, value: Arc<dyn std::any::Any + Send + Sync>) -> Box<dyn Send + Sync> {
        self.binding.keep_through_owner_return(value)
    }
}

/// One PhoneWindow. Neither ctor starts a ViewRoot, transfers WMS authority, nor draws a frame.
pub struct PhoneWindow {
    window: Arc<Window>,
    context: Weak<dyn WindowContext>,
    inflater: Arc<LayoutInflater>,
    back_dispatcher: ProxyOnBackInvokedDispatcher,
    // Decor's inward reference borrows these same PhoneWindow fields weakly. It
    // neither snapshots mutable window state nor strongly cycles back to the owner.
    fields: Arc<Mutex<Fields>>,
    // Same original MAIN transport, weak here to avoid Phone -> Decor -> Phone.
    payload_binding: OnceCell<PhonePayloadBinding>,
    panel_key_target: native_handler_runtime::ObjectToken,
    // closeContextMenu synchronizes on the same original PhoneWindow object.
    monitor: native_monitor_client::Monitor,
}
impl PhoneWindow {
    /// Original Window virtual reads the current Decor, without installing a new one.
    /// # Safety
    /// Same UI Window and borrowed event through all callbacks and RETURN.
    pub unsafe fn super_dispatch_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        let decor = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let _source = decor.view().reference()?;
        decor.super_dispatch_touch_event(event)
    }
    /// Original PhoneWindow.superDispatchKeyEvent reads the current mDecor and
    /// delegates to that SAME Decor's superclass dispatch; null dereferences here.
    /// # Safety
    /// Same UI Window/Decor/component and complete source through callback/CF release.
    pub unsafe fn super_dispatch_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        let decor = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let _source = decor.view().reference()?;
        decor.super_dispatch_key_event(event)
    }
    pub(crate) unsafe fn super_dispatch_key_shortcut_event(&self, event: &crate::native_key_event::KeyEvent)
        -> Result<bool, CallbackFailure> {
        let decor = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let _source = decor.view().reference()?;
        decor.group().dispatch_key_shortcut_event_super(decor.as_ref(), event)
    }
    /// Clears the installed content of the preserved Decor in the original Window.
    pub fn clear_content_view(&self) -> Result<(), CallbackFailure> {
        let decor = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .decor.clone();
        if let Some(decor) = decor {
            unsafe { decor.clear_content_view()?; }
        }
        Ok(())
    }

    /// Original PhoneWindow.takeSurface only commits the same nullable callback.
    /// Its positive TakenSurfaceHolder consumer is separate from this setter.
    pub fn take_surface(&self, callback: Option<crate::native_view::SurfaceTakerCallbackReference>) {
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take_surface_callback, callback);
        drop(previous);
    }
    /// Original takeInputQueue callback member; no queue is allocated by this call.
    pub fn take_input_queue(&self, callback: Option<crate::native_view::InputQueueCallbackReference>) {
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take_input_queue_callback, callback);
        drop(previous);
    }
    /// Original null-Decor guard; this does not realize a new Decor hierarchy.
    /// # Safety
    /// The original main owner retains this PhoneWindow/Context/component while
    /// invoking Decor's synchronous inherited configuration callback.
    pub unsafe fn on_multi_window_mode_changed(&self) -> Result<(), CallbackFailure> {
        let decor = self.fields.lock().unwrap_or_else(|error| error.into_inner()).decor.clone();
        if let Some(decor) = decor {
            let context = self.context.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let configuration = crate::native_system_resources::reference_configuration(resources.borrowed_handle())
                .map_err(crate::native_phone_window::decor::resource_failure)?;
            decor.on_configuration_changed(&configuration)?;
        }
        Ok(())
    }
    /// Original PiP callback on the existing same Decor only.
    /// # Safety
    /// Same serialized PhoneWindow/Decor owner and outward component root.
    pub unsafe fn on_picture_in_picture_mode_changed(&self, mode: bool) -> Result<(), CallbackFailure> {
        let decor = self.fields.lock().unwrap_or_else(|error| error.into_inner()).decor.clone();
        if let Some(decor) = decor { decor.update_picture_in_picture_outline_provider(mode)?; }
        Ok(())
    }

    /// PhoneWindow(context): Window defaults, same cached inflater, then Settings read,
    /// then the original back-proxy/checker allocation. Failure releases completed refs only.
    /// # Safety
    /// Construct on the actual Context's serialized owner and retain its component/image
    /// across every synchronous virtual call. The returned Rc stays on that owner.
    pub unsafe fn new(context: &Arc<dyn WindowContext>, ids: &DefaultFeatureResources)
        -> Result<Rc<Self>, CallbackFailure> {
        // Original PhoneWindow class initialization precedes its superclass ctor.
        let default_transition = transitions::use_default_transition();
        let window = Window::new(context, ids)?;
        let inflater = context.layout_inflater()?;
        let render_shadows = context.global_setting("render_shadows_in_compositor", 1)? != 0;
        let back_dispatcher = ProxyOnBackInvokedDispatcher::new(context);
        Ok(Rc::new(Self { window, context: Arc::downgrade(context), inflater, back_dispatcher,
            panel_key_target: native_handler_runtime::ObjectToken::new(),
            fields: Arc::new(Mutex::new(Fields { take_surface_callback: None,
                take_input_queue_callback: None, use_decor_context: false, theme: -1,
                decor_fits_system_windows: true,
                supports_picture_in_picture: false, ui_options: 0,
            activity_config_callback: None, audio_mode_listener: None,
            panels: None, panel_menu_events: None, invalidate_panel_features: 0, invalidate_panel_posted: false,
            panel_invalidation: None, prepared_panel: None, panel_chording_key: 0,
            context_menu: None, context_menu_helper: None, context_menu_callback: None,
            context_menu_submenu: None, show_context_submenu_dialog: false,
            render_shadows_in_compositor: render_shadows,
            decor: None, content_parent: None, force_decor_install: false,
            background_drawable: None, background_fallback_drawable: None, frame_resource: 0,
            is_floating: false, is_translucent: false, elevation: 0.0, load_elevation: true,
            clip_to_outline: false, text_color: 0, title: None, title_color: 0,
            title_view: None, decor_content_parent: None, decor_icon_fallback: false, closing_action_menu: false,
            action_menu_presenter_callback: None, decor_menu_restore: None, content_parent_explicitly_set: false,
            always_read_close_on_touch: false, forced_status_bar_color: false,
            forced_navigation_bar_color: false, status_bar_color: 0,
            navigation_bar_color: 0, navigation_bar_divider_color: 0,
            ensure_status_bar_contrast: false, ensure_navigation_bar_contrast: false,
            background_blur_radius: 0,
            min_width_major: Arc::new(Mutex::new(Default::default())),
            min_width_minor: Arc::new(Mutex::new(Default::default())),
            fixed_width_major: None, fixed_width_minor: None,
            fixed_height_major: None, fixed_height_minor: None,
            transition_manager: None, enter_transition: None,
            return_transition: Some(default_transition.clone()),
            exit_transition: None, reenter_transition: Some(default_transition.clone()),
            shared_element_enter_transition: None,
            shared_element_return_transition: Some(default_transition.clone()),
            shared_element_exit_transition: None,
            shared_element_reenter_transition: Some(default_transition),
            allow_enter_transition_overlap: None, allow_return_transition_overlap: None,
            background_fade_duration_millis: -1, shared_elements_use_overlay: None })),
            payload_binding: OnceCell::new(),
            monitor: native_monitor_client::Monitor::new() }))
    }

    /// Original PhoneWindow(context) used by Dialog, without the Activity-only
    /// constructor suffix. The original concrete virtual link still targets this
    /// same PhoneWindow; no ActivityConfigCallback or DecorContext is invented.
    /// # Safety
    /// Construct on this Window's actual prepared Looper owner. The
    /// returned Rc and synchronous Window virtuals remain on that same owner.
    pub unsafe fn new_for_dialog(context: &Arc<dyn WindowContext>, ids: &DefaultFeatureResources)
        -> Result<Rc<Self>, CallbackFailure> {
        let phone = Self::new(context, ids)?;
        let subclass: Rc<dyn crate::native_window::WindowSubclassLink> =
            Rc::new(PhoneWindowSubclassLink { phone: Rc::downgrade(&phone) });
        phone.window.set_subclass_binding(crate::native_window::WindowSubclassBinding::new(subclass));
        Ok(phone)
    }

    /// The actual cold-launch branch of PhoneWindow(context, null, callback). The caller
    /// must supply the original record's callback identity; this is not a preserved-window
    /// shortcut or a replacement Decor/ViewRoot. Preserved-window construction is separate.
    /// # Safety
    /// Use the published main Looper that owns this callback's actual Record. The same
    /// Context/component and image remain rooted through construction; the Rc is owner-local.
    pub unsafe fn new_main_cold(context: &Arc<dyn WindowContext>, ids: &DefaultFeatureResources,
        callback: ActivityConfigCallbackBinding) -> Result<Rc<Self>, CallbackFailure> {
        Self::new_main(context, ids, None, callback)
    }

    /// Main Activity constructor, including the original preserved Decor and ViewRoot.
    /// # Safety
    /// Construct on the callback Record's published main Looper, retaining the actual
    /// Context/component/image and any preserved-window lease on that same owner.
    /// The returned Rc and all callback access remain on this original owner.
    pub unsafe fn new_main(context: &Arc<dyn WindowContext>, ids: &DefaultFeatureResources,
        preserved: Option<&PhoneWindowReference>, callback: ActivityConfigCallbackBinding)
        -> Result<Rc<Self>, CallbackFailure> {
        let phone = Self::new(context, ids)?;
        let subclass: Rc<dyn crate::native_window::WindowSubclassLink> =
            Rc::new(PhoneWindowSubclassLink { phone: Rc::downgrade(&phone) });
        phone.window.set_subclass_binding(crate::native_window::WindowSubclassBinding::new(subclass));
        phone.fields.lock().unwrap_or_else(|error| error.into_inner()).use_decor_context = true;
        if let Some(preserved) = preserved {
            phone.adopt_preserved_decor(preserved.phone_window())?;
        }
        // Keep the original short-circuit: a forced resizable activity does not perform
        // the PackageManager FEATURE_PICTURE_IN_PICTURE query.
        let force_resizable = context.global_setting("force_resizable_activities", 0)? != 0;
        let supports_picture_in_picture = force_resizable || context.has_picture_in_picture_feature()?;
        {
            let mut fields = phone.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.supports_picture_in_picture = supports_picture_in_picture;
            fields.activity_config_callback = Some(callback);
        }
        Ok(phone)
    }

    unsafe fn adopt_preserved_decor(&self, previous: &PhoneWindow) -> Result<(), CallbackFailure> {
        let _previous_decor = previous.get_decor_view()?;
        let (decor, elevation) = {
            let fields = previous.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.decor.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?, fields.elevation)
        };
        let previous_attributes = previous.window.attributes();
        let token = previous_attributes.token.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        *self.window.attributes().token.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = token;
        self.store_view_member(PhoneViewStore::Decor(decor.clone()))?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.elevation = elevation;
            fields.load_elevation = false;
            fields.force_decor_install = true;
        }
        if let Some(root) = decor.view().view_root()? {
            let dispatcher = root.on_back_invoked_dispatcher()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            dispatcher.clear()?;
            self.on_view_root_impl_set(&root)?;
        }
        Ok(())
    }

    /// Binds only the original same-Phone MAIN transport after Activity has
    /// made it and before publishing mWindow or permitting Decor to escape.
    /// # Safety
    /// Invoke once on that original MAIN owner. This is the resident created
    /// from this exact Rc<PhoneWindow>, not another Phone or capability lookup.
    pub unsafe fn bind_payload(&self, binding: MainQueueLocalBinding<PhoneWindow>)
        -> Result<(), CallbackFailure> {
        self.bind_owner_payload(PhoneOwnerBinding::Main(binding))
    }

    /// Bind a Dialog's same Window to its actual prepared Looper capability.
    /// # Safety
    /// The binding comes from this exact Rc<PhoneWindow> on its original owner,
    /// whose thread/code outlive all outward Window sources and retirement.
    /// Its strong lease is held by the actual Dialog mWindow owner, never here.
    pub unsafe fn bind_looper_payload(&self, binding: LooperLocalBinding<PhoneWindow>)
        -> Result<(), CallbackFailure> {
        self.bind_owner_payload(PhoneOwnerBinding::Looper(binding))
    }

    unsafe fn bind_owner_payload(&self, binding: PhoneOwnerBinding) -> Result<(), CallbackFailure> {
        binding.validate(self)?;
        let context = self.context.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?;
        let component = context.context_payload_pin()?.and_then(|payload| payload.component_pin());
        if matches!(&binding, PhoneOwnerBinding::Main(_)) && component.is_none() {
            return Err(CallbackFailure::new(ReleasedPhoneWindowOwner));
        }
        // Zero records that this Window has no Actor component. Its actual
        // Window capability, not that scalar, signs its support and release.
        let component = component.as_ref().map_or(0, |component| component.identity());
        // Prebuild the descriptor on its original owner, never during a later
        // physical capture under another owner's actual field/key mutex.
        let fields = Arc::new(PhoneOwnerFields { identity: self as *const Self as usize,
            component, binding });
        self.payload_binding.set(PhonePayloadBinding { fields: fields.clone() }).map_err(|_| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "PhoneWindow physical binding was already supplied")))?;
        Ok(())
    }

    /// Original Window identity, not a policy-side or H-created substitute.
    pub fn window(&self) -> &Window { &self.window }
    /// Same-platform Activity.attach retains the same constructor-owned Window, not a
    /// new Window wrapper or an APP Rust-layout getter.
    pub fn window_owner(&self) -> Arc<Window> { self.window.clone() }
    /// Original AlertDialog constructor's Window.alwaysReadCloseOnTouchAttr.
    pub fn always_read_close_on_touch_attr(&self) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .always_read_close_on_touch = true;
    }

    fn store_view_member(&self, store: PhoneViewStore) -> Result<(), CallbackFailure> {
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match store {
                PhoneViewStore::Decor(value) => (fields.decor.replace(value), None, None),
                PhoneViewStore::Content(value) => (None, fields.content_parent.replace(value), None),
                PhoneViewStore::Title(value) => (None, None, Some(std::mem::replace(&mut fields.title_view, value))),
            }
        };
        drop(old);
        Ok(())
    }
    /// Same inflater initialized by this ctor; private-factory registration mutates it.
    pub fn layout_inflater(&self) -> &LayoutInflater { &self.inflater }
    /// One escaped lease to the same constructor-owned inflater and actual Context.
    /// It does not cloneInContext or install another private Factory2.
    pub fn layout_inflater_reference(&self)
        -> Result<crate::native_layout_inflater::LayoutInflaterReference, CallbackFailure> {
        self.inflater.reference()
    }

    /// Actual generateDecor: nullable Application selection, DecorContext construction,
    /// optional PhoneWindow theme, then the concrete DecorView constructor. No ViewRoot.
    /// # Safety
    /// Invoke on this actual Window's original Context/component owner.
    pub unsafe fn generate_decor(&self, feature_id: i32, ids: &DecorResources)
        -> Result<Arc<DecorView>, CallbackFailure> {
        let context = self.context.upgrade()
            .ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?;
        let use_decor_context = self.fields.lock().unwrap_or_else(|error| error.into_inner()).use_decor_context;
        let phone_payload = self.payload_binding.get().cloned();
        let decor_context = if use_decor_context {
            match context.application_context()? {
                None => None,
                Some(application) => {
                    let decor = decor_context::DecorContext::new(&application, &self.window, &context, phone_payload.clone())?;
                    let theme = self.fields.lock().unwrap_or_else(|error| error.into_inner()).theme;
                    if theme != -1 { decor.set_theme(theme as u32)?; }
                    Some(decor)
                }
            }
        } else { None };
        let view_context: Arc<dyn crate::native_view::ViewContext> = match &decor_context {
            Some(decor) => decor.clone(),
            None => context.view_context()?,
        };
        let decor = DecorView::new(view_context, feature_id, &self.window, &context, decor_context,
            &self.window.attributes(), &self.fields, phone_payload, ids)?;
        Ok(decor)
    }

    /// Original application registration on this same Window proxy, preserving its Checker.
    pub fn register_application_back_callback(&self, priority: i32,
        callback: Option<Arc<dyn SystemBackCallback>>) -> Result<(), CallbackFailure> {
        self.back_dispatcher.register_application_callback(priority, callback)
    }
    /// Original proxy buffers the system callback before ViewRoot installs a dispatcher.
    /// This performs no synthetic ViewRoot creation or APP callback invocation.
    pub fn register_system_back_callback(&self, callback: Arc<dyn SystemBackCallback>)
        -> Result<(), CallbackFailure> {
        self.back_dispatcher.register_system_callback(callback)
    }
    /// Remove this original callback identity from the same proxy dispatcher.
    pub fn unregister_system_back_callback(&self, callback: &Arc<dyn SystemBackCallback>)
        -> Result<(), CallbackFailure> {
        self.back_dispatcher.unregister_callback(callback)
    }
    /// Original setStatusBarColor, including an existing decor and controller.
    /// # Safety
    /// Invoke on this PhoneWindow's original owner with its Context and sources retained.
    pub unsafe fn set_status_bar_color(&self, color: i32) -> Result<(), CallbackFailure> {
        let decor = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.status_bar_color = color;
            fields.forced_status_bar_color = true;
            fields.decor.clone()
        };
        if let Some(decor) = decor { decor.update_color_views(None, false)?; }
        if let Some(callback) = self.window.window_controller_callback() {
            callback.update_status_bar_color(color)?;
        }
        Ok(())
    }
    /// Original setNavigationBarColor, including an existing decor and controller.
    /// # Safety
    /// Invoke on this PhoneWindow's original owner with its Context and sources retained.
    pub unsafe fn set_navigation_bar_color(&self, color: i32) -> Result<(), CallbackFailure> {
        let decor = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.navigation_bar_color = color;
            fields.forced_navigation_bar_color = true;
            fields.decor.clone()
        };
        if let Some(decor) = decor { decor.update_color_views(None, false)?; }
        if let Some(callback) = self.window.window_controller_callback() {
            callback.update_navigation_bar_color(color)?;
        }
        Ok(())
    }
    /// Original Window.getOnBackInvokedDispatcher().setImeOnBackInvokedDispatcher.
    pub fn set_ime_on_back_invoked_dispatcher(&self,
        ime: Option<Arc<crate::native_ime_on_back_invoked_dispatcher::ImeOnBackInvokedDispatcher>>) {
        self.back_dispatcher.set_ime_dispatcher(ime);
    }
    pub(in crate::native_phone_window) unsafe fn on_view_root_impl_set(&self, root: &crate::native_view_root_impl::ViewRootReference)
        -> Result<(), CallbackFailure> {
        let binding = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .activity_config_callback.clone();
        let callback = match binding {
            Some(binding) => Some(binding.retain().ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?),
            None => None,
        };
        root.set_activity_config_callback(callback);
        let context = self.context.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?;
        // Keep both original getOnBackInvokedDispatcher reads and the Context
        // virtual between them; a synchronous override can observe that order.
        root.on_back_invoked_dispatcher().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .update_context(&context.view_context()?);
        self.back_dispatcher.set_actual_dispatcher(root.on_back_invoked_dispatcher())?;
        self.apply_decor_fits_system_windows()
    }

    pub(in crate::native_phone_window) fn open_panels_after_restore(&self) -> Result<(), CallbackFailure> {
        self.thaw_panels()
    }

    /// PhoneWindow.onConfigurationChanged visits the existing options panel
    /// only when the ActionBar does not own it. App windows without a panel
    /// have no menu presenters to save or views to rebuild.
    pub fn on_configuration_changed(&self) -> Result<(), CallbackFailure> {
        self.configure_options_panel()
    }

    pub(crate) fn invalidate_options_panel(&self) -> Result<(), CallbackFailure> {
        self.invalidate_panel(0)
    }
    /// Original setUiOptions assigns PhoneWindow's field, not LayoutParams.
    pub fn set_ui_options(&self, options: i32) {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).ui_options = options;
    }

    pub(crate) unsafe fn set_default_decor_icon(&self, icon: u32) -> Result<(), CallbackFailure> {
        if icon == 0 { return Ok(()); }
        let (parent, fallback) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.decor_content_parent.clone(), fields.decor_icon_fallback)
        };
        let Some(toolbar) = material_decor_toolbar(parent)? else { return Ok(()); };
        if toolbar.has_icon() && !fallback { return Ok(()); }
        let context = toolbar.context()?;
        let drawable = unsafe { crate::native_toolbar::action_bar::drawable_resource(context.as_ref(), icon)? };
        unsafe { toolbar.set_icon(drawable)?; }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor_icon_fallback = false;
        Ok(())
    }

    /// Original PhoneWindow.setTheme commits mTheme before notifying an already-created
    /// DecorContext. A regular View Context is not theme-reset by this conditional suffix.
    /// # Safety
    /// Invoke on the same Window/Decor's original owner with its Context lease retained.
    pub unsafe fn set_theme(&self, resource: u32) -> Result<(), CallbackFailure> {
        let decor = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.theme = resource as i32;
            fields.decor.clone()
        };
        if let Some(decor) = decor { decor.apply_phone_window_theme(resource)?; }
        Ok(())
    }

    /// PhoneWindow.setTitle's real top-level body. Accessibility title is changed on
    /// the same LayoutParams before the Window.Callback; an APP failure retains it.
    /// # Safety
    /// Any synchronous callback and View access run on their actual original owner.
    pub unsafe fn set_title(&self, title: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let (title_view, decor_parent) = {
            let fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            (fields.title_view.clone(), fields.decor_content_parent.clone())
        };
        if title_view.is_some() { return Err(window_unpaired("TextView.setText(title)")); }
        if let Some(toolbar) = material_decor_toolbar(decor_parent)? {
            toolbar.set_window_title(title.map(|title| crate::native_spannable::PlainText::from_owned(title.to_vec())))?;
        }
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).title = title.map(<[u16]>::to_vec);
        let attributes = self.window.attributes();
        let changed = {
            let mut old = attributes.accessibility_title.lock().unwrap_or_else(|error| error.into_inner());
            if old.as_deref() == title { false } else { *old = title.map(<[u16]>::to_vec); true }
        };
        if changed {
            let decor = self.fields.lock().unwrap_or_else(|error| error.into_inner()).decor.clone();
            if let Some(decor) = decor {
                decor.view().notify_window_title_changed_if_attached()?;
            }
            self.window.dispatch_attributes_changed()?;
        }
        Ok(())
    }

    /// PhoneWindow.setTitleColor changes the actual title TextView before mTitleColor.
    /// Its real constructor-null field is not an invented successful TextView receiver.
    pub fn set_title_color(&self, color: i32) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).title_view.is_some() {
            return Err(window_unpaired("TextView.setTextColor"));
        }
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).title_color = color;
        Ok(())
    }

    /// Original closeAllPanels closes the actual panels before the context menu.
    pub fn close_all_panels(&self) -> Result<(), CallbackFailure> {
        if self.window.window_manager_owner().is_none() { return Ok(()); }
        let panels = self.fields.lock().unwrap_or_else(|error| error.into_inner()).panels.clone();
        if let Some(panels) = panels {
            for panel in panels.into_iter().flatten() {
                self.close_panel_state(&panel, true)?;
            }
        }
        let _monitor = self.monitor.enter();
        unsafe { close_context_menu(&self.fields) }
    }

    /// Closes Window.FEATURE_CONTEXT_MENU through this PhoneWindow's original menu and helper.
    pub(crate) fn close_context_menu(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.enter();
        unsafe { close_context_menu(&self.fields) }
    }

    /// Window.makeActive followed by PhoneWindow's original empty onActive override.
    pub fn make_active(&self) -> Result<(), CallbackFailure> { self.window.make_active() }

    /// Concrete PhoneWindow.onDestroy at its original Window.destroy dispatch point.
    /// The genuine constructor-null listener does nothing; a registered listener needs
    /// actual AudioManager.removeOnModeChangedListener before the field may be cleared.
    pub fn destroy(&self) -> Result<(), CallbackFailure> {
        self.window.destroy_with(|| {
            let listener = self.fields.lock().unwrap_or_else(|error| error.into_inner())
                .audio_mode_listener.clone();
            if listener.is_some() {
                return Err(CallbackFailure::new(AudioModeUnregisterUnpaired));
            }
            Ok(())
        })
    }
    /// Outward lease roots the real Context while internal GC back-edges remain weak.
    /// # Safety
    /// Runs on this PhoneWindow's original main queue; promoting the callback accesses
    /// its same main-local Record. Escaped references preserve those strong roots.
    pub unsafe fn reference(self: &Rc<Self>) -> Result<PhoneWindowReference, CallbackFailure> {
        let window = self.retained_window()?;
        let activity_config_callback = window.activity_config_callback();
        let context = self.context.upgrade()
            .ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?;
        let back_callbacks = self.back_dispatcher.retained_callbacks()?;
        let context_support = context.context_support()?;
        let phone_payload = match self.payload_binding.get() {
            Some(binding) => Some(binding.capture()
                .map_err(|_| CallbackFailure::new(ReleasedPhoneWindowOwner))?),
            None if context_support.is_none() => None,
            None => return Err(CallbackFailure::new(ReleasedPhoneWindowOwner)),
        };
        Ok(PhoneWindowReference {
            phone: self.clone(), context, activity_config_callback, window,
            _phone_payload: phone_payload, _back_callbacks: back_callbacks,
            _context_support: context_support,
        })
    }

    /// Same original nullable callback, retaining its Record without issuing
    /// another outward Window or traversing that Window's View fields.
    /// # Safety
    /// Runs on the same original main queue as this Window and its Record.
    pub unsafe fn activity_config_callback(&self) -> Result<Option<ActivityConfigCallbackReference>, CallbackFailure> {
        let binding = self.fields.lock().unwrap_or_else(|error| error.into_inner())
            .activity_config_callback.clone();
        match binding {
            Some(binding) => match binding.retain() {
                Some(reference) => Ok(Some(reference)),
                None => Err(CallbackFailure::new(ReleasedPhoneWindowOwner)),
            },
            None => Ok(None),
        }
    }
    // The only callers are reference and SDK sdk_reference on this same main owner.
    // Field borrowing ends before promoting the actual callback/whole-record root.
    unsafe fn retained_window(&self) -> Result<WindowReference, CallbackFailure> {
        let activity_config_callback = self.activity_config_callback()?;
        // Window's outward reference additionally roots the actual component, not only
        // Record.activity (which is still null at the original attach/theme call point).
        self.window.reference(activity_config_callback)
    }
}

struct PhoneWindowSubclassLink { phone: std::rc::Weak<PhoneWindow> }
impl crate::native_window::WindowSubclassLink for PhoneWindowSubclassLink {
    unsafe fn save_hierarchy_state(&self)
        -> Result<crate::native_bundle_object::BundleReference, CallbackFailure> {
        self.phone.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?
            .save_hierarchy_state()
    }
    unsafe fn restore_hierarchy_state(&self, state: &crate::native_bundle_object::BundleReference)
        -> Result<(), CallbackFailure> {
        self.phone.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?
            .restore_hierarchy_state(state)
    }
    unsafe fn open_panels_after_restore(&self) -> Result<(), CallbackFailure> {
        self.phone.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?
            .open_panels_after_restore()
    }
    unsafe fn on_view_root_impl_set(&self, root: &crate::native_view_root_impl::ViewRootReference)
        -> Result<(), CallbackFailure> {
        self.phone.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?
            .on_view_root_impl_set(root)
    }
    fn get_decor_view(&self) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure> {
        let phone = self.phone.upgrade()
            .ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?;
        // The original concrete producer is layout.rs::get_decor_view; its
        // guard/install/layout path is not replaced by this class's peek member.
        unsafe { phone.get_decor_view().map(Some) }
    }
    fn peek_decor_view(&self) -> Result<Option<crate::native_view::ViewReference>, CallbackFailure> {
        let phone = self.phone.upgrade()
            .ok_or_else(|| CallbackFailure::new(ReleasedPhoneWindowOwner))?;
        let decor = phone.fields.lock().unwrap_or_else(|error| error.into_inner()).decor.clone();
        decor.map(|decor| decor.view().reference()).transpose()
    }
}

#[derive(Debug)]
struct ReleasedPhoneWindowOwner;
impl std::fmt::Display for ReleasedPhoneWindowOwner {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("PhoneWindow lost its original rooted Context or Activity record")
    }
}
impl std::error::Error for ReleasedPhoneWindowOwner {}

fn window_unpaired(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(WindowReceiverUnpaired(operation))
}
#[derive(Debug)]
struct WindowReceiverUnpaired(&'static str);
impl std::fmt::Display for WindowReceiverUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "PhoneWindow's original {} receiver is not paired", self.0)
    }
}
impl std::error::Error for WindowReceiverUnpaired {}

#[derive(Debug)]
struct AudioModeUnregisterUnpaired;
impl std::fmt::Display for AudioModeUnregisterUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("PhoneWindow's registered AudioManager mode listener requires its original unregister receiver")
    }
}
impl std::error::Error for AudioModeUnregisterUnpaired {}

unsafe fn close_context_menu(fields: &Mutex<Fields>) -> Result<(), CallbackFailure> {
    let menu = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).context_menu.clone();
    let Some(menu) = menu else { return Ok(()); };
    menu.close(true)?;
    let (retired_menu, helper, submenu) = {
        let mut fields = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (fields.context_menu.take(), fields.context_menu_helper.take(), fields.context_menu_submenu.take())
    };
    drop(retired_menu);
    if let Some(helper) = helper { unsafe { helper.dismiss()?; } }
    if let Some(submenu) = submenu { submenu.dismiss()?; }
    Ok(())
}

/// Same PhoneWindow and Context, plus the actual whole Record for main Activity windows.
#[derive(Clone)]
pub struct PhoneWindowReference {
    phone: Rc<PhoneWindow>,
    context: Arc<dyn WindowContext>,
    activity_config_callback: Option<ActivityConfigCallbackReference>,
    _phone_payload: Option<crate::native_view::ContextOwnerPayloadPin>,
    window: WindowReference,
    _back_callbacks: Vec<SystemBackCallbackReference>,
    // Outward-only whole Actor support outlives every Window target/source.
    _context_support: Option<crate::native_view::ContextSupport>,
}

// Only the three original PhoneWindow View fields and their exact store sites.
// The source protocol does not decide layout, selection, construction or style.
enum PhoneViewStore {
    Decor(Arc<DecorView>),
    Content(Arc<crate::native_view::ViewGroup>),
    Title(Option<Arc<dyn crate::native_view::ViewObject>>),
}

impl PhoneWindowReference {
    /// Borrows the same PhoneWindow allocation held by this outward lease.
    pub fn phone_window(&self) -> &PhoneWindow { &self.phone }
    /// Clones the same inherited Window lease and its Context/Record roots.
    pub fn window(&self) -> WindowReference {
        self.window.clone()
    }
    /// Borrows this Window's actual Context while its outward lease stays live.
    pub fn context(&self) -> &dyn WindowContext { self.context.as_ref() }
    /// Clones the actual nullable callback lease, including the same whole Record root.
    pub fn activity_config_callback(&self) -> Option<ActivityConfigCallbackReference> {
        self.activity_config_callback.clone()
    }
}

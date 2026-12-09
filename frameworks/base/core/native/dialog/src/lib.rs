// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Dialog.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Dialog owner, including its actual AlertDialog/SoftInputWindow subclasses.
//! Its themed Context, PhoneWindow,
//! Handler identities and showing/created state are not duplicated by the IME.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::{Reference, SourceLease};
use crate::native_context_theme_wrapper_window::WindowThemeContext;
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher};
use crate::native_handler_runtime_owner::LooperLocalLease;
use crate::native_phone_window::PhoneWindow;
use crate::native_view::{ComponentFieldSource, ViewBinding, ViewReference};
use native_handler_runtime::ObjectToken;
use crate::native_window::{DefaultFeatureResources, Window, WindowContext};
use crate::native_window_manager_impl::WindowManagerImpl;
use crate::native_window_manager_layout_params::WindowAttributesReference;
use std::{ffi::c_void, rc::Rc, sync::{Arc, Mutex, Weak}, sync::atomic::Ordering::Relaxed};

/// The actual Dialog subclass allocation. SoftInputWindow supplies its real override.
/// This owner-local object is never sent to another thread or retained as an APP Rust vtable.
pub trait DialogObject {
    /// # Safety
    /// Same original Dialog/event/source on its owner Looper until RETURN.
    unsafe fn dispatch_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        self.dialog().dispatch_touch_event(event)
    }
    /// # Safety
    /// Same Dialog and event on its owner Looper, including virtual cancellation.
    unsafe fn on_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        self.dialog().on_touch_event(event)
    }
    /// The superclass fields embedded in this same allocation.
    fn dialog(&self) -> &Dialog;
    /// True Android declaring class, captured residently at the original bind.
    /// It describes this same concrete allocation, not a wrapper or VM class name guess.
    fn declaration_name(&self) -> &'static str;
    /// Original virtual focus callback on this same concrete object.
    fn on_window_focus_changed(&self, focused: bool) -> Result<(), CallbackFailure>;
    /// Original virtual lifecycle on the SAME owner-local subclass.
    /// # Safety
    /// Caller is this allocation's original prepared Looper owner, with its source rooted.
    unsafe fn on_create(&self) -> Result<(), CallbackFailure> { self.dialog().on_create() }
    /// # Safety
    /// Same owner/source contract as on_create.
    unsafe fn on_start(&self) -> Result<(), CallbackFailure> { self.dialog().on_start() }
    /// # Safety
    /// Same owner/source contract as on_create.
    unsafe fn on_stop(&self) -> Result<(), CallbackFailure> { self.dialog().on_stop() }
    /// # Safety
    /// Same actual Dialog owner and live KeyEvent through all synchronous callbacks.
    unsafe fn dispatch_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.dialog().dispatch_key_event(event)
    }
    /// # Safety
    /// Same original owner and source through callback RETURN.
    unsafe fn on_key_down(&self, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.dialog().on_key_down(code, event)
    }
    /// # Safety
    /// Same original owner and source through callback RETURN.
    unsafe fn on_key_up(&self, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.dialog().on_key_up(code, event)
    }
    /// # Safety
    /// Same original owner and source through callback RETURN.
    unsafe fn on_key_long_press(&self, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.dialog().on_key_long_press(code, event)
    }
    /// # Safety
    /// Same original owner and source through callback RETURN.
    unsafe fn on_key_multiple(&self, code: i32, count: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.dialog().on_key_multiple(code, count, event)
    }
    /// Original virtual default; subclasses may override their own back behavior.
    /// # Safety
    /// Same actual Dialog owner with its complete enclosing source.
    unsafe fn on_back_pressed(&self) -> Result<(), CallbackFailure> { self.dialog().on_back_pressed() }
}

struct Fields {
    created: bool,
    cancelable: bool,
    showing: bool,
    canceled: bool,
    decor: Option<ViewBinding>,
    // Original cold nullable fields. Their positive producers are not provided by
    // SoftInputWindow; a reached unpaired branch is not treated as successful/null.
    action_bar: Option<()>,
    action_mode: Option<()>,
    default_back_callback: Option<Arc<dyn crate::native_phone_window::SystemBackCallback>>,
    cancel_message: Option<native_message_client::Message>,
    /// Original dismiss listener / retained / delivered by ListenersHandler / replacement or Dialog drop.
    dismiss_listener: Option<Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>>,
    show_message: Option<native_message_client::Message>,
    listeners_handler: Option<Handler>,
    receiver: Weak<DialogTransport>,
    /// Original key listener / retained / called before Window dispatch / replacement or Dialog drop.
    on_key_listener: Option<Arc<dyn Fn(&crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> + Send + Sync>>,
}

/// Original Dialog superclass state, embedded once in the concrete SoftInputWindow.
pub struct Dialog {
    context: Arc<WindowThemeContext>,
    manager: Option<Arc<WindowManagerImpl>>,
    phone: Rc<PhoneWindow>,
    // Physical mWindow capability only. Phone/Decor keep its weak association;
    // completed support remains in their actual outward carriers.
    _phone_owner: LooperLocalLease<PhoneWindow>,
    handler: Handler,
    fields: Arc<Mutex<Fields>>,
    identity: ObjectToken,
}
impl Dialog {
    /// Constructor prefix through PhoneWindow allocation. The original constructor's
    /// setCallback/setWindowManager/gravity/listeners tail runs in bind below, after
    /// the one concrete subclass allocation exists, not on a base-only receiver.
    /// # Safety
    /// base is the caller's actual Context facet. The caller roots its complete
    /// component/image on its original prepared Looper owner through every getter and failure.
    /// This entry takes the nonzero theme selected by the original constructor;
    /// Dialog's zero-theme overload is not inferred from a global/system Theme.
    pub unsafe fn new_with_resolved_theme(base: Arc<dyn WindowContext>, theme: u32,
        ids: &DefaultFeatureResources,
        get_window_manager: impl FnOnce() -> Result<Option<Arc<WindowManagerImpl>>, CallbackFailure>)
        -> Result<Self, CallbackFailure> {
        let mut getter = Some(get_window_manager);
        Self::new_with_resolved_theme_borrowed(base, theme, ids,
            &mut || getter.take().expect("original manager lookup occurs at most once")())
    }

    /// Same constructor body, compiled in this shared Framework owner. The
    /// caller's synchronous getter is only borrowed at the original lookup point;
    /// generic caller adaptation above does not copy the Dialog business body.
    /// # Safety
    /// Same original Context/Looper/component and source contract as the constructor.
    #[inline(never)]
    pub unsafe fn new_with_resolved_theme_borrowed(base: Arc<dyn WindowContext>, theme: u32,
        ids: &DefaultFeatureResources,
        get_window_manager: &mut dyn FnMut() -> Result<Option<Arc<WindowManagerImpl>>, CallbackFailure>)
        -> Result<Self, CallbackFailure> {
        // Original instance initializer precedes Context.getTheme/the constructor body.
        let handler = Handler::new_current()?;
        if theme == 0 { return Err(unpaired("Dialog zero-theme Context.getTheme.resolveAttribute")); }
        let context = WindowThemeContext::new(base, theme)?;
        // Original lookup is on the supplied Service Context, after wrapper construction.
        let manager = get_window_manager()?;
        let window_context: Arc<dyn WindowContext> = context.clone();
        let phone = PhoneWindow::new_for_dialog(&window_context, ids)?;
        let phone_owner = LooperLocalLease::from_current_rc(phone.clone());
        phone.bind_looper_payload(phone_owner.inward_binding())?;
        Ok(Self { context, manager, phone, _phone_owner: phone_owner, handler, identity: ObjectToken::new(),
            fields: Arc::new(Mutex::new(Fields {
            created: false, cancelable: true, showing: false, canceled: false, decor: None,
            action_bar: None, action_mode: None, default_back_callback: None,
            cancel_message: None, dismiss_listener: None, show_message: None,
            listeners_handler: None, receiver: Weak::new(), on_key_listener: None,
        })) })
    }

    /// Completes the constructor on the same concrete allocation, retaining callbacks
    /// inward only. The nullable WindowManager fallback uses the actual same Context.
    /// # Safety
    /// object and every use of its Rc stay on its constructor's prepared Looper.
    /// That owner thread must outlive all escaping Dialog/Window/callback leases
    /// and their final retirement. The selected SoftInputWindow caller is on
    /// ActivityThread's process-main Looper; a future process-life UiThread must
    /// establish the same lifetime, not merely pass an arbitrary HandlerThread.
    /// All implementation/destruction code stays resident through that final
    /// owner-thread release. APP calls use SDK, not this internal Rust entry.
    pub unsafe fn bind(object: Rc<dyn DialogObject>,
        context_manager: impl FnOnce() -> Result<Arc<WindowManagerImpl>, CallbackFailure>)
        -> Result<DialogReference, CallbackFailure> {
        let mut getter = Some(context_manager);
        Self::bind_borrowed(object,
            &mut || getter.take().expect("original fallback manager lookup occurs at most once")())
    }

    /// Original non-generic constructor tail, resident in the same Dialog owner.
    /// # Safety
    /// SAME process-life constructor Looper, Rc and source through release RETURN.
    #[inline(never)]
    pub unsafe fn bind_borrowed(object: Rc<dyn DialogObject>,
        context_manager: &mut dyn FnMut() -> Result<Arc<WindowManagerImpl>, CallbackFailure>)
        -> Result<DialogReference, CallbackFailure> {
        let dialog = object.dialog();
        let context = dialog.context.clone();
        let handler = dialog.handler.clone();
        assert!(handler.is_current_thread(), "Dialog binds on its constructor's Looper owner");
        let transport = Arc::new(DialogTransport {
            object: LooperLocalLease::from_current_rc(object.clone()), context, handler,
            allocation_identity: Rc::as_ptr(&object).cast::<()>() as usize,
            identity: dialog.identity,
            declaration_name: object.declaration_name(),
            identity_hash: ((Rc::as_ptr(&object).cast::<()>() as usize as u32) & 0x7fff_ffff) as i32,
        });
        dialog.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).receiver = Arc::downgrade(&transport);
        {
            dialog.publish_decor(None)?;
            let window = dialog.window();
            let callback: Arc<dyn crate::native_window::WindowCallback> = transport.clone();
            let dismissed: Arc<dyn crate::native_window::WindowDismissedCallback> = transport.clone();
            let swipe: Arc<dyn crate::native_window::WindowSwipeDismissedCallback> = transport.clone();
            window.set_callback(Some(crate::native_window::WindowCallbackReference::new(callback, None).inward_binding()));
            window.set_on_window_dismissed_callback(Some(
                crate::native_window::WindowDismissedCallbackReference::new(dismissed, None).inward_binding()));
            window.set_on_window_swipe_dismissed_callback(Arc::downgrade(&swipe));
            window.set_window_manager(dialog.manager.clone(), None, None, false, context_manager)?;
            window.set_gravity(17)?;
            // Original ListenersHandler is a NEW identity on the existing current Looper,
            // distinct from mHandler. Its enclosing Dialog member is the original weak edge.
            let listeners = crate::native_handler_runtime_owner::new_current_rust_message_handler(false,
                Some(Arc::new(ListenersDispatcher(Arc::downgrade(&transport)))))
                .map_err(|failure| CallbackFailure::from_owned_handle(failure))?;
            dialog.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).listeners_handler = Some(Handler::from_owned_native_handle(listeners));
        }
        Ok(DialogReference { transport })
    }

    /// Same original Dialog.getWindow object.
    pub fn window(&self) -> Arc<Window> { self.phone.window_owner() }
    /// Same original ContextThemeWrapper created by the constructor.
    pub fn context(&self) -> &Arc<WindowThemeContext> { &self.context }
    /// SAME original PhoneWindow, for AlertController's original Window operations.
    pub fn phone_window(&self) -> &Rc<PhoneWindow> { &self.phone }

    pub(crate) fn set_dismiss_listener(&self, listener: Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>) {
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dismiss_listener.replace(listener);
        drop(retired);
    }

    pub(crate) fn set_key_listener(&self, listener: Arc<dyn Fn(&crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> + Send + Sync>) {
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).on_key_listener.replace(listener);
        drop(retired);
    }
    /// Original Dialog.onCreate superclass has an empty body.
    /// # Safety
    /// Called on this concrete Dialog's actual constructor Looper owner.
    pub unsafe fn on_create(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original Dialog.setTitle(CharSequence) delegates to the same Window.
    /// The selected caller supplies plain UTF-16 from its original Resources.
    /// # Safety
    /// Same actual Dialog owner through the original Window.Callback invocation.
    pub unsafe fn set_title(&self, title: Option<&[u16]>) -> Result<(), CallbackFailure> {
        self.phone.set_title(title)
    }
    /// Original findViewById on the same decor, not a rebuilt content hierarchy.
    /// # Safety
    /// Same original Dialog/View owner and full source through the virtual query.
    pub unsafe fn find_view_by_id(&self, id: i32) -> Result<Option<ViewReference>, CallbackFailure> {
        let decor = self.window().get_decor_view()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        decor.find_view_by_id(id)
    }
    fn publish_decor(&self, value: Option<ViewBinding>) -> Result<(), CallbackFailure> {
        let old = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).decor, value);
        drop(old);
        Ok(())
    }
    /// Original default tracks Back/Escape; no child dispatch or cancel runs here.
    /// # Safety
    /// Same original Dialog owner and KeyEvent allocation.
    pub unsafe fn on_key_down(&self, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        if code == 4 || code == 111 { event.start_tracking(); return Ok(true); }
        Ok(false)
    }
    /// Original inherited no-op for long press.
    /// # Safety
    /// Same original Dialog owner and retained KeyEvent.
    pub unsafe fn on_key_long_press(&self, _: i32, _: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original inherited no-op for multiple keys.
    /// # Safety
    /// Same original Dialog owner and retained KeyEvent.
    pub unsafe fn on_key_multiple(&self, _: i32, _: i32, _: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> { Ok(false) }
    /// Original legacy Back/Escape suffix, preserving enabled-callback query order.
    /// # Safety
    /// Same original Dialog owner and full source through virtual onBackPressed.
    pub unsafe fn on_key_up(&self, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        if (code == 4 || code == 111) && event.is_tracking() && !event.is_canceled()
            && !crate::native_window_on_back_invoked_dispatcher::is_on_back_invoked_callback_enabled(
                Some(self.context.view_context()?.as_ref()))? {
            self.receiver()?.object.borrow_on_owner().on_back_pressed()?;
            return Ok(true);
        }
        Ok(false)
    }
    /// Original default only cancels this same Dialog when it is cancelable.
    /// # Safety
    /// Same original Dialog owner and enclosing source.
    pub unsafe fn on_back_pressed(&self) -> Result<(), CallbackFailure> {
        let cancelable = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cancelable;
        if cancelable { self.cancel()?; }
        Ok(())
    }
    /// Actual Window-first key dispatch, then the original Dialog callback/state.
    /// # Safety
    /// Same Dialog/window hierarchy owner; transporting a KeyEvent does not grant access.
    pub unsafe fn dispatch_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        let transport = self.receiver()?;
        let listener = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).on_key_listener.clone();
        if let Some(listener) = listener {
            if listener(event)? { return Ok(true); }
        }
        if self.phone.super_dispatch_key_event(event)? { return Ok(true); }
        // This is the original mDecor read point, AFTER Window dispatch.
        // Keep its OLD outward lease through callback; a
        // reentrant replacement of the dynamic Dialog field is independent.
        let decor = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor.clone();
        let decor = decor.as_ref().map(ViewBinding::rooted).transpose()?;
        let state = decor.as_ref().and_then(|decor| decor.view().key_dispatcher_state());
        let result = event.dispatch(&DialogKeyCallback(transport.object.borrow_on_owner()),
            state.as_deref(), Some(transport.identity));
        result
    }

    /// Original Dialog.setContentView(View), delegated to this same PhoneWindow.
    /// # Safety
    /// The complete Dialog/subclass/component and supplied View remain live on
    /// their construction's original main hierarchy owner through all callbacks.
    pub unsafe fn set_content_view(&self, view: Option<Arc<dyn crate::native_view::ViewObject>>)
        -> Result<(), CallbackFailure> { self.phone.set_content_view(view) }
    /// Original virtual Window.setDecorFitsSystemWindows for the actual PhoneWindow.
    /// # Safety
    /// Same original Window/Decor/main owner and complete enclosing Dialog source.
    pub unsafe fn set_decor_fits_system_windows(&self, fits: bool)
        -> Result<(), CallbackFailure> { self.phone.set_decor_fits_system_windows(fits) }
    /// Same original PhoneWindow's proxy dispatcher, without constructing a Root.
    pub fn set_ime_on_back_invoked_dispatcher(&self,
        ime: Option<Arc<crate::native_ime_on_back_invoked_dispatcher::ImeOnBackInvokedDispatcher>>) {
        self.phone.set_ime_on_back_invoked_dispatcher(ime);
    }
    /// Original unregister on that same proxy/actual Window dispatcher.
    pub fn unregister_on_back_invoked_callback(&self,
        callback: &Arc<dyn crate::native_phone_window::SystemBackCallback>) -> Result<(), CallbackFailure> {
        self.phone.unregister_system_back_callback(callback)
    }
    /// Registers this Dialog caller's actual default-priority back callback.
    pub fn register_default_back_callback(&self, callback: Arc<dyn crate::native_phone_window::SystemBackCallback>)
        -> Result<(), CallbackFailure> {
        self.phone.register_application_back_callback(0, Some(callback))
    }
    /// Original navigation bar color on this Dialog's actual PhoneWindow.
    /// # Safety
    /// Same complete Dialog and PhoneWindow sources on the original main owner.
    pub unsafe fn set_navigation_bar_color(&self, color: i32) -> Result<(), CallbackFailure> {
        self.phone.set_navigation_bar_color(color)
    }
    /// Actual original cancelability state, not an IME-specific replacement flag.
    pub fn set_cancelable(&self, cancelable: bool) { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cancelable = cancelable; }

    /// Builder cancellation policy on the same Window. Enabling outside cancellation
    /// also enables Back cancellation, as in the original Dialog setter.
    pub(crate) fn set_canceled_on_touch_outside(&self, cancel: bool) {
        if cancel { self.set_cancelable(true); }
        self.phone.window().set_close_on_touch_outside(cancel);
    }

    /// Original isShowing: a present, VISIBLE Decor, including after hide().
    pub fn is_showing(&self) -> bool {
        let decor = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor.clone();
        match decor {
            None => false,
            Some(decor) => decor.inherited_view().visibility() == 0,
        }
    }
    fn receiver(&self) -> Result<Arc<DialogTransport>, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).receiver.upgrade().ok_or_else(|| unpaired("lost original Dialog receiver"))
    }
    fn manager(&self) -> Result<Arc<WindowManagerImpl>, CallbackFailure> {
        self.manager.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    unsafe fn decor(&self) -> Result<ViewReference, CallbackFailure> {
        self.window().get_decor_view()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    /// Original Dialog.show, including normal-only forward-navigation restoration.
    /// # Safety
    /// Same Dialog/subclass and Service/context/image root on the original main owner.
    pub unsafe fn show(&self) -> Result<(), CallbackFailure> {
        let reference = DialogReference { transport: self.receiver()? };
        self.show_inner(&reference)
    }
    unsafe fn show_inner(&self, reference: &DialogReference) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).showing {
            let decor = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor.clone();
            if let Some(decor) = decor {
                if self.window().has_feature(8) { return Err(unpaired("Dialog ActionBar invalidatePanelMenu")); }
                decor.rooted()?.view().set_visibility(0)?;
            }
            return Ok(());
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).canceled = false;
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).created {
            self.receiver()?.object.borrow_on_owner().on_create()?;
            // dispatchOnCreate commits only after the selected virtual method returns.
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).created = true;
        } else {
            let resources = WindowContext::resources(self.context.as_ref())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let configuration = crate::native_system_resources::reference_configuration_object(
                resources.borrowed_handle())
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
            self.decor()?.allocation()?.dispatch_configuration_changed(Some(&configuration))?;
        }
        self.receiver()?.object.borrow_on_owner().on_start()?;
        let decor = self.decor()?;
        self.publish_decor(Some(ViewBinding::from_allocation(&decor.allocation()?)))?;
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).action_bar.is_none() && self.window().has_feature(8) {
            return Err(unpaired("Dialog ApplicationInfo icon/logo and WindowDecorActionBar constructor"));
        }
        let attributes = self.window().attributes_reference();
        let values = attributes.attributes();
        let restore = values.soft_input_mode.load(Relaxed) & 0x100 == 0;
        if restore { values.soft_input_mode.fetch_or(0x100, Relaxed); }
        // No member borrow survives addView's reentrant Window/APP callback path.
        let decor = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor.clone();
        let decor = decor.as_ref().map(ViewBinding::rooted).transpose()?;
        self.manager()?.reference(None)?.add_view_with_component(decor.as_ref(), &attributes,
            Some(SourceLease::Rust(reference.transport.clone())))?;
        if restore { values.soft_input_mode.fetch_and(!0x100, Relaxed); }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).showing = true;
        self.send_listener_message(ListenerMessage::Show)
    }
    /// Original Dialog.onStart superclass, before a subclass's own start suffix.
    /// # Safety
    /// Same actual Dialog/Window owner and complete source through callbacks.
    pub unsafe fn on_start(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).action_bar.is_some() { return Err(unpaired("Dialog ActionBar.setShowHideAnimationEnabled(true)")); }
        let context = self.context.view_context()?;
        if crate::native_window_on_back_invoked_dispatcher::is_on_back_invoked_callback_enabled(Some(context.as_ref()))? {
            let callback: Arc<dyn crate::native_phone_window::SystemBackCallback> =
                Arc::new(DefaultBackCallback(Arc::downgrade(&self.receiver()?)));
            let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).default_back_callback.replace(callback.clone());
            drop(previous);
            self.phone.register_system_back_callback(callback)?;
            // Exact source tree normal suffix: not a Native lifetime cleanup invention.
            let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).default_back_callback.take();
            drop(previous);
        }
        Ok(())
    }
    /// Original Dialog.onStop superclass, before a subclass's own stop suffix.
    /// # Safety
    /// Same actual Dialog/Window owner and complete source through callbacks.
    pub unsafe fn on_stop(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).action_bar.is_some() { return Err(unpaired("Dialog ActionBar.setShowHideAnimationEnabled(false)")); }
        let callback = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).default_back_callback.clone();
        if let Some(callback) = callback { self.phone.unregister_system_back_callback(&callback)?; }
        Ok(())
    }
    /// Original hide changes Decor visibility, without removing it or changing mShowing.
    /// # Safety
    /// Same retained main-owner Dialog/Decor/component.
    pub unsafe fn hide(&self) -> Result<(), CallbackFailure> {
        let _transport = self.receiver()?;
        let decor = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor.clone();
        if let Some(decor) = decor {
            decor.rooted()?.view().set_visibility(8)?;
        }
        Ok(())
    }
    unsafe fn dismiss_dialog(&self) -> Result<(), CallbackFailure> {
        let decor = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor.clone();
        if decor.is_none() || !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).showing { return Ok(()); }
        if self.window().is_destroyed() {
            log(6, "Tried to dismissDialog() but the Dialog's window was already destroyed!");
            return Ok(());
        }
        let removal = (|| self.manager()?.reference(None)?
            .remove_view_immediate(&decor.as_ref().unwrap().rooted()?))();
        // Java finally: this suffix runs even if removal failed; a suffix failure
        // replaces that failure, but commits only the prefix it actually reached.
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).action_mode.is_some() { return Err(unpaired("Dialog ActionMode.finish")); }
        self.publish_decor(None)?;
        self.phone.close_all_panels()?;
        self.receiver()?.object.borrow_on_owner().on_stop()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).showing = false;
        self.send_listener_message(ListenerMessage::Dismiss)?;
        removal
    }
    fn send_listener_message(&self, which: ListenerMessage) -> Result<(), CallbackFailure> {
        let message = match which {
            ListenerMessage::Cancel => self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cancel_message.clone(),
            ListenerMessage::Dismiss => {
                let (handler, listener) = {
                    let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    (fields.listeners_handler.clone(), fields.dismiss_listener.clone())
                };
                let Some(listener) = listener else { return Ok(()); };
                let handler = handler.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let result = handler.typed(Arc::new(DismissListener(listener))).send((), MessageOptions::default());
                return match result {
                    Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                    Err(HandlerError::CallbackFailed(failure)) => Err(failure),
                    Err(error) => Err(CallbackFailure::new(error)),
                };
            }
            ListenerMessage::Show => self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).show_message.clone(),
        };
        if message.is_some() {
            // Selected SoftInputWindow has no listener setter producer. Never substitute
            // Message.clone (same identity) for original Message.obtain(message) (new one).
            return Err(unpaired("Dialog listener Message.obtain(copy)/typed listener producer"));
        }
        Ok(())
    }
    unsafe fn cancel(&self) -> Result<(), CallbackFailure> {
        let send_cancel = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            !fields.canceled && fields.cancel_message.is_some()
        };
        if send_cancel {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).canceled = true;
            self.send_listener_message(ListenerMessage::Cancel)?;
        }
        DialogReference { transport: self.receiver()? }.dismiss()
    }
    unsafe fn on_attributes_changed(&self, attributes: &WindowAttributesReference)
        -> Result<(), CallbackFailure> {
        let decor = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).decor.clone();
        if let Some(decor) = decor { self.manager()?.reference(None)?.update_view_layout(&decor.rooted()?, Some(attributes))?; }
        Ok(())
    }
}

enum ListenerMessage { Cancel, Dismiss, Show }
struct DismissListener(Arc<dyn Fn() -> Result<(), CallbackFailure> + Send + Sync>);
impl TypedEventDispatcher<()> for DismissListener {
    fn dispatch(&self, _: ()) {
        if let Err(error) = (self.0)() { std::panic::panic_any(error); }
    }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> { (self.0)() }
}
struct DialogTransport {
    object: LooperLocalLease<dyn DialogObject>,
    context: Arc<WindowThemeContext>,
    handler: Handler,
    allocation_identity: usize,
    identity: ObjectToken,
    declaration_name: &'static str,
    identity_hash: i32,
}
// The transport itself is the outward owner; it needs no second root envelope.
impl DialogTransport {
    unsafe fn invoke(self: &Arc<Self>, operation: impl FnOnce(&dyn DialogObject) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        operation(self.object.borrow_on_owner())
    }
}
/// Inward member edge to the SAME concrete Dialog. Admission is resident-only,
/// and can run on an accepting Binder/queue thread without borrowing its Rc.
#[derive(Clone)]
pub struct DialogBinding(Weak<DialogTransport>);
impl DialogBinding {
    /// Compares the actual original Dialog transport without promoting a backedge.
    pub(crate) fn names(&self, dialog: &DialogReference) -> bool {
        self.0.as_ptr() == Arc::as_ptr(&dialog.transport)
    }

    /// One active/outward reference, with no current-Dialog or Context substitute.
    pub fn rooted(&self) -> Result<DialogReference, CallbackFailure> {
        let transport = self.0.upgrade().ok_or_else(|| unpaired("lost original Dialog receiver"))?;
        Ok(DialogReference { transport })
    }
    /// Full source for an accepting registry, queued invocation or active callback.
    pub fn source_reference(&self) -> Result<Reference, CallbackFailure> {
        self.rooted()?.source_reference()
    }
}
impl ComponentFieldSource for DialogBinding {
    fn root_independent(&self) -> Result<Option<Reference>, CallbackFailure> {
        let transport = self.0.upgrade().ok_or_else(|| unpaired("lost original Dialog receiver"))?;
        let root = transport;
        Ok(Some(unsafe { Reference::from_raw_parts(Arc::into_raw(root).cast(), retain_root, release_root) }))
    }
}
struct DialogKeyCallback<'a>(&'a dyn DialogObject);
impl crate::native_key_event::Callback for DialogKeyCallback<'_> {
    unsafe fn on_key_down(&self, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.0.on_key_down(code, event)
    }
    unsafe fn on_key_up(&self, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.0.on_key_up(code, event)
    }
    unsafe fn on_key_long_press(&self, code: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.0.on_key_long_press(code, event)
    }
    unsafe fn on_key_multiple(&self, code: i32, count: i32, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        self.0.on_key_multiple(code, count, event)
    }
}
/// Resident reference to the same whole Dialog subclass. It does not own a Service
/// backedge; an active/queued/outward operation separately captures the real source.
#[derive(Clone)]
pub struct DialogReference {
    transport: Arc<DialogTransport>,
}
impl DialogReference {
    /// Original object's weak member projection, without a permanent outer root.
    pub fn inward_binding(&self) -> DialogBinding { DialogBinding(Arc::downgrade(&self.transport)) }
    /// Original Dialog.findViewById delegates to this same Window/Decor hierarchy.
    /// # Safety
    /// Runs on the actual Dialog owner with this source rooted through RETURN.
    pub unsafe fn find_view_by_id(&self, id: i32) -> Result<Option<ViewReference>, CallbackFailure> {
        self.borrow_on_owner().find_view_by_id(id)
    }
    /// Complete same Dialog subclass and original Context/Service/image source.
    /// The resident member stores no such backedge; only escaping/active use calls this.
    pub fn source_reference(&self) -> Result<Reference, CallbackFailure> {
        let root = self.transport.clone();
        Ok(unsafe { Reference::from_raw_parts(Arc::into_raw(root).cast(), retain_root, release_root) })
    }
    /// Borrows the same concrete superclass on its published main owner.
    /// # Safety
    /// Caller retains this reference and the original Service/image on that owner.
    pub unsafe fn borrow_on_owner(&self) -> &Dialog { self.transport.object.borrow_on_owner().dialog() }
    /// Original thread-safe dismiss on this Dialog's original mHandler. SoftInputWindow
    /// never installs a dismiss override; no other Dialog override is silently enabled.
    pub fn dismiss(&self) -> Result<(), CallbackFailure> {
        let root = self.transport.clone();
        if self.transport.handler.is_current_thread() {
            return unsafe { self.transport.invoke(|object| object.dialog().dismiss_dialog()) };
        }
        // One owned resident Handler reference is transferred into an escaping source view;
        // queue admission/discard/dispatch/recycle keeps both Dialog and Service/image alive.
        let handler = unsafe { Handler::from_owned_native_handle(
            crate::native_handler_runtime_owner::handler_with_source_lease(
                self.transport.handler.clone().into_owned_native_handle(), SourceLease::Rust(root.clone()))) };
        let result = handler.typed(Arc::new(DismissDispatcher(Arc::downgrade(&self.transport))))
            .send((), MessageOptions::default());
        match result {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Original post=false ignored.
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}
impl crate::native_message::RustMessageObject for DialogReference {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn identity(&self) -> ObjectToken { self.transport.identity }
    unsafe fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        // Read immutable constructor metadata; a queue-dump thread never borrows
        // the UiThread Rc merely to format this original Object.
        native_object_sdk::default_to_string(self.transport.declaration_name,
            self.transport.identity_hash).map(Some)
    }
}
struct DismissDispatcher(Weak<DialogTransport>);
impl TypedEventDispatcher<()> for DismissDispatcher {
    fn dispatch(&self, event: ()) { if let Err(error) = self.try_dispatch(event) { std::panic::panic_any(error); } }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        let object = self.0.upgrade().ok_or_else(|| unpaired("queued original Dialog dismiss lost its root"))?;
        unsafe { object.invoke(|object| object.dialog().dismiss_dialog()) }
    }
}
impl crate::native_window::WindowCallback for DialogTransport {
    unsafe fn dispatch_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        let object = self.object.borrow_on_owner();
        object.dispatch_touch_event(event)
    }
    fn retain_source(self: Arc<Self>) -> Result<Option<Reference>, CallbackFailure> {
        let root = self.clone();
        Ok(Some(unsafe { Reference::from_raw_parts(Arc::into_raw(root).cast(), retain_root, release_root) }))
    }
    unsafe fn dispatch_key_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        let object = self.object.borrow_on_owner();
        object.dispatch_key_event(event)
    }
    unsafe fn dispatch_key_shortcut_event(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        let object = self.object.borrow_on_owner();
        object.dialog().phone.super_dispatch_key_shortcut_event(event)
    }
    unsafe fn on_window_focus_changed(&self, focused: bool) -> Result<(), CallbackFailure> {
        let original = self.object.borrow_on_owner();
        original.on_window_focus_changed(focused)
    }
    unsafe fn on_attached_to_window(&self) -> Result<(), CallbackFailure> { Ok(()) } // Original Dialog empty body.
    unsafe fn on_detached_from_window(&self) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_content_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_window_attributes_changed(&self, attributes: &WindowAttributesReference)
        -> Result<(), CallbackFailure> {
        let original = self.object.borrow_on_owner();
        original.dialog().on_attributes_changed(attributes)
    }
}
impl crate::native_window::WindowDismissedCallback for DialogTransport {
    fn retain_source(self: Arc<Self>) -> Result<Option<Reference>, CallbackFailure> {
        let root = self.clone();
        Ok(Some(unsafe { Reference::from_raw_parts(Arc::into_raw(root).cast(), retain_root, release_root) }))
    }
    unsafe fn on_window_dismissed(&self, _: bool, _: bool) -> Result<(), CallbackFailure> {
        DialogReference { transport: self.object.borrow_on_owner().dialog().receiver()? }.dismiss()
    }
}
impl crate::native_window::WindowSwipeDismissedCallback for DialogTransport {
    unsafe fn on_window_swipe_dismissed(&self) -> Result<(), CallbackFailure> {
        let original = self.object.borrow_on_owner();
        let cancelable = original.dialog().fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cancelable;
        let result = if cancelable { original.dialog().cancel() } else { Ok(()) };
        result
    }
}
struct DefaultBackCallback(Weak<DialogTransport>);
impl crate::native_phone_window::SystemBackCallback for DefaultBackCallback {
    fn retain_activity(&self) -> Result<native_application_abi::SourceLease, CallbackFailure> {
        let object = self.0.upgrade().ok_or_else(|| unpaired("original Dialog back callback lost its receiver"))?;
        Ok(native_application_abi::SourceLease::Rust(object))
    }
    fn is_animation_callback(&self) -> bool { false }
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("{}@{:x}", std::any::type_name::<Self>(), self as *const Self as usize)
            .to_utf16_vec())
    }
    unsafe fn on_back_invoked(&self) -> Result<(), CallbackFailure> {
        let object = self.0.upgrade().ok_or_else(|| unpaired("original Dialog back callback lost its receiver"))?;
        object.invoke(|original| {
            original.on_back_pressed()
        })
    }
}
// These two callbacks retain only the original Dialog receiver while its
// OnBackInvokedCallback crosses the public dispatch boundary, not a new API.
// API: M:android.window.OnBackInvokedCallback#onBackInvoked()
unsafe extern "C" fn retain_root(data: *const c_void) { Arc::increment_strong_count(data.cast::<DialogTransport>()); }
// API: M:android.window.OnBackInvokedCallback#onBackInvoked()
unsafe extern "C" fn release_root(data: *const c_void) { Arc::decrement_strong_count(data.cast::<DialogTransport>()); }
struct ListenersDispatcher(Weak<DialogTransport>);
impl crate::native_handler_runtime_owner::RustMessageDispatcher for ListenersDispatcher {
    fn class_name(&self) -> &'static str { "android.app.Dialog$ListenersHandler" }
    unsafe fn handle_message(&self, message: *const c_void)
        -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        let message = native_message_client::Message::from_borrowed(message);
        let result = (|| match message.scalars().what {
            0x43..=0x45 => {
                let object = self.0.upgrade().ok_or_else(|| unpaired("Dialog listener actual weak referent is gone"))?;
                object.invoke(|_| Err(unpaired("Dialog typed listener callback producer")))
            },
            _ => Ok(()), // Original switch has no default action.
        })();
        result.map_err(|failure| crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(
            failure.into_owned_handle()))
    }
}
fn log(priority: i32, message: &str) {
    native_log_println::println(priority, &"Dialog".to_utf16_vec(),
        &message.to_utf16_vec());
}
#[derive(Debug)]
struct Unpaired(&'static str);
impl std::fmt::Display for Unpaired {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(out, "unpaired original {}", self.0) }
}
impl std::error::Error for Unpaired {}
fn unpaired(message: &'static str) -> CallbackFailure { CallbackFailure::new(Unpaired(message)) }

impl Dialog {
    /// Original Window-first dispatch followed by the actual Dialog.onTouchEvent.
    /// # Safety
    /// Same owner Looper and borrowed event through virtual calls and failure RETURN.
    pub unsafe fn dispatch_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        let transport = self.receiver()?;
        if self.phone.super_dispatch_touch_event(event)? { return Ok(true); }
        transport.object.borrow_on_owner().on_touch_event(event)
    }
    /// Original cancelable/showing gates precede the Window's outside-touch calculation.
    /// # Safety
    /// Same Dialog/event/Context on the original Looper through cancellation and RETURN.
    pub unsafe fn on_touch_event(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        let cancelable = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cancelable;
        if cancelable {
            let showing = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).showing;
            if showing && self.phone.window().should_close_on_touch(self.context.as_ref(), event)? {
                self.cancel()?;
                return Ok(true);
            }
        }
        Ok(false)
    }
}

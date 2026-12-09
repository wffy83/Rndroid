// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/WindowOnBackInvokedDispatcher.java
// Copyright (C) 2021 The Android Open Source Project

//! Original WindowOnBackInvokedDispatcher construction. This owner has the one
//! Checker/context link, callback collections and process-shared progress animator.
//! The real PhoneWindow proxy transfers its callback objects to this same instance.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions, TypedEventDispatcher};
use crate::native_view_context::ViewContext;
use crate::native_window_session_client::{WindowClient, WindowSession};
use once_cell::sync::OnceCell;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};
mod back_progress_animator;
mod back_progress_sdk;
mod back_callback_sdk;
pub use back_progress_animator::{BackEvent, BackProgressAnimator};

struct ClassState {
    enable_predictive_back: bool,
    always_enforce_predictive_back: bool,
    progress_animator: Arc<BackProgressAnimator>,
}
static CLASS: OnceCell<Result<ClassState, CallbackFailure>> = OnceCell::new();
fn initialize_class() -> Result<&'static ClassState, CallbackFailure> {
    CLASS.get_or_init(|| {
        // Original static declaration order: first both SystemProperties ints,
        // then the final BackProgressAnimator (Java line 254), once for all Roots.
        let enable_predictive_back = native_system_properties::get_int(
            "persist.wm.debug.predictive_back", 1).map_err(CallbackFailure::new)? != 0;
        let always_enforce_predictive_back = native_system_properties::get_int(
            "persist.wm.debug.predictive_back_always_enforce", 0).map_err(CallbackFailure::new)? != 0;
        let progress_animator = BackProgressAnimator::new()?;
        Ok(ClassState { enable_predictive_back, always_enforce_predictive_back, progress_animator })
    }).as_ref().map_err(Clone::clone)
}

/// Original static Checker entry. All Activity and Root consumers use these
/// same class flags/progress animator; Context adapters expose facts only.
pub fn is_on_back_invoked_callback_enabled(context: Option<&dyn ViewContext>)
    -> Result<bool, CallbackFailure> {
    let class = initialize_class()?;
    if !class.enable_predictive_back { return Ok(false); }
    if class.always_enforce_predictive_back { return Ok(true); }
    let Some(context) = context else {
        native_log_println::println(5, &units("WindowOnBackDispatcher"), &units(
            "OnBackInvokedCallback is not enabled because context is null."));
        return Ok(false);
    };
    match context.back_activity_info()? {
        Some(Some((true, enabled))) => return Ok(enabled),
        Some(None) => {
            native_log_println::println(5, &units("WindowOnBackDispatcher"), &units(
                "The ActivityInfo is null, so we cannot verify if this Activity has the 'android:enableOnBackInvokedCallback' attribute. The application attribute will be used as a fallback."));
        },
        None | Some(Some((false, _))) => {},
    }
    context.application_predictive_back_enabled()
}

/// Original Checker order; presence and compat membership come from the actual callback declaration.
/// This reads the same class policy and Context, without changing any callback collection.
pub fn check_application_callback_registration(context: Option<&dyn ViewContext>, priority: i32,
    callback_present: bool, compat_callback: bool) -> Result<bool, CallbackFailure> {
    if !is_on_back_invoked_callback_enabled(context)? && !compat_callback {
        native_log_println::println(5, &units("WindowOnBackDispatcher"), &units(
            "OnBackInvokedCallback is not enabled for the application.\nSet 'android:enableOnBackInvokedCallback=\"true\"' in the application manifest."));
        return Ok(false);
    }
    if priority < 0 {
        return Err(native_throwable_sdk::illegal_argument_message(Some(&units(&format!(
            "Application registered OnBackInvokedCallback cannot have negative priority. Priority: {priority}")))));
    }
    if !callback_present { return Err(native_throwable_sdk::null_pointer_failure()); }
    Ok(true)
}

/// The two original callback identity domains, used only by this back owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallbackIdentity {
    /// Whole resident callback allocation, retained by its original Arc.
    NativeAllocation(usize),
    /// Same ObjectToken issued once by the original SDK callback constructor.
    IssuedObject(u64),
}

/// Original OnBackInvokedCallback identity. The selected real registration
/// producer supplies the callable object; no empty successful callback exists.
pub trait BackCallback: Send + Sync {
    /// Resident original-instance identity, keeping Native and SDK-issued domains distinct.
    /// This metadata read must not invoke foreign code or acquire an outward component root.
    fn callback_identity(&self) -> CallbackIdentity {
        CallbackIdentity::NativeAllocation(self as *const Self as *const () as usize)
    }
    /// Complete original callback/component/image root for an outward or active use.
    fn retain_activity(&self) -> Result<native_application_abi::SourceLease, CallbackFailure>;
    /// Original callback interface membership, not inferred from its diagnostic name.
    fn is_animation_callback(&self) -> bool;
    /// Original Object diagnostic on this same complete callback allocation.
    fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// # Safety
    /// Run on the actual callback's main owner with its independent component/image root.
    unsafe fn on_back_invoked(&self) -> Result<(), CallbackFailure>;
    /// # Safety
    /// The callback implements OnBackAnimationCallback and is rooted on its main owner.
    unsafe fn on_back_started(&self, _event: BackEvent) -> Result<(), CallbackFailure> {
        Err(unpaired("OnBackAnimationCallback.onBackStarted"))
    }
    /// # Safety
    /// The callback implements OnBackAnimationCallback and is rooted on its main owner.
    unsafe fn on_back_cancelled(&self) -> Result<(), CallbackFailure> {
        Err(unpaired("OnBackAnimationCallback.onBackCancelled"))
    }
}
struct Fields {
    window_session: Option<WindowSession>,
    window: Option<WindowClient>,
    // Same nullable original mImeDispatcher. The original local constructor
    // creates neither an IME-side dispatcher nor an alternate callback map.
    ime_dispatcher: Option<Arc<crate::native_ime_on_back_invoked_dispatcher::ImeOnBackInvokedDispatcher>>,
    all_callbacks: Vec<(Arc<dyn BackCallback>, i32)>,
    callbacks_by_priority: BTreeMap<i32, Vec<Arc<dyn BackCallback>>>,
    checker_context: Weak<dyn ViewContext>,
}

/// The same Root-owned dispatcher allocation. No per-Root spring, new Handler
/// or alternate back-callback manager is created by the constructor.
#[repr(transparent)]
pub struct WindowOnBackInvokedDispatcher {
    storage: std::mem::ManuallyDrop<WindowOnBackInvokedDispatcherData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
pub struct WindowOnBackInvokedDispatcherData {
    fields: Mutex<Fields>,
}

impl std::ops::Deref for WindowOnBackInvokedDispatcher {
    type Target = WindowOnBackInvokedDispatcherData;
    #[inline(always)]
    fn deref(&self) -> &WindowOnBackInvokedDispatcherData { &self.storage }
}
impl std::ops::DerefMut for WindowOnBackInvokedDispatcher {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut WindowOnBackInvokedDispatcherData { &mut self.storage }
}
impl Drop for WindowOnBackInvokedDispatcher {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}
impl WindowOnBackInvokedDispatcher {
    /// Original fields first initialize to null/empty, then Checker keeps a weak
    /// reference to this same Context. Its enablement query is not called by new.
    pub fn new(context: &Arc<dyn ViewContext>) -> Result<Arc<Self>, CallbackFailure> {
        initialize_class()?;
        Ok(Arc::new(Self { storage: std::mem::ManuallyDrop::new(WindowOnBackInvokedDispatcherData { fields: Mutex::new(Fields {
            window_session: None, window: None, ime_dispatcher: None, all_callbacks: Vec::new(),
            callbacks_by_priority: BTreeMap::new(), checker_context: Arc::downgrade(context),
        }) }), }))
    }

    /// Original updateContext replaces the Checker weak reference, not the Context
    /// or class flags. This setter performs no service/application-property reads.
    pub fn update_context(&self, context: &Arc<dyn ViewContext>) {
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).checker_context,
            Arc::downgrade(context));
        drop(previous);
    }

    /// Original instance method uses only this Checker's current weak Context.
    pub fn is_on_back_invoked_callback_enabled(&self) -> Result<bool, CallbackFailure> {
        let context = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .checker_context.upgrade();
        is_on_back_invoked_callback_enabled(context.as_deref())
    }

    /// Original ordinary application callback registration through this instance's Checker.
    pub fn register_application_callback(&self, priority: i32, callback: Option<Arc<dyn BackCallback>>)
        -> Result<(), CallbackFailure> {
        let context = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .checker_context.upgrade();
        if check_application_callback_registration(context.as_deref(), priority, callback.is_some(), false)? {
            self.register_unchecked(callback.ok_or_else(native_throwable_sdk::null_pointer_failure)?, priority)?;
        }
        Ok(())
    }

    /// Original system registration bypasses the Application Checker.
    pub fn register_system_callback(&self, callback: Arc<dyn BackCallback>)
        -> Result<(), CallbackFailure> {
        self.register_unchecked(callback, -1)
    }

    /// Original CompatOnBackInvokedCallback registration at PRIORITY_DEFAULT.
    /// Checker still reads enablement first; this real compat callback then
    /// bypasses only its application opt-in rejection, not registration itself.
    pub fn register_compat_callback(&self, callback: Arc<dyn BackCallback>)
        -> Result<(), CallbackFailure> {
        let context = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .checker_context.upgrade();
        check_application_callback_registration(context.as_deref(), 0, true, true)?;
        self.register_unchecked(callback, 0)
    }

    /// Original unchecked mutation shared by checked application, compat and system callers.
    /// No collection guard crosses Binder,
    /// callback diagnostics or replaced callback final release.
    fn register_unchecked(&self, callback: Arc<dyn BackCallback>, priority: i32)
        -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ime_dispatcher.is_some() {
            return Err(unpaired("ImeOnBackInvokedDispatcher outbound registration"));
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .callbacks_by_priority.entry(priority).or_default();
        let previous_priority = self.callback_priority(&callback);
        if let Some(previous_priority) = previous_priority {
            let retired = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let callbacks = fields.callbacks_by_priority.get_mut(&previous_priority)
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                callbacks.iter().position(|entry| same_callback(entry, &callback))
                    .map(|index| callbacks.remove(index))
            };
            drop(retired);
        }
        // Original getTopCallback is AFTER removing an old priority-list entry,
        // but BEFORE allCallbacks.put updates the same callback's priority.
        let previous_top = self.get_top_callback();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .callbacks_by_priority.get_mut(&priority)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.push(callback.clone());
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(index) = fields.all_callbacks.iter().position(|(entry, _)| same_callback(entry, &callback)) {
                Some(std::mem::replace(&mut fields.all_callbacks[index], (callback.clone(), priority)))
            } else { fields.all_callbacks.push((callback.clone(), priority)); None }
        };
        drop(retired);
        let replace_top = match previous_top {
            None => true,
            Some(previous) => !same_callback(&previous, &callback)
                && self.callback_priority(&previous).ok_or_else(native_throwable_sdk::null_pointer_failure)? <= priority,
        };
        if replace_top { self.set_top_on_back_invoked_callback(Some(callback))?; }
        Ok(())
    }

    /// Original unregister keeps the partial table mutations when cancellation
    /// diagnostics or Session throws; it neither reconstructs nor rolls them back.
    pub fn unregister_callback(&self, callback: &Arc<dyn BackCallback>)
        -> Result<(), CallbackFailure> {
        let ime = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_dispatcher.clone();
        if let Some(ime) = ime {
            // Object.hashCode of the same callback allocation or its SDK-issued object.
            let hash = match callback.callback_identity() {
                CallbackIdentity::NativeAllocation(address) => address as u32 as i32,
                CallbackIdentity::IssuedObject(token) => token as u32 as i32,
            };
            return ime.unregister_on_back_invoked_callback(hash);
        }
        let Some(priority) = self.callback_priority(callback) else { return Ok(()); };
        let previous_top = self.get_top_callback();
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let callbacks = fields.callbacks_by_priority.get_mut(&priority)
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let removed = callbacks.iter().position(|entry| same_callback(entry, callback))
                .map(|index| callbacks.remove(index));
            let empty = callbacks.is_empty();
            let list = if empty { fields.callbacks_by_priority.remove(&priority) } else { None };
            let map = fields.all_callbacks.iter().position(|(entry, _)| same_callback(entry, callback))
                .map(|index| fields.all_callbacks.remove(index));
            (removed, list, map)
        };
        drop(retired);
        if previous_top.as_ref().map_or(false, |previous| same_callback(previous, callback)) {
            self.send_cancelled_if_in_progress(callback)?;
            self.set_top_on_back_invoked_callback(self.get_top_callback())?;
        }
        Ok(())
    }

    fn callback_priority(&self, callback: &Arc<dyn BackCallback>) -> Option<i32> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).all_callbacks
            .iter().find(|(entry, _)| same_callback(entry, callback)).map(|(_, priority)| *priority)
    }

    /// Assigns the original nullable IME dispatcher to this same window dispatcher.
    pub fn set_ime_dispatcher(&self,
        dispatcher: Option<Arc<crate::native_ime_on_back_invoked_dispatcher::ImeOnBackInvokedDispatcher>>) {
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).ime_dispatcher, dispatcher);
        drop(retired);
    }

    /// Original hasImeOnBackInvokedDispatcher reads the same nullable field.
    /// It neither resolves another dispatcher nor changes callback registration.
    pub fn has_ime_dispatcher(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .ime_dispatcher.is_some()
    }

    fn send_cancelled_if_in_progress(&self, callback: &Arc<dyn BackCallback>)
        -> Result<(), CallbackFailure> {
        let in_progress = initialize_class()?.progress_animator.is_back_animation_in_progress();
        if in_progress && callback.is_animation_callback() {
            // No current system registration producer implements the animation
            // interface. A future real producer must supply its actual callback.
            return Err(unpaired("OnBackAnimationCallback.onBackCancelled"));
        }
        let mut text: Vec<u16> = format!("sendCancelIfRunning: isInProgress={in_progress}callback=")
            .to_utf16_vec();
        text.extend(callback.to_string_utf16()?);
        native_log_println::println_buffer(0, 5, &units("WindowOnBackDispatcher"), &text);
        Ok(())
    }

    fn log_missing_top_callback(&self) {
        native_log_println::println_buffer(0, 6, &units("WindowOnBackDispatcher"),
            &units("There is no topCallback, even if mAllCallbacks is not empty"));
    }

    fn set_top_on_back_invoked_callback(&self, callback: Option<Arc<dyn BackCallback>>)
        -> Result<(), CallbackFailure> {
        let session = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .window_session.clone();
        let Some(session) = session else { return Ok(()); };
        let window = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.clone();
        let Some(window) = window else { return Ok(()); };
        let info = match callback {
            None => None,
            Some(callback) => {
                let priority = self.callback_priority(&callback)
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let wrapper = crate::native_ime_on_back_invoked_dispatcher::BnOnBackInvokedCallback::new_binder(
                    CallbackWrapper { callback: Arc::downgrade(&callback) }, binder::BinderFeatures::default());
                Some(Arc::new(crate::native_on_back_invoked_callback_info::OnBackInvokedCallbackInfo::new(
                    Some(wrapper), priority, callback.is_animation_callback())))
            }
        };
        match session.set_on_back_invoked_callback_info_status(Some(&window.as_binder()), info) {
            Ok(()) => Ok(()),
            Err(status) => {
                let failure = native_binder_failure_sdk::status_to_callback_failure(status);
                if !native_binder_death::is_remote_callback_failure(&failure) { return Err(failure); }
                // Original Log.e(String,String), not its Throwable overload. Keep
                // the retained original RemoteException's UTF-16 class/message.
                let readout = native_throwable_sdk::borrowed_readout(&failure)
                    .ok_or_else(|| unpaired("RemoteException.toString readout"))?;
                let view = unsafe { readout.root() }.ok_or_else(|| unpaired("RemoteException.toString root"))?;
                let description = unsafe { view.description.as_ref() }
                    .ok_or_else(|| unpaired("RemoteException.toString description"))?;
                let class = description.class_name().ok_or_else(|| unpaired("RemoteException.toString class"))?;
                let mut text = units("Failed to set OnBackInvokedCallback to WM. Error: ");
                text.extend(class.encode_utf16());
                if let Some(message) = description.message() { text.extend(units(": ")); text.extend(message); }
                native_log_println::println_buffer(0, 6, &units("WindowOnBackDispatcher"), &text);
                Ok(())
            }
        }
    }

    /// Original attachToWindow commits Session then Window, and only a real
    /// already-registered top callback triggers the original Session update.
    /// # Safety
    /// Same original Root/dispatcher main owner and complete enclosing source.
    pub unsafe fn attach_to_window(&self, session: Option<WindowSession>, window: Option<WindowClient>)
        -> Result<(), CallbackFailure> {
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).window_session, session);
        drop(previous);
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).window, window);
        drop(previous);
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).all_callbacks.is_empty() {
            self.set_top_on_back_invoked_callback(self.get_top_callback())?;
        }
        Ok(())
    }

    /// Original detachFromWindow: clear must complete before either field is
    /// cleared; failures and already-posted reset callbacks are not rolled back.
    /// # Safety
    /// Same original Root main owner as attach and callback registration.
    pub unsafe fn detach_from_window(&self) -> Result<(), CallbackFailure> {
        self.clear()?;
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window.take();
        drop(previous);
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).window_session.take();
        drop(previous);
        Ok(())
    }

    /// Original descending-priority scan, last registered callback at the first
    /// nonempty priority. No replacement callback is manufactured for an empty map.
    pub fn get_top_callback(&self) -> Option<Arc<dyn BackCallback>> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.all_callbacks.is_empty() { return None; }
        fields.callbacks_by_priority.iter().rev().find_map(|(_, callbacks)| callbacks.last().cloned())
    }

    /// Original clear, including a fresh method-reference Runnable on the one
    /// Handler.getMain class slot, even when no callback was ever registered.
    /// # Safety
    /// Original dispatcher main owner; queued reset retains the same static animator.
    pub unsafe fn clear(&self) -> Result<(), CallbackFailure> {
        let ime = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_dispatcher.clone();
        if let Some(ime) = ime {
            ime.clear()?;
            let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_dispatcher.take();
            drop(previous);
        }
        if !self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).all_callbacks.is_empty() {
            if let Some(top) = self.get_top_callback() { self.send_cancelled_if_in_progress(&top)?; }
            else { self.log_missing_top_callback(); }
            self.set_top_on_back_invoked_callback(None)?;
        }
        struct Reset(Arc<BackProgressAnimator>);
        struct Dispatch;
        impl TypedEventDispatcher<Reset> for Dispatch {
            fn dispatch(&self, event: Reset) {
                self.try_dispatch(event).expect("direct original BackProgressAnimator reset Runnable");
            }
            fn try_dispatch(&self, event: Reset) -> Result<(), CallbackFailure> {
                unsafe { event.0.reset() }
            }
        }
        let handler = crate::native_handler_runtime_owner::main_handler_class_reference()
            .map(|handle| crate::native_handler_runtime::Handler::from_owned_native_handle(handle))
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let animator = initialize_class()?.progress_animator.clone();
        match handler.typed(Arc::new(Dispatch)).send(Reset(animator), MessageOptions {
            callback_token: Some(native_handler_runtime::CallbackToken::new()),
            ..MessageOptions::default()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => {},
            Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        let callbacks = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let callbacks = std::mem::take(&mut fields.all_callbacks);
            let priorities = std::mem::take(&mut fields.callbacks_by_priority);
            (callbacks, priorities)
        };
        drop(callbacks);
        Ok(())
    }
}

fn same_callback(first: &Arc<dyn BackCallback>, second: &Arc<dyn BackCallback>) -> bool {
    // Both resident method references and SDK projections keep the original instance key.
    first.callback_identity() == second.callback_identity()
}
fn units(text: &str) -> Vec<u16> { text.to_utf16_vec() }
fn unpaired(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, operation))
}

/// Same original weak CallbackRef and Binder allocation. The inbound call posts
/// to the process main Handler and resolves the callback only when it executes.
struct CallbackWrapper { callback: Weak<dyn BackCallback> }
impl binder::Interface for CallbackWrapper {}

struct InvokeBack(Weak<dyn BackCallback>);
struct DispatchBack;
impl TypedEventDispatcher<InvokeBack> for DispatchBack {
    fn dispatch(&self, event: InvokeBack) {
        self.try_dispatch(event).expect("original main back-invoked callback");
    }

    fn try_dispatch(&self, event: InvokeBack) -> Result<(), CallbackFailure> {
        let animator = &initialize_class()?.progress_animator;
        let was_in_progress = animator.is_back_animation_in_progress();
        unsafe { animator.reset()?; }
        let Some(callback) = event.0.upgrade() else {
            native_log_println::println(3, &units("WindowOnBackDispatcher"),
                &units("Trying to call onBackInvoked() on a null callback reference."));
            return Ok(());
        };
        if callback.is_animation_callback() && !was_in_progress {
            native_log_println::println(5, &units("WindowOnBackDispatcher"),
                &units("ProgressAnimator was not in progress, skip onBackInvoked()."));
            return Ok(());
        }
        let _source = callback.retain_activity()?;
        unsafe { callback.on_back_invoked() }
    }
}

impl crate::native_ime_on_back_invoked_dispatcher::IOnBackInvokedCallback for CallbackWrapper {
    fn on_back_invoked(&self) -> binder::Result<()> {
        let result = (|| {
            let handler = crate::native_handler_runtime_owner::main_handler_class_reference()
                .map(|handle| unsafe { crate::native_handler_runtime::Handler::from_owned_native_handle(handle) })
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            match handler.typed(Arc::new(DispatchBack)).send(InvokeBack(self.callback.clone()), MessageOptions {
                callback_token: Some(native_handler_runtime::CallbackToken::new()),
                ..MessageOptions::default()
            }) {
                Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
                Err(HandlerError::CallbackFailed(failure)) => Err(failure),
                Err(error) => Err(CallbackFailure::new(error)),
            }
        })();
        result.map_err(native_binder_failure_sdk::callback_failure_to_status)
    }
}

impl crate::native_ime_on_back_invoked_dispatcher::WindowDispatcher for WindowOnBackInvokedDispatcher {
    fn register_received_callback(&self, _: Arc<crate::native_ime_on_back_invoked_dispatcher::ImeCallback>, _: i32)
        -> Result<(), CallbackFailure> {
        Err(unpaired("WindowOnBackInvokedDispatcher IME received registration"))
    }
    fn unregister_received_callback(&self, _: &Arc<crate::native_ime_on_back_invoked_dispatcher::ImeCallback>)
        -> Result<(), CallbackFailure> {
        Err(unpaired("WindowOnBackInvokedDispatcher IME received unregister"))
    }
}

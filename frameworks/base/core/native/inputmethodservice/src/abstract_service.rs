// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AbstractInputMethodService's original WindowProvider superclass and key-dispatch state.
//! Framework callers use this internal Rust owner; APP subclasses use their SDK references.
use crate::native_bundle_object::BundleReference;
use crate::native_context_impl::NativeApplicationContext;
use native_handler_runtime::CallbackFailure;
use crate::native_key_event::DispatcherState;
use crate::native_window_manager_impl::WindowManagerContext;
use crate::native_window_provider_service::WindowProviderService;
use crate::native_window_token_client::WeakContextReference;
use std::sync::{Arc, Mutex};
use std::ffi::c_void;
use native_application_abi::Reference;

/// Actual InputMethodSession interface and its inherited session fields.
pub mod session;
mod navigation_api;
mod session_wrapper;
mod wrapper;
mod cancellation_group;
/// Original internal Service Context and IME-side input connection objects.
pub mod internal;
/// Actual InputMethod receiver and session callback.
pub mod input_method;
mod references;
mod configuration_tracker;
mod navigation_bar_controller;
mod navigation_bar_frame;
mod settings_observer;
mod inline_suggestion_session_controller;
/// Original public Insets object and its APP-facing capability.
pub mod insets_abi;
pub mod insets;
/// Same constructor-issued APP SDK capability (no Framework Rust layout).
pub mod service_abi;
/// Stateless public PackageManager/PackageInfo capabilities used by the APP subclass.
pub mod package_manager_client;
mod service_sdk_owner;
pub mod soft_input_window;
/// Original concrete InputMethodService superclass of the selected IME image.
pub mod service;
pub use references::{InputMethodReference, InputMethodServiceInternalReference};

/// Original subclass factories invoked by final onBind. This facet belongs to
/// the actual Service/image allocation; the Framework superclass constructs no
/// anonymous successful InputMethod or replacement Context.
pub trait AbstractInputMethodServiceCallbacks: Send + Sync {
    /// Original virtual onCreateInputMethodInterface.
    fn on_create_input_method_interface(&self)
        -> Result<Option<InputMethodReference>, CallbackFailure>;
    /// Original createInputMethodServiceInternal, resident in this same superclass.
    fn create_input_method_service_internal(&self)
        -> Result<Option<InputMethodServiceInternalReference>, CallbackFailure>;
}

/// The original AbstractInputMethodService superclass fields, not a substitute Service
/// allocation or an independent input-method authority. Its actual subclass embeds this state.
pub struct AbstractInputMethodService {
    window_provider: WindowProviderService,
    dispatcher_state: Arc<DispatcherState>,
    input_method: Mutex<Option<references::ResidentInputMethod>>,
    input_method_service_internal: Mutex<Option<references::ResidentInternal>>,
    // Native inheritance projection only. The actual APP component owns the child;
    // its original superclass must not acquire a permanent child->base->child ring.
    concrete_service: Mutex<Option<std::sync::Weak<service::InputMethodService>>>,
}
impl AbstractInputMethodService {
    /// Original superclass/field initialization. WindowTokenClient reads current AT.mH;
    /// it must not create Handler.getMain or another Handler on the main Looper.
    pub fn new() -> Result<Self, CallbackFailure> {
        let thread = crate::native_activity_thread_package_manager::current_activity_thread()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (handler, source) = thread.get_handler_for_window_token();
        let window_provider = WindowProviderService::new(&handler, source)?;
        Ok(Self { window_provider, dispatcher_state: Arc::new(DispatcherState::new()),
            input_method: Mutex::new(None), input_method_service_internal: Mutex::new(None),
            concrete_service: Mutex::new(None) })
    }

    /// Original final getWindowType, never supplied by a guessed subclass name.
    pub fn window_type(&self) -> i32 { 2011 }

    /// Original final getWindowContextOptions returns the superclass's same Bundle.
    pub fn window_context_options(&self) -> BundleReference {
        self.window_provider.window_context_options()
    }

    /// Original final getInitialDisplayId reads the same WMG cached IWindowManager.
    /// Only an original RemoteException is rethrownFromSystemServer; local and Native
    /// failures keep their original readout/lease instead of becoming a successful id 0.
    pub fn initial_display_id(&self) -> Result<i32, CallbackFailure> {
        let service = crate::native_window_manager_global::get_window_manager_service_platform()
            .map_err(|error| match error {
                crate::native_window_manager_global_client::Error::Binder(status) =>
                    native_binder_failure_sdk::status_to_callback_failure(status),
                crate::native_window_manager_global_client::Error::Animation(failure) => failure,
            })?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service.get_ime_display_id().map_err(|failure| {
            if native_binder_death::is_remote_callback_failure(&failure) {
                native_binder_death::remote_exception::rethrow_callback_failure_from_system_server(failure)
            } else { failure }
        })
    }

    /// WindowProviderService's final factory after construction, before Service.attach.
    pub fn create_service_base_context(&self, loaded: &NativeApplicationContext)
        -> Result<NativeApplicationContext, CallbackFailure> {
        self.window_provider.create_service_base_context(loaded, || self.initial_display_id())
    }

    /// Original attachBaseContext suffix over constructor-issued facets of the whole
    /// actual subclass. The caller has committed the same Service.mBase beforehand.
    pub fn attach_base_context(&self, base: &NativeApplicationContext,
        outer: WeakContextReference, manager_context: Arc<dyn WindowManagerContext>)
        -> Result<(), CallbackFailure> {
        self.window_provider.attach_base_context(outer, manager_context,
            || Ok(self.window_type()),
            || crate::native_context_theme_wrapper::BaseContext::display_id(base),
            || Ok(Some(self.window_context_options())))
    }

    /// Same superclass, used only by this actual allocation's inherited callbacks.
    pub fn window_provider(&self) -> &WindowProviderService { &self.window_provider }

    /// Original mDispatcherState handed to the same SoftInputWindow constructor.
    pub fn dispatcher_state(&self) -> Arc<DispatcherState> { self.dispatcher_state.clone() }

    pub(crate) fn bind_concrete_input_method_service(
        &self, service: std::sync::Weak<service::InputMethodService>) {
        let mut slot = self.concrete_service.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert!(slot.is_none(), "one actual InputMethodService constructor per superclass");
        *slot = Some(service);
    }

    /// Same constructor's concrete Framework fields, never a class-name lookup.
    pub fn concrete_input_method_service(&self) -> Option<Arc<service::InputMethodService>> {
        self.concrete_service.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(std::sync::Weak::upgrade)
    }

    /// Original final onBind: lazily create each resident interface in order,
    /// then allocate a NEW Binder wrapper/HandlerCaller on every bind. A factory
    /// failure preserves the previously assigned fields. No storage lock spans
    /// virtual subclass code (which may reenter this same superclass).
    pub fn on_bind(&self, callbacks: &dyn AbstractInputMethodServiceCallbacks)
        -> Result<binder::SpIBinder, CallbackFailure> {
        if self.input_method.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            let created = callbacks.on_create_input_method_interface()?;
            let retired = std::mem::replace(&mut *self.input_method.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
                created.map(InputMethodReference::into_resident));
            drop(retired);
        }
        if self.input_method_service_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).is_none() {
            let created = callbacks.create_input_method_service_internal()?;
            let retired = std::mem::replace(&mut *self.input_method_service_internal.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
                created.map(InputMethodServiceInternalReference::into_resident));
            drop(retired);
        }
        let internal = self.input_method_service_internal.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .map(references::ResidentInternal::retain).transpose()?;
        Ok(wrapper::new(internal, self.get_input_method_internal()?)?.as_binder())
    }

    /// Original nullable protected final getInputMethodInternal, not a lookup
    /// in IMMS or a second allocation of the receiver.
    pub fn get_input_method_internal(&self) -> Result<Option<InputMethodReference>, CallbackFailure> {
        self.input_method.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().map(references::ResidentInputMethod::retain).transpose()
    }

    /// The constructor-issued Framework superclass capability passed through the
    /// actual APP component. Retain/release remain resident until their final call.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts( Arc::into_raw(self.clone()).cast(),
            retain_abstract_service, release_abstract_service, ABSTRACT_SERVICE_REFERENCE_CLASS.identity()) }
    }

    /// Original allocating-owner projection. Unknown SDK/APP references are not
    /// classifiable by a similar address, class string or opaque Rust layout.
    /// # Safety
    /// reference is borrowed from a live same-cohort Service constructor result;
    /// that component/image remains rooted until this resident retain has returned.
    pub unsafe fn from_borrowed_reference(reference: &Reference)
        -> Result<Arc<Self>, CallbackFailure> {
        if service::InputMethodService::is_concrete_reference(reference) {
            return service::InputMethodService::from_borrowed_reference(reference)
                .map(|service| service.abstract_service().clone());
        }
        if !reference.has_class(ABSTRACT_SERVICE_REFERENCE_CLASS.identity()) {
            return Err(CallbackFailure::new(InvalidAbstractServiceReference));
        }
        Arc::increment_strong_count(reference.as_ptr().cast::<Self>());
        Ok(Arc::from_raw(reference.as_ptr().cast::<Self>()))
    }
}

#[derive(Debug)]
struct InvalidAbstractServiceReference;
impl std::fmt::Display for InvalidAbstractServiceReference {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Service superclass reference has no original Framework constructor")
    }
}
impl std::error::Error for InvalidAbstractServiceReference {}

// The abstract base constructor is called by the actual InputMethodService subclass;
// these callbacks retain its one original Framework superclass allocation.
// API: C:android.inputmethodservice.AbstractInputMethodService#<init>()
unsafe extern "C" fn retain_abstract_service(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<AbstractInputMethodService>());
}
// API: C:android.inputmethodservice.AbstractInputMethodService#<init>()
unsafe extern "C" fn release_abstract_service(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<AbstractInputMethodService>()));
}

static ABSTRACT_SERVICE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

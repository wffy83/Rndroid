// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! WindowTokenClient and the original android.app.IWindowToken callback surface.
//! The Binder carries identity; the same ActivityThread H owns asynchronous resource delivery.
#[cfg(native_framework_libcore)]
use crate::{native_binder_failure_sdk, native_binder_death};
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{Binder, BorrowedParcel, TransactionCode, FIRST_CALL_TRANSACTION,
    FLAG_ONEWAY};
use binder::{declare_binder_interface, BinderFeatures, Interface, SpIBinder, StatusCode, Strong,
    WpIBinder};
use crate::native_configuration::{Configuration, ConfigurationReference};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use parking_lot::ReentrantMutex;
use std::cell::RefCell;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const DESCRIPTOR: &str = "android.app.IWindowToken";
const CONFIGURATION_CHANGED: TransactionCode = FIRST_CALL_TRANSACTION;
const WINDOW_TOKEN_REMOVED: TransactionCode = FIRST_CALL_TRANSACTION + 1;
const CONFIG_LOCALE: u32 = 4;

mod controller;
pub use controller::WindowContextController;

/// Real allocating Context/WindowProvider facet in the same Framework artifact.
/// APP components use their existing SDK/image capabilities, never this Rust ABI.
pub trait WindowTokenContext: Send + Sync {
    /// Whole allocating class root when its inward trait facet is not itself
    /// the allocation. Existing Context/Service Arc facets already own their
    /// complete object; actual WindowContext supplies its constructor root.
    fn acquire_original_object(&self) -> Result<ContextObjectRoot, CallbackFailure> {
        Ok(ContextObjectRoot::SameArc)
    }
    /// Original instanceof checks, supplied by the actual class owner.
    fn window_token_context_kind(&self) -> WindowTokenContextKind;
    /// True only for the actual AbstractInputMethodService allocation.
    fn is_input_method_service(&self) -> bool;
    /// The same Context's virtual getDisplayId.
    fn display_id(&self) -> Result<i32, CallbackFailure>;
    /// The same Context's virtual updateDisplay, after resource/callback processing.
    fn update_display(&self, display_id: i32) -> Result<(), CallbackFailure>;
    /// WindowContext dispatch or WindowProviderService.onConfigurationChanged.
    fn dispatch_configuration_changed(&self, config: &crate::native_configuration::ConfigurationReference)
        -> Result<(), CallbackFailure>;
    /// Original getResources().getConfiguration() diagnostic at the reached log site.
    fn resource_configuration_text(&self) -> Result<Vec<u16>, CallbackFailure>;
    /// Original Context.destroy -> same main thread's Context cleanup message.
    fn destroy(&self) -> Result<(), CallbackFailure>;
}

/// Constructor-specific weak promotion. Separately represented WindowContext
/// facets must return Released after the real object dies, not a false live
/// facade and not an exception in place of WeakReference.get's original null.
pub enum ContextObjectRoot {
    /// This existing trait Arc is itself the original allocation.
    SameArc,
    /// Additional complete allocation lease for a resident inward class facet.
    Reference(native_application_abi::Reference),
    /// The actual WeakReference target no longer exists.
    Released,
}

/// Original class checks needed by WindowTokenClient, not a substituted Context type.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WindowTokenContextKind {
    /// Actual ContextImpl/SystemUiContext is neither WindowContext nor WindowProviderService.
    Other,
    /// Actual android.window.WindowContext.
    WindowContext,
    /// Actual android.window.WindowProviderService, including its InputMethodService subtype.
    WindowProviderService,
}

/// WeakReference of the same original allocation. Its inward edge does not retain
/// the Service or image; each synchronous callback upgrades once and roots the
/// entire real object until success or its owned failure leaves the callback.
pub struct WeakContextReference(std::sync::Weak<dyn WindowTokenContext>);
struct RootedContext {
    context: Arc<dyn WindowTokenContext>,
    // Last: keep the original object through all callback/trait destruction.
    _root: Option<native_application_abi::Reference>,
}
impl std::ops::Deref for RootedContext {
    type Target = dyn WindowTokenContext;
    fn deref(&self) -> &Self::Target { self.context.as_ref() }
}
impl AsRef<dyn WindowTokenContext> for RootedContext {
    fn as_ref(&self) -> &(dyn WindowTokenContext + 'static) { self.context.as_ref() }
}
impl WeakContextReference {
    /// Constructor-issued projection; no opaque SDK payload or Rust layout cast.
    pub fn new<T: WindowTokenContext + 'static>(context: &Arc<T>) -> Self {
        let same: Arc<dyn WindowTokenContext> = context.clone();
        Self(Arc::downgrade(&same))
    }
    fn upgrade(&self) -> Result<Option<RootedContext>, CallbackFailure> {
        let Some(context) = self.0.upgrade() else { return Ok(None); };
        let root = match context.acquire_original_object()? {
            ContextObjectRoot::SameArc => None,
            ContextObjectRoot::Reference(root) => Some(root),
            ContextObjectRoot::Released => return Ok(None),
        };
        Ok(Some(RootedContext { context, _root: root }))
    }
}

/// Original oneway IWindowToken. Stub.asInterface invokes the local implementation directly;
/// only a remote Binder uses the AIDL Parcel path.
pub trait IWindowToken: Interface {
    /// Posts the same Configuration object to the retained ActivityThread.mH.
    fn on_configuration_changed(&self, config: Option<ConfigurationReference>, display_id: i32)
        -> Result<(), CallbackFailure>;
    /// Posts ContextImpl destruction to the same Handler.
    fn on_window_token_removed(&self) -> Result<(), CallbackFailure>;
}
declare_binder_interface! {
    IWindowToken[DESCRIPTOR] {
        native: BnWindowToken(on_transact), proxy: BpWindowToken {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IWindowToken for Binder<BnWindowToken> {
    fn on_configuration_changed(&self, config: Option<ConfigurationReference>, display_id: i32)
        -> Result<(), CallbackFailure> { self.0.on_configuration_changed(config, display_id) }
    fn on_window_token_removed(&self) -> Result<(), CallbackFailure> {
        self.0.on_window_token_removed()
    }
}
impl IWindowToken for BpWindowToken {
    fn on_configuration_changed(&self, config: Option<ConfigurationReference>, display_id: i32)
        -> Result<(), CallbackFailure> {
        send_configuration(&self.binder, config.as_ref(), display_id)
            .map_err(|error| match error {
                TokenDeliveryError::Remote(status) =>
                    native_binder_failure_sdk::status_to_callback_failure(status),
                TokenDeliveryError::Local(failure) => failure,
            })
    }
    fn on_window_token_removed(&self) -> Result<(), CallbackFailure> {
        send_removed(&self.binder).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        CONFIGURATION_CHANGED => ("onConfigurationChanged", "AIDL::java::IWindowToken::onConfigurationChanged::server"),
        WINDOW_TOKEN_REMOVED => ("onWindowTokenRemoved", "AIDL::java::IWindowToken::onWindowTokenRemoved::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "android.window.WindowTokenClient", method_name,
        transaction_code: code as i32, trace_name: Some(trace_name) })
}

fn configure(class: binder::binder_impl::InterfaceClass) {
    // API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
    extern "C" fn before_header(code: u32, _: *const std::ffi::c_void,
        _: *mut std::ffi::c_void, flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        endpoint(code).map_or(std::ptr::null_mut(), |entry|
            native_framework_binder_dispatch_client::preopen(entry, flags))
    }
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}

fn on_transact(service: &dyn IWindowToken, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch = Transaction::enter(entry)?;
    let result = (|| match code {
        CONFIGURATION_CHANGED => {
            let config = if native_binder_death::proxy::read_int(data) == 0 { None }
                else {
                    // CREATOR allocates only at the actual remote Parcel boundary.
                    let configuration = ConfigurationReference::new();
                    configuration.read_from_parcel(data)?;
                    Some(configuration)
                };
            let display_id = native_binder_death::proxy::read_int(data);
            crate::native_parcel_owner::enforce_no_data_avail(data)?;
            service.on_configuration_changed(config, display_id)
        }
        // API-34 Java Stub's no-argument branch does not enforceNoDataAvail.
        WINDOW_TOKEN_REMOVED => service.on_window_token_removed(),
        _ => unreachable!("endpoint only admits the original two methods"),
    })();
    if let Err(failure) = result {
        let checked_remote = native_binder_death::is_remote_callback_failure(&failure);
        let original = native_binder_failure_sdk::callback_failure_local_exception(failure.clone());
        match dispatch.report_original_oneway_exception(&original, checked_remote) {
            Some(true) => { dispatch.finish(data, reply); return Ok(()); },
            Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
            None => {},
        }
        return recover_failure(&mut dispatch, failure, data, reply);
    }
    dispatch.finish(data, reply);
    Ok(())
}

#[cfg(target_os = "android")]
fn recover_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    use crate::native_framework_binder_dispatch_owner::{self as recovery, OriginalSyncReply};
    let result = unsafe { recovery::recover_original_sync_failure(
        dispatch.platform_session(), failure, reply) };
    let result = match result { Ok(result) => Ok(result), Err(failure) => unsafe {
        recovery::escape_original_sync_failure(dispatch.platform_session(), failure)
    } };
    match result {
        Ok(OriginalSyncReply::Written) => { dispatch.finish(data, reply); Ok(()) },
        Ok(OriginalSyncReply::Escaped(status)) => Err(status),
        Err(_) => Err(StatusCode::INVALID_OPERATION),
    }
}
#[cfg(not(target_os = "android"))]
fn recover_failure(dispatch: &mut Transaction, failure: CallbackFailure,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    dispatch.recover_service_failure(
        &native_binder_failure_sdk::callback_failure_to_status(failure), reply)?;
    dispatch.finish(data, reply);
    Ok(())
}

fn send_configuration(token: &SpIBinder, config: Option<&ConfigurationReference>, display_id: i32)
    -> Result<(), TokenDeliveryError> {
    native_binder_failure_sdk::transact_with_descriptor(token,
        &DESCRIPTOR.to_utf16_vec(), CONFIGURATION_CHANGED,
        FLAG_ONEWAY, false, |mut data| {
            native_binder_death::proxy::write_int(&mut data, i32::from(config.is_some()))
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            if let Some(config) = config { config.write_to_parcel(&mut data, 0)?; }
            native_binder_death::proxy::write_int(&mut data, display_id)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)
        }).map(|_| ()).map_err(|error| {
            // A Parcelable/writer failure happens before IPC and is not the
            // RemoteException caught by WMS. Keep that same owned Throwable.
            if error.remote_exception {
                TokenDeliveryError::Remote(
                    native_binder_failure_sdk::callback_failure_to_status(error.failure))
            } else { TokenDeliveryError::Local(error.failure) }
        })
}

fn send_removed(token: &SpIBinder) -> binder::Result<()> {
    native_binder_death::proxy::transact_with_descriptor(token,
        &DESCRIPTOR.to_utf16_vec(), WINDOW_TOKEN_REMOVED,
        FLAG_ONEWAY, false, |_| Ok(())).map(|_| ())
}

/// WMS can catch only the original remote Binder exception. A same-process callback failure
/// is a distinct unchecked failure and must not be disguised as RemoteException.
pub enum TokenDeliveryError {
    /// Failure from a remote IWindowToken Proxy transaction.
    Remote(binder::Status),
    /// Failure from the local IWindowToken implementation.
    Local(CallbackFailure),
}
impl std::fmt::Display for TokenDeliveryError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Remote(error) => error.fmt(out), Self::Local(error) => error.fmt(out) }
    }
}
impl std::fmt::Debug for TokenDeliveryError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, out)
    }
}
impl std::error::Error for TokenDeliveryError {}

/// Original Stub.asInterface delivery: local Binder keeps this call on the WMS thread;
/// remote Binder sends an oneway AIDL transaction without awaiting a reply.
pub fn report_configuration(token: &SpIBinder, config: &ConfigurationReference, display_id: i32)
    -> Result<(), TokenDeliveryError> {
    if token.is_remote() {
        return send_configuration(token, Some(config), display_id);
    }
    let local: Strong<dyn IWindowToken> = binder::FromIBinder::try_from(token.clone())
        .map_err(|error| TokenDeliveryError::Remote(binder::Status::from(error)))?;
    local.on_configuration_changed(Some(config.clone()), display_id)
        .map_err(TokenDeliveryError::Local)
}

/// Same local/remote Binder selection for IWindowToken.onWindowTokenRemoved.
pub fn report_removed(token: &SpIBinder) -> Result<(), TokenDeliveryError> {
    if token.is_remote() { return send_removed(token).map_err(TokenDeliveryError::Remote); }
    let local: Strong<dyn IWindowToken> = binder::FromIBinder::try_from(token.clone())
        .map_err(|error| TokenDeliveryError::Remote(binder::Status::from(error)))?;
    local.on_window_token_removed().map_err(TokenDeliveryError::Local)
}

enum TokenMessage {
    Configuration { fields: Arc<Fields>, token: SpIBinder,
        config: Option<ConfigurationReference>, display_id: i32 },
    Removed { fields: Arc<Fields>, _token: SpIBinder },
}

struct TokenDispatcher;
impl TypedEventDispatcher<TokenMessage> for TokenDispatcher {
    fn dispatch(&self, event: TokenMessage) {
        self.try_dispatch(event).expect("WindowTokenClient main-H callback failed");
    }

    fn try_dispatch(&self, event: TokenMessage) -> Result<(), CallbackFailure> {
        match event {
            TokenMessage::Configuration { fields, token, config, display_id } =>
                fields.apply_configuration(&token, config, display_id, true),
            TokenMessage::Removed { fields, _token: _ } => fields.remove_context(),
        }
    }
}

fn local_failure(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Other, message.into()))
}

struct Fields {
    // Typed posts retain the SAME ActivityThread.mH; queued events retain `fields` and token.
    messages: TypedHandler<TokenMessage>,
    // Constructor-issued mH enclosing AT; resident fields must not close the
    // AT.services -> Service -> WindowToken.mH -> AT GC back-edge. Each actual
    // queued Message.target view retains it separately until recycle.
    main_thread: std::sync::Weak<dyn std::any::Any + Send + Sync>,
    configuration: ReentrantMutex<RefCell<Configuration>>,
    context: Mutex<Option<Arc<WeakContextReference>>>,
    context_cleared: AtomicBool,
    should_dump_config_for_ime: AtomicBool,
    // Weak: a strong Binder here would form Fields → Binder → TokenBinder → Fields.
    binder: Mutex<Option<WpIBinder>>,
}

impl Fields {
    fn outgoing_messages(&self) -> Result<TypedHandler<TokenMessage>, CallbackFailure> {
        let source = self.main_thread.upgrade().ok_or_else(||
            local_failure("WindowTokenClient's non-null ActivityThread H lost its original owner"))?;
        // SAFETY: one resident same-H SDK handle is transferred; source is its
        // constructor-issued original enclosing AT, not a substitute Context.
        let handler = unsafe { Handler::from_owned_native_handle(
            crate::native_handler_runtime_owner::handler_with_source_lease(
                self.messages.handler().clone().into_owned_native_handle(),
                native_application_abi::SourceLease::Rust(source))) };
        Ok(handler.typed(Arc::new(TokenDispatcher)))
    }
    fn context(&self) -> Result<Option<Arc<WeakContextReference>>, CallbackFailure> {
        if self.context_cleared.load(Ordering::Acquire) { return Ok(None); }
        self.context.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .map(Some).ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn binder(&self) -> Result<SpIBinder, CallbackFailure> {
        self.binder.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(WpIBinder::promote)
            .ok_or_else(|| local_failure("WindowTokenClient Binder was released"))
    }

    #[inline(never)] // Debug.getCallers skips this actual direct diagnostic frame.
    fn apply_configuration(&self, token: &SpIBinder, new_config: Option<ConfigurationReference>,
        new_display_id: i32, should_report_config_change: bool) -> Result<(), CallbackFailure> {
        let Some(context) = self.context()? else { return Ok(()); };
        let Some(lease) = context.upgrade()? else { return Ok(()); };
        let result = (|| {
        // readTypedObject permits null. It is checked only after the real weak Context
        // upgrade, on the posted same-H callback, not rejected early by the Binder Stub.
        let configuration_object = new_config.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // A local call queued the container's original object; a remote Stub
        // queued its CREATOR object. Scaling and the APP callback use that same
        // allocation. No lock survives an external/virtual callback below.
        configuration_object.with_fields_mut(
            crate::native_default_compatibility_info_client::apply_override_scale_if_needed);
        let new_config = configuration_object.snapshot();
        let dump = self.should_dump_config_for_ime.load(Ordering::SeqCst);
        let (display_changed, update, diff, current_config) = {
            let monitor = self.configuration.lock();
            let current = monitor.borrow();
            let current_display_id = lease.display_id()?;
            let display_changed = new_display_id != -1 && current_display_id != new_display_id;
            // ConfigurationHelper preserves this short circuit: changing display
            // does not query ResourcesManager's per-token override map at all.
            let update = display_changed
                || !crate::native_resources_manager::is_same_resources_override_config(token, &new_config)
                || current.window.bounds != new_config.window.bounds
                || current.window.max_bounds != new_config.window.max_bounds
                || (current.window.display_rotation != -1 && new_config.window.display_rotation != -1
                    && current.window.display_rotation != new_config.window.display_rotation)
                || current.diff(&new_config) != 0;
            let diff = current.diff_public_only(&new_config);
            let current_config = dump.then(|| current.clone());
            drop(current);
            if update { *monitor.borrow_mut() = new_config.clone(); }
            (display_changed, update, diff, current_config)
        };
        if !update && dump {
            configuration_log("Configuration not dispatch to IME because configuration is up to date. Current config=",
                lease.as_ref(), current_config.as_ref().expect("dump captured mConfiguration"), &new_config)?;
        }
        if update {
            crate::native_resources_manager::update_resources_for_activity(
                token, &new_config, new_display_id)?;
            if should_report_config_change && lease.window_token_context_kind() == WindowTokenContextKind::WindowContext {
                lease.dispatch_configuration_changed(&configuration_object)?;
            }
            if should_report_config_change && diff != 0
                && lease.window_token_context_kind() == WindowTokenContextKind::WindowProviderService {
                lease.dispatch_configuration_changed(&configuration_object)?;
            }
            if diff & CONFIG_LOCALE != 0 { unsafe { native_hwui_free_text_layout_caches() }; }
            if dump {
                if !should_report_config_change {
                    let mut message: Vec<u16> = "Only apply configuration update to Resources because shouldReportConfigChange is false.\n"
                        .to_utf16_vec();
                    message.extend(crate::native_debug_callers::get_callers(5)?);
                    log_configuration_text(&message);
                } else if diff == 0 {
                    configuration_log("Configuration not dispatch to IME because configuration has no  public difference with updated config.  Current config=",
                        lease.as_ref(), current_config.as_ref().expect("dump captured mConfiguration"), &new_config)?;
                }
            }
        }
        if display_changed { lease.update_display(new_display_id)?; }
        Ok(())
        })();
        // SAFETY: this constructor-issued upgrade roots the complete allocating
        // Context/Service and image. An owned callback failure must keep that root
        // until its original error boundary, including virtual callback return.
        // The outer Arc is only a concrete SDK guard projection: the inner Arc
        // still roots this same Context allocation, including its image lease.
        result
    }

    fn remove_context(&self) -> Result<(), CallbackFailure> {
        let Some(context) = self.context()? else { return Ok(()); };
        let Some(lease) = context.upgrade()? else { return Ok(()); };
        let result = lease.destroy();
        if let Err(failure) = result {
            // SAFETY: same full Context/image root as in apply_configuration.
            // Keep the complete same Context; no trait-object upcast or copy.
            return Err(failure);
        }
        // WeakReference.clear follows Context.destroy; a failure above leaves it uncleared.
        self.context_cleared.store(true, Ordering::Release);
        Ok(())
    }
}

extern "C" { fn native_hwui_free_text_layout_caches(); }

fn log_configuration_text(text: &[u16]) {
    let _ = native_log_println::println_buffer(0, 3,
        &"WindowTokenClient".to_utf16_vec(), text);
}
fn log_startup_diagnostic(text: &str) {
    let _ = native_log_println::println_buffer(0, 5,
        &"NativeStartupDiag".to_utf16_vec(),
        &text.to_utf16_vec());
}
fn configuration_log(prefix: &str, context: &dyn WindowTokenContext,
    current: &Configuration, updated: &Configuration) -> Result<(), CallbackFailure> {
    let mut text: Vec<u16> = prefix.to_utf16_vec();
    text.extend(context.resource_configuration_text()?);
    text.extend(", reported config=".encode_utf16()); text.extend(current.diagnostic_text()?);
    text.extend(", updated config=".encode_utf16()); text.extend(updated.diagnostic_text()?);
    log_configuration_text(&text); Ok(())
}

struct TokenBinder { fields: Arc<Fields> }
impl Interface for TokenBinder {}
impl IWindowToken for TokenBinder {
    fn on_configuration_changed(&self, config: Option<ConfigurationReference>, display_id: i32)
        -> Result<(), CallbackFailure> {
        let token = self.fields.binder()?;
        match self.fields.outgoing_messages()?.send(TokenMessage::Configuration {
            fields: Arc::clone(&self.fields), token, config, display_id,
        }, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn on_window_token_removed(&self) -> Result<(), CallbackFailure> {
        let token = self.fields.binder()?;
        match self.fields.outgoing_messages()?.send(TokenMessage::Removed {
            fields: Arc::clone(&self.fields), _token: token,
        },
            MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}

/// Original per-Context WindowTokenClient; actual Context class owners provide
/// their virtual configuration and destroy callbacks on the same ActivityThread H.
pub struct WindowTokenClient {
    fields: Arc<Fields>,
    binder: Strong<dyn IWindowToken>,
    window_manager: Mutex<Option<Arc<crate::native_window_manager_global::Service>>>,
    attached_to_window_container: AtomicBool,
}
impl WindowTokenClient {
    /// Retains the caller's actual ActivityThread.mH. Does not start a Looper or Binder pool.
    pub fn new(handler: &Handler,
        main_thread: std::sync::Weak<dyn std::any::Any + Send + Sync>) -> Arc<Self> {
        let fields = Arc::new(Fields {
            messages: handler.typed(Arc::new(TokenDispatcher)),
            main_thread,
            configuration: ReentrantMutex::new(RefCell::new(Configuration::default())),
            context: Mutex::new(None), context_cleared: AtomicBool::new(false),
            should_dump_config_for_ime: AtomicBool::new(false),
            binder: Mutex::new(None),
        });
        let binder = BnWindowToken::new_binder(TokenBinder { fields: fields.clone() },
            BinderFeatures::default());
        *fields.binder.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(binder.as_binder().downgrade());
        Arc::new(Self { fields, binder, window_manager: Mutex::new(None), attached_to_window_container: AtomicBool::new(false) })
    }
    /// Same real Binder object on every call; retained by this client and external Binder refs.
    pub fn binder(&self) -> SpIBinder { self.binder.as_binder() }
    /// Original one-time attachContext. A previously attached but expired weak reference still
    /// prevents a second attachment. The real class owner supplies the original
    /// AbstractInputMethodService check after mContextRef has been committed.
    pub fn attach_context(&self, context: WeakContextReference) -> Result<(), CallbackFailure> {
        let mut reference = self.fields.context.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if reference.is_some() { return Err(native_throwable_sdk::illegal_state_message(Some(
            &"Context is already attached.".to_utf16_vec()))); }
        let real_context = context.upgrade()?.ok_or_else(|| local_failure(
            "WindowTokenClient attachContext producer released its Context"))?;
        *reference = Some(Arc::new(context));
        drop(reference);
        let dump = crate::native_runtime_abi::boot_runtime_abi_facts().map_err(CallbackFailure::new)?.is_debuggable()
            && real_context.is_input_method_service();
        self.fields.should_dump_config_for_ime.store(dump, Ordering::SeqCst);
        Ok(())
    }

    fn window_manager(&self) -> Result<Option<Arc<crate::native_window_manager_global::Service>>, CallbackFailure> {
        let current = self.window_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if current.is_some() { return Ok(current); }
        let service = crate::native_window_manager_global::get_window_manager_service_platform()
            .map_err(|error| match error {
                crate::native_window_manager_global_client::Error::Binder(status) =>
                    native_binder_failure_sdk::status_to_callback_failure(status),
                crate::native_window_manager_global_client::Error::Animation(failure) => failure,
            })?;
        *self.window_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = service.clone();
        Ok(service)
    }

    /// Original attachToDisplayArea: synchronous initial resource application is
    /// not a posted configuration callback, and attachment commits only afterward.
    pub fn attach_to_display_area(&self, window_type: i32, display_id: i32,
        options: Option<&crate::native_bundle_object::BundleReference>) -> Result<bool, CallbackFailure> {
        log_startup_diagnostic(&format!("DIAG request owner=WindowTokenClient operation=attachToDisplayArea provider_at_this_hop=N/A window_type={window_type} display_id={display_id} options_present={} payload=REDACTED", options.is_some()));
        let service = self.window_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let token = self.binder();
        let configuration = service.attach_window_context_to_display_area(Some(&token), window_type, display_id, options)
            .map_err(|failure| {
                log_startup_diagnostic("DIAG error owner=WindowTokenClient operation=IWindowManager.attachWindowContextToDisplayArea provider_at_this_hop=N/A failure_class=UNKNOWN original_failure_preserved");
                rethrow_remote(failure)
            })?;
        let Some(configuration) = configuration else {
            log_startup_diagnostic("DIAG return owner=WindowTokenClient operation=attachToDisplayArea configuration_present=false");
            return Ok(false);
        };
        self.fields.apply_configuration(&token, Some(configuration), display_id, false).map_err(|failure| {
            log_startup_diagnostic("DIAG error owner=WindowTokenClient operation=applyConfiguration provider_at_this_hop=N/A failure_class=UNKNOWN original_failure_preserved");
            failure
        })?;
        self.attached_to_window_container.store(true, Ordering::SeqCst);
        log_startup_diagnostic("DIAG return owner=WindowTokenClient operation=attachToDisplayArea attached=true");
        Ok(true)
    }

    /// Original migration commits its attached bit even if WMS normally returns
    /// for an invalid/removed token; it never invents a second WindowToken.
    pub fn attach_to_window_token(&self, token: Option<&SpIBinder>) -> Result<(), CallbackFailure> {
        self.window_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .attach_window_context_to_window_token(Some(&self.binder()), token).map_err(rethrow_remote)?;
        self.attached_to_window_container.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Original method does not clear mAttachToWindowContainer after detach; the
    /// enclosing WindowContextController has its own successful-detach state.
    pub fn detach_from_window_container_if_needed(&self) -> Result<(), CallbackFailure> {
        if !self.attached_to_window_container.load(Ordering::SeqCst) { return Ok(()); }
        self.window_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .detach_window_context_from_window_container(Some(&self.binder())).map_err(rethrow_remote)
    }
    /// Original attachToDisplayContent's real WMS-null result. Non-null binding is not skipped
    /// or claimed supported; no callback or attached-state producer is admitted by this entry.
    pub fn attach_before_window_service(&self, _display_id: i32) -> Result<bool, String> {
        match crate::native_window_manager_global::get_window_manager_service_platform()
            .map_err(|error| error.to_string())? {
            None => Ok(false),
            Some(_) => Err("Native WindowTokenClient non-null WMS attachToDisplayContent is not implemented".into()),
        }
    }
    /// Original detachFromWindowContainerIfNeeded returns before querying WMS when no successful
    /// attach has occurred. A non-null attach producer must wire its detach before being admitted.
    pub fn detach_unattached(&self) {}
}

fn rethrow_remote(failure: CallbackFailure) -> CallbackFailure {
    if native_binder_death::is_remote_callback_failure(&failure) {
        native_binder_failure_sdk::rethrow_callback_failure_from_system_server(failure)
    } else { failure }
}

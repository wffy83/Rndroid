// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccessibilityManager's original process singleton and constructor/client state.
//! Services-listener default HandlerExecutor path; policy/direct-connection APIs remain absent.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod abi;
mod wire;
#[cfg(native_framework_libcore)]
mod service_info;
#[cfg(native_framework_libcore)]
pub use service_info::consume_resolve_info;
#[cfg(native_framework_libcore)]
pub(crate) mod event;
#[cfg(native_framework_libcore)]
pub use event::AccessibilityEvent;
#[cfg(native_framework_libcore)]
pub use wire::WindowAttributes;
mod listeners;
mod state_listeners;
pub use state_listeners::{AccessibilityStateChangeListener, HighTextContrastChangeListener};
mod ids { include!(concat!(env!("OUT_DIR"), "/accessibility_resource_ids.rs")); }
use abi::{Context, InstanceResult};
use binder::{BinderFeatures, FromIBinder, Interface, SpIBinder, Status, Strong, WpIBinder};
use binder::binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION};
use native_context_abi::StatusRef;
use native_handler_runtime::{CallbackFailure, Handler, MessageOptions, TypedEventDispatcher, TypedHandler};
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::{AtomicI32, Ordering};
use parking_lot::ReentrantMutex;

static INSTANCE_MONITOR: ReentrantMutex<()> = ReentrantMutex::new(()); // sInstanceSync
static INSTANCE: Mutex<Option<Arc<Manager>>> = Mutex::new(None); // sInstance field only
struct State {
    flags: i32,
    tracing_flags: i32,
    focus_width: i32,
    focus_color: i32,
    service: Option<Strong<dyn wire::Service>>,
    services_listeners: Vec<Arc<listeners::Entry>>,
    accessibility_listeners: Vec<Arc<state_listeners::Entry>>,
    high_contrast_listeners: Vec<Arc<state_listeners::Entry>>,
    policy: Option<Arc<dyn AccessibilityPolicy>>,
}
trait AccessibilityPolicy: Send + Sync {
    fn is_enabled(&self, accessibility_enabled: bool) -> binder::Result<bool>;
}
struct Fields {
    monitor: ReentrantMutex<()>, // original mLock, including reentrant policy/service calls
    state: Mutex<State>, // short field guards, never held over a virtual call or final Drop
    relevant: AtomicI32,
    interactive_timeout: AtomicI32,
    noninteractive_timeout: AtomicI32,
    performing_action: AtomicI32,
}
impl Fields {
    fn update_timeout(&self, value: i64) {
        self.interactive_timeout.store((value >> 32) as i32, Ordering::Relaxed);
        self.noninteractive_timeout.store(value as i32, Ordering::Relaxed);
    }
    fn is_enabled_locked(&self) -> binder::Result<bool> {
        let (enabled, policy) = {
            let state = self.state.lock().unwrap();
            (state.flags & 1 != 0, state.policy.clone())
        };
        if enabled || crate::native_accessibility_interaction_client::has_any_direct_connection() {
            Ok(true)
        } else {
            match policy { Some(policy) => policy.is_enabled(enabled), None => Ok(false) }
        }
    }
    fn set_state_locked(&self, flags: i32) -> binder::Result<()> {
        let _monitor = self.monitor.lock();
        let was_enabled = self.is_enabled_locked()?;
        let was_high_contrast = self.state.lock().unwrap().flags & 4 != 0;
        {
            // All four original booleans commit before notifications. Tracing
            // is updated last, as in setStateLocked, not ahead of callback posts.
            let mut state = self.state.lock().unwrap();
            state.flags = flags & 0x1007;
        }
        let enabled = self.is_enabled_locked()?;
        if was_enabled != enabled && !self.state.lock().unwrap().accessibility_listeners.is_empty() {
            // notifyAccessibilityStateChanged performs its own live
            // isEnabled call before copying the map, even under mLock.
            let notify_enabled = self.is_enabled_locked()?;
            let snapshot = self.state.lock().unwrap().accessibility_listeners.clone();
            for entry in snapshot { entry.post(notify_enabled)?; }
        }
        // Touch-exploration/audio-description listener APIs have no producer
        // in this original Native owner yet. Their live bits above remain exact;
        // this Root group introduces neither a substitute nor an empty listener.
        let high_contrast = flags & 4 != 0;
        if was_high_contrast != high_contrast {
            let (notify_enabled, snapshot) = {
                let state = self.state.lock().unwrap();
                (state.flags & 4 != 0, state.high_contrast_listeners.clone())
            };
            for entry in snapshot { entry.post(notify_enabled)?; }
        }
        self.state.lock().unwrap().tracing_flags = flags;
        Ok(())
    }
}
struct StateCallback(Arc<Fields>);
impl TypedEventDispatcher<i32> for StateCallback {
    fn dispatch(&self, flags: i32) {
        self.try_dispatch(flags).expect("original Accessibility state Handler boundary");
    }
    fn try_dispatch(&self, flags: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.0.set_state_locked(flags).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}
struct Client {
    fields: Arc<Fields>,
    state_handler: TypedHandler<i32>,
    // The process singleton's static publication already roots it. An independently
    // constructed Manager instead roots its SAME enclosing allocation only at
    // Binder/accepted Message publication, not through a resident Arc backedge.
    enclosing: Option<Weak<Manager>>,
}
impl Interface for Client {}
impl wire::Client for Client {
    fn event(&self, event: wire::Event) -> binder::Result<()> {
        match event {
            wire::Event::State(flags) => {
                // Message.sendToTarget ignores sendMessage's false result on a quitting queue.
                // It still uses message what=1, not a Runnable or immediate Binder dispatch.
                let options = MessageOptions { what: 1, ..MessageOptions::default() };
                let posted = if let Some(enclosing) = &self.enclosing {
                    let manager = enclosing.upgrade().ok_or_else(|| Status::from(binder::StatusCode::DEAD_OBJECT))?;
                    self.state_handler.send_delayed_with_source(flags, 0, options, &manager.reference())
                } else { self.state_handler.send(flags, options) };
                match posted {
                    Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => {},
                    Err(native_handler_runtime::HandlerError::CallbackFailed(failure)) =>
                        return Err(state_listeners::callback_status(failure)),
                    Err(error) => return Err(state_listeners::callback_status(
                        native_handler_runtime::CallbackFailure::new(error))),
                }
            }
            wire::Event::Relevant(value) => self.fields.relevant.store(value, Ordering::Relaxed),
            wire::Event::Services(value) => {
                self.fields.update_timeout(value);
                let snapshot = {
                    let _monitor = self.fields.monitor.lock();
                    let state = self.fields.state.lock().unwrap();
                    if state.services_listeners.is_empty() { return Ok(()); }
                    state.services_listeners.clone()
                };
                // AOSP uses the snapshot's count, but reads BOTH values from the live map.
                // Preserve that distinction; do not silently turn it into snapshot dispatch.
                for index in 0..snapshot.len() {
                    let listener = {
                        self.fields.state.lock().unwrap().services_listeners.get(index)
                        .map(|entry| entry.listener.clone()).ok_or_else(|| Status::new_exception_str(
                            binder::ExceptionCode::NULL_POINTER, Some("accessibility listener removed during dispatch")))?
                    };
                    let executor = {
                        self.fields.state.lock().unwrap().services_listeners.get(index)
                        .map(|entry| entry.executor.clone()).ok_or_else(|| Status::new_exception_str(
                            binder::ExceptionCode::NULL_POINTER, Some("accessibility executor removed during dispatch")))?
                    };
                    executor.execute_fallible_original(move || listeners::Entry::dispatch(listener))
                        .map_err(state_listeners::callback_status)?;
                }
            }
            wire::Event::Focus(width, color) => {
                let _monitor = self.fields.monitor.lock();
                let mut state = self.fields.state.lock().unwrap();
                if state.focus_width != width || state.focus_color != color {
                    state.focus_width = width;
                    state.focus_color = color;
                }
            }
        }
        Ok(())
    }
}
pub struct Manager {
    _handler: Handler,
    _fields: Arc<Fields>,
    _client: ManagerClient,
    _user: i32,
}
enum ManagerClient {
    Singleton(Strong<dyn wire::Client>),
    Direct(Arc<DirectClient>),
}
impl ManagerClient {
    fn as_binder(&self) -> binder::Result<SpIBinder> {
        match self {
            Self::Singleton(client) => Ok(client.as_binder()),
            Self::Direct(client) => client.as_binder().map_err(state_listeners::callback_status),
        }
    }
}
// Original AccessibilityManager$1 declaration / JavaBBinderHolder. Its native
// peer is cached weakly: registration's C++ Binder keeps the original outer
// Manager alive, while the Manager never strongly retains that escaping peer.
struct DirectClient {
    body: Client,
    peer: Mutex<Option<WpIBinder>>,
    _identity_hash: once_cell::sync::OnceCell<i32>,
}
impl DirectClient {
    fn as_binder(self: &Arc<Self>) -> Result<SpIBinder, CallbackFailure> {
        let manager = self.body.enclosing.as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| native_binder_failure_sdk::status_to_callback_failure(binder::StatusCode::DEAD_OBJECT.into()))?;
        let root = manager.reference();
        let mut peer = self.peer.lock().unwrap();
        if let Some(peer) = peer.as_ref().and_then(WpIBinder::promote) { return Ok(peer); }
        use native_binder_constructor_sdk::TransactionMetadata;
        let methods = [
            TransactionMetadata { code: FIRST_CALL_TRANSACTION, method_name: "setState",
                trace_name: "AIDL::java::IAccessibilityManagerClient::setState::server" },
            TransactionMetadata { code: FIRST_CALL_TRANSACTION + 1, method_name: "notifyServicesStateChanged",
                trace_name: "AIDL::java::IAccessibilityManagerClient::notifyServicesStateChanged::server" },
            TransactionMetadata { code: FIRST_CALL_TRANSACTION + 2, method_name: "setRelevantEventTypes",
                trace_name: "AIDL::java::IAccessibilityManagerClient::setRelevantEventTypes::server" },
            TransactionMetadata { code: FIRST_CALL_TRANSACTION + 3, method_name: "setFocusAppearance",
                trace_name: "AIDL::java::IAccessibilityManagerClient::setFocusAppearance::server" },
        ];
        let mut binder = native_binder_constructor_sdk::new_attached_rooted(DirectPeer(self.clone()),
            BinderFeatures::default(), &root, "android.view.accessibility.IAccessibilityManagerClient",
            "android.view.accessibility.AccessibilityManager$1", &methods)?;
        self._identity_hash.get_or_init(|| native_binder_death::object_identity_hash_code(&binder));
        *peer = Some(binder.downgrade()); Ok(binder)
    }
}
struct DirectPeer(Arc<DirectClient>);
impl native_binder_constructor_sdk::BinderImplementation for DirectPeer {
    fn on_transact(&self, code: u32, data: &BorrowedParcel<'_>, _: &mut BorrowedParcel<'_>)
        -> Result<Result<(), binder::StatusCode>, CallbackFailure> {
        use native_binder_death::proxy::{read_int, read_long};
        let event = match code.checked_sub(FIRST_CALL_TRANSACTION) {
            Some(0) => wire::Event::State(read_int(data)),
            Some(1) => wire::Event::Services(read_long(data)),
            Some(2) => wire::Event::Relevant(read_int(data)),
            Some(3) => wire::Event::Focus(read_int(data), read_int(data)),
            _ => return Ok(Err(binder::StatusCode::UNKNOWN_TRANSACTION)),
        };
        crate::native_parcel_owner::enforce_no_data_avail(data)?;
        wire::Client::event(&self.0.body, event).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(Ok(()))
    }
}
/// Only the actual independent constructor's synchronous Context reads. No
/// Context/Resources/Handler policy, cache or singleton is copied into this owner.
pub trait DirectConstructorContext {
    fn new_main_handler(&self) -> Option<Handler>;
    fn dimension(&self, id: u32) -> Result<i32, native_resources_read_abi::ResourceReadError>;
    fn color(&self, id: u32) -> Result<u32, native_resources_read_abi::ResourceReadError>;
    fn density(&self) -> Result<f32, native_resources_read_abi::ResourceReadError>;
}
unsafe fn permission(context: &Context, full: bool) -> binder::Result<i32> {
    unsafe extern "C" fn receive(out: *mut c_void, value: i32, status: StatusRef) {
        *out.cast::<Option<binder::Result<i32>>>() = Some(status.copy_result().map(|()| value));
    }
    let mut result: Option<binder::Result<i32>> = None;
    (context.permission)(context.data, full, receive, (&mut result as *mut Option<binder::Result<i32>>).cast());
    result.expect("synchronous Context permission result")
}
type Resource = Result<u32, (bool, Status)>;
unsafe extern "C" fn resource_result(out: *mut c_void, value: u32, not_found: bool, status: StatusRef) {
    *out.cast::<Option<Resource>>() = Some(status.copy_result().map(|()| value).map_err(|e| (not_found, e)));
}
unsafe fn resource(call: impl FnOnce(abi::ResourceResult, *mut c_void)) -> Resource {
    let mut result: Option<Resource> = None;
    call(resource_result, (&mut result as *mut Option<Resource>).cast());
    result.expect("synchronous Context Resources result")
}
fn log_exception(error: Status, message: &str) -> binder::Result<()> {
    let failure = native_binder_failure_sdk::status_to_callback_failure(error);
    let readout = native_throwable_sdk::borrowed_readout(&failure)
        .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    // The failure owns the exact Throwable/readout until printlns and all its exits finish.
    unsafe {
        crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
            &"AccessibilityManager".to_utf16_vec(),
            &message.to_utf16_vec(), readout)
    }.map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
        .map_err(state_listeners::callback_status)
}
unsafe fn initial_focus(context: &Context, fields: &Fields) -> binder::Result<()> {
    initial_focus_reads(fields,
        || resource(|cb, out| (context.dimension)(context.data,
            ids::ACCESSIBILITY_FOCUS_HIGHLIGHT_STROKE_WIDTH, cb, out)),
        || resource(|cb, out| (context.color)(context.data,
            ids::ACCESSIBILITY_FOCUS_HIGHLIGHT_COLOR, cb, out)),
        || resource(|cb, out| (context.density)(context.data, cb, out)))
}
fn initial_focus_reads(fields: &Fields, dimension: impl FnOnce() -> Resource,
    color: impl FnOnce() -> Resource, density: impl FnOnce() -> Resource) -> binder::Result<()> {
    let result = (|| {
        let width = dimension()? as i32;
        fields.state.lock().unwrap().focus_width = width;
        let color = color()? as i32;
        fields.state.lock().unwrap().focus_color = color;
        Ok(())
    })();
    match result {
        Ok(()) => Ok(()),
        Err((false, error)) => Err(error),
        Err((true, error)) => {
            let density = density().map_err(|(_, e)| e)?;
            let width = (4.0 * f32::from_bits(density)) as i32;
            {
                let mut state = fields.state.lock().unwrap();
                state.focus_width = width;
                state.focus_color = 0xbf39b500u32 as i32;
            }
            log_exception(error,
                "Error while initialing the focus appearance data then setting to default value by hardcoded")
        }
    }
}
fn empty_fields() -> Arc<Fields> {
    Arc::new(Fields {
        monitor: ReentrantMutex::new(()),
        state: Mutex::new(State { flags: 0, tracing_flags: 0, focus_width: 0, focus_color: 0, service: None,
            services_listeners: Vec::new(), accessibility_listeners: Vec::new(),
            high_contrast_listeners: Vec::new(), policy: None }),
        relevant: AtomicI32::new(-1), interactive_timeout: AtomicI32::new(0),
        noninteractive_timeout: AtomicI32::new(0),
        performing_action: AtomicI32::new(0),
    })
}
unsafe fn create(context: &Context) -> binder::Result<Arc<Manager>> {
    // Exact short-circuit order while holding sInstanceSync. No identity clear or cache copy.
    let user = if native_binder_process::BinderTransactionContext::capture().calling_uid() == 1000
        || permission(context, false)? == 0 || permission(context, true)? == 0 { -2 }
        else { (context.user)(context.data) };
    let main = (context.new_main_handler)(context.data);
    if main.is_null() { return Err(Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
        Some("AccessibilityManager Context main Looper is null"))); }
    let handler = Handler::from_owned_native_handle(main);
    let fields = empty_fields();
    let client = wire::BnClient::new_binder(Client { fields: fields.clone(),
        state_handler: handler.typed(Arc::new(StateCallback(fields.clone()))), enclosing: None }, BinderFeatures::default());
    let manager = Arc::new(Manager { _handler: handler, _fields: fields,
        _client: ManagerClient::Singleton(client), _user: user });
    {
        let _monitor = manager._fields.monitor.lock();
        initial_focus(context, &manager._fields)?;
        manager.try_connect_locked()?;
    }
    Ok(manager)
}

/// Original AccessibilityManager send on the caller's Looper and Binder identity.
/// The ViewRoot's retained manager handle remains valid throughout the call.
#[cfg(native_framework_libcore)]
pub(crate) unsafe fn send_accessibility_event(
    instance: *const c_void, event: &mut event::AccessibilityEvent,
) -> std::result::Result<(), CallbackFailure> {
    let manager = unsafe { &*instance.cast::<Manager>() };
    let failure = native_binder_failure_sdk::status_to_callback_failure;
    let service = {
        let _monitor = manager._fields.monitor.lock();
        let Some(service) = manager.get_service_locked().map_err(failure)? else { return Ok(()); };
        event.event_time = native_handler_runtime::uptime_millis() as i64;
        if event.action == 0 {
            event.action = manager._fields.performing_action.load(Ordering::Relaxed);
        }
        if !manager._fields.is_enabled_locked().map_err(failure)? {
            if manager._handler.is_current_thread() {
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    crate::native_view::declaration_name!("Accessibility off. Did you forget to check that?"),
                )));
            }
            crate::native_log_output::error_record(crate::native_log_output::MAIN, "AccessibilityManager",
                "AccessibilityEvent sent with accessibility disabled");
            return Ok(());
        }
        if (event.event_type & manager._fields.relevant.load(Ordering::Relaxed)) == 0 {
            return Ok(());
        }
        service
    };
    let result = {
        let _identity = native_binder_process::BinderCallingIdentity::clear();
        service.send_event(Some(event), manager._user)
    };
    match result {
        Ok(()) => Ok(()),
        Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) =>
            log_exception(error, "Error during sending AccessibilityEvent").map_err(failure),
        Err(error) => Err(failure(error)),
    }
}

/// The executing accessibility action on this retained manager.
pub(crate) unsafe fn performing_action(instance: *const c_void) -> i32 {
    unsafe { &*instance.cast::<Manager>() }._fields.performing_action.load(Ordering::Relaxed)
}

#[cfg(native_framework_libcore)]
pub(crate) unsafe fn with_performing_action<T>(instance: *const c_void, action: i32,
    perform: impl FnOnce() -> T,
) -> T {
    struct Reset<'a>(&'a AtomicI32);
    impl Drop for Reset<'_> {
        fn drop(&mut self) { self.0.store(0, Ordering::Relaxed); }
    }
    let manager = unsafe { &*instance.cast::<Manager>() };
    let current = &manager._fields.performing_action;
    current.store(action, Ordering::Relaxed);
    let _reset = Reset(current);
    perform()
}

#[cfg(native_framework_libcore)]
impl Manager {
    fn with_interaction_service<T>(
        &self, default: T, log_remote_error: Option<&str>,
        call: impl FnOnce(&SpIBinder, i32) -> binder::Result<T>,
    ) -> std::result::Result<T, CallbackFailure> {
        let failure = native_binder_failure_sdk::status_to_callback_failure;
        let service = {
            let _monitor = self._fields.monitor.lock();
            self.get_service_locked().map_err(failure)?
        };
        let Some(service) = service else { return Ok(default); };
        match call(&service.as_binder(), self._user) {
            Ok(value) => Ok(value),
            Err(error) => match log_remote_error {
                Some(message) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                    log_exception(error, message).map_err(failure)?;
                    Ok(default)
                }
                _ => Err(failure(error)),
            },
        }
    }
}

#[cfg(native_framework_libcore)]
pub(crate) unsafe fn add_interaction_connection(instance: *const c_void, window: &SpIBinder,
    leash: &SpIBinder, connection: &SpIBinder, package: Option<&[u16]>,
) -> std::result::Result<i32, CallbackFailure> {
    let manager = unsafe { &*instance.cast::<Manager>() };
    manager.with_interaction_service(-1, Some("Error while adding an accessibility interaction connection."),
        |service, user| wire::add_interaction_connection(service, window, leash, connection, package, user))
}

#[cfg(native_framework_libcore)]
pub(crate) unsafe fn remove_interaction_connection(instance: *const c_void, window: &SpIBinder)
    -> std::result::Result<(), CallbackFailure> {
    let manager = unsafe { &*instance.cast::<Manager>() };
    manager.with_interaction_service((), Some("Error while removing an accessibility interaction connection."),
        |service, _| wire::remove_interaction_connection(service, window))
}

/// Look for the shortcut's component ID in the live enabled-service list.
#[cfg(native_framework_libcore)]
pub(crate) fn enabled_service_matches(manager: &native_accessibility_manager_client::AccessibilityManager,
    target: &[u16],
) -> std::result::Result<bool, CallbackFailure> {
    let owner = unsafe { &*manager.borrowed_instance_handle().cast::<Manager>() };
    owner.with_interaction_service(false, Some("Error while obtaining the enabled AccessibilityServices."),
        |service, user| wire::enabled_service_matches(service, user, target))
}

#[cfg(native_framework_libcore)]
pub(crate) unsafe fn set_window_attributes(instance: *const c_void, display: i32, window: i32,
    attributes: &WindowAttributes,
) -> std::result::Result<(), CallbackFailure> {
    let manager = unsafe { &*instance.cast::<Manager>() };
    manager.with_interaction_service((), None,
        |service, user| wire::set_window_attributes(service, display, window, user, attributes))
        .map_err(native_binder_failure_sdk::rethrow_callback_failure_from_system_server)
}

/// The same IAccessibilityManager.Stub.asInterface result supplied to the original
/// independent constructor. No process singleton or replacement service is selected.
#[derive(Clone)]
pub struct ServiceReference(Strong<dyn wire::Service>);
pub fn service_from_binder(binder: SpIBinder) -> binder::Result<ServiceReference> {
    <dyn wire::Service>::try_from(binder).map(ServiceReference).map_err(binder::Status::from)
}
fn direct_resource(value: Result<u32, native_resources_read_abi::ResourceReadError>) -> Resource {
    value.map_err(|original| { let not_found = original.not_found;
        (not_found, state_listeners::callback_status(original.into_callback_failure())) })
}
/// ToastPresenter's weak reference and responsibility for its own registration.
/// A constructed Toast may never be shown. Pair its registration at retirement
/// even if the show path never performs the original explicit removal.
pub(crate) struct DirectManager(Weak<Manager>);
impl Drop for DirectManager {
    fn drop(&mut self) {
        let Some(manager) = self.0.upgrade() else { return; };
        let ManagerClient::Direct(client) = &manager._client else { return; };
        let service = manager._fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .service.clone();
        let binder = client.peer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(WpIBinder::promote);
        if let (Some(service), Some(binder)) = (service, binder) {
            unregister_direct_client(&service, &binder, manager._user);
        }
    }
}

fn unregister_direct_client(service: &Strong<dyn wire::Service>, client: &SpIBinder, user: i32) {
    if let Err(error) = service.remove_client(client, user) {
        let _ = log_exception(error, "Error while removing a Toast accessibility client.");
    }
}

/// AccessibilityManager(Context, supplied service, explicit userId), reached by
/// ToastPresenter. This does not call getInstance or evaluate cross-user permission.
pub(crate) fn new_direct(context: &dyn DirectConstructorContext, service: Option<&ServiceReference>, user: i32)
    -> binder::Result<DirectManager> {
    // mLock/default state and anonymous mClient declaration belong to this new Manager.
    let fields = empty_fields();
    let handler = context.new_main_handler().ok_or_else(|| Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER, Some("AccessibilityManager Context main Looper is null")))?;
    let manager = Arc::new_cyclic(|same| Manager { _handler: handler.clone(), _fields: fields.clone(), _user: user,
        _client: ManagerClient::Direct(Arc::new(DirectClient {
            body: Client { fields: fields.clone(),
                state_handler: handler.typed(Arc::new(StateCallback(fields.clone()))), enclosing: Some(same.clone()) },
            peer: Mutex::new(None), _identity_hash: once_cell::sync::OnceCell::new(),
        })) });
    {
        let _monitor = manager._fields.monitor.lock();
        initial_focus_reads(&manager._fields,
            || direct_resource(context.dimension(ids::ACCESSIBILITY_FOCUS_HIGHLIGHT_STROKE_WIDTH).map(|v| v as u32)),
            || direct_resource(context.color(ids::ACCESSIBILITY_FOCUS_HIGHLIGHT_COLOR)),
            || direct_resource(context.density().map(f32::to_bits)))?;
        manager.try_connect_with_service_locked(service.map(|value| value.0.clone()))?;
    }
    Ok(DirectManager(Arc::downgrade(&manager)))
}
impl Manager {
    fn reference(self: &Arc<Self>) -> native_application_abi::Reference {
        unsafe { native_application_abi::Reference::from_raw_parts( Arc::into_raw(self.clone()).cast(),
            retain_manager_root, release_manager_root ) }
    }
    fn try_connect_locked(&self) -> binder::Result<()> {
        self.try_connect_with_service_locked(None)
    }
    fn try_connect_with_service_locked(&self, service: Option<Strong<dyn wire::Service>>) -> binder::Result<()> {
        let service = match service { Some(service) => Some(service), None =>
            native_framework_service_manager::get_service("accessibility")
                .map_err(|error| state_listeners::callback_status(CallbackFailure::new(error)))?
                .map(<dyn wire::Service>::try_from).transpose()? };
        if let Some(service) = service {
            let mut registered_direct_client = None;
            let result = (|| {
                let client = self._client.as_binder()?;
                let pair = service.add_client(client.clone(), self._user)?;
                if matches!(self._client, ManagerClient::Direct(_)) {
                    registered_direct_client = Some(client);
                }
                self._fields.set_state_locked((pair >> 32) as i32)?;
                self._fields.relevant.store(pair as i32, Ordering::Relaxed);
                self._fields.update_timeout(service.timeout()?);
                // Java evaluates both arguments before updateFocusAppearanceLocked.
                let width = service.focus_width()?;
                let color = service.focus_color()?;
                let mut state = self._fields.state.lock().unwrap();
                state.focus_width = width;
                state.focus_color = color;
                Ok::<(), Status>(())
            })();
            if let (Err(_), Some(client)) = (&result, registered_direct_client) {
                unregister_direct_client(&service, &client, self._user);
            }
            match result {
                Ok(()) => {
                    let previous = self._fields.state.lock().unwrap().service.replace(service);
                    drop(previous);
                }
                Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                    log_exception(error, "AccessibilityManagerService is dead")?;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
    fn get_service_locked(&self) -> binder::Result<Option<Strong<dyn wire::Service>>> {
        if self._fields.state.lock().unwrap().service.is_none() { self.try_connect_locked()?; }
        Ok(self._fields.state.lock().unwrap().service.clone())
    }
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_manager_root(data: *const c_void) { Arc::increment_strong_count(data.cast::<Manager>()); }
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_manager_root(data: *const c_void) { drop(Arc::from_raw(data.cast::<Manager>())); }
/// # Safety
/// All constructor callbacks/data and output storage remain valid synchronously. Inputs are
/// never retained. A successful result transfers one owned Arc handle; errors transfer none.
#[no_mangle]
pub unsafe extern "C" fn native_accessibility_manager_get_instance(context: *const Context,
    receive: InstanceResult, output: *mut c_void) {
    let result = {
        let _monitor = INSTANCE_MONITOR.lock();
        let existing = INSTANCE.lock().unwrap().clone();
        if let Some(value) = existing { Ok(value) }
        else {
            create(&*context).map(|value| {
                let previous = INSTANCE.lock().unwrap().replace(value.clone());
                drop(previous);
                value
            })
        }
    };
    match result {
        Ok(value) => receive(output, Arc::into_raw(value).cast(), StatusRef::OK),
        Err(error) => receive(output, std::ptr::null(), StatusRef::borrow(&error)),
    }
}
/// # Safety
/// instance is one live owned handle returned by get_instance, released exactly once.
#[no_mangle]
pub unsafe extern "C" fn native_accessibility_manager_release(instance: *const c_void) {
    drop(Arc::from_raw(instance.cast::<Manager>()));
}

/// # Safety
/// instance is a live original manager. Retains one reference for a paired release.
#[no_mangle]
pub unsafe extern "C" fn native_accessibility_manager_retain(instance: *const c_void) {
    Arc::increment_strong_count(instance.cast::<Manager>());
}

/// AccessibilityManager.isEnabled, reading its live original state under mLock.
/// The direct-connection count remains exclusively in AccessibilityInteractionClient.
/// # Safety
/// instance is a borrowed live original manager and completion storage stays live.
// API: M:android.view.accessibility.AccessibilityManager#isEnabled()
#[no_mangle]
pub unsafe extern "C" fn native_accessibility_manager_is_enabled(instance: *const c_void,
    receive: abi::IntegerResult, output: *mut c_void) {
    let manager = &*instance.cast::<Manager>();
    let _monitor = manager._fields.monitor.lock();
    let result = manager._fields.is_enabled_locked();
    match result {
        Ok(enabled) => receive(output, i32::from(enabled), StatusRef::OK),
        Err(error) => receive(output, 0, StatusRef::borrow(&error)),
    }
}

/// Same original mLock/getServiceLocked/live high-contrast bit, for Root's Rust consumer.
/// # Safety
/// `instance` borrows the live manager returned by this owner's get_instance.
pub unsafe fn high_text_contrast_enabled(instance: *const c_void) -> binder::Result<bool> {
    let manager = &*instance.cast::<Manager>();
    let _monitor = manager._fields.monitor.lock();
    if manager.get_service_locked()?.is_none() { return Ok(false); }
    Ok(manager._fields.state.lock().unwrap().flags & 4 != 0)
}

/// Original isTouchExplorationEnabled for Root's focused-rect query. This
/// borrows the same manager/mLock and live service/state as the public API.
/// # Safety
/// instance borrows the actual retained AccessibilityManager allocation.
pub unsafe fn touch_exploration_enabled(instance: *const c_void) -> binder::Result<bool> {
    let manager = &*instance.cast::<Manager>();
    let _monitor = manager._fields.monitor.lock();
    if manager.get_service_locked()?.is_none() { return Ok(false); }
    Ok(manager._fields.state.lock().unwrap().flags & 2 != 0)
}

/// # Safety
/// The actual manager and synchronous completion storage remain live until return.
// API: M:android.view.accessibility.AccessibilityManager#isTouchExplorationEnabled()
#[no_mangle]
pub unsafe extern "C" fn native_accessibility_manager_is_touch_exploration_enabled(
    instance: *const c_void, receive: abi::IntegerResult, output: *mut c_void,
) {
    match touch_exploration_enabled(instance) {
        Ok(enabled) => receive(output, i32::from(enabled), StatusRef::OK),
        Err(error) => receive(output, 0, StatusRef::borrow(&error)),
    }
}

/// # Safety
/// The same manager is retained. The escaped listener retains its whole original
/// Root and resident callback code through registration, dispatch and final Drop.
pub unsafe fn add_accessibility_state_listener(instance: *const c_void,
    listener: Arc<dyn AccessibilityStateChangeListener>, handler: Option<&Handler>) {
    let manager = &*instance.cast::<Manager>();
    let _monitor = manager._fields.monitor.lock();
    let entry = state_listeners::Entry::new(state_listeners::Listener::Accessibility(listener),handler.unwrap_or(&manager._handler));
    let replaced = state_listeners::put(&mut manager._fields.state.lock().unwrap()
        .accessibility_listeners, entry);
    drop(replaced); // No initial event, no field guard while dropping a foreign listener.
}
struct ForeignStateListener {
    callback: abi::StateListener,
    // The original static Manager/map roots the listener's same enclosing object.
    root: native_application_abi::SharedReference,
    // Last: callback/root destruction must return before supplying code can unload.
    source: native_application_abi::SourceBinding,
}
impl AccessibilityStateChangeListener for ForeignStateListener {
    fn identity(&self) -> usize { self.callback.object.as_ptr() as usize }
    fn identity_hash(&self) -> i32 { self.callback.identity_hash }
    fn on_accessibility_state_changed(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let failure = unsafe { (self.callback.invoke)(self.callback.object.as_ptr(), enabled) };
        if failure.is_null() { Ok(()) } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
/// Original public one-argument registration; defaults to this Manager's same mHandler.
/// # Safety
/// Manager, callback, its complete enclosing root and code binding remain live until return.
// API: M:android.view.accessibility.AccessibilityManager#addAccessibilityStateChangeListener(android.view.accessibility.AccessibilityManager.AccessibilityStateChangeListener)
#[no_mangle]
pub unsafe extern "C" fn native_accessibility_manager_add_state_listener(instance: *const c_void,
    listener: *const abi::StateListener, root: *const native_application_abi::SharedReference,
    source: *const native_application_abi::SourceBinding) -> bool {
    let listener = Arc::new(ForeignStateListener { callback: (*listener).clone(),
        root: (*root).clone(), source: (*source).clone() });
    add_accessibility_state_listener(instance, listener, None);
    true
}
/// Original recommended timeout over live volatile fields; no Binder lookup or new cache.
/// # Safety
/// The Manager API reference is live for this synchronous field read.
// API: M:android.view.accessibility.AccessibilityManager#getRecommendedTimeoutMillis(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_accessibility_manager_recommended_timeout(instance: *const c_void,
    original_timeout: i32, ui_content_flags: i32) -> i32 {
    let manager = &*instance.cast::<Manager>();
    let mut recommended = original_timeout;
    if ui_content_flags & 4 != 0 {
        recommended = recommended.max(manager._fields.interactive_timeout.load(Ordering::Relaxed));
    }
    if ui_content_flags & 3 != 0 {
        recommended = recommended.max(manager._fields.noninteractive_timeout.load(Ordering::Relaxed));
    }
    recommended
}
/// # Safety
/// Manager and original listener binding identity remain live for this synchronous call.
pub unsafe fn remove_accessibility_state_listener(instance: *const c_void, identity: usize) -> bool {
    let manager = &*instance.cast::<Manager>();
    let _monitor = manager._fields.monitor.lock();
    let removed = state_listeners::remove(&mut manager._fields.state.lock().unwrap()
        .accessibility_listeners, identity);
    removed.is_some() // Queued callbacks independently retain the same complete listener.
}
/// # Safety
/// Same live manager/listener/Root and callback image contract as the state-listener overload.
pub unsafe fn add_high_contrast_listener(instance: *const c_void,
    listener: Arc<dyn HighTextContrastChangeListener>, handler: Option<&Handler>) {
    let manager = &*instance.cast::<Manager>();
    let _monitor = manager._fields.monitor.lock();
    let entry = state_listeners::Entry::new(state_listeners::Listener::HighContrast(listener),handler.unwrap_or(&manager._handler));
    let replaced = state_listeners::put(&mut manager._fields.state.lock().unwrap()
        .high_contrast_listeners, entry);
    drop(replaced);
}
/// # Safety
/// Same retained manager and original listener identity; removal never cancels queued work.
pub unsafe fn remove_high_contrast_listener(instance: *const c_void, identity: usize) {
    let manager = &*instance.cast::<Manager>();
    let _monitor = manager._fields.monitor.lock();
    let removed = state_listeners::remove(&mut manager._fields.state.lock().unwrap()
        .high_contrast_listeners, identity);
    drop(removed);
}

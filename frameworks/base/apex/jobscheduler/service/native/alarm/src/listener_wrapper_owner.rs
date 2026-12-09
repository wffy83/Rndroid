// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AlarmManager.ListenerWrapper and the process-shared weak listener map.
//! This file is a shared-owner implementation, not a consumer-side callback queue.
#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(all(target_os = "android", native_services_image))]
use native_framework::native_framework_binder_dispatch_client;
use native_utf16::EncodeUtf16 as _;
use binder::{BinderFeatures, Interface, SpIBinder, Strong};
use binder::unstable_api::{AIBinder, AsNative};
use native_alarm_listener_aidl::aidl::android::app::IAlarmCompleteListener::IAlarmCompleteListener;
use native_binder_death::{failure, proxy};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use native_monitor_client::Monitor;
use once_cell::sync::{Lazy, OnceCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Weak};

pub trait IAlarmListener: Interface {
    #[allow(non_snake_case)]
    fn r#doAlarm(&self, completion: Option<&Strong<dyn IAlarmCompleteListener>>) -> binder::Result<()>;
}
binder::declare_binder_interface! {
    IAlarmListener["android.app.IAlarmListener"] {
        native: BnAlarmListener(on_transact),
        proxy: BpAlarmListener {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
const ENDPOINT: Endpoint = Endpoint {
    binder_class: "android.app.AlarmManager$ListenerWrapper", method_name: "doAlarm",
    transaction_code: 1, trace_name: None,
};
extern "C" fn before_header(code: u32, _input: *const c_void, _output: *mut c_void,
    flags: u32, _context: *mut c_void) -> *mut c_void {
    if code == 1 { native_framework_binder_dispatch_client::preopen(ENDPOINT, flags) }
    else { std::ptr::null_mut() }
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
fn on_transact(service: &dyn IAlarmListener, code: u32,
    data: &binder::binder_impl::BorrowedParcel<'_>,
    reply: &mut binder::binder_impl::BorrowedParcel<'_>) -> Result<(), binder::StatusCode> {
    if code != 1 { return Err(binder::StatusCode::UNKNOWN_TRANSACTION); }
    let mut transaction = Transaction::enter(ENDPOINT)?;
    let result = match data.read::<Option<Strong<dyn IAlarmCompleteListener>>>() {
        Err(error) => transaction.recover_parcel_decode_failure(error, reply),
        Ok(callback) => {
            let remaining = data.get_data_size() - data.get_data_position();
            let result = if remaining > 0 {
                Err(binder::Status::new_exception_str(binder::ExceptionCode::BAD_PARCELABLE,
                    Some(&format!("Parcel data not fully consumed, unread size: {remaining}"))))
            } else { service.r#doAlarm(callback.as_ref()) };
            match result {
                Ok(()) => Ok(()),
                Err(error) => transaction.recover_service_failure(&error, reply),
            }
        }
    };
    transaction.finish(data, reply);
    result
}
impl IAlarmListener for BpAlarmListener {
    fn r#doAlarm(&self, completion: Option<&Strong<dyn IAlarmCompleteListener>>) -> binder::Result<()> {
        let descriptor: Vec<u16> = "android.app.IAlarmListener".to_utf16_vec();
        proxy::transact_with_descriptor(&self.binder, &descriptor, 1, 1, false,
            |mut data| data.write(&completion)).map(|_| ())
    }
}
impl IAlarmListener for binder::binder_impl::Binder<BnAlarmListener> {
    fn r#doAlarm(&self, completion: Option<&Strong<dyn IAlarmCompleteListener>>) -> binder::Result<()> {
        self.0.r#doAlarm(completion)
    }
}

/// The callback's producer owns its allocation and original unchecked failure.
#[repr(C)]
pub struct ListenerCallback {
    pub context: *mut c_void,
    pub invoke: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub destroy: unsafe extern "C" fn(*mut c_void),
    pub retain_owner: Option<unsafe extern "C" fn(*mut c_void) -> *mut c_void>,
    pub release_owner: Option<unsafe extern "C" fn(*mut c_void)>,
}
unsafe impl Send for ListenerCallback {}
unsafe impl Sync for ListenerCallback {}
impl Drop for ListenerCallback {
    fn drop(&mut self) { unsafe { (self.destroy)(self.context); } }
}
impl ListenerCallback {
    fn invoke(&self) -> Result<(), CallbackFailure> {
        let error = unsafe { (self.invoke)(self.context) };
        if error.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
    }
}

#[derive(Clone)]
struct WeakWrapper {
    state: Weak<WrapperState>,
    binder: binder::Weak<dyn IAlarmListener>,
}
struct Wrappers {
    monitor: Monitor,
    entries: Mutex<HashMap<usize, WeakWrapper>>,
}
static WRAPPERS: Lazy<Wrappers> = Lazy::new(|| Wrappers {
    monitor: Monitor::new(), entries: Mutex::new(HashMap::new()),
});

struct WrapperState {
    listener: Arc<ListenerCallback>,
    // The inner ListenerWrapper captures the manager that FIRST created it. In particular,
    // cancel through another manager must not select that second manager's service.
    service: SpIBinder,
    executor: Mutex<Option<HandlerExecutor>>,
    completion: Mutex<Option<Strong<dyn IAlarmCompleteListener>>>,
    binder: OnceCell<binder::Weak<dyn IAlarmListener>>,
    _owner_lease: Option<OwnerLease>,
}
struct OwnerLease {
    context: *mut c_void,
    release: unsafe extern "C" fn(*mut c_void),
}
unsafe impl Send for OwnerLease {}
unsafe impl Sync for OwnerLease {}
impl Drop for OwnerLease {
    fn drop(&mut self) { unsafe { (self.release)(self.context); } }
}
struct WrapperService(Arc<WrapperState>);
impl Interface for WrapperService {}
impl IAlarmListener for WrapperService {
    fn r#doAlarm(&self, completion: Option<&Strong<dyn IAlarmCompleteListener>>) -> binder::Result<()> {
        // This is one field on the wrapper, NOT a completion token per queued Runnable.
        let old = std::mem::replace(&mut *self.0.completion.lock().unwrap(), completion.cloned());
        drop(old);
        let executor = self.0.executor.lock().unwrap().clone()
            .expect("setExecutor precedes publishing the listener to AlarmManagerService");
        let state = Arc::clone(&self.0);
        // Runnable retains the actual wrapper Binder as well as its Rust field state.
        let binder = self.0.binder.get().expect("completed wrapper construction").upgrade()?;
        executor.execute_fallible_classified("android.os.Handler", move || {
            state.run(&binder.as_binder())
        }).map_err(|error| match error {
            HandlerError::CallbackFailed(error) => failure::callback_failure_to_status(error),
            other => failure::callback_failure_to_status(CallbackFailure::new(other)),
        })
    }
}
impl WrapperState {
    fn run(&self, binder: &SpIBinder) -> Result<(), CallbackFailure> {
        let callback_result = self.listener.invoke();
        // Java's finally reads mCompletion AFTER onAlarm, even if a later doAlarm replaced it.
        let completion = self.completion.lock().unwrap().clone();
        let result = match completion {
            Some(completion) => completion.r#alarmComplete(Some(binder)),
            None => Err(binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("AlarmManager.ListenerWrapper.mCompletion is null"))),
        };
        if let Err(error) = result {
            log_completion_failure(error)?;
        }
        // Neither success nor a thrown callback clears mCompletion or mExecutor.
        callback_result
    }
}

fn log_completion_failure(error: binder::Status) -> Result<(), CallbackFailure> {
    use native_throwable_print_abi::{BorrowedException, LocalExceptionReadout};
    let view = error.local_exception().and_then(|original| unsafe {
        original.readout().cast::<LocalExceptionReadout>().as_ref().map(|operations|
            BorrowedException { context: original.object(), operations: *operations })
    });
    // Missing original exception readout is still unfinished producer work, not a successful
    // Log.e with a fabricated empty stack. Retain and propagate that original failure.
    let Some(view) = view else { return Err(failure::status_to_callback_failure(error)); };
    unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 6,
        &"AlarmManager".to_utf16_vec(),
        &"Unable to report completion to Alarm Manager!".to_utf16_vec(), view) }
        .map(|_| ()).map_err(|error| CallbackFailure::new(PrintFailure(Some(error))))
}
struct PrintFailure(Option<native_throwable_print_abi::CallResult>);
unsafe impl Send for PrintFailure {}
unsafe impl Sync for PrintFailure {}
impl std::fmt::Display for PrintFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("AlarmManager: original completion-exception printing failed")
    }
}
impl std::fmt::Debug for PrintFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::error::Error for PrintFailure {}
impl Drop for PrintFailure {
    fn drop(&mut self) {
        use native_throwable_print_abi::CallResult;
        let failures = match self.0.take() {
            Some(CallResult::Format(error)) => [Some(error), None],
            Some(CallResult::Print(result)) => [Some(result.primary.output.failure),
                Some(result.suppressed.output.failure)],
            _ => [None, None],
        };
        for error in failures.into_iter().flatten() {
            if !error.payload.is_null() {
                unsafe { error.destroy.expect("Alarm completion log failure owner")(error.payload); }
            }
        }
    }
}

fn existing(listener: &Arc<ListenerCallback>)
    -> Option<(Arc<WrapperState>, Strong<dyn IAlarmListener>)> {
    let key = Arc::as_ptr(listener) as usize;
    let entry = WRAPPERS.entries.lock().unwrap().get(&key).cloned();
    let entry = entry?;
    Some((entry.state.upgrade()?, entry.binder.upgrade().ok()?))
}

extern "C" { fn AIBinder_incStrong(binder: *mut AIBinder); }
unsafe fn retain_binder(raw: *mut AIBinder) -> SpIBinder {
    AIBinder_incStrong(raw);
    binder::unstable_api::new_spibinder(raw).expect("borrowed live Binder")
}
fn export_binder(mut binder: SpIBinder) -> *mut AIBinder {
    let raw = binder.as_native_mut();
    unsafe { AIBinder_incStrong(raw); }
    raw
}

/// Adopts the original OnAlarmListener callback, not a Binder wrapper.
#[no_mangle]
pub extern "C" fn native_alarm_listener_object_create(callback: ListenerCallback) -> *mut c_void {
    Box::into_raw(Box::new(Arc::new(callback))).cast()
}
/// # Safety
/// `listener` is a live handle from this owner. The returned handle is independently owned.
#[no_mangle]
pub unsafe extern "C" fn native_alarm_listener_object_clone(listener: *const c_void)
    -> *mut c_void {
    Box::into_raw(Box::new(Arc::clone(&*listener.cast::<Arc<ListenerCallback>>()))).cast()
}
/// # Safety
/// Releases exactly one owned handle from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_alarm_listener_object_release(listener: *mut c_void) {
    drop(Box::from_raw(listener.cast::<Arc<ListenerCallback>>()));
}

/// # Safety
/// Listener/service are borrowed live references. Handler ownership transfers on entry.
/// Output receives one owned BinderNDK reference. Construction makes no callback or enqueue.
#[no_mangle]
pub unsafe extern "C" fn native_alarm_listener_wrapper_prepare(listener: *const c_void,
    service: *mut AIBinder, handler: *const c_void, output: *mut *mut AIBinder) -> *mut c_void {
    output.write(std::ptr::null_mut());
    let handler = Handler::from_owned_native_handle(handler);
    let listener = &*listener.cast::<Arc<ListenerCallback>>();
    let (state, binder) = {
        let _monitor = WRAPPERS.monitor.enter();
        match existing(listener) {
            Some(pair) => pair,
            None => {
                let owner_lease = if let Some(retain) = listener.retain_owner {
                    let context = retain(listener.context);
                    if context.is_null() {
                        return CallbackFailure::new(std::io::Error::new(
                            std::io::ErrorKind::Other,
                            "Alarm listener's Native owner was released before set"))
                            .into_owned_handle();
                    }
                    Some(OwnerLease { context,
                        release: listener.release_owner.expect("paired listener owner release") })
                } else { None };
                let state = Arc::new(WrapperState {
                    listener: Arc::clone(listener), service: retain_binder(service),
                    executor: Mutex::new(None), completion: Mutex::new(None),
                    binder: OnceCell::new(), _owner_lease: owner_lease,
                });
                let binder = BnAlarmListener::new_binder(WrapperService(Arc::clone(&state)),
                    BinderFeatures::default());
                let weak = Strong::downgrade(&binder);
                assert!(state.binder.set(weak.clone()).is_ok(), "new wrapper Binder slot");
                let mut entries = WRAPPERS.entries.lock().unwrap();
                // Keys are non-owning object identities; a live wrapper retains its listener.
                // Expired weak entries cannot alias a newly allocated listener at that address.
                entries.retain(|_, value| value.state.strong_count() != 0);
                let old = entries.insert(Arc::as_ptr(listener) as usize,
                    WeakWrapper { state: Arc::downgrade(&state), binder: weak });
                drop(entries);
                drop(old);
                (state, binder)
            }
        }
    };
    // Original setExecutor is outside synchronized(AlarmManager.class).
    let old = state.executor.lock().unwrap().replace(HandlerExecutor::new(&handler));
    drop(old);
    output.write(export_binder(binder.as_binder()));
    std::ptr::null_mut()
}

/// # Safety
/// Borrows a live listener. Null result means success; non-null is an owned CallbackFailure.
#[no_mangle]
pub unsafe extern "C" fn native_alarm_listener_wrapper_cancel(listener: *const c_void)
    -> *mut c_void {
    let listener = &*listener.cast::<Arc<ListenerCallback>>();
    let pair = { let _monitor = WRAPPERS.monitor.enter(); existing(listener) };
    let Some((state, binder)) = pair else {
        crate::native_log_output::warning_record(crate::native_log_output::MAIN, "AlarmManager",
            "Unrecognized alarm listener");
        return std::ptr::null_mut();
    };
    let descriptor: Vec<u16> = "android.app.IAlarmManager".to_utf16_vec();
    let result = proxy::transact_with_descriptor(&state.service, &descriptor, 4, 0, true,
        |mut data| { data.write(&0_i32)?; data.write(&Some(binder.as_binder())) })
        .and_then(|reply| proxy::read_exception(reply.parcel
            .expect("synchronous Alarm remove reply").borrowed_ref()));
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => failure::status_to_callback_failure(error).into_owned_handle(),
    }
}

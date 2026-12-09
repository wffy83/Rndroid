// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original constructor-local NetdCallback Binder and its three overridden events.
//! INetd and the listener remain the existing generated platform AIDL authority in the C++
//! bridge; no NDK fromBinder descriptor probe is added before the original registration call.

use binder::SpIBinder;
use native_handler_runtime::CallbackFailure;
use std::error::Error;
use std::ffi::c_void;
use std::fmt;
use std::sync::Arc;

const EX_SERVICE_SPECIFIC: i32 = -8;
const EX_TRANSACTION_FAILED: i32 = -129;

type Activity = dyn Fn(bool, i32, i64, i32) -> Result<(), CallbackFailure> + Send + Sync;
type Interface = dyn Fn(&str, bool) -> Result<(), CallbackFailure> + Send + Sync;
type Removed = dyn Fn(&str) -> Result<(), CallbackFailure> + Send + Sync;

/// Three overrides of BaseNetdUnsolicitedEventListener, each closing over the actual service
/// state. The callback Binder holds this object strongly after registration; CS does not keep
/// a second field reference to its constructor-local Java callback.
pub struct NetdCallback {
    activity: Arc<Activity>,
    link_state: Arc<Interface>,
    removed: Arc<Removed>,
}

impl NetdCallback {
    /// The enclosing CS passes its real activity tracker and live NAI collection consumers.
    pub fn new(
        activity: Arc<Activity>,
        link_state: Arc<Interface>,
        removed: Arc<Removed>,
    ) -> Arc<Self> {
        Arc::new(Self {
            activity,
            link_state,
            removed,
        })
    }

    /// Register with the *same* Context-provided INetd; only RemoteException and
    /// ServiceSpecificException are caught by the original ConnectivityService constructor.
    pub fn register(&self, netd: &SpIBinder) -> Result<(), NetdRegistrationError> {
        let callbacks = NativeCallbacks {
            owner: self as *const Self as *const c_void,
            retain,
            release,
            activity,
            link_state,
            removed,
            report_failure,
        };
        let mut exception = 0;
        let mut service_error = 0;
        let mut transport_status = 0;
        let mut description = String::new();
        unsafe {
            native_connectivity_register_netd_listener(
                netd.as_raw().cast(),
                callbacks,
                &mut exception,
                &mut service_error,
                &mut transport_status,
                (&mut description as *mut String).cast(),
                describe,
            );
        }
        if exception == 0 {
            Ok(())
        } else {
            Err(NetdRegistrationError {
                exception,
                service_error,
                transport_status,
                description,
            })
        }
    }
}

/// Original generated-AIDL error category, retaining transport and service-specific status.
#[derive(Debug)]
pub struct NetdRegistrationError {
    exception: i32,
    service_error: i32,
    transport_status: i32,
    description: String,
}

impl NetdRegistrationError {
    /// Java catches RemoteException and ServiceSpecificException, logs, then continues.
    pub fn is_constructor_caught(&self) -> bool {
        matches!(self.exception, EX_TRANSACTION_FAILED | EX_SERVICE_SPECIFIC)
    }
}

impl fmt::Display for NetdRegistrationError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "INetd.registerUnsolicitedEventListener exception={} service={} transport={}: {}",
            self.exception, self.service_error, self.transport_status, self.description
        )
    }
}

impl Error for NetdRegistrationError {}

#[repr(C)]
struct NativeCallbacks {
    owner: *const c_void,
    retain: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
    activity: unsafe extern "C" fn(*const c_void, bool, i32, i64, i32) -> *mut c_void,
    link_state: unsafe extern "C" fn(*const c_void, *const u8, usize, bool) -> *mut c_void,
    removed: unsafe extern "C" fn(*const c_void, *const u8, usize) -> *mut c_void,
    report_failure: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool,
}

extern "C" {
    fn native_connectivity_register_netd_listener(
        netd: *mut c_void,
        callbacks: NativeCallbacks,
        exception: *mut i32,
        service_error: *mut i32,
        transport_status: *mut i32,
        description_context: *mut c_void,
        describe: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    );
}

unsafe extern "C" fn describe(context: *mut c_void, bytes: *const u8, length: usize) {
    *context.cast::<String>() =
        String::from_utf8_lossy(std::slice::from_raw_parts(bytes, length)).into_owned();
}

unsafe extern "C" fn retain(owner: *const c_void) {
    Arc::increment_strong_count(owner.cast::<NetdCallback>());
}

unsafe extern "C" fn release(owner: *const c_void) {
    Arc::decrement_strong_count(owner.cast::<NetdCallback>());
}

fn callback_failure(result: Result<(), CallbackFailure>) -> *mut c_void {
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

extern "C" {
    fn native_framework_binder_dispatch_platform_report_exception(
        session: *mut c_void,
        original: *const c_void,
        remote_exception: bool,
    ) -> bool;
}

/// Consume the original callback failure only after borrowing its Throwable readout for the
/// shared Framework Binder dispatch owner. No text/status heuristic declares RemoteException.
unsafe extern "C" fn report_failure(session: *mut c_void, handle: *mut c_void) -> bool {
    let failure = CallbackFailure::from_owned_handle(handle);
    let description = failure.to_string();
    let status = native_binder_failure_sdk::callback_failure_to_status(failure);
    let original = status
        .local_exception()
        .map_or(std::ptr::null(), |exception| {
            exception as *const _ as *const c_void
        });
    let caught =
        native_framework_binder_dispatch_platform_report_exception(session, original, false);
    if !caught {
        native_log_output::error(
            native_log_output::MAIN,
            "ConnectivityService",
            &format!("NetdCallback uncaught or unclassified failure: {description}"),
        );
    }
    caught
}

unsafe extern "C" fn activity(
    owner: *const c_void,
    active: bool,
    transport: i32,
    timestamp_ns: i64,
    uid: i32,
) -> *mut c_void {
    callback_failure(((*owner.cast::<NetdCallback>()).activity)(
        active,
        transport,
        timestamp_ns,
        uid,
    ))
}

fn iface(bytes: *const u8, len: usize) -> Result<String, std::str::Utf8Error> {
    let bytes = unsafe { std::slice::from_raw_parts(bytes, len) };
    std::str::from_utf8(bytes).map(str::to_owned)
}

unsafe extern "C" fn link_state(
    owner: *const c_void,
    bytes: *const u8,
    len: usize,
    up: bool,
) -> *mut c_void {
    match iface(bytes, len) {
        Ok(interface) => {
            callback_failure(((*owner.cast::<NetdCallback>()).link_state)(&interface, up))
        }
        Err(error) => CallbackFailure::new(error).into_owned_handle(),
    }
}

unsafe extern "C" fn removed(owner: *const c_void, bytes: *const u8, len: usize) -> *mut c_void {
    match iface(bytes, len) {
        Ok(interface) => callback_failure(((*owner.cast::<NetdCallback>()).removed)(&interface)),
        Err(error) => CallbackFailure::new(error).into_owned_handle(),
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/net/NetworkPolicyManager.java
// Copyright (C) 2011 The Android Open Source Project

//! Process-shared NetworkPolicyManager callback map and INetworkPolicyListener Binder owner.
//! The service authority, rules and RemoteCallbackList remain in NetworkPolicyManagerService.

#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod abi;
use abi::{
    ConstructorContext, ListenerReference, ManagerIntResult, ManagerResult,
    NetworkPolicyListenerLocal, NetworkPolicyServiceLocal, PolicyString16,
    LISTENER_DESCRIPTOR, SERVICE_DESCRIPTOR,
};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::unstable_api::AIBinder;
use binder::{Interface, SpIBinder, Status, StatusCode};
use native_application_abi::Reference;
use native_binder_death::proxy;
use native_context_abi::StatusRef;
use native_framework_binder_client::LocalInterface;
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Once, Weak};

/// NetworkPolicyManager.java779. This is the original static process-state
/// classification, independent of the per-UID NetworkPolicy service authority.
pub fn get_default_process_network_capabilities(proc_state: i32) -> i32 {
    match proc_state {
        0..=5 => (1 << 3) | (1 << 5),
        _ => 0,
    }
}

fn status_from_failure(pointer: *mut c_void) -> binder::Result<()> {
    if pointer.is_null() {
        Ok(())
    } else {
        Err(native_binder_death::failure::callback_failure_to_status(
            unsafe { CallbackFailure::from_owned_handle(pointer) },
        ))
    }
}

struct ListenerBinder(Arc<ListenerReference>);
impl Interface for ListenerBinder {}
fn listener_endpoint(code: u32) -> Option<Endpoint> {
    let (method, trace) = match code {
        1 => (
            "onUidRulesChanged",
            "AIDL::java::INetworkPolicyListener::onUidRulesChanged::server",
        ),
        2 => (
            "onMeteredIfacesChanged",
            "AIDL::java::INetworkPolicyListener::onMeteredIfacesChanged::server",
        ),
        3 => (
            "onRestrictBackgroundChanged",
            "AIDL::java::INetworkPolicyListener::onRestrictBackgroundChanged::server",
        ),
        4 => (
            "onUidPoliciesChanged",
            "AIDL::java::INetworkPolicyListener::onUidPoliciesChanged::server",
        ),
        5 => (
            "onSubscriptionOverride",
            "AIDL::java::INetworkPolicyListener::onSubscriptionOverride::server",
        ),
        6 => (
            "onSubscriptionPlansChanged",
            "AIDL::java::INetworkPolicyListener::onSubscriptionPlansChanged::server",
        ),
        7 => (
            "onBlockedReasonChanged",
            "AIDL::java::INetworkPolicyListener::onBlockedReasonChanged::server",
        ),
        _ => return None,
    };
    Some(Endpoint {
        binder_class: "android.net.INetworkPolicyListener$Stub",
        method_name: method,
        transaction_code: code as i32,
        trace_name: Some(trace),
    })
}
extern "C" fn before_listener_header(
    code: u32,
    _: *const c_void,
    _: *mut c_void,
    flags: u32,
    _: *mut c_void,
) -> *mut c_void {
    listener_endpoint(code).map_or(std::ptr::null_mut(), |endpoint| {
        native_framework_binder_dispatch_client::preopen(endpoint, flags)
    })
}
fn configure_listener(class: InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_listener_header);
}
enum ListenerArgs {
    Scalars(Vec<i32>),
    Metered(Option<Vec<Option<Vec<u16>>>>),
}
fn decode_listener(code: u32, data: &BorrowedParcel<'_>) -> Result<ListenerArgs, StatusCode> {
    let values = match code {
        1 | 4 => ListenerArgs::Scalars(vec![data.read()?, data.read()?]),
        2 => {
            // Generated Java Stub calls Parcel.createStringArray: readInt is value-returning,
            // negative lengths are null, and each element uses readString16 independently.
            let count = proxy::read_int(data);
            let array = (count >= 0).then(||
                (0..count).map(|_| proxy::read_string16(data)).collect());
            ListenerArgs::Metered(array)
        }
        3 => ListenerArgs::Scalars(vec![i32::from(data.read::<bool>()?)]),
        7 => ListenerArgs::Scalars(vec![data.read()?, data.read()?, data.read()?]),
        _ => ListenerArgs::Scalars(Vec::new()),
    };
    if data.get_data_position() != data.get_data_size() {
        return Err(StatusCode::BAD_VALUE);
    }
    Ok(values)
}
fn invoke_metered(reference: &ListenerReference,
    values: Option<Vec<Option<Vec<u16>>>>) -> binder::Result<()> {
    let raw = values.as_ref().map(|array| array.iter().map(|item| {
        if let Some(units) = item {
            PolicyString16 { data: units.as_ptr(), len: units.len() }
        } else { PolicyString16 { data: std::ptr::null(), len: 0 } }
    }).collect::<Vec<_>>());
    let pointer = raw.as_ref().map_or(std::ptr::null(), |array| array.as_ptr());
    let length = raw.as_ref().map_or(0, Vec::len);
    status_from_failure(unsafe { (reference.metered_ifaces_changed)(
        reference.context, pointer, length) })
}
impl Remotable for ListenerBinder {
    fn get_descriptor() -> &'static str {
        LISTENER_DESCRIPTOR
    }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            configure_listener(class);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("INetworkPolicyListener class") }
    }
    fn on_transact(
        &self,
        code: TransactionCode,
        data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        let Some(endpoint) = listener_endpoint(code) else {
            return Err(StatusCode::UNKNOWN_TRANSACTION);
        };
        let mut dispatch = Transaction::enter(endpoint)?;
        let result = match decode_listener(code, data) {
            Err(error) => dispatch.recover_parcel_decode_failure(error, reply),
            Ok(values) => {
                let outcome = match (code, values) {
                    (1, ListenerArgs::Scalars(values)) => status_from_failure(unsafe {
                        (self.0.uid_rules_changed)(self.0.context, values[0], values[1])
                    }),
                    (2, ListenerArgs::Metered(values)) => invoke_metered(&self.0, values),
                    (3, ListenerArgs::Scalars(values)) => status_from_failure(unsafe {
                        (self.0.restrict_background_changed)(self.0.context, values[0] != 0)
                    }),
                    (4, ListenerArgs::Scalars(values)) => status_from_failure(unsafe {
                        (self.0.uid_policies_changed)(self.0.context, values[0], values[1])
                    }),
                    (7, ListenerArgs::Scalars(values)) => status_from_failure(unsafe {
                        (self.0.blocked_reason_changed)(
                            self.0.context, values[0], values[1], values[2])
                    }),
                    // The Parcelable callback branches are explicit until paired consumers exist.
                    (5 | 6, _) => Err(Status::new_exception_str(
                        binder::ExceptionCode::UNSUPPORTED_OPERATION,
                        Some("NetworkPolicy listener payload/consumer is unfinished"),
                    )),
                    _ => unreachable!(),
                };
                match outcome {
                    Ok(()) => Ok(()),
                    Err(error) => dispatch.recover_service_failure(&error, reply),
                }
            }
        };
        dispatch.finish(data, reply);
        result
    }
    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
}

unsafe extern "C" fn release_local_listener(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Arc<ListenerReference>>()));
}
unsafe fn complete_listener(
    result: binder::Result<()>,
    complete: ManagerResult,
    output: *mut c_void,
) {
    match result {
        Ok(()) => complete(output, StatusRef::OK),
        Err(error) => complete(output, StatusRef::borrow(&error)),
    }
}
unsafe extern "C" fn local_uid_rules(
    context: *mut c_void,
    uid: i32,
    rules: i32,
    complete: ManagerResult,
    output: *mut c_void,
) {
    let reference = &*context.cast::<Arc<ListenerReference>>();
    complete_listener(
        status_from_failure((reference.uid_rules_changed)(reference.context, uid, rules)),
        complete,
        output,
    );
}
unsafe extern "C" fn local_metered_ifaces(
    context: *mut c_void, values: *const PolicyString16, length: usize,
    complete: ManagerResult, output: *mut c_void,
) {
    let reference = &*context.cast::<Arc<ListenerReference>>();
    complete_listener(status_from_failure((reference.metered_ifaces_changed)(
        reference.context, values, length)), complete, output);
}
unsafe extern "C" fn local_restrict(
    context: *mut c_void,
    restrict: bool,
    complete: ManagerResult,
    output: *mut c_void,
) {
    let reference = &*context.cast::<Arc<ListenerReference>>();
    complete_listener(
        status_from_failure((reference.restrict_background_changed)(
            reference.context,
            restrict,
        )),
        complete,
        output,
    );
}
unsafe extern "C" fn local_uid_policies(
    context: *mut c_void,
    uid: i32,
    policies: i32,
    complete: ManagerResult,
    output: *mut c_void,
) {
    let reference = &*context.cast::<Arc<ListenerReference>>();
    complete_listener(
        status_from_failure((reference.uid_policies_changed)(
            reference.context,
            uid,
            policies,
        )),
        complete,
        output,
    );
}
unsafe extern "C" fn local_blocked(
    context: *mut c_void,
    uid: i32,
    old: i32,
    new: i32,
    complete: ManagerResult,
    output: *mut c_void,
) {
    let reference = &*context.cast::<Arc<ListenerReference>>();
    complete_listener(
        status_from_failure((reference.blocked_reason_changed)(
            reference.context,
            uid,
            old,
            new,
        )),
        complete,
        output,
    );
}
static LOCAL_LISTENER: NetworkPolicyListenerLocal = NetworkPolicyListenerLocal {
    uid_rules_changed: local_uid_rules,
    metered_ifaces_changed: local_metered_ifaces,
    restrict_background_changed: local_restrict,
    uid_policies_changed: local_uid_policies,
    blocked_reason_changed: local_blocked,
};

struct Listener {
    binder: SpIBinder,
}
impl Listener {
    fn new(reference: ListenerReference) -> Arc<Self> {
        let reference = Arc::new(reference);
        let binder = Binder::new(ListenerBinder(reference.clone())).as_binder();
        let local = Box::new(reference);
        assert!(
            unsafe {
                native_framework_binder_client::attach_interface(
                    &binder,
                    LISTENER_DESCRIPTOR,
                    Box::into_raw(local).cast(),
                    (&LOCAL_LISTENER as *const NetworkPolicyListenerLocal).cast(),
                    release_local_listener,
                )
            },
            "INetworkPolicyListener local interface attachment"
        );
        Arc::new(Self { binder })
    }
}

struct Manager {
    _context: Reference,
    service: SpIBinder,
    local: Option<Arc<LocalInterface>>,
    // ConcurrentHashMap callback->proxy. No Rust field lock crosses service calls.
    callbacks: Mutex<Vec<(usize, Arc<Listener>)>>,
}
impl Manager {
    fn listener_call(&self, listener: &Listener, add: bool) -> binder::Result<()> {
        if let Some(local) = &self.local {
            unsafe extern "C" fn receive(out: *mut c_void, status: StatusRef) {
                *out.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
            }
            let mut result = None;
            let table = unsafe { local.table::<NetworkPolicyServiceLocal>() };
            unsafe {
                (table.listener)(
                    local.context(),
                    listener.binder.as_raw().cast(),
                    add,
                    receive,
                    (&mut result as *mut Option<binder::Result<()>>).cast(),
                )
            };
            return result.expect("NPMS local listener completion");
        }
        let descriptor = SERVICE_DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor(
            &self.service,
            &descriptor,
            if add { 6 } else { 7 },
            0,
            true,
            |mut parcel| parcel.write(&Some(listener.binder.clone())),
        )?
        .parcel
        .expect("synchronous NPMS reply");
        proxy::read_exception(reply.borrowed_ref())
    }

    fn int_query(&self, operation: i32, uid: i32, metered: bool) -> binder::Result<i32> {
        if let Some(local) = &self.local {
            unsafe extern "C" fn receive(out: *mut c_void, value: i32, status: StatusRef) {
                *out.cast::<Option<binder::Result<i32>>>() =
                    Some(status.copy_result().map(|()| value));
            }
            let mut result = None;
            let table = unsafe { local.table::<NetworkPolicyServiceLocal>() };
            unsafe {
                (table.int_query)(
                    local.context(),
                    operation,
                    uid,
                    metered,
                    receive,
                    (&mut result as *mut Option<binder::Result<i32>>).cast(),
                )
            };
            return result.expect("NPMS local query completion");
        }
        let descriptor = SERVICE_DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor(
            &self.service,
            &descriptor,
            operation as u32,
            0,
            true,
            |mut parcel| {
                parcel.write(&uid)?;
                if operation == 25 {
                    parcel.write(&metered)?;
                }
                Ok(())
            },
        )?
        .parcel
        .expect("synchronous NPMS query reply");
        proxy::read_exception(reply.borrowed_ref())?;
        reply.borrowed_ref().read::<i32>().map_err(Status::from)
    }
}

/// # Safety
/// The Context reference and Binder are borrowed for construction; the latter is retained.
#[no_mangle]
pub unsafe extern "C" fn native_network_policy_manager_new(
    context: *const ConstructorContext,
    service: *mut AIBinder,
) -> *const c_void {
    extern "C" {
        fn AIBinder_incStrong(value: *mut AIBinder);
    }
    AIBinder_incStrong(service);
    let service =
        binder::unstable_api::new_spibinder(service).expect("NetworkPolicyManager missing Binder");
    let manager = Manager {
        _context: (*context).context.clone(),
        local: LocalInterface::query(&service, SERVICE_DESCRIPTOR).map(Arc::new),
        service,
        callbacks: Mutex::new(Vec::new()),
    };
    Arc::into_raw(Arc::new(manager)).cast()
}
/// # Safety
/// `manager` is a live owner handle.
#[no_mangle]
pub unsafe extern "C" fn native_network_policy_manager_retain(manager: *const c_void) {
    Arc::increment_strong_count(manager.cast::<Manager>());
}
/// # Safety
/// Consumes one owner reference.
#[no_mangle]
pub unsafe extern "C" fn native_network_policy_manager_release(manager: *const c_void) {
    Arc::decrement_strong_count(manager.cast::<Manager>());
}

/// # Safety
/// `manager` is a live retained handle. The returned weak handle must be released once.
#[no_mangle]
pub unsafe extern "C" fn native_network_policy_manager_downgrade(
    manager: *const c_void,
) -> *mut c_void {
    // Balance this temporary Arc before returning; the caller's strong manager is untouched.
    Arc::increment_strong_count(manager.cast::<Manager>());
    let strong = Arc::from_raw(manager.cast::<Manager>());
    let weak = Arc::downgrade(&strong);
    drop(strong);
    Box::into_raw(Box::new(weak)).cast()
}

/// # Safety
/// `weak` is a live weak handle made by this owner. A non-null return owns one strong reference.
#[no_mangle]
pub unsafe extern "C" fn native_network_policy_manager_weak_upgrade(
    weak: *const c_void,
) -> *const c_void {
    let weak = &*weak.cast::<Weak<Manager>>();
    weak.upgrade().map_or(std::ptr::null(), Arc::into_raw).cast()
}

/// # Safety
/// `weak` is a live weak handle made by this owner; the result needs its own release.
#[no_mangle]
pub unsafe extern "C" fn native_network_policy_manager_weak_clone(
    weak: *const c_void,
) -> *mut c_void {
    Box::into_raw(Box::new((*weak.cast::<Weak<Manager>>()).clone())).cast()
}

/// # Safety
/// Consumes exactly one weak handle made by this owner.
#[no_mangle]
pub unsafe extern "C" fn native_network_policy_manager_weak_release(weak: *mut c_void) {
    drop(Box::from_raw(weak.cast::<Weak<Manager>>()));
}
/// # Safety
/// Consumes the callback reference even if Binder construction fails.
#[no_mangle]
pub unsafe extern "C" fn native_network_policy_listener_new(
    listener: ListenerReference,
) -> *const c_void {
    Arc::into_raw(Listener::new(listener)).cast()
}
/// # Safety
/// `listener` is a live owner handle.
#[no_mangle]
pub unsafe extern "C" fn native_network_policy_listener_retain(listener: *const c_void) {
    Arc::increment_strong_count(listener.cast::<Listener>());
}
/// # Safety
/// Consumes one owner reference.
#[no_mangle]
pub unsafe extern "C" fn native_network_policy_listener_release(listener: *const c_void) {
    Arc::decrement_strong_count(listener.cast::<Listener>());
}
/// # Safety
/// Manager/listener live until this synchronous completion.
#[no_mangle]
pub unsafe extern "C" fn native_network_policy_manager_listener(
    manager: *const c_void,
    listener: *const c_void,
    add: bool,
    complete: ManagerResult,
    output: *mut c_void,
) {
    let manager = &*manager.cast::<Manager>();
    let listener = &*listener.cast::<Listener>();
    complete_listener(manager.listener_call(listener, add), complete, output);
}
/// # Safety
/// Consumes one callback reference, including on missing/unregistered removal.
#[no_mangle]
pub unsafe extern "C" fn native_network_policy_manager_callback(
    manager: *const c_void,
    callback: ListenerReference,
    add: bool,
    complete: ManagerResult,
    output: *mut c_void,
) {
    let manager = &*manager.cast::<Manager>();
    let identity = callback.identity as usize;
    if add {
        let listener = Listener::new(callback);
        let result = manager.listener_call(&listener, true);
        if result.is_ok() {
            let previous = {
                let mut callbacks = manager.callbacks.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(index) = callbacks.iter().position(|(key, _)| *key == identity) {
                    Some(std::mem::replace(&mut callbacks[index].1, listener))
                } else {
                    callbacks.push((identity, listener));
                    None
                }
            };
            drop(previous);
        }
        complete_listener(result, complete, output);
    } else {
        drop(callback);
        let previous = {
            let mut callbacks = manager.callbacks.lock().unwrap_or_else(|e| e.into_inner());
            callbacks
                .iter()
                .position(|(key, _)| *key == identity)
                .map(|index| callbacks.remove(index).1)
        };
        if let Some(listener) = previous {
            complete_listener(manager.listener_call(&listener, false), complete, output);
        } else {
            complete(output, StatusRef::OK);
        }
    }
}
/// # Safety
/// Manager lives until synchronous completion.
#[no_mangle]
pub unsafe extern "C" fn native_network_policy_manager_int_query(
    manager: *const c_void,
    operation: i32,
    uid: i32,
    metered: bool,
    complete: ManagerIntResult,
    output: *mut c_void,
) {
    match (*manager.cast::<Manager>()).int_query(operation, uid, metered) {
        Ok(value) => complete(output, value, StatusRef::OK),
        Err(error) => complete(output, 0, StatusRef::borrow(&error)),
    }
}

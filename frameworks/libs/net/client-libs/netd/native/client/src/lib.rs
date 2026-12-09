// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The reached INetd methods. Local calls use generated C++ INetd; remote calls
//! use the shared Framework BinderProxy. This client owns no netd state or authority.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{BorrowedParcel, Parcel};
use binder::unstable_api::{new_spibinder, AIBinder, AsNative};
use binder::{ExceptionCode, SpIBinder, Status, StatusCode};
use native_binder_death::proxy;
use native_throwable_print_abi::{BorrowedException, Cause, LocalExceptionReadout};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, fmt, ptr::NonNull, sync::Arc};

const DESCRIPTOR: &str = "android.net.INetd";
const TETHER: i32 = 1;
const ALERT: i32 = 2;
const REGISTER: i32 = 3;
const LIST: i32 = 4;
const SET_USER_PERMISSION: i32 = 5;
const CLEAR_USER_PERMISSION: i32 = 6;

#[repr(C)]
#[derive(Default)]
struct StatusOut { exception: i32, transaction: i32, service_error: i32 }
#[repr(C)]
struct TetherValue {
    iface: *const u16, iface_length: usize, rx_bytes: i64, rx_packets: i64,
    tx_bytes: i64, tx_packets: i64, if_index: i32,
}
extern "C" {
    fn native_netd_client_local(binder: *mut AIBinder, output: *mut *mut c_void) -> i32;
    fn native_netd_client_local_release(manager: *mut c_void);
    fn native_netd_client_transaction_code(method: i32) -> u32;
    fn native_netd_client_tether_get_stats(manager: *const c_void, entries: *mut c_void,
        append: unsafe extern "C" fn(*mut c_void, *const TetherValue) -> bool,
        status: *mut StatusOut, description: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_netd_client_bandwidth_set_global_alert(manager: *const c_void, bytes: i64,
        status: *mut StatusOut, description: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_netd_client_register_listener(manager: *const c_void, listener: *mut AIBinder,
        status: *mut StatusOut, description: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_netd_client_interface_get_list(manager: *const c_void, names: *mut c_void,
        append: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
        status: *mut StatusOut, description: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_netd_client_network_set_permission_for_user(manager: *const c_void,
        permission: i32, uids: *const i32, length: usize, status: *mut StatusOut,
        description: *mut c_void, emit: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_netd_client_network_clear_permission_for_user(manager: *const c_void,
        uids: *const i32, length: usize, status: *mut StatusOut,
        description: *mut c_void, emit: unsafe extern "C" fn(*mut c_void, *const u8, usize));
    fn native_netstats_alert_listener_create(callbacks: AlertCallbacks) -> *mut AIBinder;
    fn native_framework_binder_dispatch_platform_report_exception(
        session: *mut c_void, original: *const c_void, remote_exception: bool) -> bool;
}

const ALERT_OBSERVER_CLASS: &str =
    "com.android.server.net.NetworkStatsService$AlertObserver";
#[repr(C)]
struct AlertCallbacks {
    owner: *const c_void,
    retain: unsafe extern "C" fn(*const c_void),
    release: unsafe extern "C" fn(*const c_void),
    quota: unsafe extern "C" fn(*const c_void, *const u16, usize, bool,
        *const u16, usize, bool) -> *mut c_void,
    report_failure: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool,
    class_name: *const u8,
    class_name_length: usize,
}

/// NetworkStatsService's actual quota override, with nullable Java String values in UTF-16.
pub type QuotaCallback = dyn Fn(Option<Vec<u16>>, Option<Vec<u16>>)
    -> Result<(), CallbackFailure> + Send + Sync;
struct AlertOwner { callback: Arc<QuotaCallback> }
unsafe extern "C" fn alert_retain(owner: *const c_void) {
    Arc::increment_strong_count(owner.cast::<AlertOwner>());
}
unsafe extern "C" fn alert_release(owner: *const c_void) {
    Arc::decrement_strong_count(owner.cast::<AlertOwner>());
}
unsafe extern "C" fn alert_quota(owner: *const c_void, alert: *const u16,
    alert_length: usize, alert_present: bool, iface: *const u16,
    iface_length: usize, iface_present: bool) -> *mut c_void {
    let units = |pointer: *const u16, length: usize, present: bool| {
        present.then(|| if length == 0 { Vec::new() }
            else { std::slice::from_raw_parts(pointer, length).to_vec() })
    };
    let owner = &*owner.cast::<AlertOwner>();
    match (owner.callback)(units(alert, alert_length, alert_present),
        units(iface, iface_length, iface_present)) {
        Ok(()) => std::ptr::null_mut(),
        Err(failure) => failure.into_owned_handle(),
    }
}
unsafe extern "C" fn alert_report_failure(session: *mut c_void, handle: *mut c_void) -> bool {
    let failure = CallbackFailure::from_owned_handle(handle);
    let status = native_binder_death::failure::callback_failure_to_status(failure);
    let original = status.local_exception().map_or(std::ptr::null(),
        |value| value as *const _ as *const c_void);
    native_framework_binder_dispatch_platform_report_exception(session, original, false)
}

/// The separate NetworkStatsService.AlertObserver Binder and direct provider callback target.
/// BaseNetd's ten inert methods remain inherited; only onQuotaLimitReached is overridden.
pub struct NetdAlertObserver { binder: SpIBinder, owner: Arc<AlertOwner> }
impl NetdAlertObserver {
    /// Construct one distinct service-owned quota callback Binder, separate from Updater.
    pub fn new(callback: Arc<QuotaCallback>) -> Result<Self, NetdCallError> {
        let owner = Arc::new(AlertOwner { callback });
        let callbacks = AlertCallbacks { owner: Arc::as_ptr(&owner).cast(), retain: alert_retain,
            release: alert_release, quota: alert_quota, report_failure: alert_report_failure,
            class_name: ALERT_OBSERVER_CLASS.as_ptr(),
            class_name_length: ALERT_OBSERVER_CLASS.len() };
        let binder = unsafe { new_spibinder(native_netstats_alert_listener_create(callbacks)) }
            .ok_or_else(out_of_memory)?;
        Ok(Self { binder, owner })
    }
    /// Register this exact Binder through the shared INetd client.
    pub fn binder(&self) -> &SpIBinder { &self.binder }
    /// Provider notifyAlertReached calls the same Java observer directly after clearing
    /// its Binder identity; unlike netd Binder ingress, ifName may truly be null here.
    pub fn on_quota_limit_reached(&self, alert_name: Option<Vec<u16>>,
        if_name: Option<Vec<u16>>) -> Result<(), CallbackFailure> {
        (self.owner.callback)(alert_name, if_name)
    }
}
unsafe extern "C" fn emit_message(context: *mut c_void, bytes: *const u8, length: usize) {
    if length != 0 {
        (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(bytes, length));
    }
}

/// Exact Binder status plus its producer-owned Throwable lease. Consumers apply their own
/// original catch policy; this client does not swallow service or transport failures.
pub struct NetdCallError(Status);
impl NetdCallError {
    /// Generated checked RemoteException catch membership.
    pub fn is_remote(&self) -> bool {
        native_binder_death::is_remote_aidl_exception_status(&self.0)
    }
    /// ServiceSpecificException catch membership.
    pub fn is_service_specific(&self) -> bool {
        self.0.exception_code() == ExceptionCode::SERVICE_SPECIFIC
    }
    /// IllegalStateException catch membership.
    pub fn is_illegal_state(&self) -> bool {
        self.0.exception_code() == ExceptionCode::ILLEGAL_STATE
    }
    /// Borrow the exact status and original exception readout.
    pub fn status(&self) -> &Status { &self.0 }
    /// Transfer the exact status to the consumer's exception boundary.
    pub fn into_status(self) -> Status { self.0 }
    /// Transfer the same producer-owned Throwable to Log.wtf's original caught-error overload.
    /// The boxed status keeps the borrowed readout alive until the log owner releases its cause.
    pub fn into_cause(self) -> Cause {
        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<NetdCallError>()));
        }
        let error = Box::new(self);
        let readout = error.0.local_exception().and_then(|original| {
            let operations = unsafe { original.readout().cast::<LocalExceptionReadout>().as_ref() }?;
            Some(BorrowedException { context: original.object(), operations: *operations })
        });
        let context = Box::into_raw(error).cast();
        Cause { context, release: Some(release), describe: None, print_stack: None,
            readout: readout.unwrap_or(BorrowedException {
                context, ..BorrowedException::UNAVAILABLE
            }) }
    }
}
impl From<Status> for NetdCallError {
    fn from(value: Status) -> Self { Self(value) }
}
impl fmt::Display for NetdCallError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(original) = self.0.local_exception() {
            let readout = unsafe { original.readout().cast::<LocalExceptionReadout>().as_ref() };
            if let Some(describe) = readout.and_then(|value| value.describe) {
                let mut text = Vec::new();
                unsafe { describe(original.object(), (&mut text as *mut Vec<u8>).cast(),
                    emit_message); }
                return out.write_str(&String::from_utf8_lossy(&text));
            }
        }
        self.0.fmt(out)
    }
}
impl fmt::Debug for NetdCallError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl std::error::Error for NetdCallError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.0) }
}

fn original_status(status: Status, failure: CallbackFailure) -> Status {
    native_binder_failure_sdk::callback_failure_with_status(failure, status)
}
fn unimplemented(method: &str) -> NetdCallError {
    original_status(Status::from_raw_transaction_error(
        StatusCode::UNKNOWN_TRANSACTION as i32, 0),
        native_framework_exception_sdk::remote_exception_message(
            Some(&format!("Method {method} is unimplemented.").to_utf16_vec()))).into()
}
fn out_of_memory() -> NetdCallError {
    original_status(Status::from_raw_transaction_error(StatusCode::NO_MEMORY as i32, 0),
        native_throwable_sdk::out_of_memory_failure()).into()
}
fn bad_parcelable(message: &str) -> NetdCallError {
    proxy::project_native_aidl_status(
        Status::new_exception_str(ExceptionCode::BAD_PARCELABLE, Some(message))).into()
}
fn local_result(status: StatusOut, message: Vec<u8>) -> Result<(), NetdCallError> {
    if status.exception == 0 { return Ok(()); }
    let text = String::from_utf8_lossy(&message);
    Err(proxy::project_native_aidl_status(Status::from_ndk_fields(
        status.exception, status.transaction, status.service_error, Some(&text), None)).into())
}

/// Java TetherStatsParcel, retaining nullable iface separately from empty UTF-16.
#[derive(Default)]
pub struct TetherStatsParcel {
    /// Nullable interface name.
    pub iface: Option<Vec<u16>>,
    /// Received bytes.
    pub rx_bytes: i64,
    /// Received packets.
    pub rx_packets: i64,
    /// Transmitted bytes.
    pub tx_bytes: i64,
    /// Transmitted packets.
    pub tx_packets: i64,
    /// Interface index.
    pub if_index: i32,
}

/// One original INetd.Stub.asInterface result, retaining the exact Binder and local interface.
pub struct NetdClient { binder: SpIBinder, local: Option<NonNull<c_void>> }
// The local generated INetd is retained by atomic android::sp<> and admits concurrent calls.
unsafe impl Send for NetdClient {}
unsafe impl Sync for NetdClient {}
impl Drop for NetdClient {
    fn drop(&mut self) {
        if let Some(local) = self.local {
            unsafe { native_netd_client_local_release(local.as_ptr()); }
        }
    }
}
impl NetdClient {
    /// Query the local interface once. Remote Binders are retained without a descriptor IPC.
    pub fn from_binder(mut binder: SpIBinder) -> Result<Self, NetdCallError> {
        let mut local = std::ptr::null_mut();
        let code = unsafe { native_netd_client_local(binder.as_native_mut(), &mut local) };
        if code != 0 {
            let status = Status::from_raw_transaction_error(code, 0);
            return Err(if code == StatusCode::NO_MEMORY as i32 {
                original_status(status, native_throwable_sdk::out_of_memory_failure()).into()
            } else { status.into() });
        }
        Ok(Self { binder, local: NonNull::new(local) })
    }
    fn remote_call<F>(&self, method: i32, name: &str, write: F) -> Result<Parcel, NetdCallError>
    where F: FnOnce(BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor(&self.binder, &descriptor,
            unsafe { native_netd_client_transaction_code(method) }, 0, true, write)
            .map_err(NetdCallError::from)?;
        if !reply.handled { return Err(unimplemented(name)); }
        let parcel = reply.parcel.expect("synchronous generated INetd reply Parcel");
        proxy::read_native_aidl_exception(parcel.borrowed_ref()).map_err(NetdCallError::from)?;
        Ok(parcel)
    }

    /// Synchronous tether snapshot. Null array and null elements are not changed into empties:
    /// NetworkStatsService's subsequent foreach/dereference retains its original failure.
    pub fn tether_get_stats(&self) -> Result<Option<Vec<Option<TetherStatsParcel>>>, NetdCallError> {
        if let Some(local) = self.local {
            struct Sink { values: Vec<Option<TetherStatsParcel>>, error: Option<NetdCallError> }
            unsafe extern "C" fn append(context: *mut c_void, value: *const TetherValue) -> bool {
                let sink = &mut *context.cast::<Sink>();
                let value = &*value;
                if sink.values.try_reserve(1).is_err() {
                    sink.error = Some(out_of_memory());
                    return false;
                }
                let mut iface = Vec::new();
                if iface.try_reserve_exact(value.iface_length).is_err() {
                    sink.error = Some(out_of_memory());
                    return false;
                }
                if value.iface_length != 0 {
                    if value.iface.is_null() {
                        sink.error = Some(bad_parcelable("null local tether interface"));
                        return false;
                    }
                    iface.extend_from_slice(std::slice::from_raw_parts(
                        value.iface, value.iface_length));
                }
                sink.values.push(Some(TetherStatsParcel { iface: Some(iface),
                    rx_bytes: value.rx_bytes, rx_packets: value.rx_packets,
                    tx_bytes: value.tx_bytes, tx_packets: value.tx_packets,
                    if_index: value.if_index }));
                true
            }
            let mut sink = Sink { values: Vec::new(), error: None };
            let mut status = StatusOut::default();
            let mut message = Vec::new();
            unsafe { native_netd_client_tether_get_stats(local.as_ptr(),
                (&mut sink as *mut Sink).cast(), append, &mut status,
                (&mut message as *mut Vec<u8>).cast(), emit_message); }
            local_result(status, message)?;
            if let Some(error) = sink.error { return Err(error); }
            return Ok(Some(sink.values));
        }
        let reply = self.remote_call(TETHER, "tetherGetStats", |_| Ok(()))?;
        let parcel = reply.borrowed_ref();
        let count = proxy::read_int(parcel);
        if count < 0 { return Ok(None); }
        let mut values = Vec::new();
        values.try_reserve_exact(count as usize).map_err(|_| out_of_memory())?;
        for _ in 0..count {
            values.push(if proxy::read_int(parcel) == 0 { None }
                else { Some(read_tether_stats(parcel)?) });
        }
        Ok(Some(values))
    }

    /// Original bandwidthSetGlobalAlert call, leaving the caller's catch policy unchanged.
    pub fn bandwidth_set_global_alert(&self, bytes: i64) -> Result<(), NetdCallError> {
        if let Some(local) = self.local {
            let mut status = StatusOut::default();
            let mut message = Vec::new();
            unsafe { native_netd_client_bandwidth_set_global_alert(local.as_ptr(), bytes,
                &mut status, (&mut message as *mut Vec<u8>).cast(), emit_message); }
            return local_result(status, message);
        }
        self.remote_call(ALERT, "bandwidthSetGlobalAlert",
            |mut parcel| parcel.write(&bytes)).map(|_| ())
    }

    /// Pass the caller's exact listener Binder. Netd may retain it before returning an error;
    /// this client neither unregisters nor rolls back that lease.
    pub fn register_unsolicited_event_listener(&self, listener: &SpIBinder)
        -> Result<(), NetdCallError> {
        if let Some(local) = self.local {
            let mut status = StatusOut::default();
            let mut message = Vec::new();
            unsafe { native_netd_client_register_listener(local.as_ptr(), listener.as_raw(),
                &mut status, (&mut message as *mut Vec<u8>).cast(), emit_message); }
            return local_result(status, message);
        }
        self.remote_call(REGISTER, "registerUnsolicitedEventListener",
            |mut parcel| parcel.write(&Some(listener.clone()))).map(|_| ())
    }

    /// Generated String[] result, with nullable array/elements and original UTF-16 units.
    pub fn interface_get_list(&self) -> Result<Option<Vec<Option<Vec<u16>>>>, NetdCallError> {
        if let Some(local) = self.local {
            struct Sink { names: Vec<Option<Vec<u16>>>, error: Option<NetdCallError> }
            unsafe extern "C" fn append(context: *mut c_void,
                name: *const u16, length: usize) -> bool {
                let sink = &mut *context.cast::<Sink>();
                if sink.names.try_reserve(1).is_err() {
                    sink.error = Some(out_of_memory());
                    return false;
                }
                let mut units = Vec::new();
                if units.try_reserve_exact(length).is_err() {
                    sink.error = Some(out_of_memory());
                    return false;
                }
                if length != 0 {
                    if name.is_null() {
                        sink.error = Some(bad_parcelable("null local interface name"));
                        return false;
                    }
                    units.extend_from_slice(std::slice::from_raw_parts(name, length));
                }
                sink.names.push(Some(units));
                true
            }
            let mut sink = Sink { names: Vec::new(), error: None };
            let mut status = StatusOut::default();
            let mut message = Vec::new();
            unsafe { native_netd_client_interface_get_list(local.as_ptr(),
                (&mut sink as *mut Sink).cast(), append, &mut status,
                (&mut message as *mut Vec<u8>).cast(), emit_message); }
            local_result(status, message)?;
            if let Some(error) = sink.error { return Err(error); }
            return Ok(Some(sink.names));
        }
        let reply = self.remote_call(LIST, "interfaceGetList", |_| Ok(()))?;
        let parcel = reply.borrowed_ref();
        let count = proxy::read_int(parcel);
        if count < 0 { return Ok(None); }
        let mut names = Vec::new();
        names.try_reserve_exact(count as usize).map_err(|_| out_of_memory())?;
        for _ in 0..count { names.push(proxy::read_string16(parcel)); }
        Ok(Some(names))
    }

    /// PermissionMonitor's original synchronous INetd call, including empty UID arrays.
    pub fn network_set_permission_for_user(&self, permission: i32, uids: &[i32])
        -> Result<(), NetdCallError> {
        if let Some(local) = self.local {
            let mut status = StatusOut::default();
            let mut message = Vec::new();
            unsafe { native_netd_client_network_set_permission_for_user(local.as_ptr(),
                permission, uids.as_ptr(), uids.len(), &mut status,
                (&mut message as *mut Vec<u8>).cast(), emit_message); }
            return local_result(status, message);
        }
        self.remote_call(SET_USER_PERMISSION, "networkSetPermissionForUser", |mut parcel| {
            parcel.write(&permission)?;
            parcel.write(uids)
        }).map(|_| ())
    }

    /// PermissionMonitor's original synchronous permission-clear call, including empty arrays.
    pub fn network_clear_permission_for_user(&self, uids: &[i32])
        -> Result<(), NetdCallError> {
        if let Some(local) = self.local {
            let mut status = StatusOut::default();
            let mut message = Vec::new();
            unsafe { native_netd_client_network_clear_permission_for_user(local.as_ptr(),
                uids.as_ptr(), uids.len(), &mut status,
                (&mut message as *mut Vec<u8>).cast(), emit_message); }
            return local_result(status, message);
        }
        self.remote_call(CLEAR_USER_PERMISSION, "networkClearPermissionForUser",
            |mut parcel| parcel.write(uids)).map(|_| ())
    }
}

fn read_tether_stats(parcel: &BorrowedParcel<'_>) -> Result<TetherStatsParcel, NetdCallError> {
    // Generated Java readFromParcel checks the declared extent before each field, then always
    // seeks to start + size in finally, including on early return and malformed size.
    let start = parcel.get_data_position();
    let size = proxy::read_int(parcel);
    let result = (|| {
        if size < 4 { return Err(bad_parcelable("Parcelable too small")); }
        let mut value = TetherStatsParcel::default();
        let done = |parcel: &BorrowedParcel<'_>| {
            i64::from(parcel.get_data_position()) - i64::from(start) >= i64::from(size)
        };
        if done(parcel) { return Ok(value); }
        value.iface = proxy::read_string16(parcel);
        if done(parcel) { return Ok(value); }
        value.rx_bytes = proxy::read_long(parcel);
        if done(parcel) { return Ok(value); }
        value.rx_packets = proxy::read_long(parcel);
        if done(parcel) { return Ok(value); }
        value.tx_bytes = proxy::read_long(parcel);
        if done(parcel) { return Ok(value); }
        value.tx_packets = proxy::read_long(parcel);
        if done(parcel) { return Ok(value); }
        value.if_index = proxy::read_int(parcel);
        Ok(value)
    })();
    if i64::from(start) > i64::from(i32::MAX) - i64::from(size) {
        return Err(bad_parcelable("Overflow in the size of parcelable"));
    }
    let end = i64::from(start) + i64::from(size);
    unsafe { parcel.set_data_position(end as i32) }
        .map_err(|status| NetdCallError::from(Status::from(status)))?;
    result
}

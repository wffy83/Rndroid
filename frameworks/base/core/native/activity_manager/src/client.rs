// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityManager.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless access to the shared Framework ActivityManager service Singleton.

#[cfg(not(native_framework_libcore))]
extern crate self as native_activity_manager_framework_client;
#[cfg(not(native_framework_libcore))]
extern crate native_progress_reporter;
#[cfg(not(native_framework_libcore))]
extern crate native_ro_system_properties;
#[cfg(not(native_framework_libcore))]
extern crate native_uri;

#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod user_switch;
mod component_binder;
pub use component_binder::INativeActivityManager;
mod component;
pub use component::create_component_binder;
mod uri_permission;
pub use uri_permission::check_uri_permission;
mod user_sdk;
pub mod local_abi;
mod raw_uid_observer;
pub use raw_uid_observer::{RawUidObserver, RawUidObserverCallbacks, RawUidObserverRegistrationError};

use binder::unstable_api::{new_spibinder, AIBinder};
use binder::{BinderFeatures, Interface, SpIBinder, Strong};
use native_activity_manager_compat_aidl::aidl::android::app::IUidObserver::{BnUidObserver, IUidObserver};
use native_binder_death::proxy;
use native_application_abi::Reference;
use native_context_abi::StatusRef;
use std::{ffi::c_void, sync::{Arc, Mutex}};

/// LockSettings' system_server call into the published AMS and its original local listener.
pub fn unlock_user_with_local_listener(service: &SpIBinder, user: i32,
    listener: &crate::native_progress_reporter::ProgressListener) -> binder::Result<bool> {
    let local = native_framework_binder_client::LocalInterface::query(service, local_abi::DESCRIPTOR)
        .ok_or(binder::StatusCode::INVALID_OPERATION)?;
    unsafe { (local.table::<local_abi::ActivityManagerLocal>().unlock_user)(
        local.context(), user, listener) }
}

extern "C" {
    fn native_activity_manager_process_state_am_to_proto(state: i32) -> i32;
    fn native_activity_manager_framework_new(context: *const Reference) -> Reference;
    fn native_activity_manager_framework_initialize();
    fn native_activity_manager_framework_get_service(
        complete: unsafe extern "C" fn(*mut c_void, StatusRef, *mut AIBinder), output: *mut c_void);
    fn native_activity_manager_framework_is_low_ram_device_static() -> i32;
}

/// Original ActivityManager conversion, implemented once in its shared Framework owner.
pub fn process_state_am_to_proto(state: i32) -> i32 {
    unsafe { native_activity_manager_process_state_am_to_proto(state) }
}

/// Original Context-owned manager, not the static activity Binder and not AMS authority.
pub trait UidImportanceListener: Send + Sync + 'static {
    /// Receives a UID's client-adjusted importance from the original Binder observer.
    fn on_uid_importance(&self, uid: i32, importance: i32) -> binder::Result<()>;
}
fn same_listener(a: &Arc<dyn UidImportanceListener>, b: &Arc<dyn UidImportanceListener>) -> bool {
    std::ptr::eq(Arc::as_ptr(a) as *const (), Arc::as_ptr(b) as *const ())
}
struct ImportanceRegistration {
    listener: Arc<dyn UidImportanceListener>,
    observer: Strong<dyn IUidObserver>,
}
#[derive(Clone)]
/// The Context-cached Framework ActivityManager instance and its listener registrations.
pub struct ActivityManager {
    _owner: native_application_abi::SharedReference,
    importance: Arc<Mutex<Vec<ImportanceRegistration>>>,
}
impl ActivityManager {
    /// Original Context-bound getPackageImportance: receiver lookup precedes op-package
    /// argument evaluation, then AMS's real package/LRU query precedes client SDK adjustment.
    /// Only RemoteException is rethrown by the original Framework boundary.
    pub fn get_package_importance(&self, package: &str,
        op_package: impl FnOnce() -> binder::Result<String>,
        target_sdk: impl FnOnce() -> binder::Result<i32>) -> binder::Result<i32> {
        let result = (|| {
            let service = find_component_service()?;
            let caller = op_package()?;
            let state = service.ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("ActivityManager service is null")))?
                .getPackageProcessState(package, Some(&caller))?;
            let mut importance = proc_state_to_importance(state);
            let sdk = target_sdk()?;
            if sdk < 26 {
                importance = match importance { 230 => 130, 325 => 150, 350 => 170, value => value };
            }
            Ok(importance)
        })();
        result.map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }

    /// Same Context/cache identity selected by SystemServiceRegistry; no Binder acquisition.
    pub fn new(context: &Reference) -> Self {
        Self { _owner: unsafe { native_application_abi::SharedReference::from_owned(native_activity_manager_framework_new(context)) },
            importance: Arc::new(Mutex::new(Vec::new())) }
    }

    /// Original ActivityManager listener map and IActivityManager Binder transaction. The
    /// caller supplies its own Context operations so this shared client does not copy Context
    /// or AMS state. The same Context-cached manager keeps the observer Binder until removal.
    pub fn add_on_uid_importance_listener(
        &self,
        listener: Arc<dyn UidImportanceListener>,
        cutpoint: i32,
        op_package: impl FnOnce() -> binder::Result<String>,
        target_sdk: Arc<dyn Fn() -> Result<i32, String> + Send + Sync>,
    ) -> binder::Result<()> {
        let mut registrations = self.importance.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if registrations.iter().any(|entry| same_listener(&entry.listener, &listener)) {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                Some("Listener already registered")));
        }
        let observer = BnUidObserver::new_binder(
            ImportanceObserver { listener: listener.clone(), target_sdk }, BinderFeatures::default());
        let service = get_service()?.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("ActivityManager service is null")))?;
        let state = importance_to_proc_state(cutpoint);
        let package = op_package()?;
        let descriptor: Vec<u16> = "android.app.IActivityManager".to_utf16_vec();
        let reply = proxy::transact_with_descriptor(&service, &descriptor, 2, 0, true,
            |mut data| { data.write(&observer)?; data.write(&3_i32)?;
                data.write(&state)?; data.write(&package) })?
            .parcel.expect("synchronous registerUidObserver reply");
        proxy::read_exception(reply.borrowed_ref())?;
        registrations.push(ImportanceRegistration { listener, observer });
        Ok(())
    }

    /// Removes the local listener before the original remote unregisterUidObserver call.
    pub fn remove_on_uid_importance_listener(
        &self, listener: &Arc<dyn UidImportanceListener>) -> binder::Result<()> {
        let mut registrations = self.importance.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let index = registrations.iter().position(|entry| same_listener(&entry.listener, listener))
            .ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("Listener not registered")))?;
        // API-34 removes its ArrayMap entry before the remote unregister call.
        let removed = registrations.remove(index);
        let service = get_service()?.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("ActivityManager service is null")))?;
        let descriptor: Vec<u16> = "android.app.IActivityManager".to_utf16_vec();
        let reply = proxy::transact_with_descriptor(&service, &descriptor, 3, 0, true,
            |mut data| data.write(&removed.observer))?
            .parcel.expect("synchronous unregisterUidObserver reply");
        proxy::read_exception(reply.borrowed_ref())
    }
}

struct ImportanceObserver {
    listener: Arc<dyn UidImportanceListener>,
    target_sdk: Arc<dyn Fn() -> Result<i32, String> + Send + Sync>,
}
impl Interface for ImportanceObserver {}
impl IUidObserver for ImportanceObserver {
    fn r#onUidGone(&self, uid: i32, _disabled: bool) -> binder::Result<()> {
        self.listener.on_uid_importance(uid, 1000)
    }
    fn r#onUidActive(&self, _uid: i32) -> binder::Result<()> { Ok(()) }
    fn r#onUidIdle(&self, _uid: i32, _disabled: bool) -> binder::Result<()> { Ok(()) }
    fn r#onUidStateChanged(&self, uid: i32, state: i32, _sequence: i64,
        _capability: i32) -> binder::Result<()> {
        let sdk = (self.target_sdk)().map_err(|error| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some(&error)))?;
        let mut importance = proc_state_to_importance(state);
        if sdk < 26 {
            importance = match importance { 230 => 130, 325 => 150, 350 => 170, other => other };
        }
        self.listener.on_uid_importance(uid, importance)
    }
    fn r#onUidProcAdjChanged(&self, _uid: i32, _adj: i32) -> binder::Result<()> { Ok(()) }
    fn r#onUidCachedChanged(&self, _uid: i32, _cached: bool) -> binder::Result<()> { Ok(()) }
}
fn importance_to_proc_state(importance: i32) -> i32 {
    if importance == 1000 { 20 } else if importance >= 400 { 15 }
    else if importance >= 350 { 14 } else if importance >= 325 { 13 }
    else if importance >= 300 { 11 } else if importance >= 230 { 9 }
    else if importance >= 150 { 7 }
    else if importance >= 125 { 4 } else { 2 }
}
fn proc_state_to_importance(state: i32) -> i32 {
    if state == 20 { 1000 } else if state >= 15 { 400 } else if state == 14 { 350 }
    else if state >= 13 { 325 } else if state >= 11 { 300 } else if state >= 9 { 230 }
    else if state >= 7 { 200 } else if state >= 4 { 125 } else { 100 }
}

/// Zygote's original preloaded-class entry; does not call getService or create Binder threads.
pub fn initialize() { unsafe { native_activity_manager_framework_initialize() }; }

/// Returns the original activity service, retrying only while the shared Singleton is null.
/// The owner returns a new strong reference, which this wrapper immediately adopts.
pub fn get_service() -> binder::Result<Option<SpIBinder>> {
    unsafe extern "C" fn receive(output: *mut c_void, status: StatusRef, raw: *mut AIBinder) {
        let binder = new_spibinder(raw);
        *output.cast::<Option<binder::Result<Option<SpIBinder>>>>() = Some(status.copy_result().map(|()| binder));
    }
    let mut result: Option<binder::Result<Option<SpIBinder>>> = None;
    unsafe { native_activity_manager_framework_get_service(receive,
        (&mut result as *mut Option<binder::Result<Option<SpIBinder>>>).cast()); }
    result.expect("synchronous ActivityManager Singleton lookup")
}

/// Original ActivityManager.getService().notifyCleartextNetwork, without an identity change.
/// Local AIDL dispatch calls the same AMS owner directly; a remote service uses API-34 tx179.
pub fn notify_cleartext_network(uid: i32, first_packet: &[u8]) -> binder::Result<()> {
    let service = get_service()?.ok_or_else(|| binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER, Some("ActivityManager service is null")))?;
    if let Some(local) = native_framework_binder_client::LocalInterface::query(
        &service, local_abi::DESCRIPTOR) {
        unsafe extern "C" fn complete(output: *mut c_void, status: StatusRef) {
            *output.cast::<Option<binder::Result<()>>>() = Some(status.copy_result());
        }
        let mut result = None;
        unsafe {
            (local.table::<local_abi::ActivityManagerLocal>().notify_cleartext_network)(
                local.context(), uid, first_packet.as_ptr(), first_packet.len(), complete,
                (&mut result as *mut Option<binder::Result<()>>).cast());
        }
        return result.expect("synchronous ActivityManager local call");
    }
    let descriptor: Vec<u16> = local_abi::DESCRIPTOR.to_utf16_vec();
    let reply = proxy::transact_with_descriptor(&service, &descriptor,
        local_abi::NOTIFY_CLEARTEXT_NETWORK, 0, true, |mut data| {
            data.write(&uid)?;
            data.write(first_packet)
        })?.parcel.expect("synchronous notifyCleartextNetwork reply");
    proxy::read_exception(reply.borrowed_ref())
}

/// Original IActivityManager.getMemoryTrimLevel used by JobConcurrencyManager. This is an
/// AIDL call, not an ActivityManager wrapper that rethrows RemoteException from system_server.
pub fn get_memory_trim_level() -> binder::Result<i32> {
    let service = get_service()?.ok_or_else(|| binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER, Some("ActivityManager service is null")))?;
    if let Some(local) = native_framework_binder_client::LocalInterface::query(
        &service, local_abi::DESCRIPTOR) {
        unsafe extern "C" fn complete(output: *mut c_void, status: StatusRef, value: i32) {
            *output.cast::<Option<binder::Result<i32>>>() =
                Some(status.copy_result().map(|()| value));
        }
        let mut result = None;
        unsafe {
            (local.table::<local_abi::ActivityManagerLocal>().get_memory_trim_level)(
                local.context(), complete,
                (&mut result as *mut Option<binder::Result<i32>>).cast());
        }
        return result.expect("synchronous ActivityManager local memory query");
    }
    let descriptor: Vec<u16> = local_abi::DESCRIPTOR.to_utf16_vec();
    let reply = proxy::transact_with_descriptor(&service, &descriptor,
        local_abi::GET_MEMORY_TRIM_LEVEL, 0, true, |_| Ok(()))?
        .parcel.expect("synchronous getMemoryTrimLevel reply");
    proxy::read_exception(reply.borrowed_ref())?;
    reply.read().map_err(binder::Status::from)
}

/// Original ActivityManager.handleIncomingUser, including the fast path before getService.
/// The original local interface is retained across the call; only RemoteException is rethrown.
pub fn handle_incoming_user(calling_pid: i32, calling_uid: i32, user_id: i32,
    allow_all: bool, require_full: bool, name: Option<&str>, caller_package: Option<&str>)
    -> binder::Result<i32> {
    initialize();
    // UserHandle.getUserId uses Java's signed division, including its toward-zero rule.
    if calling_uid / 100_000 == user_id { return Ok(user_id); }
    let result = (|| {
        let service = get_service()?.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("ActivityManager service is null")))?;
        if let Some(local) = native_framework_binder_client::LocalInterface::query(
            &service, local_abi::DESCRIPTOR) {
            unsafe extern "C" fn complete(output: *mut c_void, status: StatusRef, value: i32) {
                *output.cast::<Option<binder::Result<i32>>>() =
                    Some(status.copy_result().map(|()| value));
            }
            let arguments = local_abi::IncomingUserArguments {
                calling_pid, calling_uid, user_id, allow_all, require_full,
                name: local_abi::IncomingUserText::borrowed(name),
                caller_package: local_abi::IncomingUserText::borrowed(caller_package),
            };
            let mut result = None;
            unsafe { (local.table::<local_abi::ActivityManagerLocal>().handle_incoming_user)(
                local.context(), &arguments, complete,
                (&mut result as *mut Option<binder::Result<i32>>).cast()); }
            return result.expect("synchronous ActivityManager incoming-user reply");
        }
        let descriptor: Vec<u16> = local_abi::DESCRIPTOR.to_utf16_vec();
        let reply = proxy::transact_with_descriptor(&service, &descriptor,
            local_abi::HANDLE_INCOMING_USER, 0, true, |mut data| {
                data.write(&calling_pid)?; data.write(&calling_uid)?; data.write(&user_id)?;
                data.write(&allow_all)?; data.write(&require_full)?;
                data.write(&name)?; data.write(&caller_package)
            })?.parcel.expect("synchronous handleIncomingUser reply");
        proxy::read_exception(reply.borrowed_ref())?;
        reply.read().map_err(binder::Status::from)
    })();
    result.map_err(|status| if native_binder_death::is_remote_aidl_exception_status(&status) {
        native_binder_death::remote_exception::rethrow_from_system_server(status)
    } else { status })
}

/// Typed Native component extension of the SAME original ActivityManager service Singleton.
pub fn get_component_service() -> binder::Result<binder::Strong<dyn INativeActivityManager>> {
    find_component_service()?.ok_or_else(|| binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER, Some("ActivityManager service is null")))
}

/// Nullable view for original callers (notably StrictMode) which explicitly handle absent AMS.
/// Missing Native extension is an error, not a missing-service fallback.
pub fn find_component_service() -> binder::Result<Option<binder::Strong<dyn INativeActivityManager>>> {
    use binder::binder_impl::IBinderInternal;
    let mut activity = match get_service()? { Some(activity) => activity, None => return Ok(None) };
    let extension = activity.get_extension().map_err(binder::Status::from)?
        .ok_or_else(|| binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
            Some("ActivityManager Native component extension is missing")))?;
    extension.into_interface::<dyn INativeActivityManager>().map(Some).map_err(binder::Status::from)
}

/// ActivityManager.getCurrentUser through the same activity authority and live Binder caller.
pub fn current_user_id() -> binder::Result<i32> {
    get_component_service()?.getCurrentUserId()
}

/// Uses the shared ActivityManager Singleton and its same owner-specific Binder extension.
/// Keep null name/observer available to the original UserController checks, in their order.
pub fn register_user_switch_observer(observer: Option<&SpIBinder>, name: Option<&str>) -> binder::Result<()> {
    get_component_service()?.registerUserSwitchObserver(observer, name)
}

/// Original unregister does not clear the caller identity or perform a client-side permission check.
pub fn unregister_user_switch_observer(observer: Option<&SpIBinder>) -> binder::Result<()> {
    get_component_service()?.unregisterUserSwitchObserver(observer)
}

/// Reads the process-shared ActivityManager/RoSystemProperties/Build low-RAM decision.
/// Original deprecated ActivityManager API: ro.test_harness with false fallback.
pub fn is_running_in_test_harness()->Result<bool,native_handler_runtime::CallbackFailure>{
    extern "C"{fn native_activity_manager_sdk_test_harness(output:*mut bool)->*mut c_void;}
    let mut output=std::mem::MaybeUninit::uninit();
    let failure=unsafe{native_activity_manager_sdk_test_harness(output.as_mut_ptr())};
    if failure.is_null(){Ok(unsafe{output.assume_init()})}
    else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(failure)})}
}

/// Reads the process-shared ActivityManager/RoSystemProperties/Build low-RAM decision.
/// The existing integer SDK transport retains only its legacy failure diagnostic. Platform
/// consumers needing the original Build error call the same Framework owner's Rust method.
pub fn is_low_ram_device_static() -> Result<bool, String> {
    match unsafe { native_activity_manager_framework_is_low_ram_device_static() } {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err("ActivityManager low-RAM query: Build initialization failed".to_owned()),
    }
}

/// Same static owner/short-circuit decision and actual Build failure allocation,
/// for a caller whose original construction must not compress failure to text.
pub fn is_low_ram_device_static_original() -> Result<bool, native_handler_runtime::CallbackFailure> {
    let mut output = std::mem::MaybeUninit::uninit();
    let failure = unsafe {
        native_activity_manager_framework_is_low_ram_device_static_original(output.as_mut_ptr())
    };
    if failure.is_null() { Ok(unsafe { output.assume_init() }) }
    else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
}
extern "C" {
    fn native_activity_manager_framework_is_low_ram_device_static_original(output: *mut bool) -> *mut c_void;
}

/// Original static ActivityManager.isSmallBatteryDevice, using RoSystemProperties' snapshot.
pub fn is_small_battery_device() -> Result<bool,native_handler_runtime::CallbackFailure> {
    initialize();
    Ok(crate::native_ro_system_properties::fields()?.config_small_battery)
}

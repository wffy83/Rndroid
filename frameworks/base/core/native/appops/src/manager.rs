// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Context-cached AppOpsManager, backed by the original single AppOpsService Binder.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

use binder::unstable_api::{new_spibinder, AIBinder};
use binder::binder_impl::IBinderInternal;
use binder::{Status, StatusCode, Strong};
use native_application_abi::Reference;
use native_appops_raw_abi::{RawAppOpsTable, ResultCallback, StatusRef, PUBLIC_DESCRIPTOR};
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::{
    INativeAppOps::INativeAppOps, NativeAppOpTarget::NativeAppOpTarget,
};
use native_framework_binder_client::LocalInterface;
#[cfg(not(target_os = "android"))]
use native_monitor_client::Monitor;
#[cfg(not(target_os = "android"))]
use once_cell::sync::Lazy;
#[cfg(not(target_os = "android"))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    ffi::c_void,
    sync::{
        Arc,
    },
};

// Original process-shared sAppOpsToNote[_NUM_OP] (API34). The short data lock never spans
// the service query; concurrent first callers may query independently, as in the original.
static APP_OPS_TO_NOTE: std::sync::Mutex<[u8; 136]> = std::sync::Mutex::new([0; 136]);
#[cfg(target_os = "android")]
use crate::native_appops_framework_noted::{self as noted, CollectionMode};
// Preserve the old host-only contract; it is not Android noted-collection evidence.
#[cfg(not(target_os = "android"))]
static FULL_LOG: AtomicBool = AtomicBool::new(false);
#[cfg(not(target_os = "android"))]
type SelfNotedCallback = dyn Fn(&native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::NativeAppOpResult::NativeAppOpResult)
    -> binder::Result<()> + Send + Sync;
#[cfg(not(target_os = "android"))]
struct NotedState {
    monitor: Monitor,
    callback: std::sync::Mutex<Option<Arc<SelfNotedCallback>>>,
    config: std::sync::Mutex<(i32, i32, i64)>,
}
#[cfg(not(target_os = "android"))]
static NOTED_STATE: Lazy<NotedState> = Lazy::new(|| NotedState {
    monitor: Monitor::new(), callback: std::sync::Mutex::new(None),
    config: std::sync::Mutex::new((-1, 0, 0)),
});
pub(super) enum Service {
    Local(LocalInterface),
    Remote(Strong<dyn INativeAppOps>),
}
pub(super) struct AppOpsManager {
    _context: Reference,
    // Keep the original public Binder identity as well as its Native transport extension.
    _public_binder: binder::SpIBinder,
    pub(super) service: Service,
    pub(super) watchers: super::watchers::Watchers,
    pub(super) compat_change_enabled: extern "C" fn(i64) -> bool,
}
extern "C" {
    fn AIBinder_incStrong(binder: *mut AIBinder);
    fn getuid() -> u32;
}
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<AppOpsManager>());
}
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<AppOpsManager>()));
}
pub(super) fn failure_kind(status: &Status) -> u8 {
    if native_binder_death::is_remote_aidl_exception_status(status) {
        if status.transaction_error() == StatusCode::DEAD_OBJECT {
            1
        } else {
            2
        }
    } else {
        0
    }
}
/// Original asInterface and initial Context/service field assignment, before PM evaluation.
/// # Safety
/// Context and non-null service are borrowed. Callback copies status and takes the new reference;
/// all callbacks are synchronous and must not unwind. The reference is released by its owner.
#[no_mangle]
pub unsafe extern "C" fn native_appops_manager_new(
    context: *const Reference,
    raw: *mut AIBinder,
    compat_change_enabled: extern "C" fn(i64) -> bool,
    output: *mut c_void,
    complete: unsafe extern "C" fn(*mut c_void, *const Reference, StatusRef),
) {
    assert!(!raw.is_null(), "AppOpsManager non-null service");
    AIBinder_incStrong(raw);
    let mut binder = new_spibinder(raw).expect("retained AppOps Binder");
    let service = if let Some(local) = LocalInterface::query(&binder, PUBLIC_DESCRIPTOR) {
        Ok(Service::Local(local))
    } else {
        // Native AIDL is the existing typed extension of the same public Binder, not another
        // published service or an authority copy. No death-triggered lookup/retry is introduced.
        binder
            .get_extension()
            .map_err(Status::from)
            .and_then(|extension| {
                extension.ok_or_else(|| {
                    Status::new_exception_str(
                        binder::ExceptionCode::ILLEGAL_STATE,
                        Some("AppOps Native extension missing"),
                    )
                })
            })
            .and_then(|b| {
                b.into_interface::<dyn INativeAppOps>()
                    .map_err(Status::from)
            })
            .map(Service::Remote)
    };
    match service {
        Ok(service) => {
            let reference = unsafe { Reference::from_raw_parts(
                Arc::into_raw(Arc::new(AppOpsManager {
                    _context: (*context).clone(),
                    _public_binder: binder,
                    service,
                    watchers: super::watchers::Watchers::new(),
                    compat_change_enabled,
                }))
                .cast(),
                retain,
                release,
            ) };
            complete(output, &reference, StatusRef::OK);
            // Callback retains its own reference.
            drop(reference);
        }
        Err(status) => complete(output, std::ptr::null(), StatusRef::borrow(&status)),
    }
}
/// Non-eng constructor tail, after the original Context.getPackageManager evaluation.
#[no_mangle]
pub extern "C" fn native_appops_manager_finish_non_eng() {
    #[cfg(target_os = "android")]
    noted::finish_non_eng();
    #[cfg(not(target_os = "android"))]
    FULL_LOG.store(false, Ordering::Relaxed);
}
pub(super) unsafe extern "C" fn receive(output: *mut c_void, mode: i32, status: StatusRef, _: u8) {
    *output.cast::<Option<binder::Result<i32>>>() = Some(status.copy_result().map(|()| mode));
}
/// Original AppOpsManager.checkPackage service call, before the shared mode/exception policy.
/// # Safety
/// Manager/package and callback arguments are borrowed for this non-unwinding synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_appops_manager_check_package(manager: *const c_void, uid: i32,
    package: *const u8, length: usize, output: *mut c_void, complete: ResultCallback) {
    let manager = &*manager.cast::<AppOpsManager>();
    let package_name = (!package.is_null()).then(|| std::str::from_utf8(
        std::slice::from_raw_parts(package, length)).expect("AppOps UTF-8"));
    let result = match &manager.service {
        Service::Local(local) => {
            let mut result = None;
            (local.table::<RawAppOpsTable>().check_package)(local.context(), uid, package, length,
                receive, (&mut result as *mut Option<binder::Result<i32>>).cast());
            result.expect("synchronous local AppOps checkPackage reply")
        },
        Service::Remote(remote) => remote.checkPackage(uid, package_name),
    };
    match result {
        Ok(mode) => complete(output, mode, StatusRef::OK, 0),
        Err(status) => {
            // AppOpsManager.checkPackage's original catch belongs HERE, not in Registry or
            // another consumer. Capture the RuntimeException at its producer and retain cause.
            let status = if failure_kind(&status) != 0 {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status };
            // If the underlying proxy still lacks a usable Throwable readout, preserve the
            // explicit failure classification instead of pretending the wrapper was created.
            complete(output, 0, StatusRef::borrow(&status), failure_kind(&status));
        },
    }
}
/// Original AppOpsManager.setRestriction, including its calling UID and catch boundary.
/// # Safety
/// Manager and nullable package views remain borrowed throughout the synchronous callback.
#[no_mangle]
pub unsafe extern "C" fn native_appops_manager_set_restriction(manager: *const c_void,
    code: i32, usage: i32, mode: i32, packages: *const native_appops_raw_abi::NullablePackage,
    length: usize, present: bool, output: *mut c_void, complete: ResultCallback) {
    let manager = &*manager.cast::<AppOpsManager>();
    let uid = native_binder_process::calling_uid() as i32;
    let result = match &manager.service {
        Service::Local(local) => {
            let mut result: Option<binder::Result<i32>> = None;
            (local.table::<RawAppOpsTable>().set_audio_restriction)(local.context(),
                code, usage, uid, mode, packages, length, present, receive,
                (&mut result as *mut Option<binder::Result<i32>>).cast());
            result.expect("synchronous AppOps setAudioRestriction reply").map(|_| ())
        }
        Service::Remote(remote) => {
            let packages = native_appops_raw_abi::copy_packages(packages, length, present);
            remote.setAudioRestriction(code, usage, uid, mode, packages.as_deref())
        }
    };
    match result {
        Ok(()) => complete(output, 0, StatusRef::OK, 0),
        Err(status) => {
            let status = if failure_kind(&status) != 0 {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status };
            complete(output, 0, StatusRef::borrow(&status), failure_kind(&status));
        }
    }
}
/// Original unsafeCheckOpRawNoThrow (NoThrow concerns returned modes, not RemoteException).
/// # Safety
/// Manager reference and UTF-8 package bytes remain live through the synchronous callback.
#[no_mangle]
pub unsafe extern "C" fn native_appops_manager_check_raw(
    manager: *const c_void,
    code: i32,
    uid: i32,
    package: *const u8,
    length: usize,
    output: *mut c_void,
    complete: ResultCallback,
) {
    let manager = &*manager.cast::<AppOpsManager>();
    let package_name =
        std::str::from_utf8(std::slice::from_raw_parts(package, length)).expect("AppOps UTF-8");
    let result = match &manager.service {
        Service::Local(local) => {
            let mut result = None;
            (local.table::<RawAppOpsTable>().check)(
                local.context(),
                code,
                uid,
                package,
                length,
                receive,
                (&mut result as *mut Option<binder::Result<i32>>).cast(),
            );
            result.expect("synchronous local AppOps reply")
        }
        Service::Remote(remote) => remote.checkOperation(
            code,
            &NativeAppOpTarget {
                uid,
                packageName: Some(package_name.to_owned()),
                attributionTag: None,
            },
            true,
        ),
    };
    match result {
        Ok(mode) => complete(output, mode, StatusRef::OK, 0),
        Err(status) => complete(output, 0, StatusRef::borrow(&status), failure_kind(&status)),
    }
}
/// AppOpsManager.checkOp service phase. MODE_ERRORED is converted to SecurityException by
/// the shared Framework owner after this ordinary, non-raw Binder result returns.
/// # Safety
/// The Manager and UTF-8 package remain valid for this synchronous, non-unwinding callback.
#[no_mangle]
pub unsafe extern "C" fn native_appops_manager_check_ordinary(
    manager: *const c_void, code: i32, uid: i32, package: *const u8, length: usize,
    output: *mut c_void, complete: ResultCallback,
) {
    let manager = &*manager.cast::<AppOpsManager>();
    let package_name = std::str::from_utf8(std::slice::from_raw_parts(package, length))
        .expect("AppOps UTF-8");
    let result = match &manager.service {
        Service::Local(local) => {
            let mut result = None;
            (local.table::<RawAppOpsTable>().check_ordinary)(local.context(), code, uid,
                package, length, receive,
                (&mut result as *mut Option<binder::Result<i32>>).cast());
            result.expect("synchronous local AppOps reply")
        }
        Service::Remote(remote) => remote.checkOperation(code, &NativeAppOpTarget {
            uid, packageName: Some(package_name.to_owned()), attributionTag: None,
        }, false),
    };
    match result {
        Ok(mode) => complete(output, mode, StatusRef::OK, 0),
        Err(status) => {
            // checkOp catches RemoteException at this shared Framework boundary, before its
            // MODE_ERRORED policy. Keep the original cause rather than only tagging the error.
            let status = if failure_kind(&status) != 0 {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status };
            complete(output, 0, StatusRef::borrow(&status), failure_kind(&status));
        }
    }
}

impl AppOpsManager {
    fn note_service(&self) -> binder::Result<Strong<dyn INativeAppOps>> {
        match &self.service {
            Service::Remote(remote) => Ok(remote.clone()),
            Service::Local(_) => {
                // The existing typed extension has the same AppOpsService Arc and Binder
                // identity. No RawAppOpsTable/private C operation is added for this API.
                let mut public = self._public_binder.clone();
                public.get_extension().map_err(Status::from)?
                    .ok_or_else(|| Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                        Some("AppOps same-Binder Native extension is unpaired")))?
                    .into_interface::<dyn INativeAppOps>().map_err(Status::from)
            }
        }
    }

    #[cfg(target_os = "android")]
    pub(super) fn note_no_throw(&self, code: i32, uid: i32, package: Option<&str>, tag: Option<&str>,
        message: Option<&str>) -> binder::Result<i32> {
        // collectNoteOpCallsForValidation is disabled in this original AOSP configuration.
        let mode = self.collection_mode(code, uid, package)?;
        let generated = if mode == CollectionMode::Async && message.is_none() {
            Some(noted::formatted_stack_trace().map_err(native_binder_failure_sdk::callback_failure_to_status)?)
        } else { None };
        let result = noted::service_client::note_operation(&self.note_service()?, code, &NativeAppOpTarget {
            uid, packageName: package.map(str::to_owned), attributionTag: tag.map(str::to_owned),
        }, mode == CollectionMode::Async, message.or(generated.as_deref()),
            unsafe { getuid() } == 1000 || generated.is_some())?;
        if result.mode == 0 {
            match mode {
                CollectionMode::SelfNoted => noted::collect_noted_op_for_self(&result),
                CollectionMode::Sync => noted::collect_noted_op_sync(&result),
                _ => Ok(()),
            }
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        }
        Ok(result.mode)
    }

    #[cfg(target_os = "android")]
    fn collection_mode(&self, code: i32, uid: i32, package: Option<&str>) -> binder::Result<CollectionMode> {
        if self.should_collect_notes(code)? {
            noted::collection_mode(uid, package).map_err(native_binder_failure_sdk::callback_failure_to_status)
        } else { Ok(CollectionMode::None) }
    }

    #[cfg(target_os = "android")]
    pub(super) fn note_proxy_no_throw(&self, code: i32,
        source: &framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState,
        message: Option<&str>, skip_proxy: bool,
        check_context_permission: impl FnOnce() -> binder::Result<bool>) -> binder::Result<i32> {
        let next = source.next.first();
        // A14 intentionally passes getNextAttributionTag here, not getNextPackageName.
        let mode = self.collection_mode(code, next.map_or(-1, |next| next.uid),
            next.and_then(|next| next.attributionTag.as_deref()))?;
        let generated = if mode == CollectionMode::Async && message.is_none() {
            Some(noted::formatted_stack_trace().map_err(native_binder_failure_sdk::callback_failure_to_status)?)
        } else { None };
        let result = noted::service_client::note_proxy_operation(&self.note_service()?, code, source,
            mode == CollectionMode::Async, message.or(generated.as_deref()),
            unsafe { getuid() } == 1000 || generated.is_some(), skip_proxy)?;
        if result.mode == 0 {
            if mode == CollectionMode::SelfNoted {
                noted::collect_noted_op_for_self(&result)
                    .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
            } else if mode == CollectionMode::Sync && (check_context_permission()?
                || native_binder_process::calling_uid() as i32 == next.map_or(-1, |next| next.uid)) {
                noted::collect_noted_op_sync(&result)
                    .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
            }
        }
        Ok(result.mode)
    }

    #[cfg(target_os = "android")]
    fn note(&self, code: i32, uid: i32, package: Option<&str>, tag: Option<&str>,
        message: Option<&str>) -> binder::Result<i32> {
        let mode = self.note_no_throw(code, uid, package, tag, message)?;
        if mode == 2 {
            if code != 6 {
                return Err(Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("AppOps noteOp error simple-name producer is unpaired for this operation")));
            }
            let message = format!("{} from uid {uid} not allowed to perform READ_CALL_LOG",
                package.unwrap_or("null"));
            return Err(super::runtime_failure_code("java.lang.SecurityException", &message,
                binder::ExceptionCode::SECURITY));
        }
        Ok(mode)
    }

    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)] // Original explicit-token overload.
    pub(super) fn start_no_throw(&self, token: &binder::SpIBinder, code: i32, uid: i32,
        package: Option<&str>, start_if_default: bool, tag: Option<&str>, message: Option<&str>,
        attribution_flags: i32, chain_id: i32) -> binder::Result<i32> {
        // Validation collection is disabled in this AOSP configuration, just as for note.
        let mode = self.collection_mode(code, uid, package)?;
        let generated = if mode == CollectionMode::Async && message.is_none() {
            Some(noted::formatted_stack_trace().map_err(native_binder_failure_sdk::callback_failure_to_status)?)
        } else { None };
        let result = noted::service_client::start_operation(&self.note_service()?, token, code,
            &NativeAppOpTarget { uid, packageName: package.map(str::to_owned),
                attributionTag: tag.map(str::to_owned) }, start_if_default,
            mode == CollectionMode::Async, message.or(generated.as_deref()),
            unsafe { getuid() } == 1000 || generated.is_some(), attribution_flags, chain_id)?;
        if result.mode == 0 {
            match mode {
                CollectionMode::SelfNoted => noted::collect_noted_op_for_self(&result),
                CollectionMode::Sync => noted::collect_noted_op_sync(&result),
                _ => Ok(()),
            }.map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        }
        Ok(result.mode)
    }

    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)] // Original explicit-token proxy overload.
    pub(super) fn start_proxy_no_throw(&self, token: &binder::SpIBinder, code: i32,
        source: &framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState,
        message: Option<&str>, skip_proxy: bool, proxy_flags: i32, proxied_flags: i32,
        chain_id: i32, check_context_permission: impl FnOnce() -> binder::Result<bool>)
        -> binder::Result<i32> {
        let next = source.next.first();
        // startProxy uses next PACKAGE, unlike noteProxy's original next-tag expression.
        let mode = self.collection_mode(code, next.map_or(-1, |next| next.uid),
            next.and_then(|next| next.packageName.as_deref()))?;
        let generated = if mode == CollectionMode::Async && message.is_none() {
            Some(noted::formatted_stack_trace().map_err(native_binder_failure_sdk::callback_failure_to_status)?)
        } else { None };
        let result = noted::service_client::start_proxy_operation(&self.note_service()?, token,
            code, source, mode == CollectionMode::Async, message.or(generated.as_deref()),
            unsafe { getuid() } == 1000 || generated.is_some(), skip_proxy,
            proxy_flags, proxied_flags, chain_id)?;
        if result.mode == 0 {
            if mode == CollectionMode::SelfNoted {
                noted::collect_noted_op_for_self(&result)
                    .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
            } else if mode == CollectionMode::Sync && (check_context_permission()?
                || native_binder_process::calling_uid() as i32 == next.map_or(-1, |next| next.uid)) {
                noted::collect_noted_op_sync(&result)
                    .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
            }
        }
        Ok(result.mode)
    }

    #[cfg(not(target_os = "android"))]
    fn note(&self, code: i32, uid: i32, package: Option<&str>, tag: Option<&str>,
        message: Option<&str>) -> binder::Result<i32> {
        let collect = self.should_collect_notes(code)?;
        let collect_self = if collect {
            let _monitor = NOTED_STATE.monitor.enter();
            uid == unsafe { getuid() } as i32
                && Some(package.unwrap_or("android"))
                    == native_context_abi::current_op_package_name()?.as_deref()
        } else { false };
        if collect && !collect_self {
            return Err(Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                Some("AppOps non-self noted-op collection producer is unpaired")));
        }
        let result = self.note_service()?.noteOperation(code, &NativeAppOpTarget {
            uid, packageName: package.map(str::to_owned), attributionTag: tag.map(str::to_owned),
        }, false, message, unsafe { getuid() } == 1000)?;
        if result.mode == 0 && collect_self {
            {
                let _monitor = NOTED_STATE.monitor.enter();
                let callback = NOTED_STATE.callback.lock().unwrap_or_else(|e| e.into_inner()).clone();
                if let Some(callback) = callback { callback(&result)?; }
            }
            let (sampled, distance, expiration) = *NOTED_STATE.config.lock()
                .unwrap_or_else(|e| e.into_inner());
            let collecting = !(sampled == -1 && distance == 0
                && expiration >= native_handler_runtime::elapsed_realtime_millis() as i64);
            if collecting {
                return Err(Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("AppOps MessageCollector runtime access sampling producer is unpaired")));
            }
        }
        if result.mode == 2 {
            if code != 6 {
                return Err(Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("AppOps noteOp error simple-name producer is unpaired for this operation")));
            }
            let message = format!("{} from uid {uid} not allowed to perform READ_CALL_LOG",
                package.unwrap_or("null"));
            return Err(super::runtime_failure_code("java.lang.SecurityException", &message,
                binder::ExceptionCode::SECURITY));
        }
        Ok(result.mode)
    }

    fn should_collect_notes(&self, code: i32) -> binder::Result<bool> {
        let index = usize::try_from(code).ok().filter(|index| *index < 136)
            .ok_or_else(|| super::runtime_failure("java.lang.ArrayIndexOutOfBoundsException",
                &format!("Index {code} out of bounds for length 136")))?;
        let cached = APP_OPS_TO_NOTE.lock().unwrap_or_else(|error| error.into_inner())[index];
        if cached == 0 {
            let result = match &self.service {
                Service::Local(local) => {
                    let mut result: Option<binder::Result<i32>> = None;
                    unsafe { (local.table::<RawAppOpsTable>().should_collect_notes)(
                        local.context(), code, receive,
                        (&mut result as *mut Option<binder::Result<i32>>).cast()); }
                    result.expect("synchronous AppOps shouldCollectNotes reply").map(|value| value != 0)
                },
                Service::Remote(remote) => {
                    #[cfg(target_os = "android")]
                    { noted::service_client::should_collect_notes(remote, code) }
                    #[cfg(not(target_os = "android"))]
                    { remote.shouldCollectNotes(code) }
                },
            };
            match result {
                Ok(value) => APP_OPS_TO_NOTE.lock().unwrap_or_else(|error| error.into_inner())[index] =
                    if value { 2 } else { 1 },
                // getNotedOpCollectionMode's inner catch returns DONT_COLLECT without caching.
                Err(status) if failure_kind(&status) != 0 => return Ok(false),
                Err(status) => return Err(status),
            }
        }
        Ok(APP_OPS_TO_NOTE.lock().unwrap_or_else(|error| error.into_inner())[index] == 2)
    }
}

/// Original AppOpsManager.noteOp(int,int,String,String,String), including nullable strings,
/// the shared collection decision, real service note side effects and MODE_ERRORED policy.
/// # Safety
/// Manager and present UTF-8 slices are live for this synchronous call. Absent slices need not
/// be dereferenceable. Completion borrows the original Status and must copy it without unwind.
// API: M:android.app.AppOpsManager#noteOp(int,int,java.lang.String,java.lang.String,java.lang.String)
#[no_mangle]
pub unsafe extern "C" fn native_appops_manager_note_op(
    manager: *const c_void, code: i32, uid: i32,
    package: *const u8, package_len: usize, has_package: bool,
    tag: *const u8, tag_len: usize, has_tag: bool,
    message: *const u8, message_len: usize, has_message: bool,
    output: *mut c_void, complete: ResultCallback,
) {
    let text = |bytes, length, present| if present {
        Some(std::str::from_utf8(std::slice::from_raw_parts(bytes, length)).expect("AppOps UTF-8"))
    } else { None };
    let result = (*manager.cast::<AppOpsManager>()).note(code, uid,
        text(package, package_len, has_package), text(tag, tag_len, has_tag),
        text(message, message_len, has_message));
    match result {
        Ok(mode) => complete(output, mode, StatusRef::OK, 0),
        Err(status) => {
            let status = if failure_kind(&status) != 0 {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status };
            complete(output, 0, StatusRef::borrow(&status), failure_kind(&status));
        }
    }
}

/// Original three-argument startOpNoThrow path used by Power Notifier, delegating to the same
/// explicit-token overload and process-shared collection state as PermissionChecker.
/// # Safety
/// The manager, non-null token, UTF-8 package and callback context remain live for this
/// synchronous call. Callbacks copy borrowed values and must not unwind.
#[no_mangle]
pub unsafe extern "C" fn native_appops_manager_start_no_throw(
    manager: *const c_void, token: *mut AIBinder, code: i32, uid: i32,
    package: *const u8, package_len: usize, output: *mut c_void, complete: ResultCallback,
) {
    let manager = &*manager.cast::<AppOpsManager>();
    #[cfg(target_os = "android")]
    let result = {
        AIBinder_incStrong(token);
        let token = new_spibinder(token).expect("retained nonnull AppOps token");
        let package = std::str::from_utf8(std::slice::from_raw_parts(package, package_len))
            .expect("AppOps UTF-8");
        manager.start_no_throw(&token, code, uid, Some(package), false, None, None, 0, -1)
    };
    #[cfg(not(target_os = "android"))]
    let result = (|| -> binder::Result<i32> {
        if manager.should_collect_notes(code)? {
            // Wake-lock's original permission is not collectable. Other operations must not
            // silently lose the original self/sync/async noted-op callbacks and message.
            return Err(Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some("AppOpsManager collecting startOp path is not implemented")));
        }
        let collect_message = getuid() == 1000;
        match &manager.service {
            Service::Local(local) => {
                let mut result: Option<binder::Result<i32>> = None;
                (local.table::<RawAppOpsTable>().start)(local.context(), token.cast(), code, uid,
                    package, package_len, collect_message, receive,
                    (&mut result as *mut Option<binder::Result<i32>>).cast());
                result.expect("synchronous AppOps startOperation reply")
            },
            Service::Remote(remote) => {
                AIBinder_incStrong(token);
                let token = new_spibinder(token).expect("retained AppOps token");
                let target = NativeAppOpTarget { uid,
                    packageName: Some(std::str::from_utf8(std::slice::from_raw_parts(package, package_len))
                        .expect("AppOps UTF-8").to_owned()), attributionTag: None };
                remote.startOperation(&token, code, &target, false, false, None,
                    collect_message, 0, -1).map(|result| result.mode)
            },
        }
    })();
    match result {
        Ok(mode) => complete(output, mode, StatusRef::OK, 0),
        Err(status) => {
            let status = if failure_kind(&status) != 0 {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status };
            complete(output, 0, StatusRef::borrow(&status), failure_kind(&status));
        },
    }
}

/// Original explicit-token finishOp. Context's overload evaluates its token before entry;
/// only the original RemoteException catch is translated, with its actual retained cause.
/// # Safety
/// Manager, non-null token, nullable UTF-8 strings and callback arguments are borrowed for
/// this synchronous non-unwinding call. The caller retains every input until return.
#[no_mangle]
pub unsafe extern "C" fn native_appops_manager_finish(
    manager: *const c_void, token: *mut AIBinder, code: i32, uid: i32,
    package: *const u8, package_len: usize, has_package: bool,
    tag: *const u8, tag_len: usize, has_tag: bool, output: *mut c_void, complete: ResultCallback,
) {
    let manager = &*manager.cast::<AppOpsManager>();
    let result = match &manager.service {
        Service::Local(local) => {
            let mut result: Option<binder::Result<i32>> = None;
            (local.table::<RawAppOpsTable>().finish)(local.context(), token.cast(), code, uid,
                package, package_len, has_package, tag, tag_len, has_tag, receive,
                (&mut result as *mut Option<binder::Result<i32>>).cast());
            result.expect("synchronous local AppOps finishOperation reply").map(|_| ())
        },
        Service::Remote(remote) => {
            AIBinder_incStrong(token);
            let token = new_spibinder(token).expect("retained AppOps token");
            let text = |bytes, len, present| if present {
                Some(std::str::from_utf8(std::slice::from_raw_parts(bytes, len))
                    .expect("AppOps UTF-8").to_owned())
            } else { None };
            remote.finishOperation(&token, code, &NativeAppOpTarget { uid,
                packageName: text(package, package_len, has_package),
                attributionTag: text(tag, tag_len, has_tag) })
        },
    };
    match result {
        Ok(()) => complete(output, 0, StatusRef::OK, 0),
        Err(status) => {
            let status = if failure_kind(&status) != 0 {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status };
            complete(output, 0, StatusRef::borrow(&status), failure_kind(&status));
        },
    }
}

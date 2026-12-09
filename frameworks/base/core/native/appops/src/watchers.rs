// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOpsManager's distinct mode/started/noted watcher maps in its shared Framework owner.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_user_handle;
use super::manager::{AppOpsManager, Service, failure_kind, receive};
use binder::{BinderFeatures, Interface, Strong, SpIBinder};
use native_application_abi::SharedReference;
use native_appops_raw_abi::{ModeWatchCallbacks, ModeWatchEvent, RawAppOpsTable, ResultCallback,
    StatusRef, WatchCallback, WatchEvent};
use native_appops_service_aidl::aidl::com::android::server::appop::nativeappops::{
    INativeAppOpsModeCallback::{BnNativeAppOpsModeCallback, INativeAppOpsModeCallback},
    INativeAppOpsStartedCallback::{BnNativeAppOpsStartedCallback, INativeAppOpsStartedCallback},
    INativeAppOpsNotedCallback::{BnNativeAppOpsNotedCallback, INativeAppOpsNotedCallback},
};
use native_binder_process::BinderCallingIdentity;
use native_handler_runtime::{Handler, HandlerExecutor, CallbackFailure};
use native_monitor_client::Monitor;
use std::{ffi::c_void, sync::{Mutex, MutexGuard}};

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|e| e.into_inner()) }
struct WatchMap<T> { monitor: Monitor, entries: Mutex<Vec<(usize, T)>> }
impl<T> WatchMap<T> {
    fn new() -> Self { Self { monitor: Monitor::new(), entries: Mutex::new(Vec::new()) } }
}
pub(super) struct Watchers {
    mode: WatchMap<Strong<dyn INativeAppOpsModeCallback>>,
    started: WatchMap<Strong<dyn INativeAppOpsStartedCallback>>,
    noted: WatchMap<Strong<dyn INativeAppOpsNotedCallback>>,
}
impl Watchers {
    pub(super) fn new() -> Self { Self { mode: WatchMap::new(), started: WatchMap::new(), noted: WatchMap::new() } }
}

#[derive(Clone)]
struct ModeListener { reference: SharedReference, callbacks: ModeWatchCallbacks }
impl ModeListener {
    fn dispatch(&self, event: &ModeWatchEvent, callback: native_appops_raw_abi::ModeWatchCallback)
        -> binder::Result<()> {
        let mut result: Option<binder::Result<i32>> = None;
        unsafe { callback(self.reference.as_reference().as_ptr(), event, receive,
            (&mut result as *mut Option<binder::Result<i32>>).cast()); }
        result.expect("synchronous AppOps mode listener").map(|_| ())
    }
}
#[derive(Clone)]
struct Mode(ModeListener);
impl Interface for Mode {}
impl INativeAppOpsModeCallback for Mode {
    fn opChanged(&self, code: i32, uid: i32, package: Option<&str>) -> binder::Result<()> {
        let mut event = ModeWatchEvent {
            code, uid, user_id: 0,
            package: package.map_or(std::ptr::null(), str::as_ptr),
            package_len: package.map_or(0, str::len), has_package: package.is_some(),
            op_name: std::ptr::null(), op_name_len: 0,
        };
        // AppOpsManager's internal overload runs first. The metadata index and public
        // overload are reached only if it returns, including for the WMS no-op public method.
        self.0.dispatch(&event, self.0.callbacks.internal)?;
        let name = crate::native_appops_framework_metadata_client::op_name(code)
            .map_err(|index| super::runtime_failure("java.lang.ArrayIndexOutOfBoundsException",
                &format!("Index {index} out of bounds")))?;
        if let Some(name) = name {
            event.op_name = name.as_ptr();
            event.op_name_len = name.len();
            event.user_id = native_user_handle::get_user_id(uid);
            self.0.dispatch(&event, self.0.callbacks.public)?;
        }
        Ok(())
    }
}

unsafe fn attach_mode_callback(binder: &SpIBinder, callback: Mode) {
    unsafe extern "C" fn release(data: *mut c_void) { drop(Box::from_raw(data.cast::<Mode>())); }
    unsafe extern "C" fn deliver(data: *const c_void, event: *const ModeWatchEvent,
        complete: ResultCallback, output: *mut c_void) {
        let event = &*event;
        let package = if event.has_package { Some(std::str::from_utf8_unchecked(
            std::slice::from_raw_parts(event.package, event.package_len))) } else { None };
        match (*data.cast::<Mode>()).opChanged(event.code, event.uid, package) {
            Ok(()) => complete(output, 0, StatusRef::OK, 0),
            Err(error) => complete(output, 0, StatusRef::borrow(&error), 0),
        }
    }
    static TABLE: native_appops_raw_abi::ModeCallbackTable =
        native_appops_raw_abi::ModeCallbackTable { deliver };
    assert!(native_framework_binder_client::attach_interface(binder,
        native_appops_raw_abi::MODE_DESCRIPTOR, Box::into_raw(Box::new(callback)).cast(),
        (&TABLE as *const native_appops_raw_abi::ModeCallbackTable).cast(), release),
        "new AppOps mode callback is local");
}

fn service_mode_watch(manager: &AppOpsManager, action: u8, code: i32, package: Option<&str>,
    flags: i32, callback: &Strong<dyn INativeAppOpsModeCallback>) -> binder::Result<()> {
    match &manager.service {
        Service::Local(local) => {
            let binder = callback.as_binder();
            let has_package = package.is_some();
            let package = package.unwrap_or("");
            let mut result: Option<binder::Result<i32>> = None;
            unsafe { (local.table::<RawAppOpsTable>().mode_watch)(local.context(), action, code,
                package.as_ptr(), package.len(), has_package, flags,
                binder.as_raw().cast(), receive,
                (&mut result as *mut Option<binder::Result<i32>>).cast()); }
            result.expect("synchronous local AppOps mode watch").map(|_| ())
        }
        Service::Remote(service) => match action {
            0 => service.startWatchingMode(code, package, flags, callback),
            1 => service.stopWatchingMode(callback),
            _ => unreachable!("AppOps mode watch action"),
        },
    }
}

/// Original mode watcher map and reentrant monitor, retained across both Binder registrations.
/// # Safety
/// Borrowed manager/listener/UTF-8 package/callbacks remain live through this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_appops_manager_watch_mode(manager: *const c_void, action: u8,
    code: i32, package: *const u8, package_len: usize, has_package: bool,
    listener: *const SharedReference, callbacks: *const ModeWatchCallbacks,
    output: *mut c_void, complete: ResultCallback) {
    let manager = &*manager.cast::<AppOpsManager>();
    let listener = &*listener;
    let key = listener.as_reference().as_ptr() as usize;
    let package = if has_package { Some(std::str::from_utf8_unchecked(
        std::slice::from_raw_parts(package, package_len))) } else { None };
    let map = &manager.watchers.mode;
    let _guard = map.monitor.enter();
    let result = match action {
        0 => {
            let callback = {
                let mut entries = lock(&map.entries);
                if let Some((_, callback)) = entries.iter().find(|(id, _)| *id == key) {
                    callback.clone()
                } else {
                    let implementation = Mode(ModeListener {
                        reference: listener.clone(), callbacks: *callbacks,
                    });
                    let callback = BnNativeAppOpsModeCallback::new_binder(
                        implementation.clone(), BinderFeatures::default());
                    attach_mode_callback(&callback.as_binder(), implementation);
                    entries.push((key, callback.clone()));
                    callback
                }
            };
            let flags = if (manager.compat_change_enabled)(148_180_766) { 0 } else { 2 };
            service_mode_watch(manager, action, code, package, flags, &callback)
        }
        1 => {
            let callback = {
                let mut entries = lock(&map.entries);
                entries.iter().position(|(id, _)| *id == key).map(|index| entries.remove(index).1)
            };
            match callback { Some(callback) => service_mode_watch(manager, action, code, package, 0, &callback),
                None => Ok(()) }
        }
        _ => unreachable!("AppOps mode watch action"),
    };
    match result {
        Ok(()) => complete(output, 0, StatusRef::OK, 0),
        Err(status) => {
            let kind = failure_kind(&status);
            let status = if kind != 0 {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status };
            complete(output, 0, StatusRef::borrow(&status), kind);
        }
    }
}

#[derive(Clone)]
struct Listener { reference: SharedReference, callback: WatchCallback }
impl Listener {
    fn call(&self, event: &Event, name: Option<&str>) -> binder::Result<()> {
        let tag = event.attribution.as_deref();
        let view = WatchEvent {
            code: event.code, uid: event.uid,
            package: event.package.as_ptr(), package_len: event.package.len(),
            attribution: tag.map_or(std::ptr::null(), str::as_ptr),
            attribution_len: tag.map_or(0, str::len), has_attribution: tag.is_some(),
            flags: event.flags, mode: event.mode, started_type: event.started_type,
            attribution_flags: event.attribution_flags, attribution_chain_id: event.attribution_chain_id,
            op_name: name.map_or(std::ptr::null(), str::as_ptr), op_name_len: name.map_or(0, str::len),
        };
        let mut result: Option<binder::Result<i32>> = None;
        unsafe { (self.callback)(self.reference.as_reference().as_ptr(), &view, receive,
            (&mut result as *mut Option<binder::Result<i32>>).cast()); }
        result.expect("synchronous AppOps listener").map(|_| ())
    }
}
struct Event {
    code: i32, uid: i32, package: String, attribution: Option<String>, flags: i32,
    mode: i32, started_type: i32, attribution_flags: i32, attribution_chain_id: i32,
}
#[derive(Clone)]
struct Started(Listener);
impl Interface for Started {}
impl INativeAppOpsStartedCallback for Started {
    fn opStarted(&self, code: i32, uid: i32, package: &str, attribution: Option<&str>,
        flags: i32, mode: i32, started_type: i32, attribution_flags: i32,
        attribution_chain_id: i32) -> binder::Result<()> {
        self.0.call(&Event { code, uid, package: package.to_owned(), attribution: attribution.map(str::to_owned),
            flags, mode, started_type, attribution_flags, attribution_chain_id }, None)
    }
}
#[derive(Clone)]
struct Noted { listener: Listener, executor: HandlerExecutor }
impl Interface for Noted {}
impl INativeAppOpsNotedCallback for Noted {
    fn opNoted(&self, code: i32, uid: i32, package: &str, attribution: Option<&str>,
        flags: i32, mode: i32) -> binder::Result<()> {
        let _identity = BinderCallingIdentity::clear();
        let listener = self.listener.clone();
        let event = Event { code, uid, package: package.to_owned(), attribution: attribution.map(str::to_owned),
            flags, mode, started_type: 0, attribution_flags: 0, attribution_chain_id: 0 };
        self.executor.execute_fallible(move || {
            // Lookup is inside the submitted Runnable, not before executor admission.
            let name = crate::native_appops_framework_metadata_client::op_name(code)
                .map_err(|index| CallbackFailure::new(super::runtime_failure(
                    "java.lang.ArrayIndexOutOfBoundsException", &format!("Index {index} out of bounds"))))?;
            match name { Some(name) => listener.call(&event, Some(name)).map_err(CallbackFailure::new),
                None => Ok(()) }
        }).map_err(|error| super::runtime_failure("java.util.concurrent.RejectedExecutionException", &error.to_string()))
    }
}

// Rust AIDL classes are per-link-unit. The existing local-interface registry preserves direct
// Java Stub calls across DSOs instead of silently turning a local oneway callback into transact.
unsafe fn attach_callback<T>(binder: &SpIBinder, callback: T, started: bool) {
    unsafe extern "C" fn release<T>(data: *mut c_void) { drop(Box::from_raw(data.cast::<T>())); }
    use native_appops_raw_abi::{WatchCallbackTable, STARTED_DESCRIPTOR, NOTED_DESCRIPTOR};
    unsafe extern "C" fn deliver(data: *const c_void, event: *const WatchEvent,
        complete: ResultCallback, output: *mut c_void, started: bool) {
        let event = &*event;
        let package = std::str::from_utf8_unchecked(std::slice::from_raw_parts(event.package, event.package_len));
        let tag = if event.has_attribution { Some(std::str::from_utf8_unchecked(
            std::slice::from_raw_parts(event.attribution, event.attribution_len))) } else { None };
        let result = if started { (*data.cast::<Started>()).opStarted(event.code, event.uid, package, tag,
            event.flags, event.mode, event.started_type, event.attribution_flags, event.attribution_chain_id) }
            else { (*data.cast::<Noted>()).opNoted(event.code, event.uid, package, tag, event.flags, event.mode) };
        match result { Ok(()) => complete(output, 0, StatusRef::OK, 0),
            Err(status) => complete(output, 0, StatusRef::borrow(&status), 0) }
    }
    unsafe extern "C" fn started_delivery(data: *const c_void, event: *const WatchEvent,
        complete: ResultCallback, output: *mut c_void) { deliver(data, event, complete, output, true); }
    unsafe extern "C" fn noted_delivery(data: *const c_void, event: *const WatchEvent,
        complete: ResultCallback, output: *mut c_void) { deliver(data, event, complete, output, false); }
    static STARTED: WatchCallbackTable = WatchCallbackTable { deliver: started_delivery };
    static NOTED: WatchCallbackTable = WatchCallbackTable { deliver: noted_delivery };
    assert!(native_framework_binder_client::attach_interface(binder,
        if started { STARTED_DESCRIPTOR } else { NOTED_DESCRIPTOR },
        Box::into_raw(Box::new(callback)).cast(),
        (if started { &STARTED } else { &NOTED } as *const WatchCallbackTable).cast(), release::<T>),
        "new AppOps callback is local");
}

fn service_watch(manager: &AppOpsManager, action: u8, operations: &[i32],
    started: Option<&Strong<dyn INativeAppOpsStartedCallback>>,
    noted: Option<&Strong<dyn INativeAppOpsNotedCallback>>) -> binder::Result<()> {
    match &manager.service {
        Service::Local(local) => {
            let callback: SpIBinder = match started { Some(callback) => callback.as_binder(),
                None => noted.expect("noted callback").as_binder() };
            let mut result: Option<binder::Result<i32>> = None;
            unsafe { (local.table::<RawAppOpsTable>().watch)(local.context(), action,
                operations.as_ptr(), operations.len(), callback.as_raw().cast(), receive,
                (&mut result as *mut Option<binder::Result<i32>>).cast()); }
            result.expect("synchronous local AppOps watch").map(|_| ())
        }
        Service::Remote(service) => match action {
            0 => service.startWatchingStarted(operations, started.unwrap()),
            1 => service.stopWatchingStarted(started.unwrap()),
            2 => service.startWatchingNoted(operations, noted.unwrap()),
            3 => service.stopWatchingNoted(noted.unwrap()),
            _ => unreachable!("internal AppOps watch action"),
        },
    }
}

/// The required Context.mainExecutor overload is projected as its actual existing Handler.
/// # Safety
/// manager/listener are live borrowed references; handler transfers one owned handle for
/// noted start and is null otherwise. All byte arrays and callbacks are synchronous borrows.
#[no_mangle]
pub unsafe extern "C" fn native_appops_manager_watch(manager: *const c_void, action: u8,
    operations: *const i32, length: usize, listener: *const SharedReference,
    callback: WatchCallback, handler: *const c_void, output: *mut c_void, complete: ResultCallback) {
    let manager = &*manager.cast::<AppOpsManager>();
    let operations = std::slice::from_raw_parts(operations, length);
    let listener = &*listener;
    let key = listener.as_reference().as_ptr() as usize;
    let handler = if handler.is_null() { None } else { Some(Handler::from_owned_native_handle(handler)) };
    let result = match action {
        0 => {
            let map = &manager.watchers.started;
            let installed = {
                let _guard = map.monitor.enter();
                let mut entries = lock(&map.entries);
                if entries.iter().any(|(id, _)| *id == key) { None } else {
                    let implementation = Started(Listener { reference: listener.clone(), callback });
                    let callback = BnNativeAppOpsStartedCallback::new_binder(implementation.clone(), BinderFeatures::default());
                    attach_callback(&callback.as_binder(), implementation, true);
                    entries.push((key, callback.clone())); Some(callback)
                }
            };
            // The inserted callback remains in the map on a service failure, as in Java.
            match installed { Some(callback) => service_watch(manager, action, operations, Some(&callback), None),
                None => Ok(()) }
        }
        1 => {
            let map = &manager.watchers.started;
            let _guard = map.monitor.enter();
            let removed = { let mut entries = lock(&map.entries);
                entries.iter().position(|(id, _)| *id == key).map(|index| entries.remove(index).1) };
            // Stop keeps the reentrant Java monitor, not the Rust data mutex, across the call.
            match removed { Some(callback) => service_watch(manager, action, operations, Some(&callback), None),
                None => Ok(()) }
        }
        2 => {
            let map = &manager.watchers.noted;
            let installed = {
                let _guard = map.monitor.enter();
                let mut entries = lock(&map.entries);
                if entries.iter().any(|(id, _)| *id == key) { None } else {
                    let executor = HandlerExecutor::new(handler.as_ref().expect("Context main Handler"));
                    let implementation = Noted { listener: Listener { reference: listener.clone(), callback }, executor };
                    let callback = BnNativeAppOpsNotedCallback::new_binder(implementation.clone(), BinderFeatures::default());
                    attach_callback(&callback.as_binder(), implementation, false);
                    entries.push((key, callback.clone())); Some(callback)
                }
            };
            match installed { Some(callback) => service_watch(manager, action, operations, None, Some(&callback)),
                None => Ok(()) }
        }
        3 => {
            let map = &manager.watchers.noted;
            let _guard = map.monitor.enter();
            let removed = { let mut entries = lock(&map.entries);
                entries.iter().position(|(id, _)| *id == key).map(|index| entries.remove(index).1) };
            match removed { Some(callback) => service_watch(manager, action, operations, None, Some(&callback)),
                None => Ok(()) }
        }
        _ => unreachable!("internal AppOps watch action"),
    };
    match result { Ok(()) => complete(output, 0, StatusRef::OK, 0),
        Err(status) => complete(output, 0, StatusRef::borrow(&status), failure_kind(&status)) }
}

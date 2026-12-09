// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Framework NetworkStatsManager.registerUsageCallback and its caller-owned UsageCallback.
//! The manager instance remains Context-cached in its DSO; each call creates a distinct
//! UsageCallbackWrapper Binder there and stores the returned request on the same callback.
#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::NetworkStatsManager;
use super::usage_abi::{NormalizedRequest, RequestRef, UsageCallbackOps};
use native_handler_runtime::CallbackFailure;
use native_network_template_client::{NetworkTemplate, retain_owner_reference};
use binder::unstable_api::{new_spibinder, AsNative};
use std::{ffi::c_void, sync::{Arc, Mutex}};

pub type UsageTask = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;
pub type UsageExecutor = Arc<dyn Fn(UsageTask) -> Result<(), CallbackFailure> + Send + Sync>;

/// Original caller subclass identity. In particular, two registrations using this same object
/// create two Binder wrappers but both assign this one `request` field (second overwrites first).
pub struct UsageCallback {
    request: Mutex<Option<UsageRequest>>,
    on_threshold: Arc<dyn Fn(NetworkTemplate) -> Result<(), CallbackFailure> + Send + Sync>,
}
impl UsageCallback {
    pub fn new(callback: impl Fn(NetworkTemplate) -> Result<(), CallbackFailure>
        + Send + Sync + 'static) -> Self {
        Self { request: Mutex::new(None), on_threshold: Arc::new(callback) }
    }
    pub fn request(&self) -> Option<UsageRequest> {
        self.request.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
}

/// One normalized DataUsageRequest returned by the service. The Template wrapper retains the
/// same shared Framework owner reference, including across request-field overwrites.
#[derive(Clone)]
pub struct UsageRequest {
    pub request_id: i32,
    pub template: NetworkTemplate,
    pub threshold_bytes: i64,
}

struct Registration {
    executor: UsageExecutor,
    callback: Mutex<Option<Arc<UsageCallback>>>,
}
unsafe extern "C" fn on_threshold(context: *mut c_void,
    template: *const c_void) -> *mut c_void {
    let registration = &*context.cast::<Registration>();
    let Some(template) = retain_owner_reference(template) else {
        return CallbackFailure::new(binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("UsageCallback request.template is null")))
            .into_owned_handle();
    };
    let callback = registration.callback.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let Some(callback) = callback else {
        native_log_output::error(native_log_output::MAIN, "NetworkStatsManager",
            "onThresholdReached with released callback");
        return std::ptr::null_mut();
    };
    let invoke = Arc::clone(&callback.on_threshold);
    match (registration.executor)(Box::new(move || invoke(template))) {
        Ok(()) => std::ptr::null_mut(),
        Err(error) => error.into_owned_handle(),
    }
}
unsafe extern "C" fn on_released(context: *mut c_void) {
    *(*context.cast::<Registration>()).callback.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}
unsafe extern "C" fn release(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Registration>()));
}
const CALLBACK_OPS: UsageCallbackOps = UsageCallbackOps {
    on_threshold, on_released, release,
};

extern "C" {
    fn native_network_stats_manager_note_uid_foreground(
        manager: *const c_void, uid: i32, foreground: bool,
    ) -> *mut c_void;
    fn native_network_stats_manager_new_usage_callback(
        callback_context: *mut c_void, callback_ops: UsageCallbackOps,
    ) -> *mut binder::unstable_api::AIBinder;
    fn native_network_stats_manager_register_usage_callback(
        manager: *const c_void, package: *const u16, package_len: usize,
        template: *const c_void, threshold_bytes: i64,
        callback_binder: *mut binder::unstable_api::AIBinder,
        output: *mut NormalizedRequest,
    ) -> *mut c_void;
    fn native_network_stats_manager_unregister_usage_request(
        manager: *const c_void, request: RequestRef,
    ) -> *mut c_void;
    fn native_network_stats_manager_force_update(manager: *const c_void) -> *mut c_void;
    fn native_network_stats_manager_set_default_global_alert(
        manager: *const c_void, alert_bytes: i64,
    ) -> *mut c_void;
}

impl NetworkStatsManager {
    /// Original API delegates to this same Context-cached manager and Service.
    pub fn note_uid_foreground(&self, uid: i32, foreground: bool)
        -> Result<(), CallbackFailure> {
        let error = unsafe { native_network_stats_manager_note_uid_foreground(
            self.0.as_ptr(), uid, foreground) };
        if error.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
    }
    /// Original NetworkStatsManager.forceUpdate delegates to its constructor-cached service.
    pub fn force_update(&self) -> Result<(), CallbackFailure> {
        let error = unsafe { native_network_stats_manager_force_update(self.0.as_ptr()) };
        if error.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
    }

    /// Original hidden setDefaultGlobalAlert delegates the unmodified input to the cached
    /// INetworkStatsService; only the Service owns permission, clamp and persistence state.
    pub fn set_default_global_alert(&self, alert_bytes: i64)
        -> Result<(), CallbackFailure> {
        let error = unsafe { native_network_stats_manager_set_default_global_alert(
            self.0.as_ptr(), alert_bytes) };
        if error.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
    }

    /// Original requireNonNull(template/callback/executor) are represented by Rust references,
    /// then DataUsageRequest and a fresh UsageCallbackWrapper are constructed before evaluating
    /// Context.getOpPackageName. The supplied package closure performs that original lookup.
    pub fn register_usage_callback(
        &self, template: &NetworkTemplate, threshold_bytes: i64,
        executor: UsageExecutor, callback: &Arc<UsageCallback>,
        op_package_name: impl FnOnce() -> Result<String, CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        let registration = Box::new(Registration {
            executor, callback: Mutex::new(Some(Arc::clone(callback))),
        });
        let mut wrapper = unsafe { new_spibinder(
            native_network_stats_manager_new_usage_callback(
                Box::into_raw(registration).cast(), CALLBACK_OPS)) }
            .expect("UsageCallbackWrapper Binder allocation");
        let package: Vec<u16> = op_package_name()?.to_utf16_vec();
        let mut normalized = NormalizedRequest::default();
        let error = unsafe { native_network_stats_manager_register_usage_callback(
            self.0.as_ptr(), package.as_ptr(), package.len(), template.as_owner_reference(),
            threshold_bytes, wrapper.as_native_mut(),
            &mut normalized) };
        if !error.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(error) });
        }
        *callback.request.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(UsageRequest { request_id: normalized.request_id,
                template: template.clone(), threshold_bytes: normalized.threshold_bytes });
        Ok(())
    }

    /// Original validation reads the mutable callback.request field once. In NPMS the second
    /// registration overwrites it, so unregistering the shared callback targets the Wi-Fi
    /// request only, leaving the earlier mobile wrapper independently registered.
    pub fn unregister_usage_callback(&self, callback: &Arc<UsageCallback>)
        -> Result<(), CallbackFailure> {
        let request = callback.request().filter(|request| request.request_id != 0)
            .ok_or_else(|| CallbackFailure::new(binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("Invalid UsageCallback"))))?;
        let error = unsafe { native_network_stats_manager_unregister_usage_request(
            self.0.as_ptr(), RequestRef { request_id: request.request_id,
                template: request.template.as_owner_reference(),
                threshold_bytes: request.threshold_bytes }) };
        if error.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
    }
}

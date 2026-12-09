// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ExplicitHealthCheckService wrapper and asynchronous main Handler owner.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub(crate) mod wire;
pub mod abi;
use abi::{PackageConfigView, ServiceCallbacks, StringView};
use binder::{BinderFeatures, Interface, Strong};
use binder::binder_impl::BorrowedParcel;
use binder::unstable_api::{AIBinder, AsNative};
use crate::native_bundle_object::{BundleReference as Bundle, Parcelable};
use native_handler_runtime::{CallbackFailure, HandlerError, Looper, MessageOptions, TypedEventDispatcher, TypedHandler};
use crate::native_remote_callback_client::RemoteCallback;
use std::{ffi::c_void, sync::{Arc, Mutex}};
use wire::{BnExplicitHealthCheckService, IExplicitHealthCheckService, PackageConfig};
extern "C" { fn AIBinder_incStrong(binder: *mut AIBinder); }

struct Callbacks(ServiceCallbacks);
impl Drop for Callbacks { fn drop(&mut self) { unsafe { (self.0.release)(self.0.data) } } }
struct Core {
    callbacks: Callbacks,
    handler: Mutex<Option<TypedHandler<Arc<Request>>>>,
    passed_callback: Mutex<Option<RemoteCallback>>,
    // Original enclosing Service.mApplication, retained by the escaping wrapper.
    application_root: Mutex<Option<native_application_abi::SharedReference>>,
}
enum Operation {
    SetCallback(Option<RemoteCallback>), Request(Option<String>), Cancel(Option<String>),
    Supported(Option<RemoteCallback>), Requested(Option<RemoteCallback>),
}
// Message.obj owns the Service lease; the Handler dispatcher owns no Core/backreference.
struct Request { service: Arc<Core>, operation: Operation }
struct Dispatcher;
impl TypedEventDispatcher<Arc<Request>> for Dispatcher {
    fn dispatch(&self, request: Arc<Request>) { let _ = self.try_dispatch(request); }
    fn try_dispatch(&self, request: Arc<Request>) -> Result<(), CallbackFailure> {
        request.service.dispatch(&request.operation)
    }
}
fn native_gap(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
// The original callback.sendResult dereference. Capture at this producer, not when the
// Handler or Binder boundary later reports the already-owned exception.
fn null_dereference_failure() -> CallbackFailure {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view),
        root_view: None, get_cause: None, unknown_host: false, dead_system: false,
        java_error: false, thread_death: false, runtime_exception: true,
    };
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(native_throwable_text_abi::Description::utf8(
            "java.lang.NullPointerException", None), native_stack_trace_capture()),
        (&READOUT as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    native_binder_death::failure::status_to_callback_failure(
        binder::Status::new_exception(binder::ExceptionCode::NULL_POINTER, None)
            .with_local_exception(original))
}
fn result_handle(handle: *mut c_void) -> Result<(), CallbackFailure> {
    if handle.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(handle) }) }
}
unsafe fn read_name(view: StringView) -> Option<String> {
    if view.data.is_null() { None } else {
        Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(view.data, view.length)).to_owned())
    }
}
impl Core {
    fn dispatch(&self, operation: &Operation) -> Result<(), CallbackFailure> {
        let callbacks = &self.callbacks.0;
        match operation {
            Operation::SetCallback(callback) => {
                *self.passed_callback.lock().unwrap_or_else(|e| e.into_inner()) = callback.clone();
            }
            Operation::Request(package) => {
                let view = StringView { data: package.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
                    length: package.as_ref().map_or(0, |p| p.len()) };
                result_handle(unsafe { (callbacks.request)(callbacks.data, view) })?;
            }
            Operation::Cancel(package) => {
                let view = StringView { data: package.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
                    length: package.as_ref().map_or(0, |p| p.len()) };
                result_handle(unsafe { (callbacks.cancel)(callbacks.data, view) })?;
            }
            Operation::Supported(callback) => {
                unsafe extern "C" fn receive(output: *mut c_void, values: *const PackageConfigView, count: usize) {
                    let values = if count == 0 { &[][..] } else { std::slice::from_raw_parts(values, count) };
                    *output.cast::<Option<Vec<Option<PackageConfig>>>>() = Some(values.iter().map(|row|
                        Some(PackageConfig { package_name: read_name(row.package_name),
                            health_check_timeout_millis: row.timeout_millis })).collect());
                }
                let mut values: Option<Vec<Option<PackageConfig>>> = None;
                result_handle(unsafe { (callbacks.supported)(callbacks.data, receive,
                    (&mut values as *mut Option<Vec<Option<PackageConfig>>>).cast()) })?;
                let values = values.ok_or_else(|| native_gap("ExplicitHealthCheckService subclass supported-list response missing"))?;
                let bundle = Bundle::new();
                bundle.put_parcelable_array_list(Some(wire::EXTRA_SUPPORTED_PACKAGES),
                    values.into_iter().map(|value| value.map(package_config_parcelable)).collect())?;
                let bundle = unsafe { native_bundle_object_client::Bundle::from_owned(bundle.into_owned_handle()) };
                callback.as_ref().ok_or_else(null_dereference_failure)?
                    .send_result(Some(&bundle))?;
            }
            Operation::Requested(callback) => {
                unsafe extern "C" fn receive(output: *mut c_void, values: *const StringView, count: usize) {
                    let values = if count == 0 { &[][..] } else { std::slice::from_raw_parts(values, count) };
                    *output.cast::<Option<Vec<Option<String>>>>() = Some(values.iter().map(|row| read_name(*row)).collect());
                }
                let mut values: Option<Vec<Option<String>>> = None;
                result_handle(unsafe { (callbacks.requested)(callbacks.data, receive,
                    (&mut values as *mut Option<Vec<Option<String>>>).cast()) })?;
                let values = values.ok_or_else(|| native_gap("ExplicitHealthCheckService subclass requested-list response missing"))?;
                let bundle = Bundle::new();
                bundle.put_string_array_list(Some(wire::EXTRA_REQUESTED_PACKAGES),
                    values.into_iter().map(|value| value.map(|value| value.to_utf16_vec())).collect())?;
                let bundle = unsafe { native_bundle_object_client::Bundle::from_owned(bundle.into_owned_handle()) };
                callback.as_ref().ok_or_else(null_dereference_failure)?
                    .send_result(Some(&bundle))?;
            }
        }
        Ok(())
    }
    fn post(self: &Arc<Self>, operation: Operation) -> binder::Result<()> {
        let handler = self.handler.lock().unwrap_or_else(|e| e.into_inner()).clone()
            .expect("original constructor-assigned ExplicitHealthCheckService Handler");
        let source = self.application_root.lock().unwrap_or_else(|e| e.into_inner()).clone()
            .ok_or_else(|| native_binder_death::failure::callback_failure_to_status(
                native_gap("ExplicitHealthCheckService wrapper was not bound to its original Application")))?;
        let request = Arc::new(Request { service: self.clone(), operation });
        match handler.send_message_with_source(request, MessageOptions::default(), source.as_reference()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => {
                if let Some(original) = error.uncaught() { unsafe { native_thread_client::pend_uncaught(original) }; }
                Err(binder::StatusCode::FAILED_TRANSACTION.into())
            }
            Err(HandlerError::NullTokenOnSharedHandler) => Err(binder::StatusCode::BAD_VALUE.into()),
        }
    }
}
// Same Framework PackageConfig object and Parcelable body. These operations stay in the
// permanently resident Framework owner; APP callbacks never receive a Rust struct/table.
fn package_config_parcelable(value: PackageConfig) -> Arc<Parcelable> {
    use native_bundle_object_abi::{ParcelableOps, ParcelableReference, ParcelResult, Text};
    // API: M:android.service.watchdog.ExplicitHealthCheckService.PackageConfig#writeToParcel(android.os.Parcel,int)
    unsafe extern "C" fn clone_reference(value: *const c_void) -> *const c_void {
        Arc::increment_strong_count(value.cast::<PackageConfig>()); value
    }
    // API: M:android.service.watchdog.ExplicitHealthCheckService.PackageConfig#writeToParcel(android.os.Parcel,int)
    unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<PackageConfig>())); }
    // API: M:android.service.watchdog.ExplicitHealthCheckService.PackageConfig#writeToParcel(android.os.Parcel,int)
    unsafe extern "C" fn class_name(_: *const c_void) -> Text {
        Text { data: wire::PACKAGE_CONFIG_CLASS.as_ptr(), length: wire::PACKAGE_CONFIG_CLASS.len() }
    }
    // API: M:android.service.watchdog.ExplicitHealthCheckService.PackageConfig#writeToParcel(android.os.Parcel,int)
    unsafe extern "C" fn write(value: *const c_void, parcel: *mut c_void, _: i32) -> ParcelResult {
        let result = (|| {
            let mut parcel = BorrowedParcel::from_raw(parcel.cast()).ok_or(binder::StatusCode::BAD_VALUE)?;
            (*value.cast::<PackageConfig>()).write_to_parcel(&mut parcel)
        })();
        ParcelResult { status: result.err().map_or(0, |error| error as i32), failure: std::ptr::null_mut() }
    }
    // API: M:android.service.watchdog.ExplicitHealthCheckService.PackageConfig#describeContents()
    unsafe extern "C" fn describe_contents(_: *const c_void) -> i32 { 0 }
    static OPS: ParcelableOps = ParcelableOps { clone_reference, release, class_name, write, describe_contents };
    Arc::new(unsafe { Parcelable::from_owned(ParcelableReference {
        object: Arc::into_raw(Arc::new(value)).cast(), operations: &OPS }) })
}
struct Endpoint(Arc<Core>);
impl Interface for Endpoint {}
impl IExplicitHealthCheckService for Endpoint {
    fn set_callback(&self, callback: Option<RemoteCallback>) -> binder::Result<()> { self.0.post(Operation::SetCallback(callback)) }
    fn request(&self, package: Option<String>) -> binder::Result<()> { self.0.post(Operation::Request(package)) }
    fn cancel(&self, package: Option<String>) -> binder::Result<()> { self.0.post(Operation::Cancel(package)) }
    fn get_supported_packages(&self, callback: Option<RemoteCallback>) -> binder::Result<()> { self.0.post(Operation::Supported(callback)) }
    fn get_requested_packages(&self, callback: Option<RemoteCallback>) -> binder::Result<()> { self.0.post(Operation::Requested(callback)) }
}
struct Service { wrapper: Strong<dyn IExplicitHealthCheckService>, core: Arc<Core> }

#[no_mangle]
/// # Safety
/// `callbacks` addresses a valid table with live data/resident functions and paired reference
/// operations. `output` addresses a writable handle slot, consumed only on successful return.
pub unsafe extern "C" fn native_explicit_health_check_service_new(callbacks: *const ServiceCallbacks,
    output: *mut *mut c_void) -> *mut c_void {
    let callbacks = *callbacks;
    (callbacks.retain)(callbacks.data);
    let core = Arc::new(Core { callbacks: Callbacks(callbacks), handler: Mutex::new(None),
        passed_callback: Mutex::new(None), application_root: Mutex::new(None) });
    // Java field construction creates mWrapper before the final async main Handler.
    let wrapper = BnExplicitHealthCheckService::new_binder(Endpoint(core.clone()), BinderFeatures::default());
    let Some(queue) = Looper::main_queue() else {
        return native_gap("ExplicitHealthCheckService construction has no main Looper").into_owned_handle();
    };
    *core.handler.lock().unwrap_or_else(|e| e.into_inner()) = Some(queue.create_handler(true, false).typed(Arc::new(Dispatcher)));
    *output = Box::into_raw(Box::new(Service { wrapper, core })).cast();
    std::ptr::null_mut()
}
#[no_mangle]
/// # Safety
/// `service` is its live constructor handle; `source` is the same image-issued
/// Application binding from this Service's real onBind. Success writes one owned
/// Binder; failure leaves output untouched. Code outlives callback/root release.
pub unsafe extern "C" fn native_explicit_health_check_service_binder(service: *mut c_void,
    source: *const native_application_abi::SourceBinding, output: *mut *mut AIBinder) -> *mut c_void {
    if source.is_null() || output.is_null() {
        return native_gap("ExplicitHealthCheckService onBind omitted its source/output").into_owned_handle();
    }
    let source = &*source;
    let Some(root) = source.rooted_shared() else {
        return native_gap("ExplicitHealthCheckService onBind source retired").into_owned_handle();
    };
    let service = &*service.cast::<Service>();
    *service.core.application_root.lock().unwrap_or_else(|e| e.into_inner()) = Some(root);
    let binder = service.wrapper.as_binder();
    let raw = binder.as_native().cast_mut();
    AIBinder_incStrong(raw);
    output.write(raw);
    std::ptr::null_mut()
}
#[no_mangle]
/// # Safety
/// `service` is one live owned new handle, destroyed exactly once. Binder/queued-work leases
/// retain their independent original service references after this handle is released.
pub unsafe extern "C" fn native_explicit_health_check_service_destroy(service: *mut c_void) {
    drop(Box::from_raw(service.cast::<Service>()));
}

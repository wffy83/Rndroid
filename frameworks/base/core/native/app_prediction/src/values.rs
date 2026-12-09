// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected original android.app.prediction value constructors/builders.
//! This fragment belongs to framework.jar; APPs receive the same opaque
//! allocation, never a copied AppTarget/AppTargetEvent implementation.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard}};

/// Original AppTargetId fields; selected constructor retains the String even
/// before a getter is selected by a real consumer.
pub struct AppTargetId { _id: Option<Arc<Vec<u16>>> }
struct TargetFields {
    id: Arc<Value>, package: Arc<Vec<u16>>, user: i32,
    class_name: Option<Arc<Vec<u16>>>, rank: i32,
}
struct TargetBuilder(Mutex<TargetFields>);
/// Original immutable target; its strong fields remain live until retirement.
pub struct AppTarget { _fields: TargetFields }
struct EventFields { target: Option<Arc<Value>>, location: Option<Arc<Vec<u16>>>, action: i32 }
struct EventBuilder(Mutex<EventFields>);
/// Original immutable event; its target and location remain strongly retained.
pub struct AppTargetEvent { _fields: EventFields }
// Canonical owner allocation, with the real finite declaring class retained
// alongside its fields. Class checks do not rely on monomorphized addresses.
enum Value { Id(AppTargetId), TargetBuilder(TargetBuilder), Target(AppTarget),
    EventBuilder(EventBuilder), Event(AppTargetEvent) }

unsafe fn clone_arc(data: *const c_void) -> Arc<Value> {
    Arc::increment_strong_count(data.cast::<Value>());
    Arc::from_raw(data.cast::<Value>())
}
// Named C-layout issuer operations used by BOTH reference creation and proof.
// API: C:android.app.prediction.AppTargetId#<init>(String)
unsafe extern "C" fn retain_value(data: *const c_void) { Arc::increment_strong_count(data.cast::<Value>()); }
// API: C:android.app.prediction.AppTargetId#<init>(String)
unsafe extern "C" fn release_value(data: *const c_void) { drop(Arc::from_raw(data.cast::<Value>())); }
fn original_reference(value: Value) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(value)).cast(), retain_value, release_value, VALUE_REFERENCE_CLASS.identity()) }
}
unsafe fn acquire_original(value: &Reference) -> Result<Arc<Value>, CallbackFailure> {
    if !value.has_class(VALUE_REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(InvalidPredictionValue));
    }
    Ok(clone_arc(value.as_ptr()))
}
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe fn text(data: *const u16, length: usize, present: bool)
    -> Result<Option<Arc<Vec<u16>>>, CallbackFailure> {
    if !present { return Ok(None); }
    let mut value = Vec::new();
    value.try_reserve_exact(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    if length != 0 { value.extend_from_slice(std::slice::from_raw_parts(data, length)); }
    Ok(Some(Arc::new(value)))
}

/// Original AppTargetId(String), retaining the nullable same String value.
/// # Safety
/// Present UTF-16 spans and canonical receiver references stay live through
/// this synchronous call. Output, when present, is writable uninitialized
/// Reference storage; success transfers one original object, failure one CF.
// API: C:android.app.prediction.AppTargetId#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_app_target_id_sdk_new(data: *const u16, length: usize,
    present: bool, output: *mut Reference) -> *mut c_void { finish((|| {
    // Original ctor stores even a null String; @NonNull is not a runtime check.
    output.write(original_reference(Value::Id(AppTargetId { _id: text(data, length, present)? })));
    Ok(())
})()) }
/// Original AppTarget.Builder constructor, with its actual validation order.
/// # Safety
/// Present UTF-16 spans and canonical receiver references stay live through
/// this synchronous call. Output, when present, is writable uninitialized
/// Reference storage; success transfers one original object, failure one CF.
// API: C:android.app.prediction.AppTarget.Builder#<init>(android.app.prediction.AppTargetId,String,android.os.UserHandle)
#[no_mangle]
pub unsafe extern "C" fn native_app_target_builder_sdk_new(id: *const Reference,
    package: *const u16, length: usize, package_present: bool, user: i32, user_present: bool,
    output: *mut Reference) -> *mut c_void { finish((|| {
    let id = acquire_original(id.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
    if !matches!(&*id, Value::Id(_)) { return Err(CallbackFailure::new(InvalidPredictionValue)); }
    let package = text(package, length, package_present)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !user_present { return Err(native_throwable_sdk::null_pointer_failure()); }
    output.write(original_reference(Value::TargetBuilder(TargetBuilder(Mutex::new(TargetFields {
        id, package, user, class_name: None, rank: 0 })))));
    Ok(())
})()) }
/// Original setClassName on the same mutable builder.
/// # Safety
/// Present UTF-16 spans and canonical receiver references stay live through
/// this synchronous call. Output, when present, is writable uninitialized
/// Reference storage; success transfers one original object, failure one CF.
// API: M:android.app.prediction.AppTarget.Builder#setClassName(String)
#[no_mangle]
pub unsafe extern "C" fn native_app_target_builder_sdk_set_class(receiver: *const Reference,
    data: *const u16, length: usize, present: bool) -> *mut c_void { finish((|| {
    let object = acquire_original(&*receiver)?;
    let Value::TargetBuilder(receiver) = &*object else { return Err(CallbackFailure::new(InvalidPredictionValue)); };
    let name = text(data, length, present)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let retired = std::mem::replace(&mut lock(&receiver.0).class_name, Some(name));
    drop(retired);
    Ok(())
})()) }
/// Original build creates a target retaining the same identifier fields.
/// # Safety
/// Present UTF-16 spans and canonical receiver references stay live through
/// this synchronous call. Output, when present, is writable uninitialized
/// Reference storage; success transfers one original object, failure one CF.
// API: M:android.app.prediction.AppTarget.Builder#build()
#[no_mangle]
pub unsafe extern "C" fn native_app_target_builder_sdk_build(receiver: *const Reference,
    output: *mut Reference) -> *mut c_void { finish((|| {
    let object = acquire_original(&*receiver)?;
    let Value::TargetBuilder(receiver) = &*object else { return Err(CallbackFailure::new(InvalidPredictionValue)); };
    let fields = lock(&receiver.0);
    // This selected three-argument constructor has already checked package.
    // build creates a NEW target, while retaining the SAME AppTargetId object.
    let fields = TargetFields { id: fields.id.clone(), package: fields.package.clone(), user: fields.user,
        class_name: fields.class_name.clone(), rank: fields.rank };
    output.write(original_reference(Value::Target(AppTarget { _fields: fields })));
    Ok(())
})()) }
/// Original event-builder constructor retaining the same nullable target.
/// # Safety
/// Present UTF-16 spans and canonical receiver references stay live through
/// this synchronous call. Output, when present, is writable uninitialized
/// Reference storage; success transfers one original object, failure one CF.
// API: C:android.app.prediction.AppTargetEvent.Builder#<init>(android.app.prediction.AppTarget,int)
#[no_mangle]
pub unsafe extern "C" fn native_app_target_event_builder_sdk_new(target: *const Reference,
    action: i32, output: *mut Reference) -> *mut c_void { finish((|| {
    let target = target.as_ref().map(|target| acquire_original(target)).transpose()?;
    if target.as_ref().map_or(false, |target| !matches!(&**target, Value::Target(_))) {
        return Err(CallbackFailure::new(InvalidPredictionValue));
    }
    output.write(original_reference(Value::EventBuilder(EventBuilder(Mutex::new(EventFields {
        target, location: None, action })))));
    Ok(())
})()) }
/// Original setLaunchLocation stores the same nullable String value.
/// # Safety
/// Present UTF-16 spans and canonical receiver references stay live through
/// this synchronous call. Output, when present, is writable uninitialized
/// Reference storage; success transfers one original object, failure one CF.
// API: M:android.app.prediction.AppTargetEvent.Builder#setLaunchLocation(String)
#[no_mangle]
pub unsafe extern "C" fn native_app_target_event_builder_sdk_set_location(receiver: *const Reference,
    data: *const u16, length: usize, present: bool) -> *mut c_void { finish((|| {
    let object = acquire_original(&*receiver)?;
    let Value::EventBuilder(receiver) = &*object else { return Err(CallbackFailure::new(InvalidPredictionValue)); };
    let location = text(data, length, present)?;
    let retired = std::mem::replace(&mut lock(&receiver.0).location, location);
    drop(retired);
    Ok(())
})()) }
/// Original event build creates a distinct event with the same captures.
/// # Safety
/// Present UTF-16 spans and canonical receiver references stay live through
/// this synchronous call. Output, when present, is writable uninitialized
/// Reference storage; success transfers one original object, failure one CF.
// API: M:android.app.prediction.AppTargetEvent.Builder#build()
#[no_mangle]
pub unsafe extern "C" fn native_app_target_event_builder_sdk_build(receiver: *const Reference,
    output: *mut Reference) -> *mut c_void { finish((|| {
    let object = acquire_original(&*receiver)?;
    let Value::EventBuilder(receiver) = &*object else { return Err(CallbackFailure::new(InvalidPredictionValue)); };
    let fields = lock(&receiver.0);
    let fields = EventFields { target: fields.target.clone(), location: fields.location.clone(), action: fields.action };
    output.write(original_reference(Value::Event(AppTargetEvent { _fields: fields })));
    Ok(())
})()) }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }
#[derive(Debug)]
struct InvalidPredictionValue;
impl std::fmt::Display for InvalidPredictionValue {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("NativeBoundary: prediction API received a different original value issuer")
    }
}
impl std::error::Error for InvalidPredictionValue {}

static VALUE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

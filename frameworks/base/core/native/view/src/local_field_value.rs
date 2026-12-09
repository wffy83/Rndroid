// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! MAIN carrier for self-owned APP data. The real Rust object owns its
//! dependencies directly; this value only keeps it alive and releases it on MAIN.
use native_application_abi::{LocalFieldValue,Reference,SharedReference};
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::{Looper,MainQueueLocalLease};
use std::{ffi::c_void,rc::Rc,sync::{Arc,Weak}};
struct Local{object:Reference}
struct Value{local:MainQueueLocalLease<Local>}
enum LocalHandle { Strong(Arc<Value>), Weak(Weak<Value>) }
impl LocalHandle {
    fn value(&self) -> Option<Arc<Value>> { match self {
        Self::Strong(value) => Some(value.clone()),
        Self::Weak(value) => value.upgrade(),
    } }
}
// API: M:java.lang.ThreadLocal#get(), M:android.util.SparseArray#get(int), C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<LocalHandle>());}
// API: M:java.lang.ThreadLocal#get(), M:android.util.SparseArray#get(int), C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<LocalHandle>()));}
// API: M:java.lang.ThreadLocal#get(), M:android.util.SparseArray#get(int), C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn borrow(data:*const c_void,out:*mut *const Reference)->*mut c_void{
    if !Looper::is_current_main_thread(){return crate::native_view::construction::unpaired(
        "MAIN field value borrowed outside its actual owner").into_owned_handle();}
    let LocalHandle::Strong(value) = &*data.cast::<LocalHandle>() else {
        return crate::native_view::construction::unpaired("MAIN field borrow requires its owning value").into_owned_handle();
    };
    // The owner keeps this value alive after this callback returns.
    let local = match value.local.try_borrow_on_owner() {
        Ok(local) => local,
        Err(error) => return CallbackFailure::new(error).into_owned_handle(),
    };
    out.write(&local.object);
    std::ptr::null_mut()
}
// API: M:java.lang.ThreadLocal#set(T), M:android.util.SparseArray#put(int,E), C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn upgrade(data:*const c_void,out:*mut LocalFieldValue)->*mut c_void{
    let Some(value) = (*data.cast::<LocalHandle>()).value() else {
        return crate::native_view::construction::unpaired(
            "non-null MAIN field value lost its original holder").into_owned_handle();
    };
    out.write(issued_value(value));
    std::ptr::null_mut()
}
fn checked_owner(owner:&Reference)->Result<&LocalHandle,CallbackFailure>{
    if !owner.has_class(native_application_abi::ReferenceClass::LOCAL_FIELD_VALUE) {
        return Err(crate::native_view::construction::unpaired("local field value has another original Frame issuer"));
    }
    Ok(unsafe { &*owner.as_ptr().cast::<LocalHandle>() })
}
fn checked(value: &LocalFieldValue) -> Result<Arc<Value>, CallbackFailure> {
    checked_owner(value.owner().as_reference())?.value().ok_or_else(||crate::native_view::construction::unpaired(
        "non-null MAIN field value lost its original holder"))
}
/// Check an independently owning MAIN value at a migrated callback boundary.
/// The actual Rust object owns its dependencies; a weak declaration or a legacy
/// field graph cannot stand in for that responsibility. No graph is acquired.
pub fn require_owned(value: &LocalFieldValue) -> Result<(), CallbackFailure> {
    if !matches!(checked_owner(value.owner().as_reference())?, LocalHandle::Strong(_)) {
        return Err(crate::native_view::construction::unpaired("callback requires the owning MAIN value"));
    }
    Ok(())
}
/// Hold the actual non-View owner allocation and its MAIN value together.
/// # Safety
/// physical names the same original enclosing allocation as `value`.
pub unsafe fn source_for_owner(value: &LocalFieldValue,
    physical: Arc<dyn std::any::Any + Send + Sync>, _identity: usize)
    -> Result<native_application_abi::SourceLease, CallbackFailure> {
    let actual = checked(value)?;
    Ok(native_application_abi::SourceLease::Rust(Arc::new((physical, actual))))
}
fn checked_main_object(object: Option<&Reference>) -> Result<&Reference, CallbackFailure> {
    if !Looper::is_current_main_thread(){return Err(crate::native_view::construction::unpaired(
        "MAIN declaring-field construction outside its actual owner"));}
    let object=object.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if object.as_ptr().is_null(){return Err(native_throwable_sdk::null_pointer_failure());}
    Ok(object)
}
unsafe fn owned_value(object:&Reference)->LocalFieldValue {
    let local=MainQueueLocalLease::from_main_rc(Rc::new(Local{object:object.clone()}));
    issued_value(Arc::new(Value{local}))
}
/// The Application-issued MAIN value operation for self-owned APP data.
pub fn main_value_issue() -> native_application_abi::fields::LocalValueIssue { issue }
// API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn issue(object:*const Reference,out:*mut LocalFieldValue)->*mut c_void{
    let result=(||{
        let object=checked_main_object(object.as_ref())?;
        out.write(owned_value(object));Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

// Both constructor and successful root return metadata for this SAME Value.
// This never creates another local target/capability or field publisher.
fn issued_value(value:Arc<Value>)->LocalFieldValue{
    let binding=unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(LocalHandle::Weak(Arc::downgrade(&value)))).cast(),retain,release, native_application_abi::ReferenceClass::LOCAL_FIELD_VALUE) };
    let owner=unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(LocalHandle::Strong(value))).cast(),retain,release, native_application_abi::ReferenceClass::LOCAL_FIELD_VALUE) };
    // LocalHandle is atomic metadata. MainQueueLocalLease retains and retires the actual Rc.
    unsafe {
        LocalFieldValue::from_owner_parts(
            SharedReference::from_owned(owner), borrow, upgrade, SharedReference::from_owned(binding),
        )
    }
}

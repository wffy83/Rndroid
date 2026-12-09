// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! References to the sole shared PersistableBundle owner. No map or codec lives in clients.
#[cfg(native_framework_libcore)]
use crate::native_persistable_bundle_abi;
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative, StatusCode};
use native_persistable_bundle_abi as abi;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// One strong reference to the same original Framework PersistableBundle object.
#[derive(Debug)]
pub struct PersistableBundle(*const c_void);
unsafe impl Send for PersistableBundle {}
unsafe impl Sync for PersistableBundle {}
impl Clone for PersistableBundle {
    fn clone(&self) -> Self { unsafe { Self::from_borrowed(self.0) } }
}
impl Drop for PersistableBundle { fn drop(&mut self) { unsafe { abi::native_pb_release(self.0); } } }
impl Default for PersistableBundle { fn default() -> Self { Self::new() } }
/// The existing public API value projection; nested bundles retain their original identity.
#[derive(Clone, Debug)]
pub enum Value {
    /// Original null value, distinct from an absent key.
    Null,
    /// Original String value.
    String(String),
    /// Original int value.
    Integer(i32),
    /// Original long value.
    Long(i64),
    /// Original double bits.
    Double(f64),
    /// Original boolean value.
    Boolean(bool),
    /// A retained reference to the original nested PersistableBundle.
    Bundle(PersistableBundle),
}
fn text(value: Option<&str>) -> abi::Text { value.map(abi::Text::new).unwrap_or_else(abi::Text::null) }
unsafe fn value(view: abi::Value) -> Option<Value> {
    Some(match view.tag {
        -2 => return None, -1 => Value::Null,
        0 => Value::String(view.text.read().unwrap().to_owned()),
        1 => Value::Integer(view.bits as i32), 6 => Value::Long(view.bits),
        8 => Value::Double(f64::from_bits(view.bits as u64)), 9 => Value::Boolean(view.bits != 0),
        25 => Value::Bundle(PersistableBundle::from_borrowed(view.bundle)),
        _ => unreachable!("shared owner value tag"),
    })
}
fn status(code: i32) -> Result<(), StatusCode> {
    binder::binder_impl::status_result(code)
}
fn callback_result(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
impl PersistableBundle {

    /// Original BaseBundle.getString(key, default), with the SAME owner's cast/log behavior.
    pub fn get_string(&self, key: Option<&str>, default: Option<&str>)
        -> Result<Option<String>, native_handler_runtime::CallbackFailure> {
        extern "C" {
            fn native_pb_sdk_get_string_default(value: *const c_void, key: abi::Text,
                default: abi::Text, output: *mut c_void, receive: abi::TextReceiver) -> *mut c_void;
        }
        // API: M:android.os.BaseBundle#getString(String,String)
        unsafe extern "C" fn receive(output: *mut c_void, value: abi::Text) {
            *output.cast::<Option<Option<String>>>() = Some(value.read().map(str::to_owned));
        }
        let mut output = None;
        let failure = unsafe { native_pb_sdk_get_string_default(self.0, text(key), text(default),
            (&mut output as *mut Option<Option<String>>).cast(), receive) };
        if failure.is_null() { Ok(output.expect("synchronous original getString result")) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Allocates the original empty mutable PersistableBundle in its shared owner.
    pub fn new() -> Self { Self(unsafe { abi::native_pb_new() }) }
    /// Borrowed owner identity; the caller must retain it before this reference is dropped.
    pub fn as_owner_reference(&self) -> *const c_void { self.0 }
    /// One owned SDK lease of this same PersistableBundle, without copying its contents.
    /// The two callback addresses are the original resident owner exports, not APP thunks.
    pub fn as_reference(&self) -> native_application_abi::Reference {
        unsafe { abi::native_pb_retain(self.0); }
        unsafe { native_application_abi::Reference::from_class_parts(
            self.0, abi::native_pb_retain, abi::native_pb_release, native_application_abi::ReferenceClass::PERSISTABLE_BUNDLE) }
    }
    /// Retains a live SDK lease only when it names this exact PersistableBundle owner.
    ///
    /// # Safety
    /// reference was produced from this original owner, and remains live through this call.
    /// Matching operations do not make arbitrary foreign data safe to interpret.
    pub unsafe fn from_borrowed_reference(reference: &native_application_abi::Reference)
        -> Option<Self> {
        if !reference.has_class(native_application_abi::ReferenceClass::PERSISTABLE_BUNDLE) {
            return None;
        }
        Some(Self::from_borrowed(reference.as_ptr()))
    }
    /// Adopts one original owned handle without changing its reference count or contents.
    ///
    /// # Safety
    /// value is one non-null, unconsumed owned reference issued by this shared owner.
    pub unsafe fn from_owned(value: *const c_void) -> Self { Self(value) }
    /// Retains one reference to the same original object.
    /// # Safety
    /// `value` must be a live, non-null handle borrowed from this shared owner.
    pub unsafe fn from_borrowed(value: *const c_void) -> Self { abi::native_pb_retain(value); Self(value) }
    /// Original map size, including the owner's original unparcel transition.
    pub fn len(&self) -> Result<usize, CallbackFailure> {
        let mut output = 0;
        callback_result(unsafe { abi::native_pb_len(self.0, &mut output) })?;
        Ok(output)
    }
    /// Original map emptiness on this same object.
    pub fn is_empty(&self) -> Result<bool, CallbackFailure> { self.len().map(|size| size == 0) }
    /// Original shallow-copy constructor; nested objects keep their identity.
    pub fn shallow_copy(&self) -> Result<Self, CallbackFailure> { self.copy(false) }
    /// Original deep copy through the same owner's recursive rules.
    pub fn deep_copy(&self) -> Result<Self, CallbackFailure> { self.copy(true) }
    fn copy(&self, deep: bool) -> Result<Self, CallbackFailure> {
        let mut output = std::ptr::null();
        callback_result(unsafe { abi::native_pb_copy(self.0, deep, &mut output) })?;
        Ok(Self(output))
    }
    /// Original map insertion, retaining the supplied nested object's owner reference.
    pub fn put(&self, key: Option<&str>, item: Value) -> Result<(), CallbackFailure> {
        let mut view = abi::Value { tag: -1, bits: 0, text: abi::Text::null(), bundle: std::ptr::null() };
        match &item {
            Value::Null => {}, Value::String(value) => { view.tag = 0; view.text = abi::Text::new(value); },
            Value::Integer(value) => { view.tag = 1; view.bits = i64::from(*value); },
            Value::Long(value) => { view.tag = 6; view.bits = *value; },
            Value::Double(value) => { view.tag = 8; view.bits = value.to_bits() as i64; },
            Value::Boolean(value) => { view.tag = 9; view.bits = i64::from(*value); },
            Value::Bundle(value) => { view.tag = 25; view.bundle = value.0; },
        }
        callback_result(unsafe { abi::native_pb_put(self.0, text(key), view) })
    }
    /// Original nullable-key lookup; missing and stored null remain distinct.
    pub fn get(&self, key: Option<&str>) -> Result<Option<Value>, CallbackFailure> {
        // API: M:android.os.BaseBundle#get(String)
        unsafe extern "C" fn receive(context: *mut c_void, _: abi::Text, view: abi::Value) {
            *context.cast::<Option<Value>>() = value(view);
        }
        let mut result = None;
        callback_result(unsafe { abi::native_pb_get(self.0, text(key),
            (&mut result as *mut Option<Value>).cast(), receive) })?;
        Ok(result)
    }
    /// Original key/value projection in the owner's iteration order.
    pub fn entries(&self) -> Result<Vec<(Option<String>, Value)>, CallbackFailure> {
        // API: M:android.os.BaseBundle#keySet(), M:android.os.BaseBundle#get(String)
        unsafe extern "C" fn receive(context: *mut c_void, key: abi::Text, view: abi::Value) {
            (*context.cast::<Vec<(Option<String>, Value)>>()).push((key.read().map(str::to_owned), value(view).unwrap()));
        }
        let mut result = Vec::new();
        callback_result(unsafe { abi::native_pb_entries(self.0,
            (&mut result as *mut Vec<(Option<String>, Value)>).cast(), receive) })?;
        Ok(result)
    }
    /// Original key set projection, retaining nullable keys and iteration order.
    pub fn keys(&self) -> Result<Vec<Option<String>>, CallbackFailure> {
        self.entries().map(|entries| entries.into_iter().map(|(key, _)| key).collect())
    }
    /// Original Parcel CREATOR path, including a genuinely null bundle.
    pub fn read_nullable(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, StatusCode> {
        let mut output = std::ptr::null();
        status(unsafe { abi::native_pb_read(parcel.as_native().cast(), &mut output) })?;
        Ok((!output.is_null()).then(|| Self(output)))
    }
    /// Original nullable Parcel writer on this same owner object.
    pub fn write_nullable(parcel: &mut BorrowedParcel<'_>, value: Option<&Self>) -> Result<(), StatusCode> {
        status(unsafe { abi::native_pb_write(value.map(|value| value.0).unwrap_or(std::ptr::null()), parcel.as_native_mut().cast()) })
    }
}

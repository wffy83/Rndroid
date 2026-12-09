// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Long.valueOf cache and immutable Long object, in CoreOj only.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex}};
#[path = "object_methods.rs"] mod object_methods;
use object_methods::METHODS as LONG_METHODS;
#[repr(C)]
struct Declaration { class: &'static str }
const CLASS: &str = "java.lang.Long";
/// declaration / instance metadata / original immutable class / instance end;
/// value / instance scalar / original Number value / instance end;
/// identity_hash / instance scalar / lazy shared Core Object hash / instance end.
/// LongCache and outward References retain the SAME object, not a new wrapper.
#[repr(C)]
pub struct Long { declaration: Declaration, value: i64, identity_hash:std::sync::atomic::AtomicI32 }
fn object(value: i64) -> Arc<Long> { Arc::new(Long { declaration: Declaration { class: CLASS }, value,
    identity_hash:std::sync::atomic::AtomicI32::new(0) }) }
impl Long {
    /// Original Long(long), always fresh.
    pub fn new(value:i64)->Arc<Self>{object(value)}
    /// Original longValue.
    pub fn long_value(&self)->i64{self.value}
    /// Original Number.intValue, narrowing like Java.
    pub fn int_value(&self)->i32{self.value as i32}
    /// Original Long.hashCode folds the two 32-bit halves.
    pub fn hash_code(&self)->i32{(self.value^(self.value>>32)) as i32}
    /// Original equals after the other object's actual class is admitted by its
    /// producer. Failed projection remains the caller's original failure.
    pub fn equals(&self,other:Option<&Self>)->bool{other.is_some_and(|other|self.value==other.value)}
    /// Original compareTo(Long) on the owner-admitted nullable receiver.
    pub(super) fn compare_to(&self, other: Option<&Self>) -> Result<i32, CallbackFailure> {
        let other = other.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to read from field 'long java.lang.Long.value' on a null object reference in method 'int java.lang.Long.compareTo(java.lang.Long)'"
                .encode_utf16().collect::<Vec<_>>())))?;
        Ok(self.value.cmp(&other.value) as i32)
    }
    /// Same live allocation fact, without a hash, mutation or new wrapper.
    pub fn identity(&self)->usize{self as *const Self as usize}
    /// Original System.identityHashCode on this object's sole persistent slot.
    pub fn identity_hash_code(&self)->i32{crate::native_java_lang_object::identity_hash_code(&self.identity_hash)}
    /// Original Long.toString using the existing original decimal body.
    pub fn to_string_units(&self)->Result<Vec<u16>,CallbackFailure>{super::decimal_string(self.value)}
}
static CACHE: Mutex<Option<Vec<Arc<Long>>>> = Mutex::new(None);
/// Original Long.valueOf; the cache and allocation remain CoreOj-owned.
pub fn value_of(value: i64) -> Result<Arc<Long>, CallbackFailure> {
    if !(-128..=127).contains(&value) { return Ok(object(value)); }
    let mut cache = CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if cache.is_none() {
        let mut values = Vec::new();
        if values.try_reserve_exact(256).is_err() { drop(cache); return Err(native_throwable_sdk::out_of_memory_failure()); }
        for value in -128..=127 { values.push(object(value)); }
        *cache = Some(values);
    }
    Ok(cache.as_ref().unwrap()[(value + 128) as usize].clone())
}
// API: M:java.lang.Long#valueOf(long)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Long>()); }
// API: M:java.lang.Long#valueOf(long)
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Long>())); }
/// # Safety
/// output adopts one original Core Long allocation; cached identities are shared.
// API: M:java.lang.Long#valueOf(long)
#[no_mangle]
pub unsafe extern "C" fn native_long_value_of_sdk(value: i64, output: *mut native_object_sdk::Object) -> *mut c_void {
    match value_of(value) { Ok(value) => {
        output.write(native_object_sdk::Object::from_owner(
            unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain, release, REFERENCE_CLASS.identity()) }, &LONG_METHODS)); std::ptr::null_mut()
    }, Err(error) => error.into_owned_handle() }
}
const _:native_object_sdk::LongObjectConstructor=native_long_value_of_sdk;
/// # Safety
/// Same canonical original Long receiver, not an APP i64 pointer/fake reference.
// API: M:java.lang.Long#longValue()
#[no_mangle]
pub unsafe extern "C" fn native_long_long_value_sdk(value: *const Reference, output: *mut i64) -> *mut c_void {
    let result = (|| {
        let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !value.has_class(REFERENCE_CLASS.identity()) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, "original Core Long API issuer required")));
        }
        // Issuer counters may be merged by the compiler; admit the canonical
        // immutable declaration BEFORE reading this concrete Long payload.
        if (*value.as_ptr().cast::<Declaration>()).class != CLASS {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData, "original Core Long declaring class required")));
        }
        output.write((*value.as_ptr().cast::<Long>()).value); Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

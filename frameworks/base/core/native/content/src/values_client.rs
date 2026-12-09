// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless APP SDK for the same Framework-owned ContentValues.
use native_content_values_abi as abi;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

extern "C" {
    fn native_content_values_sdk_new(output: *mut abi::Reference) -> *mut c_void;
    fn native_content_values_sdk_put_boolean(value: *const abi::Reference, key: abi::Text,
        boolean: bool, present: bool) -> *mut c_void;
    fn native_content_values_sdk_contains_key(value: *const abi::Reference, key: abi::Text, output: *mut bool);
    fn native_content_values_sdk_remove(value: *const abi::Reference, key: abi::Text);
    fn native_content_values_sdk_get_boolean(value: *const abi::Reference, key: abi::Text,
        output: *mut bool, present: *mut bool) -> *mut c_void;
    fn native_content_values_sdk_put_blob(value: *const abi::Reference, key: abi::Text,
        bytes: *const u8, length: usize, present: bool) -> *mut c_void;
    fn native_content_values_sdk_clear(value: *const abi::Reference);
}
fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
fn text(value: Option<&[u16]>) -> abi::Text {
    abi::Text { data: value.map_or(std::ptr::null(), |value| value.as_ptr()),
        length: value.map_or(0, <[u16]>::len) }
}
/// Opaque mutable ContentValues object. Cloning retains, rather than copying, its map.
pub struct ContentValues(abi::Reference);
// Calls execute in the original owner. Sharing a handle does not make the originally
// unsynchronized ArrayMap a transactional container; callers retain the original discipline.
unsafe impl Send for ContentValues {}
unsafe impl Sync for ContentValues {}
impl Clone for ContentValues {
    fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data); } Self(self.0) }
}
impl Drop for ContentValues {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } }
}
impl ContentValues {
    /// Original default constructor, allocating the map only in Framework.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut result = std::mem::MaybeUninit::uninit();
        checked(unsafe { native_content_values_sdk_new(result.as_mut_ptr()) })?;
        Ok(Self(unsafe { result.assume_init() }))
    }
    /// Adopts one owner-issued reference returned by the Provider transport.
    /// # Safety
    /// The reference transfers one live Framework object with its matching callbacks.
    pub unsafe fn from_owned(reference: abi::Reference) -> Self { Self(reference) }
    /// Borrows the same API object for an insert; a storing callee retains before return.
    pub fn as_reference(&self) -> abi::Reference { self.0 }
    /// Original put(String,String), preserving null versus empty.
    pub fn put_string(&self, key: Option<&[u16]>, value: Option<&[u16]>) -> Result<(), CallbackFailure> {
        checked(unsafe { (self.0.put_string)(self.0.data, text(key), text(value)) })
    }
    /// Original put(String,Integer), preserving nullable boxing.
    pub fn put_integer(&self, key: Option<&[u16]>, value: Option<i32>) -> Result<(), CallbackFailure> {
        checked(unsafe { (self.0.put_integer)(self.0.data, text(key), value.unwrap_or(0), value.is_some()) })
    }
    /// Original put(String,Long), preserving nullable boxing.
    pub fn put_long(&self, key: Option<&[u16]>, value: Option<i64>) -> Result<(), CallbackFailure> {
        checked(unsafe { (self.0.put_long)(self.0.data, text(key), value.unwrap_or(0), value.is_some()) })
    }
    /// Original put(String,Boolean), preserving nullable boxing in the shared object.
    pub fn put_boolean(&self, key: Option<&[u16]>, value: Option<bool>) -> Result<(), CallbackFailure> {
        checked(unsafe { native_content_values_sdk_put_boolean(&self.0, text(key),
            value.unwrap_or(false), value.is_some()) })
    }
    /// Original byte[] put, retaining bytes as one value object in the shared map.
    pub fn put_byte_array(&self, key: Option<&[u16]>, value: Option<&[u8]>) -> Result<(), CallbackFailure> {
        checked(unsafe { native_content_values_sdk_put_blob(&self.0, text(key),
            value.map_or(std::ptr::null(), <[u8]>::as_ptr), value.map_or(0, <[u8]>::len), value.is_some()) })
    }
    /// Original clear on this same map, rather than allocating another ContentValues.
    pub fn clear(&self) -> Result<(), CallbackFailure> {
        unsafe { native_content_values_sdk_clear(&self.0); }
        Ok(())
    }
    /// Original containsKey: an explicitly stored null still returns true.
    pub fn contains_key(&self, key: Option<&[u16]>) -> Result<bool, CallbackFailure> {
        let mut output = false;
        unsafe { native_content_values_sdk_contains_key(&self.0, text(key), &mut output); }
        Ok(output)
    }
    /// Original remove on this same map, not a copied APP value set.
    pub fn remove(&self, key: Option<&[u16]>) -> Result<(), CallbackFailure> {
        unsafe { native_content_values_sdk_remove(&self.0, text(key)); }
        Ok(())
    }
    /// Original getAsBoolean with successful null distinguished from false.
    pub fn get_as_boolean(&self, key: Option<&[u16]>) -> Result<Option<bool>, CallbackFailure> {
        let mut output = false;
        let mut present = false;
        checked(unsafe { native_content_values_sdk_get_boolean(&self.0, text(key), &mut output, &mut present) })?;
        Ok(present.then_some(output))
    }
    /// Original ContentValues.toString, rendered by the same Framework map owner.
    pub fn spelling(&self) -> Result<Vec<u16>, CallbackFailure> {
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(output: *mut c_void, value: abi::Text) {
            *output.cast::<Option<Vec<u16>>>() = Some(if value.length == 0 { Vec::new() }
                else { std::slice::from_raw_parts(value.data, value.length).to_vec() });
        }
        let mut value = None;
        checked(unsafe { (self.0.spelling)(self.0.data,
            (&mut value as *mut Option<Vec<u16>>).cast(), receive) })?;
        Ok(value.expect("same ContentValues synchronous String result"))
    }
    /// Original Object get(String)==null, with no numeric/String coercion.
    pub fn is_null(&self, key: Option<&[u16]>) -> Result<bool, CallbackFailure> {
        let mut value = false;
        checked(unsafe { (self.0.is_null)(self.0.data, text(key), &mut value) })?;
        Ok(value)
    }
    /// Original getAsString, including numeric toString and a successful null.
    pub fn get_as_string(&self, key: Option<&[u16]>) -> Result<Option<Vec<u16>>, CallbackFailure> {
        // API: M:android.content.ContentValues#getAsString(String)
        unsafe extern "C" fn receive(output: *mut c_void, value: abi::Text) {
            *output.cast::<Option<Vec<u16>>>() = if value.data.is_null() { None }
            else { Some(std::slice::from_raw_parts(value.data, value.length).to_vec()) };
        }
        let mut result = None;
        checked(unsafe { (self.0.string)(self.0.data, text(key),
            (&mut result as *mut Option<Vec<u16>>).cast(), receive) })?;
        Ok(result)
    }
    /// Original getAsInteger, including narrowing Long and the NumberFormat-only log/null path.
    pub fn get_as_integer(&self, key: Option<&[u16]>) -> Result<Option<i32>, CallbackFailure> {
        let mut value = 0;
        let mut present = false;
        checked(unsafe { (self.0.integer)(self.0.data, text(key), &mut value, &mut present) })?;
        Ok(present.then_some(value))
    }
    /// Original getAsLong, including Integer widening and the NumberFormat-only log/null path.
    pub fn get_as_long(&self, key: Option<&[u16]>) -> Result<Option<i64>, CallbackFailure> {
        let mut value = 0;
        let mut present = false;
        checked(unsafe { (self.0.long)(self.0.data, text(key), &mut value, &mut present) })?;
        Ok(present.then_some(value))
    }
}

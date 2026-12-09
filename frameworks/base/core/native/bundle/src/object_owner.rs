// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/BaseBundle.java
//   Copyright (C) 2014 The Android Open Source Project
// frameworks/base/core/java/android/os/Bundle.java
//   Copyright (C) 2007 The Android Open Source Project
// frameworks/base/core/java/com/android/internal/view/menu/ListMenuPresenter.java
//   Copyright (C) 2011 The Android Open Source Project

//! Original Bundle object ownership used across framework images. Existing Bundle codecs
//! remain in the original module; reference clones never serialize or copy the object.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_bundle_object;
#[cfg(not(native_framework_libcore))]
extern crate native_abs_saved_state;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle;
#[cfg(not(native_framework_libcore))]
extern crate native_indenting_print_writer;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_log_wtf;
#[cfg(not(native_framework_libcore))]
extern crate native_sparse_array;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{binder_impl::BorrowedParcel, unstable_api::{AsNative, new_spibinder, AIBinder}, SpIBinder, StatusCode};
use crate::native_bundle::Bundle;
use native_monitor_client::Monitor;
use native_bundle_object_abi::{ParcelableReference, ParcelResult, ProjectedMetadataIntResult,
    ProjectedMetadataScalar, Text};
use std::{ffi::c_void, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicI32, Ordering}}};
mod parcelable_reference;
mod object_map;
#[cfg(target_os="android")]
mod parcelable_creator;
#[cfg(target_os="android")]
pub use parcelable_creator::read_parcelable_list;
use object_map::{Map, Value, AppendError};
pub use parcelable_reference::Parcelable;
#[cfg(native_framework_libcore)]
pub(crate) use object_map::{ParcelableArrayItem, ResidentIntent};
type ParcelableList = Vec<Option<Arc<Parcelable>>>;
fn projected_call_class(kind: u32) -> &'static str {
    match kind { 1 => "java.lang.String", 2 => "java.lang.Long", 3 => "java.lang.Double",
        4 => "java.lang.Boolean", 5 => "[B", 6 => "[Ljava.lang.String;",
        7 => "android.util.MemoryIntArray", 8 => "java.util.ArrayList",
        9 => "android.os.RemoteCallback", 10 => "android.os.IBinder", 11 => "[I",
        12 => "android.os.Parcelable", _ => "null" }
}
/// Original Bundle.getBinder checked-cast on the same Content call Bundle.
/// # Safety
/// Name/output and kind are the original synchronous projected value loan.
// API: M:android.os.Bundle#getBinder(String)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_projected_is_binder(name:Text,kind:u32,output:*mut bool)->*mut c_void{
    output.write(false);
    let result=match kind{0=>Ok(()),10=>{output.write(true);Ok(())},
        _=>crate::native_bundle::reference_type_warning(key(name),projected_call_class(kind),"IBinder","android.os.IBinder")};
    result.err().map_or(std::ptr::null_mut(),native_handler_runtime::CallbackFailure::into_owned_handle)
}
/// Original BaseBundle.getIntArray checked cast on the same projected Content Bundle.
/// # Safety
/// Name and output are synchronous loans; kind is the paired producer's value tag.
// API: M:android.os.BaseBundle#getIntArray(String)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_projected_is_int_array(name: Text, kind: u32,
    output: *mut bool) -> *mut c_void {
    output.write(false);
    let result = match kind { 0 => Ok(()), 11 => { output.write(true); Ok(()) },
        _ => crate::native_bundle::reference_type_warning(key(name), projected_call_class(kind), "int[]", "[I") };
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
/// BaseBundle.getInt's original null/default or caught wrong-boxed-type path.
/// # Safety
/// Name and output are synchronous loans; kind is the existing Content value's
/// class tag. The producer handles its original correctly typed Integer before
/// calling this branch, so no boxed Long is narrowed to an Integer here.
// API: M:android.os.BaseBundle#getInt(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_projected_get_int(name: Text, kind: u32,
    default: i32, output: *mut i32) -> *mut c_void {
    let result = if kind == 0 { Ok(default) } else {
        Bundle::get_int_type_warning(key(name).expect("required key"), projected_call_class(kind), default)
    };
    match result { Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle() }
}
/// Bundle.getParcelable's original checked reference cast, without inventing a
/// second object from a value that the Content producer already retains.
/// # Safety
/// Name, original producer tag and output obey the synchronous Content loan.
// API: M:android.os.Bundle#getParcelable(String)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_projected_is_parcelable(name: Text, kind: u32,
    output: *mut bool) -> *mut c_void {
    output.write(false);
    let result = match kind {
        0 => Ok(()),
        7 | 9 | 12 => { output.write(true); Ok(()) },
        _ => crate::native_bundle::reference_type_warning(key(name), projected_call_class(kind),
            "Parcelable", "android.os.Parcelable"),
    };
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
/// Original ArrayList checked-cast on the same typed Content Bundle projection.
/// # Safety
/// kind8 list is borrowed from this shared owner; output transfers a same-list retention.
// API: M:android.os.Bundle#getParcelableArrayList(String)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_projected_get_parcelable_list(name: Text,
    kind: u32, list: *const c_void, output: *mut *const c_void) -> *mut c_void {
    output.write(std::ptr::null());
    let result = match kind {
        0 => Ok(()),
        8 => { native_bundle_object_list_retain(list); output.write(list); Ok(()) },
        _ => crate::native_bundle::reference_type_warning(key(name), projected_call_class(kind),
            "ArrayList", "java.util.ArrayList"),
    };
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
/// Original boxed getBoolean on the existing Content call's same typed Bundle value.
/// # Safety
/// Key is borrowed UTF-8; tag is the paired Content value producer's original kind.
// API: M:android.os.BaseBundle#getBoolean(String,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_projected_get_boolean(name: Text,
    kind: u32, value: bool, default: bool, output: *mut bool) -> *mut c_void {
    let result = match kind {
        0 => Ok(default), 4 => Ok(value),
        _ => crate::native_bundle::Bundle::get_boolean_type_warning(key(name).expect("required key"),
            projected_call_class(kind), default),
    };
    match result { Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle() }
}
/// Original boxed getLong on the existing Content call's same typed Bundle value.
/// # Safety
/// Key, output and producer kind obey the synchronous paired carrier contract.
// API: M:android.os.BaseBundle#getLong(String,long)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_projected_get_long(name: Text,
    kind: u32, value: i64, default: i64, output: *mut i64) -> *mut c_void {
    let result = match kind {
        0 => Ok(default), 2 => Ok(value),
        _ => crate::native_bundle::Bundle::get_long_type_warning(key(name).expect("required key"),
            projected_call_class(kind), default),
    };
    match result { Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(error) => error.into_owned_handle() }
}

/// # Safety
/// raw is this owner's original list reference.
// API: M:android.os.Bundle#getParcelableArrayList(String)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_list_retain(raw: *const c_void) {
    Arc::increment_strong_count(raw.cast::<ParcelableList>());
}
/// # Safety
/// Consumes one original list reference, after every borrowed element call returns.
// API: M:android.os.Bundle#getParcelableArrayList(String)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_list_release(raw: *const c_void) {
    drop(Arc::from_raw(raw.cast::<ParcelableList>()));
}
/// # Safety
/// raw is an original list kept live by the caller.
// API: M:java.util.ArrayList#size()
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_list_size(raw: *const c_void) -> usize {
    (*raw.cast::<ParcelableList>()).len()
}
/// # Safety
/// raw is live, output writable, and index is checked before an element is retained.
// API: M:java.util.ArrayList#get(int)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_list_get(raw: *const c_void, index: i32,
    output: *mut ParcelableReference) -> *mut c_void {
    let result = (|| {
        let values = &*raw.cast::<ParcelableList>();
        let value = usize::try_from(index).ok().and_then(|index| values.get(index))
            .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(&
                format!("Index {index} out of bounds for length {}", values.len()).to_utf16_vec())))?;
        output.write(value.as_ref().map_or(ParcelableReference {
            object: std::ptr::null(), operations: std::ptr::null() }, |value| value.as_ref().clone().into_owned()));
        Ok::<_, native_handler_runtime::CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
/// # Safety
/// Bundle/key and all non-null Parcelable operations are borrowed through return.
// API: M:android.os.Bundle#putParcelableList(String,java.util.List<? extends android.os.Parcelable>)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_put_parcelable_list(raw: *const c_void,
    name: Text, values: *const ParcelableReference, length: usize, present: bool) -> *mut c_void {
    Arc::increment_strong_count(raw.cast::<Object>());
    let bundle = BundleReference(Arc::from_raw(raw.cast::<Object>()));
    let values = if !present { Value::Null } else {
        let values = if length == 0 { &[] } else { std::slice::from_raw_parts(values, length) };
        Value::ParcelableList(Arc::new(values.iter().map(|value| (!value.object.is_null())
            .then(|| Arc::new(Parcelable::from_owned(ParcelableReference {
                object: ((*value.operations).clone_reference)(value.object),
                operations: value.operations })))).collect()))
    };
    bundle.put_value(key(name), values).err().map_or(std::ptr::null_mut(),
        native_handler_runtime::CallbackFailure::into_owned_handle)
}
/// # Safety
/// Bundle/key are live; output receives null or one owned reference to the same list.
// API: M:android.os.Bundle#getParcelableArrayList(String)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_get_parcelable_list(raw: *const c_void,
    name: Text, output: *mut *const c_void) -> *mut c_void {
    output.write(std::ptr::null());
    Arc::increment_strong_count(raw.cast::<Object>());
    let bundle = BundleReference(Arc::from_raw(raw.cast::<Object>()));
    let result = (|| {
        // Preserve nullable keys; the original map access is after unparcel.
        bundle.unparcel()?;
        let value = {
            let contents = bundle.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &*contents {
                Contents::Map(map) | Contents::Parcelled(_, Some(map)) =>
                    map.get(key(name).map(|key| key.to_utf16_vec()).as_deref()),
                _ => return Err(native_throwable_sdk::null_pointer_failure()),
            }
        };
        match value {
            None | Some(Value::Null) => {},
            Some(Value::ParcelableList(values)) => output.write(Arc::into_raw(values).cast()),
            Some(Value::StringList(_)) => return Err(native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "Bundle String-list through Parcelable-list element carrier is not paired"))),
            Some(Value::Lazy(_)) => return Err(native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "Bundle lazy Parcelable-list CREATOR is not paired"))),
            Some(value) => crate::native_bundle::reference_type_warning(key(name), value.class_name()?,
                "ArrayList", "java.util.ArrayList")?,
        }
        Ok::<_, native_handler_runtime::CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
/// # Safety
/// List and borrowed original Parcel remain live during all Parcelable writers.
// API: M:android.os.Parcel#writeList(java.util.List)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_list_write(raw: *const c_void,
    parcel: *mut c_void) -> ParcelResult {
    let Some(mut parcel) = BorrowedParcel::from_raw(parcel.cast()) else {
        return ParcelResult { status: StatusCode::BAD_VALUE as i32, failure: std::ptr::null_mut() };
    };
    let values = &*raw.cast::<ParcelableList>();
    // Public writeList has no writeValue tag/length envelope; reuse its exact element writer.
    object_map::write_parcelable_list_body(&mut parcel, values)
}
/// # Safety
/// Parcel is borrowed and output writable. A nonempty actual CREATOR remains explicitly unpaired.
// API: M:android.os.Parcel#readArrayList(ClassLoader)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_list_read(parcel: *const c_void,
    output: *mut *const c_void) -> i32 {
    output.write(std::ptr::null());
    let Some(parcel) = BorrowedParcel::from_raw(parcel.cast_mut().cast()) else {
        return StatusCode::BAD_VALUE as i32;
    };
    match parcel.read::<i32>() {
        Ok(0) => { output.write(Arc::into_raw(Arc::new(ParcelableList::new())).cast()); 0 },
        Ok(length) if length < 0 => 0,
        Ok(_) => StatusCode::INVALID_OPERATION as i32,
        Err(error) => error as i32,
    }
}

/// Original BaseBundle.dumpStats(key,value), shared by the actual Bundle and
/// PersistableBundle owners. The raw/API transport codec does not acquire Writer
/// or CoreOj implementation dependencies just because this method exists.
#[cfg(target_os = "android")]
pub fn dump_value_stats(writer: &crate::native_indenting_print_writer::IndentingPrintWriter,
    key: Option<&[u16]>, write: impl FnOnce(&mut BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure>)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    let size = {
        let mut parcel = binder::binder_impl::Parcel::new();
        write(&mut parcel.borrowed())?;
        parcel.borrowed_ref().get_data_position()
    };
    if size <= 1024 { return Ok(false); }
    let mut line = key.unwrap_or(&[110, 117, 108, 108]).to_vec();
    line.extend(format!(" [size={size}]").encode_utf16());
    writer.println(Some(&line))?;
    Ok(true)
}

/// The SAME SparseArray of actual resident framework saved-state objects.
/// Parcelable callbacks acquire their own complete state/source lease outside its storage loan.
#[cfg(target_os = "android")]
pub type SparseSavedStates = Arc<Mutex<crate::native_sparse_array::SparseArray<crate::native_abs_saved_state::SavedState>>>;

// readFromParcel replaces mParcelledData but does not clear an already-owned
// mMap. Keep that same map until the actual next unparcel operation.
enum Contents { Parcelled(Bundle, Option<Map>), Map(Map), MissingMap }
// Original BaseBundle lazy bookkeeping, protected by its same Bundle monitor.
// This lock is only a short native field projection, never a callback monitor.
struct LazyValues { count: i32, owns: bool,
    parcel: Option<std::sync::Weak<crate::native_bundle::SourceParcel>> }
#[repr(transparent)]
struct Object {
    storage: std::mem::ManuallyDrop<ObjectData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
struct ObjectData { monitor: Monitor, contents: Mutex<Contents>, lazy: Mutex<LazyValues>, allow_fds: AtomicBool,
    // Original FLAG_HAS_FDS/FLAG_HAS_FDS_KNOWN, independently of FLAG_ALLOW_FDS.
    // -1 is unknown; 0/1 are the cached actual query result.
    fds: AtomicI32 }

impl std::ops::Deref for Object {
    type Target = ObjectData;
    #[inline(always)]
    fn deref(&self) -> &ObjectData { &self.storage }
}
impl std::ops::DerefMut for Object {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut ObjectData { &mut self.storage }
}

impl Object {
    fn has_file_descriptors(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        let known = self.fds.load(Ordering::Relaxed);
        if known >= 0 { return Ok(known != 0); }
        let mut index = 0;
        let found = loop {
            let value = {
                let contents = self.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                match &*contents {
                    Contents::Parcelled(bundle, _) => break bundle.has_file_descriptors(),
                    Contents::Map(map) => if index < map.len() { Some(map.entry(index).map_err(|status|
                        native_binder_death::failure::status_to_callback_failure(binder::Status::from(status)))?.1) } else { None },
                    Contents::MissingMap => None,
                }
            };
            let Some(value) = value else { break false; };
            if object_map::value_has_file_descriptors(value)? { break true; }
            index += 1;
        };
        self.fds.store(i32::from(found), Ordering::Relaxed);
        Ok(found)
    }

    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let previous = native_binder_death::proxy::push_allow_fds(parcel,
            self.allow_fds.load(Ordering::Relaxed));
        let result = write_inner(Some(self), parcel);
        native_binder_death::proxy::restore_allow_fds(parcel, previous);
        if !result.failure.is_null() {
            return Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(result.failure) });
        }
        binder::binder_impl::status_result(result.status)
            .map_err(binder::Status::from)
            .map_err(native_binder_death::failure::status_to_callback_failure)
    }
}

#[cfg(target_os = "android")]
impl crate::native_abs_saved_state::SavedStateObject for Object {
    fn class_name(&self) -> &'static str { "android.os.Bundle" }

    fn describe_contents(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        self.has_file_descriptors().map(i32::from)
    }

    fn object_to_string_utf16(&self, _: i32) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        let _monitor = self.monitor.enter();
        let count = match &*self.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            Contents::Parcelled(bundle, _) => {
                let size = bundle.parcelled_data_size_for_launch();
                return Ok(if size == 0 { "Bundle[EMPTY_PARCEL]".to_utf16_vec() }
                    else { format!("Bundle[mParcelledData.dataSize={size}]").to_utf16_vec() });
            }
            Contents::Map(map) => map.len(),
            Contents::MissingMap => return Err(native_throwable_sdk::null_pointer_failure()),
        };
        let mut text = "Bundle[{".to_utf16_vec();
        for index in 0..count {
            let (key, value) = {
                let contents = self.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let Contents::Map(map) = &*contents else { return Err(native_throwable_sdk::null_pointer_failure()); };
                map.entry(index).map_err(|status|
                    native_binder_death::failure::status_to_callback_failure(binder::Status::from(status)))?
            };
            if index != 0 { text.extend(", ".encode_utf16()); }
            text.extend(key.unwrap_or_else(|| "null".to_utf16_vec()));
            text.push(u16::from(b'='));
            match value {
                Value::Null => text.extend("null".encode_utf16()),
                Value::SparseSavedStates(states) => text.extend(
                    crate::native_sparse_array::SparseArray::object_to_string_shared(&states,
                        |state| state.rooted()?.object_to_string_utf16())?),
                _ => return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, "Bundle saved-state diagnostic value has no formatter"))),
            }
        }
        text.extend("}]".encode_utf16());
        Ok(text)
    }

    fn bundle_state(self: Arc<Self>) -> Option<BundleReference> { Some(BundleReference(self)) }

    unsafe fn write_to_parcel(&self, destination: Option<&mut BorrowedParcel<'_>>, _: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.write_to_parcel(destination.ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
}

impl Drop for Object {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}
fn new_object(contents: Contents) -> Arc<Object> {
    let fds = match &contents { Contents::Parcelled(bundle, _) => i32::from(bundle.has_file_descriptors()),
        Contents::Map(_) => 0, Contents::MissingMap => -1 };
    Arc::new(Object { storage: std::mem::ManuallyDrop::new(ObjectData { monitor: Monitor::new(), contents: Mutex::new(contents),
        lazy: Mutex::new(LazyValues { count: 0, owns: true, parcel: None }),
        allow_fds: AtomicBool::new(true), fds: AtomicI32::new(fds) }), })
}
fn owned(contents: Contents) -> *const c_void {
    Arc::into_raw(new_object(contents)).cast()
}
unsafe fn object<'a>(raw: *const c_void) -> &'a Object { &*raw.cast::<Object>() }

#[no_mangle]
pub extern "C" fn native_bundle_object_new() -> *const c_void { owned(Contents::Map(Map::default())) }
/// # Safety
/// Borrows a live object from this owner; creates one independently releasable reference.
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_retain(raw: *const c_void) {
    Arc::increment_strong_count(raw.cast::<Object>());
}
/// # Safety
/// Consumes exactly one live owned reference from this owner.
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_release(raw: *const c_void) {
    drop(Arc::from_raw(raw.cast::<Object>()));
}
/// Original BaseBundle.putBoolean delegates to the existing same-object map operation.
/// # Safety
/// `raw` is a borrowed live original Bundle and `key` is nullable readable UTF-8.
/// The synchronous return transfers one owned original failure, or null on success.
// API: M:android.os.BaseBundle#putBoolean(String,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_put_boolean(raw: *const c_void,
    key: Text, value: bool) -> *mut c_void {
    Arc::increment_strong_count(raw.cast::<Object>());
    let bundle = BundleReference(Arc::from_raw(raw.cast::<Object>()));
    let name = (!key.data.is_null()).then(|| if key.length == 0 { "" }
        else { std::str::from_utf8_unchecked(std::slice::from_raw_parts(key.data, key.length)) });
    bundle.put_boolean(name, value).err().map_or(std::ptr::null_mut(),
        native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// # Safety
/// Borrows a live Bundle and a required key through the synchronous result.
// API: M:android.os.BaseBundle#getBoolean(String,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_get_boolean(raw: *const c_void,
    name: Text, default: bool, output: *mut bool) -> *mut c_void {
    let bundle = BundleReference::from_owner_reference(raw);
    match bundle.get_boolean(key(name).expect("required key"), default) {
        Ok(value) => { output.write(value); std::ptr::null_mut() }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// # Safety
/// The Bundle and UTF-8 key remain live through return.
// API: M:android.os.BaseBundle#putInt(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_put_int(raw: *const c_void, name: Text,
    value: i32) -> *mut c_void {
    BundleReference::from_owner_reference(raw).put_int(key(name), value).err()
        .map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// # Safety
/// The Bundle and required UTF-8 key remain live. Output is writable.
// API: M:android.os.BaseBundle#getInt(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_get_int(raw: *const c_void, name: Text,
    default: i32, output: *mut i32) -> *mut c_void {
    match BundleReference::from_owner_reference(raw).get_int(key(name).expect("required key"), default) {
        Ok(value) => {
            output.write(value);
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// # Safety
/// The Bundle, nullable UTF-8 key and nullable array loan remain live through return.
// API: M:android.os.BaseBundle#putIntArray(String,int[])
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_put_int_array(raw: *const c_void, name: Text,
    values: *const i32, count: usize) -> *mut c_void {
    let result = (|| {
        let values = if values.is_null() {
            None
        } else {
            let mut copy = Vec::new();
            copy.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            copy.extend_from_slice(std::slice::from_raw_parts(values, count));
            Some(copy)
        };
        BundleReference::from_owner_reference(raw).put_int_array(key(name), values)
    })();
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// # Safety
/// The receiver synchronously borrows the original array and does not retain its pointer.
// API: M:android.os.BaseBundle#getIntArray(String)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_get_int_array(raw: *const c_void, name: Text,
    output: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const i32, usize) -> bool)
    -> *mut c_void {
    match BundleReference::from_owner_reference(raw).get_int_array(key(name)) {
        Ok(values) => {
            let (data, count) = values.as_ref().map_or((std::ptr::null(), 0),
                |values| (values.as_ptr(), values.len()));
            if receive(output, data, count) {
                std::ptr::null_mut()
            } else {
                native_throwable_sdk::out_of_memory_failure().into_owned_handle()
            }
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// # Safety
/// The Bundle and nullable UTF-8 key remain live through return.
// API: M:android.os.BaseBundle#remove(String)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_remove(raw: *const c_void, name: Text) -> *mut c_void {
    BundleReference::from_owner_reference(raw).remove(key(name)).err()
        .map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// # Safety
/// The Bundle and UTF-8 key remain live. Output is writable.
// API: M:android.os.BaseBundle#containsKey(String)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_contains_key(raw: *const c_void, name: Text,
    output: *mut bool) -> *mut c_void {
    match BundleReference::from_owner_reference(raw).value_for_key(key(name)) {
        Ok(value) => {
            output.write(value.is_some());
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}

/// Original Bundle.putFloat on the same owned ArrayMap.
/// # Safety
/// Live Bundle and nullable key through return.
// API: M:android.os.Bundle#putFloat(String,float)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_put_float(raw: *const c_void,
    name: Text, value: f32) -> *mut c_void {
    let result = BundleReference::from_owner_reference(raw).put_float(key(name), value);
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// Original Bundle.putBinder. The map retains the actual nullable binder peer.
/// # Safety
/// Raw Bundle and any binder peer are live through the synchronous call.
// API: M:android.os.Bundle#putBinder(String,android.os.IBinder)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_put_binder(raw: *const c_void,
    name: Text, value: *mut c_void) -> *mut c_void {
    extern "C" { fn AIBinder_incStrong(value: *mut AIBinder); }
    let binder = if value.is_null() { None } else {
        AIBinder_incStrong(value.cast());
        new_spibinder(value.cast())
    };
    let result = BundleReference::from_owner_reference(raw).put_binder(key(name), binder);
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// # Safety
/// Same live Bundle and readable key. A nonnull result transfers one owning peer.
// API: M:android.os.Bundle#getBinder(String)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_get_binder(raw: *const c_void,
    name: Text, output: *mut *mut c_void) -> *mut c_void {
    let result = BundleReference::from_owner_reference(raw).get_binder(key(name)).map(|value| {
        let pointer = if let Some(mut value) = value {
            let pointer = value.as_native_mut().cast();
            std::mem::forget(value);
            pointer
        } else { std::ptr::null_mut() };
        output.write(pointer);
    });
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
/// # Safety
/// Bundle/key/value are borrowed original API references for this synchronous call.
// API: M:android.os.BaseBundle#putString(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_put_string(raw: *const c_void,
    name: Text, value: *const u16, length: usize) -> *mut c_void {
    let bundle = BundleReference::from_owner_reference(raw);
    let name = (!name.data.is_null()).then(|| if name.length == 0 { "" }
        else { std::str::from_utf8_unchecked(std::slice::from_raw_parts(name.data, name.length)) });
    let value = (!value.is_null()).then(|| if length == 0 { &[][..] }
        else { std::slice::from_raw_parts(value, length) });
    bundle.put_string(name, value).err().map_or(std::ptr::null_mut(),
        native_handler_runtime::CallbackFailure::into_owned_handle)
}
/// # Safety
/// Bundle/key and synchronous receiver stay live. Null pointer denotes a null String.
// API: M:android.os.BaseBundle#getString(String)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_get_string(raw: *const c_void,
    name: Text, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
    let bundle = BundleReference::from_owner_reference(raw);
    let name = (!name.data.is_null()).then(|| if name.length == 0 { "" }
        else { std::str::from_utf8_unchecked(std::slice::from_raw_parts(name.data, name.length)) });
    match bundle.get_string_nullable(name) {
        Ok(value) => { receive(output, value.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()),
            value.as_ref().map_or(0, Vec::len)); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
/// # Safety
/// Source is borrowed and output writable. Failure leaves output null.
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_copy(raw: *const c_void,
    output: *mut *const c_void) -> i32 {
    *output = std::ptr::null();
    match copy_object(object(raw)) {
        Ok(copy) => { *output = Arc::into_raw(copy).cast(); 0 }
        Err(error) => error as i32,
    }
}
// Same BaseBundle copy constructor, shared by the SDK and original platform
// Bundle.clone() consumer. This does not reuse the source object's identity.
fn copy_object(source: &Object) -> Result<Arc<Object>, StatusCode> {
    let _monitor = source.monitor.enter();
    let (copy, owns) = {
        let contents = source.contents.lock().unwrap();
        let has_map = matches!(&*contents, Contents::Map(_) | Contents::Parcelled(_, Some(_)));
        if has_map {
            source.lazy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).owns = false;
        }
        let copy = match &*contents {
            Contents::Parcelled(bundle, map) => bundle.shallow_copy().map(|bundle| Contents::Parcelled(bundle, map.clone())),
            Contents::Map(map) => Ok(Contents::Map(map.clone())),
            Contents::MissingMap => Ok(Contents::MissingMap),
        }?;
        (copy, !has_map)
    };
    let copy = new_object(copy);
    copy.lazy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).owns = owns;
    copy.allow_fds.store(source.allow_fds.load(Ordering::Relaxed), Ordering::Relaxed);
    copy.fds.store(source.fds.load(Ordering::Relaxed), Ordering::Relaxed);
    Ok(copy)
}
/// # Safety
/// Object is a borrowed live Bundle. FD allowance belongs to this Bundle, not its values.
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_set_allow_fds(raw: *const c_void, allow: bool) -> bool {
    object(raw).allow_fds.swap(allow, Ordering::Relaxed)
}
/// # Safety
/// Parcel is a live borrowed NDK Parcel; output receives nullable owned Bundle.
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_read(parcel: *const c_void,
    output: *mut *const c_void) -> i32 {
    *output = std::ptr::null();
    let Some(parcel) = BorrowedParcel::from_raw(parcel.cast_mut().cast()) else {
        return StatusCode::BAD_VALUE as i32;
    };
    match BundleReference::read_nullable_status(&parcel) {
        Ok(value) => {
            *output = value.map_or(std::ptr::null(), BundleReference::into_owned_handle);
            0
        }
        Err(error) => error as i32,
    }
}

/// # Safety
/// The input is a live NDK Parcel and the output can receive an owned nullable Bundle.
// API: M:android.os.Parcel#readBundle()
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_read_original(parcel: *const c_void,
    output: *mut *const c_void) -> *mut c_void {
    let Some(parcel) = BorrowedParcel::from_raw(parcel.cast_mut().cast()) else {
        return native_throwable_sdk::null_pointer_failure().into_owned_handle();
    };
    match BundleReference::read_nullable(&parcel) {
        Ok(value) => {
            output.write(value.map_or(std::ptr::null(), BundleReference::into_owned_handle));
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
/// # Safety
/// Object is null or borrowed from this owner; Parcel is a live writable NDK Parcel.
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_write(raw: *const c_void,
    parcel: *mut c_void) -> ParcelResult {
    let Some(mut parcel) = BorrowedParcel::from_raw(parcel.cast()) else {
        return ParcelResult { status: StatusCode::BAD_VALUE as i32, failure: std::ptr::null_mut() };
    };
    let value = if raw.is_null() { None } else { Some(object(raw)) };
    // Bundle.writeToParcel pushes the original Parcel policy around BOTH representation
    // branches. Preserve the finally even when a Parcelable callback returns an exception.
    let previous = value.map(|value| native_binder_death::proxy::push_allow_fds(
        &mut parcel, value.allow_fds.load(Ordering::Relaxed)));
    let result = write_inner(value, &mut parcel);
    if let Some(previous) = previous {
        native_binder_death::proxy::restore_allow_fds(&mut parcel, previous);
    }
    result
}

fn write_inner(value: Option<&Object>, parcel: &mut BorrowedParcel<'_>) -> ParcelResult {
    if let Some(value) = value {
        let count = {
            // BaseBundle holds its monitor only while checking/copying mParcelledData.
            // It explicitly leaves that monitor before invoking map Parcelable writers.
            let _monitor = value.monitor.enter();
            let contents = value.contents.lock().unwrap();
            match &*contents {
                Contents::Map(map) => map.len(),
                Contents::Parcelled(bundle, _) => return ParcelResult {
                    status: Bundle::write_nullable(parcel, Some(bundle))
                        .map(|()| 0).unwrap_or_else(|error| error as i32),
                    failure: std::ptr::null_mut(),
                },
                Contents::MissingMap => return ParcelResult { status: StatusCode::INVALID_OPERATION as i32,
                    failure: std::ptr::null_mut() },
            }
        };
        // Neither the original Bundle monitor nor an extra field mutex spans class-owner code.
        return Map::write(parcel, count, |index| {
            let contents = value.contents.lock().unwrap();
            let Contents::Map(map) = &*contents else { unreachable!("map cannot become parcelled"); };
            map.entry(index)
        });
    }
    // The original null envelope is one concrete Parcel.writeInt(-1).
    match native_binder_death::proxy::write_int(parcel, -1) {
        Ok(()) => ParcelResult { status: 0, failure: std::ptr::null_mut() },
        Err(original) => ParcelResult { status: StatusCode::UNKNOWN_ERROR as i32,
            failure: native_binder_death::failure::status_to_callback_failure(original).into_owned_handle() },
    }
}

unsafe fn key<'a>(text: Text) -> Option<&'a str> {
    if text.data.is_null() { None }
    else { Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(text.data, text.length))) }
}

/// # Safety
/// All non-null borrowed Text spans are valid UTF-8 for this synchronous call. The Package
/// caller supplies the value from the same resolved ProviderInfo, without a second query.
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_projected_metadata_get_int(
    name: Text, value: ProjectedMetadataScalar,
) -> ProjectedMetadataIntResult {
    use crate::native_bundle::ProjectedMetadataValue as Value;
    let value = if !value.present { Value::Absent } else { match value.kind {
        -1 => Value::Null,
        0 => match key(value.text) {
            Some(text) => Value::String(text),
            None => return ProjectedMetadataIntResult { value: 0,
                status: StatusCode::BAD_VALUE as i32, failure: std::ptr::null_mut() },
        },
        1 if value.bits == 0 || value.bits == 1 => Value::Boolean(value.bits != 0),
        2 => match i32::try_from(value.bits) {
            Ok(bits) => Value::Integer(bits),
            Err(_) => return ProjectedMetadataIntResult { value: 0,
                status: StatusCode::BAD_VALUE as i32, failure: std::ptr::null_mut() },
        },
        3 => match u32::try_from(value.bits) {
            Ok(bits) => Value::FloatBits(bits),
            Err(_) => return ProjectedMetadataIntResult { value: 0,
                status: StatusCode::BAD_VALUE as i32, failure: std::ptr::null_mut() },
        },
        4 => match u32::try_from(value.bits) {
            Ok(bits) => Value::Resource(bits),
            Err(_) => return ProjectedMetadataIntResult { value: 0,
                status: StatusCode::BAD_VALUE as i32, failure: std::ptr::null_mut() },
        },
        _ => return ProjectedMetadataIntResult { value: 0,
            status: StatusCode::BAD_VALUE as i32, failure: std::ptr::null_mut() },
    } };
    match crate::native_bundle::projected_metadata_get_int(key(name), value) {
        Ok(value) => ProjectedMetadataIntResult { value, status: 0, failure: std::ptr::null_mut() },
        Err(error) => ProjectedMetadataIntResult {
            value: 0, status: 0,
            failure: native_handler_runtime::CallbackFailure::new(error).into_owned_handle(),
        },
    }
}
/// # Safety
/// Object/key and optional value are borrowed for this call. Only an accepted put retains value.
// API: M:android.os.Bundle#putParcelable(String,android.os.Parcelable)
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_put_parcelable(raw: *const c_void, name: Text,
    value: *const ParcelableReference) -> *mut c_void {
    let object = object(raw);
    if !matches!(&*object.contents.lock().unwrap(), Contents::Map(_)) {
        // Explicit unfinished lazy-unparcel path; never return success or an empty replacement.
        return native_binder_death::failure::status_to_callback_failure(
            StatusCode::INVALID_OPERATION.into()).into_owned_handle();
    }
    let value = value.as_ref().map(|value| Arc::new(Parcelable::from_owned(ParcelableReference {
        object: ((*value.operations).clone_reference)(value.object), operations: value.operations,
    })));
    let old = {
        let mut contents = object.contents.lock().unwrap();
        let Contents::Map(map) = &mut *contents else { unreachable!("map cannot become parcelled"); };
        map.put(key(name).map(|name| name.to_utf16_vec()), value.map_or(Value::Null, Value::Parcelable))
    };
    let old = match old { Ok(old) => old, Err(error) => return error.into_callback_failure().into_owned_handle() };
    drop(old);
    object.fds.store(-1, Ordering::Relaxed);
    std::ptr::null_mut()
}
/// # Safety
/// Borrows object/key, and transfers a nullable same-object Parcelable reference to output.
#[no_mangle]
pub unsafe extern "C" fn native_bundle_object_get_parcelable(raw: *const c_void, name: Text,
    output: *mut ParcelableReference) -> i32 {
    *output = ParcelableReference { object: std::ptr::null(), operations: std::ptr::null() };
    let value = {
        let contents = object(raw).contents.lock().unwrap();
        match &*contents {
            Contents::Map(map) => map.get(key(name).map(|name| name.to_utf16_vec()).as_deref()),
            Contents::Parcelled(_, _) | Contents::MissingMap => return StatusCode::INVALID_OPERATION as i32,
        }
    };
    match value {
        Some(Value::Parcelable(value)) => { *output = value.as_ref().clone().into_owned(); },
        Some(Value::Null) | None => {},
        Some(_) => return StatusCode::BAD_TYPE as i32,
    }
    0
}

/// The original Bundle object for platform callers inside Framework/services.
/// Its Object, map, monitor and SDK references are the same resident owner;
/// no second mutable map or Framework singleton is introduced.
#[derive(Clone)]
pub struct BundleReference(Arc<Object>);
impl Default for BundleReference { fn default() -> Self { Self::new() } }
impl BundleReference {
    /// Original BaseBundle.isEmpty on its own mutable state.
    pub(crate) fn is_empty(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.unparcel()?;
        let contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*contents {
            Contents::Map(map) | Contents::Parcelled(_, Some(map)) => Ok(map.len() == 0),
            _ => Err(native_throwable_sdk::null_pointer_failure()),
        }
    }
    /// The same Bundle creator's already-received lazy BaseBundle payload.
    /// No value is decoded, reparcelled or copied before the original getter.
    pub fn from_parcelled(value: Bundle) -> Self {
        Self(new_object(Contents::Parcelled(value, None)))
    }

    /// The original Parcelable is the Bundle itself on the presenter save path.
    #[cfg(target_os = "android")]
    pub(crate) fn into_saved_state(self) -> crate::native_abs_saved_state::SavedState {
        crate::native_abs_saved_state::SavedState::new(self.0)
    }
    /// Original Bundle diagnostic using its resident map or still-parcelled payload.
    #[cfg(target_os = "android")]
    pub fn diagnostic_string_utf16(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        crate::native_abs_saved_state::SavedStateObject::object_to_string_utf16(self.0.as_ref(), 0)
    }
    /// Original Bundle.clone(), distinct identity and a shallow value copy.
    pub fn shallow_copy(&self) -> Result<Self, native_handler_runtime::CallbackFailure> {
        copy_object(&self.0).map(Self).map_err(binder::Status::from)
            .map_err(native_binder_death::failure::status_to_callback_failure)
    }
    /// Original BaseBundle.remove on the actual mutable ArrayMap. Retired
    /// values release only after its storage guard has gone out of scope.
    pub fn remove(&self, name: Option<&str>) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.unparcel()?;
        let units = name.map(|name| name.to_utf16_vec());
        let old = {
            let mut contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &mut *contents {
                Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map.remove(units.as_deref()),
                _ => return Err(native_throwable_sdk::null_pointer_failure()),
            }
        };
        drop(old);
        Ok(())
    }
    pub fn put_float(&self, name: Option<&str>, value: f32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.put_value(name, Value::Float(value))
    }
    /// BaseBundle.putIntArray retains the array in this Bundle's original map.
    pub fn put_int_array(&self, name: Option<&str>, values: Option<Vec<i32>>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.put_value(name, values.map_or(Value::Null, |values| Value::IntArray(Arc::new(values))))
    }

    /// BaseBundle.getIntArray retains the existing immutable storage during the SDK read.
    pub fn get_int_array(&self, name: Option<&str>)
        -> Result<Option<Arc<Vec<i32>>>, native_handler_runtime::CallbackFailure> {
        match self.value_for_key(name)? {
            None | Some(Value::Null | Value::String(None)) => Ok(None),
            Some(Value::IntArray(values)) => Ok(Some(values)),
            Some(value) => {
                crate::native_bundle::reference_type_warning(name, value.class_name()?, "int[]", "[I")?;
                Ok(None)
            }
        }
    }
    /// The same IBinder is retained until removal or final Bundle retirement.
    pub fn put_binder(&self, name: Option<&str>, binder: Option<SpIBinder>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.put_value(name, binder.map_or(Value::Null, Value::Binder))
    }

    /// Unparcels once at the original getter and retains the same Binder object.
    pub fn get_binder(&self, name: Option<&str>)
        -> Result<Option<SpIBinder>, native_handler_runtime::CallbackFailure> {
        match self.value_for_key(name)? {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Binder(value)) => Ok(Some(value)),
            Some(value) => {
                crate::native_bundle::reference_type_warning(name, value.class_name()?, "IBinder", "android.os.IBinder")?;
                Ok(None)
            }
        }
    }
    /// Same boxed Float read; the wrong-type warning remains Bundle-owned.
    pub fn get_float(&self, name: &str, default: f32)
        -> Result<f32, native_handler_runtime::CallbackFailure> {
        use crate::native_bundle::ProjectedMetadataValue as Projected;
        let value = match self.value(name)? {
            None | Some(Value::Null | Value::String(None)) => return Ok(default),
            Some(Value::Float(value)) => return Ok(value),
            Some(Value::Integer(value)) => Projected::Integer(value),
            Some(Value::Boolean(value)) => Projected::Boolean(value),
            Some(Value::String(_)) => Projected::String(""),
            Some(value) => {
                // Both original warning lines and CCE retain the real class;
                // do not coerce another Number to float.
                return Bundle::get_float_type_warning(name, value.class_name()?, default);
            }
        };
        crate::native_bundle::projected_metadata_get_float(Some(name), value, default)
            .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)
    }
    /// Already-received IRemoteCallback payload for the existing platform Parcelable readers.
    /// This borrows its original lazy envelope, without another Parcel or copied map. The
    /// selected CacheQuota/health-check replies originate in real IPC, not local map writers.
    pub fn original_callback_payload(&self) -> Result<Bundle, native_handler_runtime::CallbackFailure> {
        match &*self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            Contents::Parcelled(bundle, None) => Ok(bundle.clone()),
            _ => Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "callback Parcelable reader for a local object-map remains unpaired"))),
        }
    }
    /// # Safety
    /// raw is a live constructor/SDK-issued Bundle object from this original owner.
    pub unsafe fn from_owner_reference(raw: *const c_void) -> Self {
        Arc::increment_strong_count(raw.cast::<Object>());
        Self(Arc::from_raw(raw.cast::<Object>()))
    }
    /// Transfers one owned reference to the existing Bundle SDK representation.
    pub fn into_owned_handle(self) -> *const c_void { Arc::into_raw(self.0).cast() }
    /// Original API reference to this SAME object; only the outward APP boundary uses its table.
    pub fn as_reference(&self) -> native_application_abi::Reference {
        unsafe { native_application_abi::Reference::from_class_parts(
            Arc::into_raw(self.0.clone()).cast(), native_bundle_object_retain,
            native_bundle_object_release, native_application_abi::ReferenceClass::BUNDLE,
        ) }
    }

    /// Retain this owner’s object from a live, type-erased SDK reference.
    pub fn from_borrowed_reference(reference: &native_application_abi::Reference) -> Option<Self> {
        if !reference.has_class(native_application_abi::ReferenceClass::BUNDLE) {
            return None;
        }
        // The class identifies this owner's Arc allocation before the pointer is read.
        Some(unsafe { Self::from_owner_reference(reference.as_ptr()) })
    }

    /// Original setAllowFds; this policy belongs to this Bundle.
    pub fn set_allow_fds(&self, allow: bool) -> bool {
        self.0.allow_fds.swap(allow, Ordering::Relaxed)
    }

    /// Read the original lazy Bundle from a Binder Parcelable's status-code boundary.
    pub fn read_nullable_status(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, StatusCode> {
        Bundle::read_nullable(parcel).map(|value| value.map(Self::from_parcelled))
    }

    /// Nullable original AIDL Bundle envelope over this same mutable object.
    pub fn read_nullable(parcel: &BorrowedParcel<'_>)
        -> Result<Option<Self>, native_handler_runtime::CallbackFailure> {
        Bundle::read_nullable_original(parcel).map(|value| value.map(Self::from_parcelled))
    }
    /// Original same-object nullable writer, including the actual allow-FD finally.
    pub fn write_nullable(parcel: &mut BorrowedParcel<'_>, value: Option<&Self>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        match value {
            Some(value) => value.write_to_parcel(parcel, 0),
            None => native_binder_death::proxy::write_int(parcel, -1)
                .map_err(native_binder_death::failure::status_to_callback_failure),
        }
    }
    /// Original putBundle retains the SAME nested object, not a serialized map copy.
    pub fn put_bundle(&self, name: Option<&str>, value: Option<Self>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.put_value(name, value.map_or(Value::Null, Value::Bundle))
    }
    /// Original putParcelable for a same-platform owner. This retains the SAME
    /// object and uses this Bundle's normal unparcel/ArrayMap/retirement body.
    pub fn put_parcelable(&self, name: Option<&str>, value: Option<Parcelable>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.put_value(name, value.map_or(Value::Null, |value| Value::Parcelable(Arc::new(value))))
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn put_intent(&self, name: &str, intent: ResidentIntent)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.put_value(Some(name), Value::Intent(intent))
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn put_char_sequence(&self, name: &str, value: crate::native_spannable::TextRef)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.put_value(Some(name), Value::CharSequence(value))
    }

    /// Replaces one slot after the caller has unpacked the Bundle and validated its Intent edges.
    /// The returned value is released after the caller's ownership edit ends.
    #[cfg(native_framework_libcore)]
    pub(crate) fn replace_parcelable_array(&self, name: Option<&str>, value: Option<Arc<[Option<ParcelableArrayItem>]>>)
        -> Result<Option<Value>, native_handler_runtime::CallbackFailure> {
        self.replace_resident_value(name, value.map_or(Value::Null, Value::ParcelableArray))
    }
    /// Original putSparseParcelableArray for the actual hierarchy state values.
    #[cfg(target_os = "android")]
    pub fn put_sparse_saved_states(&self, name: Option<&str>, value: Option<SparseSavedStates>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.put_value(name, value.map_or(Value::Null, Value::SparseSavedStates))
    }
    fn put_value(&self, name: Option<&str>, value: Value)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.unparcel()?;
        self.replace_resident_value(name, value).map(drop)
    }

    fn replace_resident_value(&self, name: Option<&str>, value: Value)
        -> Result<Option<Value>, native_handler_runtime::CallbackFailure> {
        let old = {
            let mut contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let map = match &mut *contents {
                Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map,
                _ => return Err(native_throwable_sdk::null_pointer_failure()),
            };
            map.put(name.map(|name| name.to_utf16_vec()), value)
        };
        let old = old.map_err(object_map::PutFailure::into_callback_failure)?;
        self.0.fds.store(-1, Ordering::Relaxed);
        Ok(old)
    }
    /// Original Bundle boxed-primitive put operations at Intent.parseUri's
    /// same-platform call site. The key and String value retain every original
    /// UTF-16 unit; this updates this SAME mutable ArrayMap, without a Parcel.
    pub fn put_original_scalar_utf16(&self, name: Option<&[u16]>,
        value: crate::native_bundle::OriginalScalarValue)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.unparcel()?;
        let value = match value {
            crate::native_bundle::OriginalScalarValue::Null => Value::Null,
            crate::native_bundle::OriginalScalarValue::Integer(value) => Value::Integer(value),
            crate::native_bundle::OriginalScalarValue::Short(value) => Value::Short(value),
            crate::native_bundle::OriginalScalarValue::Byte(value) => Value::Byte(value),
            crate::native_bundle::OriginalScalarValue::Character(value) => Value::Character(value),
            crate::native_bundle::OriginalScalarValue::String(value) => Value::String(value),
            crate::native_bundle::OriginalScalarValue::Long(value) => Value::Long(value),
            crate::native_bundle::OriginalScalarValue::Float(value) => Value::Float(value),
            crate::native_bundle::OriginalScalarValue::Double(value) => Value::Double(value),
            crate::native_bundle::OriginalScalarValue::Boolean(value) => Value::Boolean(value),
            _ => return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "not a boxed primitive Intent URI extra"))),
        };
        let old = {
            let mut contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let map = match &mut *contents {
                Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map,
                _ => {
                    drop(contents);
                    return Err(native_throwable_sdk::null_pointer_failure());
                },
            };
            map.put(name.map(<[u16]>::to_vec), value)
        };
        let old = old.map_err(object_map::PutFailure::into_callback_failure)?;
        drop(old);
        Ok(())
    }
    fn value(&self, name: &str) -> Result<Option<Value>, native_handler_runtime::CallbackFailure> {
        self.value_for_key(Some(name))
    }
    fn value_for_key(&self, name: Option<&str>) -> Result<Option<Value>, native_handler_runtime::CallbackFailure> {
        self.unparcel()?;
        let name = name.map(|name| name.to_utf16_vec());
        let contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*contents {
            Contents::Map(map) | Contents::Parcelled(_, Some(map)) => Ok(map.get(name.as_deref())),
            _ => Err(native_throwable_sdk::null_pointer_failure()),
        }
    }
    /// Original nullable typed nested Bundle getter on the same resident map.
    pub fn get_bundle(&self, name: &str) -> Result<Option<Self>, native_handler_runtime::CallbackFailure> {
        match self.value(name)? {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Bundle(value)) => Ok(Some(value)),
            Some(value) => {
                self.type_warning(name, "Bundle", &value)?;
                Ok(None)
            },
        }
    }
    /// BaseBundle.getString on the same resident map, preserving UTF16/null and the original
    /// caught cast/typeWarning. Callback/error printing occurs outside the field borrow.
    pub fn get_string(&self, name: &str)
        -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        self.get_string_nullable(Some(name))
    }
    /// Same original nullable-key map lookup as BaseBundle.getString(String).
    pub fn get_string_nullable(&self, name: Option<&str>)
        -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        self.unparcel()?;
        let key = name.map(|name| name.to_utf16_vec());
        let value = {
            let fields = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &*fields {
                Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map.get(key.as_deref()),
                _ => return Err(native_throwable_sdk::null_pointer_failure()),
            }
        };
        match value {
            None | Some(Value::Null | Value::String(None)) => Ok(None),
            Some(Value::String(value)) => Ok(value),
            #[cfg(native_framework_libcore)]
            Some(Value::CharSequence(text)) if text.text().as_any().is::<crate::native_spannable::PlainText>() =>
                text.text().to_utf16().map(Some),
            Some(value) => {
                crate::native_bundle::string_type_warning(name, value.class_name()?)?;
                Ok(None)
            },
        }
    }
    /// Original deprecated getParcelable, retaining an actual issued Parcelable
    /// instead of its bytes/class name. No fragment state is fabricated for null.
    pub fn get_parcelable(&self, name: &str)
        -> Result<Option<Parcelable>, native_handler_runtime::CallbackFailure> {
        match self.value(name)? {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Parcelable(value)) => Ok(Some(value.as_ref().clone())),
            Some(Value::Lazy(_) | Value::Bundle(_)) => Err(native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "Bundle actual lazy/resident Parcelable projection is not paired"))),
            Some(value) => {
                crate::native_bundle::reference_type_warning(Some(name), value.class_name()?,
                    "Parcelable", "android.os.Parcelable")?;
                Ok(None)
            },
        }
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn is_parcelled(&self) -> bool {
        matches!(*self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner), Contents::Parcelled(..))
    }

    /// Ownership inspection uses the resident map. It never runs a Parcelable creator.
    #[cfg(native_framework_libcore)]
    pub(crate) fn resident_intent(&self, key: &[u16])
        -> Option<ResidentIntent> {
        let contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Contents::Map(map) = &*contents else { return None; };
        match map.get(Some(key)) {
            Some(Value::Intent(intent)) => Some(intent),
            _ => None,
        }
    }

    /// Visits only resident ownership edges. It never runs a Parcelable creator.
    #[cfg(native_framework_libcore)]
    pub(crate) fn visit_resident_intents(&self, visit: impl FnMut(&ResidentIntent)) {
        let contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Contents::Map(map) | Contents::Parcelled(_, Some(map)) = &*contents { map.visit_intents(visit); }
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn get_intent(&self, key: &str)
        -> Result<Option<ResidentIntent>, native_handler_runtime::CallbackFailure> {
        match self.value_with_creator(key, Some(4), parcelable_creator::read_intent_parcelable)? {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Intent(intent)) => Ok(Some(intent)),
            Some(value) => {
                crate::native_bundle::typed_reference_warning(key, value.class_name()?, "android.content.Intent")?;
                Ok(None)
            },
        }
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn get_parcelable_array(&self, key: &str)
        -> Result<Option<Arc<[Option<ParcelableArrayItem>]>>, native_handler_runtime::CallbackFailure> {
        match self.value_with_creator(key, Some(16), parcelable_creator::read_intent_parcelable_array)? {
            None | Some(Value::Null) => Ok(None),
            Some(Value::ParcelableArray(items)) => Ok(Some(items)),
            Some(value) => {
                crate::native_bundle::reference_type_warning(Some(key), value.class_name()?,
                    "Parcelable[]", "[Landroid.os.Parcelable;")?;
                Ok(None)
            },
        }
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn get_char_sequence(&self, key: &str)
        -> Result<Option<crate::native_spannable::TextRef>, native_handler_runtime::CallbackFailure> {
        match self.value(key)? {
            None | Some(Value::Null) => Ok(None),
            Some(Value::CharSequence(text)) => Ok(Some(text)),
            Some(Value::String(text)) => Ok(text.map(crate::native_spannable::PlainText::from_owned)),
            Some(value) => {
                crate::native_bundle::reference_type_warning(Some(key), value.class_name()?, "CharSequence", "java.lang.CharSequence")?;
                Ok(None)
            },
        }
    }

    /// The typed Uri read used by Intent's original stream migration.
    #[cfg(native_framework_libcore)]
    pub(crate) fn get_uri(&self, name: &str)
        -> Result<Option<Arc<crate::native_uri::Uri>>, native_handler_runtime::CallbackFailure> {
        let Some(value) = self.value(name)? else { return Ok(None); };
        let actual_class = match &value {
            Value::Null => return Ok(None),
            Value::Parcelable(parcelable) => {
                // Authenticate the Uri owner before reading the Parcelable layout.
                if let Some(uri) = unsafe { crate::native_uri::retain_parcelable(parcelable.as_reference()) } {
                    return Ok(Some(uri));
                }
                parcelable.class_name()
            }
            Value::Lazy(value) if value.tag() == 4 => return Err(native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "Bundle lazy Uri Parcelable reader is not paired"))),
            value => value.class_name()?,
        };
        crate::native_bundle::typed_reference_warning(name, actual_class, "android.net.Uri")?;
        Ok(None)
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn parcelable_list_entries(&self, name: &str)
        -> Result<Option<Arc<ParcelableList>>, native_handler_runtime::CallbackFailure> {
        match self.value(name)? {
            None | Some(Value::Null) => Ok(None),
            Some(Value::ParcelableList(values)) => Ok(Some(values)),
            Some(value) => {
                crate::native_bundle::reference_type_warning(Some(name), value.class_name()?,
                    "ArrayList", "java.util.ArrayList")?;
                Ok(None)
            }
        }
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn string_list_entries(&self, name: &str)
        -> Result<Option<Arc<Vec<Option<Vec<u16>>>>>, native_handler_runtime::CallbackFailure> {
        match self.value(name)? {
            None | Some(Value::Null) => Ok(None),
            Some(Value::StringList(values)) => Ok(Some(values)),
            Some(value) => {
                crate::native_bundle::string_array_list_type_warning(Some(name), value.class_name()?)?;
                Ok(None)
            }
        }
    }
    /// Original getStringArrayList nullable read used by ActivityTransitionState.
    /// No shared-element producer has been paired here; an actual positive List
    /// remains explicitly unfinished rather than being replaced by an empty list.
    pub fn get_string_array_list(&self, name: &str)
        -> Result<Option<Vec<Vec<u16>>>, native_handler_runtime::CallbackFailure> {
        match self.value(name)? {
            None | Some(Value::Null) => Ok(None),
            Some(Value::StringList(values)) => values.iter().map(|value| value.clone().ok_or_else(||
                native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "nullable String-list element in the existing non-null getter carrier is not paired"))))
                .collect::<Result<Vec<_>, _>>().map(Some),
            Some(Value::Lazy(value)) if value.tag() == 11 => Err(native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "Bundle actual String ArrayList values are not paired"))),
            Some(value) => {
                crate::native_bundle::string_array_list_type_warning(Some(name), value.class_name()?)?;
                Ok(None)
            },
        }
    }
    /// Original hierarchy's actual CREATOR is supplied by Window, never a new registry.
    #[cfg(target_os = "android")]
    pub fn get_sparse_saved_states(&self, name: &str, creator: &dyn crate::native_abs_saved_state::SavedStateCreator)
        -> Result<Option<SparseSavedStates>, native_handler_runtime::CallbackFailure> {
        self.get_nullable_sparse_saved_states(Some(name), creator)
    }
    /// Original nullable key used by submenu action View state.
    #[cfg(target_os = "android")]
    pub(crate) fn get_nullable_sparse_saved_states(&self, name: Option<&str>, creator: &dyn crate::native_abs_saved_state::SavedStateCreator)
        -> Result<Option<SparseSavedStates>, native_handler_runtime::CallbackFailure> {
        self.unparcel()?;
        let units = name.map(|name| name.to_utf16_vec());
        let index = {
            let contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &*contents {
                Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map.index_of(units.as_deref()),
                _ => return Err(native_throwable_sdk::null_pointer_failure()),
            }
        };
        let Some(index) = index else { return Ok(None); };
        let _selected = match self.value_for_key(name)? {
            None | Some(Value::Null) => return Ok(None),
            Some(Value::SparseSavedStates(value)) => return Ok(Some(value)),
            Some(Value::Lazy(value)) if value.tag() == 12 => value,
            Some(value) => { self.type_warning(name.unwrap_or("null"), "SparseArray", &value)?; return Ok(None); },
        };
        let _monitor = self.0.monitor.enter();
        // Same captured-index recheck as BaseBundle.unwrapLazyValueFromMapLocked;
        // a shallow alias may already have published this supplier's object.
        let current = {
            let contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &*contents { Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map.entry(index)
                .map_err(|_| native_throwable_sdk::array_index_out_of_bounds(index as i32))?.1,
                _ => return Err(native_throwable_sdk::null_pointer_failure()) }
        };
        let value = match current {
            Value::Lazy(value) if value.tag() == 12 => value,
            Value::Null => return Ok(None),
            Value::SparseSavedStates(value) => return Ok(Some(value)),
            value => { drop(_monitor); self.type_warning(name.unwrap_or("null"), "SparseArray", &value)?; return Ok(None); },
        };
        let _parcel = value.source_loan();
        let resolved = value.resolve(|source| self.decode_sparse_saved_states(source, creator))?;
        let array = match &resolved { Value::Null => None,
            Value::SparseSavedStates(value) => Some(value.clone()),
            _ => unreachable!("same original SparseArray supplier") };
        // Original BaseBundle.getValueAt commits at the captured ArrayMap index;
        // CREATOR reentry must not turn this into a new lookup by key.
        self.commit_lazy_value(index, resolved)?;
        Ok(array)
    }
    #[cfg(target_os = "android")]
    fn decode_sparse_saved_states(&self, parcel: &BorrowedParcel<'_>,
        creator: &dyn crate::native_abs_saved_state::SavedStateCreator)
        -> Result<Value, native_handler_runtime::CallbackFailure> {
        // Original source.readValue starts at mPosition, not at a new parcel's
        // zero. The actual CREATOR below sees this SAME source/absolute cursor.
        let tag = native_binder_death::proxy::read_int(parcel);
        if tag != 12 {
            return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "actual non-SparseArray lazy value reader")));
        }
        let expected = native_binder_death::proxy::read_int(parcel);
        let start = parcel.get_data_position();
        let value = Self::read_sparse_saved_states_body(parcel, creator)?;
        let actual = parcel.get_data_position().wrapping_sub(start);
        if actual != expected {
            let text = match &value {
                Value::Null => "null".to_utf16_vec(),
                Value::SparseSavedStates(array) => crate::native_sparse_array::SparseArray::object_to_string_shared(array,
                    |state| state.rooted()?.object_to_string_utf16())?,
                _ => unreachable!("original SparseArray read body"),
            };
            Self::parcel_length_warning(&text, "VAL_SPARSEARRAY", actual, expected)?;
        }
        Ok(value)
    }
    #[cfg(target_os = "android")]
    fn read_sparse_saved_states_body(parcel: &BorrowedParcel<'_>,
        creator: &dyn crate::native_abs_saved_state::SavedStateCreator)
        -> Result<Value, native_handler_runtime::CallbackFailure> {
        let count = native_binder_death::proxy::read_int(parcel);
        if count < 0 { return Ok(Value::Null); }
        let array = Arc::new(Mutex::new(crate::native_sparse_array::SparseArray::try_with_capacity(count)?));
        for _ in 0..count {
            let key = native_binder_death::proxy::read_int(parcel);
            let tag = native_binder_death::proxy::read_int(parcel);
            let state = if tag == -1 { None } else if tag == 4 {
                let length = native_binder_death::proxy::read_int(parcel);
                let start = parcel.get_data_position();
                let state = crate::native_abs_saved_state::read_typed(Some(parcel), creator)?;
                let actual = parcel.get_data_position().wrapping_sub(start);
                if actual != length {
                    let object = match &state {
                        Some(state) => state.object_to_string_utf16()?,
                        None => "null".to_utf16_vec(),
                    };
                    // Original readValue logs this mismatch, then returns the SAME
                    // object at its actual cursor. It neither throws BadParcelable
                    // nor seeks to the declared end of a misbehaving CREATOR.
                    Self::parcel_length_warning(&object, "VAL_PARCELABLE", actual, length)?;
                }
                state
            } else {
                return Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, "SparseArray hierarchy non-Parcelable value")));
            };
            // Keep the creator's complete source lease until the original array
            // field accepts the SAME resident object, including an owned failure.
            let old = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .append_nullable(key, state.as_ref().map(|state| state.resident()))?;
            drop(old);
            drop(state);
        }
        Ok(Value::SparseSavedStates(array))
    }
    #[cfg(target_os = "android")]
    fn parcel_length_warning(object: &[u16], kind: &str, actual: i32, expected: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let mut text: Vec<u16> = "Unparcelling of ".to_utf16_vec();
        text.extend_from_slice(object);
        text.extend(format!(" of type {kind}  consumed {actual} bytes, but {expected} expected.").encode_utf16());
        crate::native_log_wtf::wtf_stack_units(crate::native_log_output::SYSTEM, "Parcel", &text)
            .map(|_| ()).map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)
    }
    fn type_warning(&self, name: &str, expected: &str, value: &Value)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let cast_target = match expected {
            "Bundle" => "android.os.Bundle", "SparseArray" => "android.util.SparseArray",
            _ => unreachable!("original two reference getters"),
        };
        crate::native_bundle::reference_type_warning(Some(name), value.class_name()?, expected, cast_target)
    }
    /// Original new Bundle(), with its empty mutable ArrayMap.
    pub fn new() -> Self {
        Self(new_object(Contents::Map(Map::default())))
    }
    /// Original Bundle.EMPTY: one Bundle with the canonical immutable ArrayMap.EMPTY.
    /// Ordinary shallow copies still allocate their own mutable ArrayMap.
    pub fn empty() -> Self {
        static EMPTY: Mutex<Option<Arc<Object>>> = Mutex::new(None);
        let mut slot = EMPTY.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Self(slot.get_or_insert_with(|| new_object(Contents::Map(Map::immutable_empty()))).clone())
    }

    /// Original BaseBundle.putString, including explicit null values and nullable keys.
    pub fn put_string(&self, name: Option<&str>, value: Option<&[u16]>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.unparcel()?;
        let retired = {
            let mut fields = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &mut *fields {
                Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map.put(
                    name.map(|name| name.to_utf16_vec()), Value::String(value.map(<[u16]>::to_vec))),
                _ => return Err(native_throwable_sdk::null_pointer_failure()),
            }
        };
        let retired = retired.map_err(object_map::PutFailure::into_callback_failure)?;
        drop(retired);
        Ok(())
    }
    /// Original same-platform Bundle.putParcelableArrayList: retains the same Parcelable
    /// objects and does not run a writer until a real Parcel consumer asks for serialization.
    pub fn put_parcelable_array_list(&self, name: Option<&str>, values: Vec<Option<Arc<Parcelable>>>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.put_value(name, Value::ParcelableList(Arc::new(values)))
    }
    /// Original reached Bundle.putStringArrayList, preserving nullable elements.
    pub fn put_string_array_list(&self, name: Option<&str>, values: Vec<Option<Vec<u16>>>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.put_value(name, Value::StringList(Arc::new(values)))
    }

    /// Original Bundle.hasFileDescriptors caches the actual query and does not force a
    /// parcelled Bundle's map. Sparse states call their actual describeContents virtual.
    pub fn has_file_descriptors(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.0.has_file_descriptors()
    }

    /// Original BaseBundle.dumpStats over the SAME itemwise map. No map/SparseArray
    /// storage loan crosses a Parcelable writer, CREATOR, or recursive Bundle call.
    #[cfg(target_os = "android")]
    pub fn dump_stats(writer: &crate::native_indenting_print_writer::IndentingPrintWriter,
        bundle: Option<&Self>, creator: &dyn crate::native_abs_saved_state::SavedStateCreator)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        writer.increase_indent()?;
        let Some(bundle) = bundle else {
            // This early return deliberately does not decreaseIndent in AOSP.
            return writer.println(Some(&"[null]".to_utf16_vec()));
        };
        bundle.unparcel()?;
        // getItemwiseMap holds this same original Bundle monitor while resolving
        // ALL lazy values, before the first statistics writer.
        let _monitor = bundle.0.monitor.enter();
        let mut at = 0;
        loop {
            let value = {
                let contents = bundle.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let map = match &*contents { Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map,
                    _ => return Err(native_throwable_sdk::null_pointer_failure()) };
                if at >= map.len() { None } else { Some(map.entry(at).map_err(|status|
                    native_binder_death::failure::status_to_callback_failure(binder::Status::from(status)))?.1) }
            };
            let Some(value) = value else { break; };
            if let Value::Lazy(lazy) = value {
                let _parcel = lazy.source_loan();
                let value = lazy.resolve(|source| match lazy.tag() {
                    12 => bundle.decode_sparse_saved_states(source, creator),
                    _ => Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported, "Bundle itemwise non-hierarchy Parcelable CREATOR is not paired"))),
                })?;
                bundle.commit_lazy_value(at, value)?;
            }
            at += 1;
        }
        drop(_monitor);
        let mut index = 0;
        loop {
            let entry = {
                let contents = bundle.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let map = match &*contents { Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map,
                    _ => return Err(native_throwable_sdk::null_pointer_failure()) };
                if index >= map.len() { None } else { Some(map.entry(index).map_err(|status|
                    native_binder_death::failure::status_to_callback_failure(binder::Status::from(status)))?) }
            };
            let Some((key, value)) = entry else { break; };
            Self::dump_value_stats(writer, key.as_deref(), &value, creator)?;
            index += 1;
        }
        writer.decrease_indent()?;
        Ok(())
    }
    #[cfg(target_os = "android")]
    fn dump_value_stats(writer: &crate::native_indenting_print_writer::IndentingPrintWriter,
        key: Option<&[u16]>, value: &Value, creator: &dyn crate::native_abs_saved_state::SavedStateCreator)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        if !dump_value_stats(writer, key, |parcel| object_map::write_value(parcel, value))? {
            return Ok(());
        }
        match value {
            Value::Bundle(bundle) => Self::dump_stats(writer, Some(bundle), creator),
            Value::SparseSavedStates(array) => {
                writer.increase_indent()?;
                let mut index = 0;
                loop {
                    let item = {
                        let mut array = array.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        if index >= array.api_size() { None } else {
                            Some((array.key_at_compacted(index)?, array.value_at_compacted(index)?))
                        }
                    };
                    let Some((key, state)) = item else { break; };
                    let key: Vec<u16> = format!("0x{:x}", key as u32).to_utf16_vec();
                    dump_value_stats(writer, Some(&key), |parcel| {
                        let state=match state{crate::native_sparse_array::SparseValue::Null=>None,
                            crate::native_sparse_array::SparseValue::Value(state)=>Some(state),
                            crate::native_sparse_array::SparseValue::Deleted=>return Err(object_map::deleted_sparse_value_failure())};
                        parcel.write(&if state.is_some() { 4_i32 } else { -1_i32 })
                            .map_err(|status| native_binder_death::failure::status_to_callback_failure(
                                binder::Status::from(status)))?;
                        if let Some(state) = state {
                            let length_at = parcel.get_data_position();
                            parcel.write(&-1_i32).map_err(|status| native_binder_death::failure::status_to_callback_failure(binder::Status::from(status)))?;
                            let start = parcel.get_data_position();
                            let state = state.rooted()?;
                            unsafe { crate::native_abs_saved_state::write_typed(Some(&state), Some(parcel), 0)?; }
                            let end = parcel.get_data_position();
                            unsafe { parcel.set_data_position(length_at).map_err(|status| native_binder_death::failure::status_to_callback_failure(binder::Status::from(status)))?; }
                            parcel.write(&(end - start)).map_err(|status| native_binder_death::failure::status_to_callback_failure(binder::Status::from(status)))?;
                            unsafe { parcel.set_data_position(end).map_err(|status| native_binder_death::failure::status_to_callback_failure(binder::Status::from(status)))?; }
                        }
                        Ok(())
                    })?;
                    index += 1;
                }
                writer.decrease_indent()?;
                Ok(())
            },
            _ => Ok(()),
        }
    }

    /// Borrow this exact shared object identity, without transferring ownership.
    pub fn as_owner_reference(&self) -> *const c_void { Arc::as_ptr(&self.0).cast() }
    /// Original getSize of mParcelledData; live map state reports zero without a writer.
    pub fn parcelled_data_size_for_launch(&self) -> i32 {
        let contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*contents {
            Contents::Parcelled(value, _) => value.parcelled_data_size_for_launch(),
            _ => 0,
        }
    }

    /// Original AIDL OUT readFromParcel replaces contents in this same object.
    /// Decoding failures precede its field commit. An existing mMap remains owned
    /// until the next unparcel; old Parcel data releases outside the field guard.
    /// The Java method resets ALLOW_FDS only after read succeeds.
    pub fn read_from_parcel(&self, parcel: &BorrowedParcel<'_>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let bundle = Bundle::read_original_body(parcel)?;
        let fds = bundle.has_file_descriptors();
        if bundle.weak_source_parcel().is_some() {
            self.0.lazy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).owns = true;
        }
        let old = {
            let mut contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let old = std::mem::replace(&mut *contents, Contents::MissingMap);
            let (old_parcel, map) = match old {
                Contents::Map(map) => (None, Some(map)),
                Contents::Parcelled(parcel, map) => (Some(parcel), map),
                Contents::MissingMap => (None, None),
            };
            *contents = Contents::Parcelled(bundle, map);
            old_parcel
        };
        drop(old);
        self.0.allow_fds.store(true, Ordering::Relaxed);
        self.0.fds.store(i32::from(fds), Ordering::Relaxed);
        Ok(())
    }

    /// Original writeToParcel, with the same ALLOW_FDS finally and live ArrayMap
    /// entries used by the SDK writer. Parcelable failures remain owned.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, _flags: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.0.write_to_parcel(parcel)
    }

    /// BaseBundle.putInt on the actual OUT object. The reached WMS producer
    /// writes the same mutable map, not an independently returned synchronization ID.
    pub fn put_int(&self, name: Option<&str>, value: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.unparcel()?;
        let old = {
            let mut contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let map = match &mut *contents {
                Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map,
                _ => {
                    drop(contents);
                    return Err(native_throwable_sdk::null_pointer_message(Some(&
                        "Attempt to invoke virtual method 'java.lang.Object android.util.ArrayMap.put(java.lang.Object, java.lang.Object)' on a null object reference"
                            .to_utf16_vec())));
                },
            };
            map.put(name.map(|name| name.to_utf16_vec()), Value::Integer(value))
        };
        let old = old.map_err(object_map::PutFailure::into_callback_failure)?;
        drop(old);
        Ok(())
    }

    /// BaseBundle.getInt retains nullable/absent default and the original boxed
    /// cast warning. Parcel decoding and Log callbacks execute outside field guards.
    pub fn get_int(&self, name: &str, default: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        self.unparcel()?;
        let name_units: Vec<u16> = name.to_utf16_vec();
        let value = {
            let contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &*contents {
                Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map.get(Some(&name_units)),
                Contents::MissingMap | Contents::Parcelled(_, None) => {
                    drop(contents);
                    return Err(native_throwable_sdk::null_pointer_message(Some(&
                        "Attempt to invoke virtual method 'java.lang.Object android.util.ArrayMap.get(java.lang.Object)' on a null object reference"
                            .to_utf16_vec())));
                },
            }
        };
        match value {
            Some(Value::Integer(value)) => Ok(value),
            Some(Value::Null | Value::String(None)) | None => Ok(default),
            Some(Value::Parcelable(value)) =>
                Bundle::get_int_type_warning(name, value.class_name(), default),
            Some(value) => Bundle::get_int_type_warning(name, value.class_name()?, default),
        }
    }

    /// BaseBundle.putBoolean unparcels and writes this same mutable ArrayMap.
    pub fn put_boolean(&self, name: Option<&str>, value: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.unparcel()?;
        let old = {
            let mut contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let map = match &mut *contents {
                Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map,
                _ => {
                    drop(contents);
                    return Err(native_throwable_sdk::null_pointer_message(Some(&
                        "Attempt to invoke virtual method 'java.lang.Object android.util.ArrayMap.put(java.lang.Object, java.lang.Object)' on a null object reference"
                            .to_utf16_vec())));
                },
            };
            map.put(name.map(|name| name.to_utf16_vec()), Value::Boolean(value))
        };
        let old = old.map_err(object_map::PutFailure::into_callback_failure)?;
        drop(old);
        Ok(())
    }

    /// BaseBundle.getBoolean preserves absent/null/default and the caught boxed cast.
    pub fn get_boolean(&self, name: &str, default: bool)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.unparcel()?;
        let name_units: Vec<u16> = name.to_utf16_vec();
        let value = {
            let contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &*contents {
                Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map.get(Some(&name_units)),
                Contents::MissingMap | Contents::Parcelled(_, None) => {
                    drop(contents);
                    return Err(native_throwable_sdk::null_pointer_message(Some(&
                        "Attempt to invoke virtual method 'java.lang.Object android.util.ArrayMap.get(java.lang.Object)' on a null object reference"
                            .to_utf16_vec())));
                },
            }
        };
        match value {
            Some(Value::Boolean(value)) => Ok(value),
            Some(Value::Null | Value::String(None)) | None => Ok(default),
            Some(Value::Parcelable(value)) =>
                Bundle::get_boolean_type_warning(name, value.class_name(), default),
            Some(value) => Bundle::get_boolean_type_warning(name, value.class_name()?, default),
        }
    }

    #[cfg(target_os = "android")]
    fn commit_lazy_value(&self, index: usize, value: Value)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let _monitor = self.0.monitor.enter();
        let retired = {
            let mut contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &mut *contents { Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map.replace_at(index, value),
                _ => Err(native_throwable_sdk::null_pointer_failure()) }
        }?;
        let (count, owns, parcel) = {
            let mut lazy = self.0.lazy.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            lazy.count = lazy.count.wrapping_sub(1);
            (lazy.count, lazy.owns, lazy.parcel.clone())
        };
        if owns {
            if count < 0 { return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Lazy values ref count below 0".to_utf16_vec()))); }
            if count == 0 {
                let parcel = parcel.and_then(|source| source.upgrade()).ok_or_else(||
                    native_throwable_sdk::illegal_state_message(Some(
                        &"Parcel recycled earlier than expected".to_utf16_vec())))?;
                parcel.recycle();
                self.0.lazy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).parcel = None;
            }
        }
        // Source loans and old suppliers retire after field guards and the
        // original explicit recycle point, through foreign-release RETURN.
        drop(retired);
        Ok(())
    }

    pub(crate) fn unparcel(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        let _monitor = self.0.monitor.enter();
        let bundle = {
            let contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match &*contents { Contents::Parcelled(bundle, _) => Some(bundle.clone()), _ => None }
        };
        let Some(bundle) = bundle else { return Ok(()); };
        if !self.0.lazy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).owns {
            return Err(native_throwable_sdk::illegal_state_message(None));
        }
        let parcel = bundle.weak_source_parcel();
        let lazy_count = std::cell::Cell::new(0_i32);
        // BaseBundle clears/allocates its same map after the count, and commits
        // each value during decoding. A later failure preserves that prefix.
        let entered_decode = std::cell::Cell::new(false);
        let negative_count = std::cell::Cell::new(false);
        let result = bundle.unparcel_scalar_map(|count| {
            if count < 0 { negative_count.set(true); return Ok(()); }
            let (capacity, old_values) = {
                let mut contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let previous = std::mem::replace(&mut *contents, Contents::MissingMap);
                let (old_parcel, existing_map) = match previous {
                    Contents::Map(map) => (None, Some(map)),
                    Contents::Parcelled(parcel, map) => (Some(parcel), map),
                    Contents::MissingMap => (None, None),
                };
                let was_existing = existing_map.is_some();
                let mut map = existing_map.unwrap_or_default();
                let old_values = map.clear();
                let capacity = map.ensure_capacity(count as usize);
                // Allocation/ensureCapacity precedes the original try/finally.
                // If it fails, retain the incoming Parcel and existing erased map.
                let map = if was_existing || capacity.is_ok() { Some(map) } else { None };
                *contents = match old_parcel {
                    Some(parcel) => Contents::Parcelled(parcel, map),
                    None => map.map_or(Contents::MissingMap, Contents::Map),
                };
                (capacity, old_values)
            };
            drop(old_values);
            capacity.map_err(object_map::CapacityFailure::into_callback_failure)?;
            entered_decode.set(true);
            Ok(())
        }, |name, value| {
            let value = match value {
                crate::native_bundle::OriginalScalarValue::Null => Value::Null,
                crate::native_bundle::OriginalScalarValue::Integer(value) => Value::Integer(value),
                crate::native_bundle::OriginalScalarValue::IntArray(values) =>
                    values.map_or(Value::Null, |values| Value::IntArray(Arc::new(values))),
                crate::native_bundle::OriginalScalarValue::Short(value) => Value::Short(value),
                crate::native_bundle::OriginalScalarValue::Byte(value) => Value::Byte(value),
                crate::native_bundle::OriginalScalarValue::Character(value) => Value::Character(value),
                crate::native_bundle::OriginalScalarValue::String(value) => Value::String(value),
                crate::native_bundle::OriginalScalarValue::Long(value) => Value::Long(value),
                crate::native_bundle::OriginalScalarValue::Float(value) => Value::Float(value),
                crate::native_bundle::OriginalScalarValue::Double(value) => Value::Double(value),
                crate::native_bundle::OriginalScalarValue::Boolean(value) => Value::Boolean(value),
                crate::native_bundle::OriginalScalarValue::Binder(value) => value.map_or(Value::Null, Value::Binder),
                crate::native_bundle::OriginalScalarValue::Bundle(value) => value.map_or(Value::Null, |value|
                    Value::Bundle(Self(new_object(Contents::Parcelled(value, None))))),
                crate::native_bundle::OriginalScalarValue::Lazy(value) => {
                    lazy_count.set(lazy_count.get().wrapping_add(1));
                    Value::Lazy(object_map::LazyValue::new(value))
                },
                crate::native_bundle::OriginalScalarValue::PersistableBundle(_) => return Err(
                    native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::Unsupported, "ordinary Bundle PersistableBundle value reader is not paired"))),
            };
            let append = {
                let mut contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let map = match &mut *contents {
                    Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map,
                    _ => unreachable!("nonnegative count allocated map"),
                };
                map.append(name, value)
            };
            match append {
                Ok(()) => Ok(()),
                Err((AppendError::Full, _key, _value)) => Err(native_throwable_sdk::illegal_state_message(
                    Some(&"Array is full".to_utf16_vec()))),
                Err((AppendError::OutOfOrder { hash, last_hash, index }, name, value)) => {
                    let cause = native_throwable_sdk::runtime_exception_message(Some(&
                        "here".to_utf16_vec()));
                    let message: Vec<u16> = format!("New hash {hash} is before end of array hash {last_hash} at index {index}")
                        .to_utf16_vec();
                    unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
                        &"ArrayMap".to_utf16_vec(), &message,
                        cause.uncaught().map_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE,
                            |uncaught| uncaught.readout)) }
                        .map_err(|error| crate::native_log_wtf::LogPrintFailure::from(error).into_callback_failure())?;
                    let old = {
                        let mut contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        let map = match &mut *contents {
                            Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map,
                            _ => unreachable!("original map retained while warning"),
                        };
                        map.put(name, value)
                    };
                    let old = old.map_err(object_map::PutFailure::into_callback_failure)?;
                    drop(old);
                    Ok(())
                },
            }
        });
        if negative_count.get() || !entered_decode.get() { return result; }
        let result = result.and_then(|()| {
            let duplicate = {
                let contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                match &*contents {
                    Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map.duplicate_key(),
                    _ => None,
                }
            };
            if let Some(key) = duplicate {
                let mut message: Vec<u16> = "Duplicate key in ArrayMap: ".to_utf16_vec();
                match key { Some(key) => message.extend(key), None => message.extend("null".encode_utf16()) }
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            }
            Ok(())
        });
        let num_lazy = if result.is_ok() { lazy_count.get() } else { 0 };
        let result = match result {
            Err(failure) if crate::native_bundle::is_bad_parcelable(&failure) && crate::native_bundle::should_defuse() => {
                (|| {
                    let readout = native_throwable_sdk::borrowed_readout(&failure).ok_or_else(|| failure.clone())?;
                    unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
                        &"Bundle".to_utf16_vec(),
                        &"Failed to parse Bundle, but defusing quietly".to_utf16_vec(), readout) }
                        .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
                    let retired = {
                        let mut contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        match &mut *contents { Contents::Map(map) | Contents::Parcelled(_, Some(map)) => map.clear(),
                            _ => unreachable!("readArrayMap retained its map") }
                    };
                    drop(retired);
                    Ok(())
                })()
            },
            other => other,
        };
        // Original finally runs after both success and all readArrayMap errors.
        // A failed read never returned its local count, even if the map contains
        // earlier lazy entries. Recycle that SAME Parcel with its prefix intact.
        if let Some(parcel) = parcel {
            self.0.lazy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).parcel = None;
            if num_lazy == 0 {
                if let Some(source) = parcel.upgrade() { source.recycle(); }
            } else {
                self.0.lazy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).parcel = Some(parcel);
            }
            self.0.lazy.lock().unwrap_or_else(std::sync::PoisonError::into_inner).count = num_lazy;
        }
        // Original initializeFromParcelLocked finally clears mParcelledData.
        // Count<0 and allocation failure have already returned before this scope.
        let old = {
            let mut contents = self.0.contents.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if matches!(&*contents, Contents::Parcelled(_, _)) {
                let old = std::mem::replace(&mut *contents, Contents::MissingMap);
                let Contents::Parcelled(parcel, map) = old else { unreachable!() };
                *contents = map.map_or(Contents::MissingMap, Contents::Map);
                Some(parcel)
            } else { None }
        };
        drop(old);
        result
    }
}

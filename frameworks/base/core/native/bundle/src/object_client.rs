// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Bundle.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless reference client for the shared original Bundle owner.
use binder::{binder_impl::BorrowedParcel, StatusCode};
use binder::unstable_api::AsNative;
use native_bundle_object_abi as abi;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr::NonNull};
/// Original checked getBinder projection; the caller retains its same Binder.
pub fn projected_call_is_binder(name:&str,kind:u32)->Result<bool,native_handler_runtime::CallbackFailure>{
    extern "C"{fn native_bundle_object_projected_is_binder(name:Text,kind:u32,out:*mut bool)->*mut c_void;}
    let mut out=false;
    let failure=unsafe{native_bundle_object_projected_is_binder(key(Some(name)),kind,&mut out)};
    if failure.is_null(){Ok(out)}else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(failure)})}
}

mod parcelable_reference;
pub use parcelable_reference::Parcelable;
pub use abi::{ParcelableOps, ParcelableReference, ParcelResult, ProjectedMetadataScalar, Text};

/// A malformed internal Package metadata carrier is not the original ClassCastException;
/// wrong boxed types log in the Bundle owner and return zero. Log's original printing failure
/// retains its owned cause through the shared Handler failure handle.
#[derive(Debug)]
pub enum ProjectedMetadataIntError {
    /// Internal typed PM metadata carrier violated the agreed shape.
    InvalidCarrier(StatusCode),
    /// Log.w(Throwable) failed while printing the original ClassCast cause.
    Log(native_handler_runtime::CallbackFailure),
}

/// `BaseBundle.getInt(key)` for a scalar already projected from the same ProviderInfo query.
/// The original Bundle owner, not Host, classifies boxed values and emits typeWarning.
pub fn projected_metadata_get_int(
    name: &str, value: ProjectedMetadataScalar,
) -> Result<i32, ProjectedMetadataIntError> {
    let result = unsafe { abi::native_bundle_object_projected_metadata_get_int(key(Some(name)), value) };
    if !result.failure.is_null() {
        return Err(ProjectedMetadataIntError::Log(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(result.failure)
        }));
    }
    binder::binder_impl::status_result(result.status)
        .map_err(ProjectedMetadataIntError::InvalidCarrier)?;
    Ok(result.value)
}

impl Parcelable {
    /// Original Parcelable.describeContents flags, including CONTENTS_FILE_DESCRIPTOR.
    pub fn describe_contents(&self) -> i32 {
        let reference = self.as_borrowed();
        unsafe { ((*reference.operations).describe_contents)(reference.object) }
    }
}

/// Keeps the original writer failure object separate from native Parcel status failures.
#[derive(Debug)]
pub enum WriteError {
    /// Native Parcel operation failed before or after a class-owner callback.
    Parcel(StatusCode),
    /// The original Parcelable writer threw; no error text or status reconstructs this object.
    Callback(native_handler_runtime::CallbackFailure),
}
impl std::fmt::Display for WriteError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Parcel(error) => write!(output, "Bundle Parcel: {error:?}"),
            Self::Callback(error) => std::fmt::Display::fmt(error, output),
        }
    }
}
impl std::error::Error for WriteError {}

fn key(value: Option<&str>) -> Text {
    value.map_or(Text { data: std::ptr::null(), length: 0 },
        |value| Text { data: value.as_ptr(), length: value.len() })
}
/// Original BaseBundle.getIntArray type warning/null semantics for the same Content value.
pub fn projected_call_is_int_array(name: &str, kind: u32)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    extern "C" { fn native_bundle_object_projected_is_int_array(name: Text, kind: u32, output: *mut bool) -> *mut c_void; }
    let mut output = false;
    let failure = unsafe { native_bundle_object_projected_is_int_array(key(Some(name)), kind, &mut output) };
    if failure.is_null() { Ok(output) } else { Err(unsafe {
        native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
}
/// Same producer's Content Bundle scalar tag and bits, not a second Bundle map.
pub struct ProjectedCallValue {
    /// Original 0=null,1=String,2=Long,3=Double,4=Boolean,5=byte[],6=String[],7=MemoryIntArray,8=ArrayList,9=RemoteCallback,10=IBinder,11=int[].
    pub kind: u32,
    /// Actual boxed Long value, used only for kind2.
    pub integer: i64,
    /// Actual boxed Boolean value, used only for kind4.
    pub boolean: bool,
}
/// BaseBundle.getInt's null/wrong-boxed-type branch on the same Content call.
/// The original correctly typed putInt/result is already handled by its producer;
/// this does not narrow a boxed Long or reinterpret this carrier as PM metadata.
pub fn projected_call_get_int_default(name: &str, kind: u32, default: i32)
    -> Result<i32, native_handler_runtime::CallbackFailure> {
    let mut output = default;
    let failure = unsafe { abi::native_bundle_object_projected_get_int(key(Some(name)),
        kind, default, &mut output) };
    if failure.is_null() { Ok(output) } else { Err(unsafe {
        native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
}
/// Original getParcelable checked-cast for an already-projected value. The same
/// successful Parcelable is retained by the caller's existing typed value; no
/// temporary Bundle/object or serialization is introduced just for this check.
pub fn projected_call_is_parcelable(name: &str, kind: u32)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    let mut output = false;
    let failure = unsafe { abi::native_bundle_object_projected_is_parcelable(key(Some(name)),
        kind, &mut output) };
    if failure.is_null() { Ok(output) } else { Err(unsafe {
        native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
}
/// Original BaseBundle.getBoolean on an already-projected Content call Bundle.
pub fn projected_call_get_boolean(name: &str, value: ProjectedCallValue, default: bool)
    -> Result<bool, native_handler_runtime::CallbackFailure> {
    let mut output = default;
    let failure = unsafe { abi::native_bundle_object_projected_get_boolean(key(Some(name)),
        value.kind, value.boolean, default, &mut output) };
    if failure.is_null() { Ok(output) } else { Err(unsafe {
        native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
}
/// Original BaseBundle.getLong on the same producer value, including typeWarning failure.
pub fn projected_call_get_long(name: &str, value: ProjectedCallValue, default: i64)
    -> Result<i64, native_handler_runtime::CallbackFailure> {
    let mut output = default;
    let failure = unsafe { abi::native_bundle_object_projected_get_long(key(Some(name)),
        value.kind, value.integer, default, &mut output) };
    if failure.is_null() { Ok(output) } else { Err(unsafe {
        native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
}
/// Original getParcelableArrayList cast warning, retaining the same successful list.
pub fn projected_call_get_parcelable_list(name: &str, value: ProjectedCallValue,
    list: Option<&ParcelableList>)
    -> Result<Option<ParcelableList>, native_handler_runtime::CallbackFailure> {
    let mut output = std::ptr::null();
    let failure = unsafe { abi::native_bundle_object_projected_get_parcelable_list(key(Some(name)),
        value.kind, list.map_or(std::ptr::null(), ParcelableList::as_raw), &mut output) };
    if !failure.is_null() { return Err(unsafe {
        native_handler_runtime::CallbackFailure::from_owned_handle(failure) }); }
    Ok(NonNull::new(output.cast_mut()).map(ParcelableList))
}

/// One reference to an original Bundle, not an encoded snapshot.
pub struct Bundle(NonNull<c_void>);
/// Same original record-free Parcelable ArrayList retained by Bundle and local callers.
pub struct ParcelableList(NonNull<c_void>);
unsafe impl Send for ParcelableList {}
unsafe impl Sync for ParcelableList {}
impl Clone for ParcelableList {
    fn clone(&self) -> Self {
        unsafe { abi::native_bundle_object_list_retain(self.0.as_ptr()); }
        Self(self.0)
    }
}
impl Drop for ParcelableList {
    fn drop(&mut self) { unsafe { abi::native_bundle_object_list_release(self.0.as_ptr()); } }
}
impl std::fmt::Debug for ParcelableList {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.debug_struct("ParcelableList").field("size", &self.len()).finish()
    }
}
// Internal Content value equality uses the retained original list identity, not copied items.
impl PartialEq for ParcelableList { fn eq(&self, other: &Self) -> bool { self.0 == other.0 } }
impl ParcelableList {
    /// # Safety
    /// raw is borrowed from the shared Bundle list owner and retained through this call.
    pub unsafe fn from_borrowed(raw: *const c_void) -> Self {
        abi::native_bundle_object_list_retain(raw);
        Self(NonNull::new(raw.cast_mut()).expect("original Parcelable ArrayList"))
    }
    /// Borrowed original list capability, not a foreign Vec address.
    pub fn as_raw(&self) -> *const c_void { self.0.as_ptr() }
    /// Original ArrayList.size.
    pub fn len(&self) -> usize { unsafe { abi::native_bundle_object_list_size(self.as_raw()) } }
    /// Whether the actual list contains no elements.
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    /// Original nullable element, retaining its same Parcelable object.
    pub fn get(&self, index: i32) -> Result<Option<Parcelable>, native_handler_runtime::CallbackFailure> {
        let mut output = ParcelableReference { object: std::ptr::null(), operations: std::ptr::null() };
        let failure = unsafe { abi::native_bundle_object_list_get(self.as_raw(), index, &mut output) };
        if !failure.is_null() { return Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure) }); }
        Ok((!output.object.is_null()).then(|| unsafe { Parcelable::from_owned(output) }))
    }
    /// Original Parcel.writeList; invokes each Parcelable writer in its original owner.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), WriteError> {
        let result = unsafe { abi::native_bundle_object_list_write(self.as_raw(), parcel.as_native_mut().cast()) };
        if !result.failure.is_null() { return Err(WriteError::Callback(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(result.failure) })); }
        binder::binder_impl::status_result(result.status).map_err(WriteError::Parcel)
    }
    /// Original readArrayList. Nonempty incoming CREATOR is explicitly unpaired, not empty.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, StatusCode> {
        let mut output = std::ptr::null();
        binder::binder_impl::status_result(unsafe {
            abi::native_bundle_object_list_read(parcel.as_native().cast(), &mut output) })?;
        Ok(NonNull::new(output.cast_mut()).map(Self))
    }
}
// The shared owner protects its own state and retained Parcel.
unsafe impl Send for Bundle {}
unsafe impl Sync for Bundle {}
impl Clone for Bundle {
    fn clone(&self) -> Self {
        unsafe { abi::native_bundle_object_retain(self.0.as_ptr()); }
        Self(self.0)
    }
}
impl Drop for Bundle {
    fn drop(&mut self) { unsafe { abi::native_bundle_object_release(self.0.as_ptr()); } }
}
impl Default for Bundle { fn default() -> Self { Self::new() } }
impl Bundle {
    /// Original putParcelableList; null, empty and null elements stay distinct.
    pub fn put_parcelable_list(&self, name: Option<&str>, values: Option<&[Option<&Parcelable>]>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let entries: Vec<_> = values.unwrap_or(&[]).iter().map(|value| value.map_or(
            ParcelableReference { object: std::ptr::null(), operations: std::ptr::null() },
            Parcelable::as_borrowed)).collect();
        let failure = unsafe { abi::native_bundle_object_put_parcelable_list(self.as_owner_reference(),
            key(name), entries.as_ptr(), entries.len(), values.is_some()) };
        if failure.is_null() { Ok(()) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original getParcelableArrayList retains the same list, including a genuine empty list.
    pub fn get_parcelable_array_list(&self, name: Option<&str>)
        -> Result<Option<ParcelableList>, native_handler_runtime::CallbackFailure> {
        let mut output = std::ptr::null();
        let failure = unsafe { abi::native_bundle_object_get_parcelable_list(self.as_owner_reference(),
            key(name), &mut output) };
        if !failure.is_null() { return Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure) }); }
        Ok(NonNull::new(output.cast_mut()).map(ParcelableList))
    }
    /// # Safety
    /// Adopts one non-null owned reference from the original shared Bundle owner.
    pub unsafe fn from_owned(raw: *const c_void) -> Self {
        Self(NonNull::new(raw.cast_mut()).expect("owned Bundle"))
    }
    /// Original non-null empty Bundle.
    pub fn new() -> Self {
        Self(NonNull::new(unsafe { abi::native_bundle_object_new() }.cast_mut())
            .expect("owned Bundle"))
    }
    /// Borrows the stable object identity without transferring a reference.
    pub fn as_owner_reference(&self) -> *const c_void { self.0.as_ptr() }
    /// Original nullable String value on this SAME shared Bundle, not a call-result projection.
    pub fn put_string(&self, name: Option<&str>, value: Option<&[u16]>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { abi::native_bundle_object_put_string(self.0.as_ptr(), key(name),
            value.map_or(std::ptr::null(), <[u16]>::as_ptr), value.map_or(0, <[u16]>::len)) };
        if failure.is_null() { Ok(()) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original BaseBundle.getString, preserving null and the producer's typeWarning failure.
    pub fn get_string(&self, name: Option<&str>)
        -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        // API: M:android.os.BaseBundle#getString(String)
        unsafe extern "C" fn receive(output: *mut c_void, value: *const u16, length: usize) {
            *output.cast::<Option<Vec<u16>>>() = (!value.is_null()).then(||
                if length == 0 { Vec::new() } else { std::slice::from_raw_parts(value, length).to_vec() });
        }
        let mut output = None;
        let failure = unsafe { abi::native_bundle_object_get_string(self.0.as_ptr(), key(name),
            (&mut output as *mut Option<Vec<u16>>).cast(), receive) };
        if failure.is_null() { Ok(output) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original BaseBundle.putBoolean on this same shared object. Unparcel failures
    /// transfer their original Throwable instead of becoming a default or status text.
    pub fn put_boolean(&self, name: Option<&str>, value: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let failure = unsafe { abi::native_bundle_object_put_boolean(self.0.as_ptr(), key(name), value) };
        if failure.is_null() { Ok(()) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure)
        }) }
    }
    /// Original BaseBundle.getBoolean on this object's actual contents.
    pub fn get_boolean(&self, name: &str, default: bool)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let mut value = default;
        let failure = unsafe { abi::native_bundle_object_get_boolean(
            self.0.as_ptr(), key(Some(name)), default, &mut value) };
        if failure.is_null() { Ok(value) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure)
        }) }
    }
    /// Original BaseBundle.putInt on the shared Bundle.
    pub fn put_int(&self, name: Option<&str>, value: i32) -> Result<(), CallbackFailure> {
        bundle_mutation(unsafe { abi::native_bundle_object_put_int(self.0.as_ptr(), key(name), value) })
    }

    /// Original BaseBundle.getInt with its nullable/absent and boxed-cast semantics.
    pub fn get_int(&self, name: &str, default: i32) -> Result<i32, CallbackFailure> {
        let mut output = default;
        bundle_mutation(unsafe {
            abi::native_bundle_object_get_int(self.0.as_ptr(), key(Some(name)), default, &mut output)
        })?;
        Ok(output)
    }

    /// Move a caller-owned array's values into this Bundle. None and an empty array differ.
    pub fn put_int_array(&self, name: Option<&str>, values: Option<&[i32]>)
        -> Result<(), CallbackFailure> {
        let (data, length) = values.map_or((std::ptr::null(), 0),
            |values| (values.as_ptr(), values.len()));
        bundle_mutation(unsafe {
            abi::native_bundle_object_put_int_array(self.0.as_ptr(), key(name), data, length)
        })
    }

    /// Read the original primitive array into an owned set of values for SDK callers.
    pub fn get_int_array(&self, name: Option<&str>) -> Result<Option<Vec<i32>>, CallbackFailure> {
        // API: M:android.os.BaseBundle#getIntArray(String)
        unsafe extern "C" fn receive(output: *mut c_void, data: *const i32, length: usize) -> bool {
            if data.is_null() {
                return true;
            }
            let mut values = Vec::new();
            if values.try_reserve_exact(length).is_err() {
                return false;
            }
            values.extend_from_slice(std::slice::from_raw_parts(data, length));
            *output.cast::<Option<Vec<i32>>>() = Some(values);
            true
        }
        let mut result: Option<Vec<i32>> = None;
        bundle_mutation(unsafe {
            abi::native_bundle_object_get_int_array(self.0.as_ptr(), key(name),
                (&mut result as *mut Option<Vec<i32>>).cast(), receive)
        })?;
        Ok(result)
    }

    /// Original BaseBundle.remove, retiring the same entry from this map.
    pub fn remove(&self, name: Option<&str>) -> Result<(), CallbackFailure> {
        bundle_mutation(unsafe { abi::native_bundle_object_remove(self.0.as_ptr(), key(name)) })
    }

    /// Original BaseBundle.containsKey, including keys whose stored value is null.
    pub fn contains_key(&self, name: Option<&str>) -> Result<bool, CallbackFailure> {
        let mut output = false;
        bundle_mutation(unsafe {
            abi::native_bundle_object_contains_key(self.0.as_ptr(), key(name), &mut output)
        })?;
        Ok(output)
    }
    /// Original Bundle.putFloat before the same framework Parcel writer runs.
    pub fn put_float(&self, name: Option<&str>, value: f32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_bundle_object_put_float(raw: *const c_void, name: Text,
            value: f32) -> *mut c_void; }
        let result = unsafe { native_bundle_object_put_float(self.0.as_ptr(), key(name), value) };
        if result.is_null() { Ok(()) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(result)
        }) }
    }
    /// Retains this Binder in the same original Bundle map.
    pub fn put_binder(&self, name: Option<&str>, value: Option<&binder::SpIBinder>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_bundle_object_put_binder(raw: *const c_void, name: Text,
            value: *mut c_void) -> *mut c_void; }
        let mut retained = value.cloned();
        let result = unsafe { native_bundle_object_put_binder(self.0.as_ptr(), key(name),
            retained.as_mut().map_or(std::ptr::null_mut(), |value| value.as_native_mut().cast())) };
        if result.is_null() { Ok(()) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(result)
        }) }
    }
    /// Returns the same Binder peer reified by this original Bundle's unmarshalling.
    pub fn get_binder(&self, name: Option<&str>)
        -> Result<Option<binder::SpIBinder>, native_handler_runtime::CallbackFailure> {
        extern "C" { fn native_bundle_object_get_binder(raw: *const c_void, name: Text,
            output: *mut *mut c_void) -> *mut c_void; }
        let mut peer = std::ptr::null_mut();
        let result = unsafe { native_bundle_object_get_binder(self.0.as_ptr(), key(name), &mut peer) };
        if result.is_null() {
            Ok(if peer.is_null() { None } else { unsafe { binder::unstable_api::new_spibinder(peer.cast()) } })
        } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(result) })
        }
    }
    /// One owned SDK lease of this same Bundle, using its original resident operations.
    /// No Bundle map is copied and no APP-local retain/release adapter is installed.
    pub fn as_reference(&self) -> native_application_abi::Reference {
        unsafe { abi::native_bundle_object_retain(self.0.as_ptr()); }
        unsafe { native_application_abi::Reference::from_class_parts(
            self.0.as_ptr(),
            abi::native_bundle_object_retain,
            abi::native_bundle_object_release,
            native_application_abi::ReferenceClass::BUNDLE,
        ) }
    }
    /// The same mutable saved-state Bundle passed to the original Activity callback.
    pub fn from_activity_state(state: &native_application_abi::ActivitySavedState) -> Option<Self> {
        unsafe { Self::from_borrowed_reference(state.as_reference()) }
    }

    /// Retains the same Bundle for a normal Activity save-state call.
    pub fn activity_saved_state(&self) -> native_application_abi::ActivitySavedState {
        unsafe { native_application_abi::ActivitySavedState::from_owner_reference(self.as_reference()) }
    }

    /// Retains the same Bundle only when the SDK lease names this exact resident owner.
    ///
    /// # Safety
    /// The reference is a live, read-only loan issued by a registered SDK owner.
    pub unsafe fn from_borrowed_reference(reference: &native_application_abi::Reference)
        -> Option<Self> {
        if !reference.has_class(native_application_abi::ReferenceClass::BUNDLE) {
            return None;
        }
        Some(Self::from_borrowed(reference.as_ptr()))
    }
    /// # Safety
    /// Borrows a live, non-null reference from this shared owner.
    pub unsafe fn from_borrowed(raw: *const c_void) -> Self {
        abi::native_bundle_object_retain(raw);
        Self(NonNull::new(raw.cast_mut()).expect("borrowed Bundle"))
    }
    /// Original new Bundle(source), independent object and shallow contents.
    pub fn shallow_copy(&self) -> Result<Self, StatusCode> {
        let mut output = std::ptr::null();
        binder::binder_impl::status_result(unsafe {
            abi::native_bundle_object_copy(self.0.as_ptr(), &mut output)
        })?;
        Ok(Self(NonNull::new(output.cast_mut()).expect("copied Bundle")))
    }
    /// Original Bundle.setAllowFds, returning the previous value on this same Bundle.
    pub fn set_allow_fds(&self, allow: bool) -> bool {
        unsafe { abi::native_bundle_object_set_allow_fds(self.0.as_ptr(), allow) }
    }
    /// Original Parcel.readBundle nullable envelope and lazy body.
    pub fn read_nullable(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>, StatusCode> {
        let mut output = std::ptr::null();
        binder::binder_impl::status_result(unsafe {
            abi::native_bundle_object_read(parcel.as_native().cast(), &mut output)
        })?;
        Ok(NonNull::new(output.cast_mut()).map(Self))
    }
    /// Original Parcel.readBundle, including the native owner of Java-style failures.
    pub fn read_nullable_original(parcel: &BorrowedParcel<'_>)
        -> Result<Option<Self>, native_handler_runtime::CallbackFailure> {
        let mut output = std::ptr::null();
        let failure = unsafe {
            abi::native_bundle_object_read_original(parcel.as_native().cast(), &mut output)
        };
        if failure.is_null() { Ok(NonNull::new(output.cast_mut()).map(Self)) } else { Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure)
        }) }
    }
    /// Original Parcel.writeBundle, preserving null separately from an empty map.
    pub fn write_nullable(parcel: &mut BorrowedParcel<'_>, value: Option<&Self>)
        -> Result<(), WriteError> {
        let result = unsafe { abi::native_bundle_object_write(
            value.map_or(std::ptr::null(), Self::as_owner_reference),
            parcel.as_native_mut().cast()) };
        if !result.failure.is_null() {
            return Err(WriteError::Callback(unsafe {
                native_handler_runtime::CallbackFailure::from_owned_handle(result.failure)
            }));
        }
        binder::binder_impl::status_result(result.status).map_err(WriteError::Parcel)
    }
    /// The same writeBundle body for a typed Android caller, preserving the original
    /// unchecked Parcel/Parcelable failure. No status code is reclassified in the APP.
    /// An invalid native Parcel contract remains a Native diagnostic, not a Throwable.
    pub fn write_nullable_typed(parcel: &mut BorrowedParcel<'_>, value: Option<&Self>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        Self::write_nullable(parcel, value).map_err(|error| match error {
            WriteError::Callback(original) => original,
            error @ WriteError::Parcel(_) => native_handler_runtime::CallbackFailure::new(error),
        })
    }
    /// Original putParcelable retains the same object, including explicit null.
    pub fn put_parcelable(&self, name: Option<&str>, value: Option<&Parcelable>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let value = value.map(Parcelable::as_borrowed);
        let failure = unsafe { abi::native_bundle_object_put_parcelable(
            self.0.as_ptr(), key(name), value.as_ref().map_or(std::ptr::null(), |value| value)) };
        if failure.is_null() { Ok(()) } else {
            Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
        }
    }
    /// Old untyped getParcelable: does not pre-check the consumer's expected subtype.
    /// Lazy incoming-map support is not yet paired; that path returns an explicit error.
    pub fn get_parcelable(&self, name: Option<&str>) -> Result<Option<Parcelable>, StatusCode> {
        let mut value = ParcelableReference { object: std::ptr::null(), operations: std::ptr::null() };
        binder::binder_impl::status_result(unsafe { abi::native_bundle_object_get_parcelable(
            self.0.as_ptr(), key(name), &mut value) })?;
        Ok(if value.object.is_null() { None } else { Some(unsafe { Parcelable::from_owned(value) }) })
    }
}

fn bundle_mutation(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

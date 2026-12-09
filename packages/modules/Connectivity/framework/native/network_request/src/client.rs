// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque shared framework-connectivity value handles for the JobInfo/JobStore consumers.
//! XML attribute names, legacy format migration and job network-type policy belong to JobStore
//! and JobInfo. This client contains neither that policy nor Connectivity's capability algorithms.
#![allow(missing_docs)]

use binder::binder_impl::BorrowedParcel;
use binder::unstable_api::AsNative;
use native_bundle_object_abi::ParcelableReference;
use native_bundle_object_client::Parcelable;
use std::ffi::c_void;
use std::fmt;
use std::ptr::NonNull;

type Emit = unsafe extern "C" fn(*mut c_void, *const u8, usize);
type EmitUid = unsafe extern "C" fn(*mut c_void, bool, i32, i32);
extern "C" {
    fn native_network_request_error_read(
        error: *mut c_void,
        kind: *mut i32,
        status: *mut i32,
        context: *mut c_void,
        emit: Emit,
    );
    fn native_network_request_error_release(error: *mut c_void);
    fn native_network_request_builder_new() -> *mut c_void;
    fn native_network_request_builder_from(request: *const c_void) -> *mut c_void;
    fn native_network_request_builder_release(builder: *mut c_void);
    fn native_network_request_builder_clear(builder: *mut c_void);
    fn native_network_request_builder_capability(
        builder: *mut c_void,
        capability: i32,
        operation: i32,
    ) -> *mut c_void;
    fn native_network_request_builder_transport(
        builder: *mut c_void,
        transport: i32,
        add: bool,
    ) -> *mut c_void;
    fn native_network_request_builder_uids(
        builder: *mut c_void,
        ranges: *const i32,
        count: usize,
        present: bool,
    ) -> *mut c_void;
    fn native_network_request_builder_build(builder: *const c_void) -> *const c_void;
    fn native_network_request_retain(request: *const c_void);
    fn native_network_request_release(request: *const c_void);
    fn native_network_request_copy(request: *const c_void) -> *const c_void;
    fn native_network_request_to_string(
        request: *const c_void,
        context: *mut c_void,
        emit: Emit,
    ) -> *mut c_void;
    fn native_network_request_copy_capabilities(request: *const c_void) -> *const c_void;
    fn native_network_request_new_with_capabilities(
        capabilities: *const c_void,
        legacy: i32,
        id: i32,
        kind: i32,
    ) -> *const c_void;
    fn native_network_request_equals(left: *const c_void, right: *const c_void) -> bool;
    fn native_network_request_bits(request: *const c_void, field: i32) -> u64;
    fn native_network_request_metadata(request: *const c_void, field: i32) -> i32;
    fn native_network_request_uids(
        request: *const c_void,
        context: *mut c_void,
        emit: EmitUid,
    ) -> bool;
    fn native_network_request_read(parcel: *mut c_void, output: *mut *const c_void) -> *mut c_void;
    fn native_network_request_write(request: *const c_void, parcel: *mut c_void) -> *mut c_void;
    fn native_network_request_parcelable_reference(request: *const c_void) -> ParcelableReference;
    fn native_network_request_from_parcelable(value: *const ParcelableReference) -> *const c_void;
    fn native_network_capabilities_retain(capabilities: *const c_void);
    fn native_network_capabilities_new() -> *const c_void;
    fn native_network_capabilities_change_bit(
        capabilities: *const c_void,
        field: i32,
        bit: i32,
        add: bool,
    ) -> *mut c_void;
    fn native_network_capabilities_clear_all(capabilities: *const c_void);
    fn native_network_capabilities_release(capabilities: *const c_void);
    fn native_network_capabilities_copy(capabilities: *const c_void) -> *const c_void;
    fn native_network_capabilities_bits(capabilities: *const c_void, field: i32) -> u64;
    fn native_network_capabilities_set_single_uid(
        capabilities: *const c_void,
        uid: i32,
    ) -> *mut c_void;
    fn native_network_capabilities_set_requestor(
        capabilities: *const c_void,
        uid: i32,
        package: *const u8,
        package_len: usize,
    );
    fn native_network_capabilities_add_foreground(capabilities: *const c_void);
    fn native_network_capabilities_has_uid_ranges(capabilities: *const c_void) -> bool;
    fn native_network_capabilities_policy_field(capabilities: *const c_void, field: i32) -> bool;
    fn native_network_capabilities_clear_admin_and_owner(capabilities: *const c_void);
    fn native_network_capabilities_read(
        parcel: *mut c_void,
        output: *mut *const c_void,
    ) -> *mut c_void;
    fn native_network_capabilities_write(
        capabilities: *const c_void,
        parcel: *mut c_void,
    ) -> *mut c_void;
    fn native_network_capabilities_parcelable_reference(
        capabilities: *const c_void,
    ) -> ParcelableReference;
    fn native_network_capabilities_from_parcelable(
        value: *const ParcelableReference,
    ) -> *const c_void;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorKind {
    Parcel,
    IllegalArgument,
    NullPointer,
    MissingParcelableOwner,
}

/// Original error classification and message, retained in the producing Connectivity DSO.
/// MissingParcelableOwner is an explicit implementation blocker, never an Android exception
/// substituted for a valid bearer-specific request.
pub struct Error(NonNull<c_void>);
unsafe impl Send for Error {}
unsafe impl Sync for Error {}
impl Error {
    pub fn details(&self) -> (ErrorKind, i32, String) {
        unsafe extern "C" fn emit(context: *mut c_void, value: *const u8, size: usize) {
            *context.cast::<String>() =
                String::from_utf8(std::slice::from_raw_parts(value, size).to_vec())
                    .expect("Connectivity owner emits UTF-8");
        }
        let mut kind = 0;
        let mut status = 0;
        let mut message = String::new();
        unsafe {
            native_network_request_error_read(
                self.0.as_ptr(),
                &mut kind,
                &mut status,
                (&mut message as *mut String).cast(),
                emit,
            );
        }
        (
            match kind {
                0 => ErrorKind::Parcel,
                1 => ErrorKind::IllegalArgument,
                2 => ErrorKind::NullPointer,
                3 => ErrorKind::MissingParcelableOwner,
                _ => unreachable!("Connectivity error ABI kind"),
            },
            status,
            message,
        )
    }
}
impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.details().fmt(f)
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, status, message) = self.details();
        write!(f, "{kind:?}({status}): {message}")
    }
}
impl std::error::Error for Error {}
impl Drop for Error {
    fn drop(&mut self) {
        unsafe { native_network_request_error_release(self.0.as_ptr()) }
    }
}
fn result(error: *mut c_void) -> Result<(), Error> {
    match NonNull::new(error) {
        None => Ok(()),
        Some(error) => Err(Error(error)),
    }
}

pub const NET_CAPABILITY_NOT_METERED: i32 = 11;
pub const NET_CAPABILITY_INTERNET: i32 = 12;
pub const NET_CAPABILITY_NOT_RESTRICTED: i32 = 13;
pub const NET_CAPABILITY_TRUSTED: i32 = 14;
pub const NET_CAPABILITY_NOT_VPN: i32 = 15;
pub const NET_CAPABILITY_VALIDATED: i32 = 16;
pub const NET_CAPABILITY_NOT_ROAMING: i32 = 18;
pub const NET_CAPABILITY_NOT_VCN_MANAGED: i32 = 28;
pub const TRANSPORT_CELLULAR: i32 = 0;
/// Original NetworkRequest.Type.LISTEN ordinal.
pub const REQUEST_TYPE_LISTEN: i32 = 1;

/// Opaque NetworkCapabilities value retained in the original framework-connectivity DSO.
/// Clones share the same value; `copy` invokes the original copy constructor semantics.
pub struct NetworkCapabilities(NonNull<c_void>);
unsafe impl Send for NetworkCapabilities {}
unsafe impl Sync for NetworkCapabilities {}
impl Default for NetworkCapabilities {
    fn default() -> Self {
        Self::new()
    }
}
impl Clone for NetworkCapabilities {
    fn clone(&self) -> Self {
        unsafe { native_network_capabilities_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for NetworkCapabilities {
    fn drop(&mut self) {
        unsafe { native_network_capabilities_release(self.0.as_ptr()) };
    }
}
impl NetworkCapabilities {
    /// Original `new NetworkCapabilities()` defaults NOT_RESTRICTED, TRUSTED and NOT_VPN.
    pub fn new() -> Self {
        Self(
            NonNull::new(unsafe { native_network_capabilities_new() }.cast_mut())
                .expect("NetworkCapabilities allocation"),
        )
    }
    pub fn clear_all(&mut self) {
        unsafe { native_network_capabilities_clear_all(self.0.as_ptr()) };
    }
    pub fn add_capability(&mut self, capability: i32) -> Result<&mut Self, Error> {
        result(unsafe {
            native_network_capabilities_change_bit(self.0.as_ptr(), 0, capability, true)
        })?;
        Ok(self)
    }
    pub fn remove_capability(&mut self, capability: i32) -> Result<&mut Self, Error> {
        result(unsafe {
            native_network_capabilities_change_bit(self.0.as_ptr(), 0, capability, false)
        })?;
        Ok(self)
    }
    pub fn add_transport(&mut self, transport: i32) -> Result<&mut Self, Error> {
        result(unsafe {
            native_network_capabilities_change_bit(self.0.as_ptr(), 2, transport, true)
        })?;
        Ok(self)
    }
    /// Independent NetworkCapabilities copy, retaining the original full payload.
    pub fn copy(&self) -> Self {
        Self(
            NonNull::new(unsafe { native_network_capabilities_copy(self.0.as_ptr()) }.cast_mut())
                .expect("NetworkCapabilities copy allocation"),
        )
    }
    /// Opaque owner reference for a synchronous C ABI call; receiver retains it if stored.
    pub fn as_owner_reference(&self) -> *const c_void {
        self.0.as_ptr()
    }
    /// A retained Parcelable lease to this exact NetworkCapabilities object.
    pub fn as_parcelable(&self) -> Parcelable {
        unsafe {
            Parcelable::from_owned(native_network_capabilities_parcelable_reference(
                self.0.as_ptr(),
            ))
        }
    }
    /// Owner-table-validated cast after Bundle's untyped getter, distinct from a null value.
    pub fn from_parcelable(value: &Parcelable) -> Option<Self> {
        let borrowed = value.as_borrowed();
        NonNull::new(unsafe { native_network_capabilities_from_parcelable(&borrowed) }.cast_mut())
            .map(Self)
    }
    /// Retains a borrowed reference from this same framework-connectivity owner.
    /// # Safety
    /// Non-null reference is live for this call and came from the capabilities owner.
    pub unsafe fn retain_from_borrowed(reference: *const c_void) -> Option<Self> {
        let reference = NonNull::new(reference.cast_mut())?;
        native_network_capabilities_retain(reference.as_ptr());
        Some(Self(reference))
    }
    /// The three original bitsets, without discarding other Parcelable fields.
    pub fn capability_bits(&self) -> u64 {
        unsafe { native_network_capabilities_bits(self.0.as_ptr(), 0) }
    }
    pub fn forbidden_capability_bits(&self) -> u64 {
        unsafe { native_network_capabilities_bits(self.0.as_ptr(), 1) }
    }
    pub fn transport_bits(&self) -> u64 {
        unsafe { native_network_capabilities_bits(self.0.as_ptr(), 2) }
    }
    pub fn has_capability(&self, capability: i32) -> bool {
        (0..64).contains(&capability) && self.capability_bits() & (1u64 << capability) != 0
    }
    pub fn has_uid_ranges(&self) -> bool {
        unsafe { native_network_capabilities_has_uid_ranges(self.0.as_ptr()) }
    }
    pub fn has_ssid(&self) -> bool {
        unsafe { native_network_capabilities_policy_field(self.0.as_ptr(), 0) }
    }
    pub fn has_signal_strength(&self) -> bool {
        unsafe { native_network_capabilities_policy_field(self.0.as_ptr(), 1) }
    }
    pub fn has_subscription_ids(&self) -> bool {
        unsafe { native_network_capabilities_policy_field(self.0.as_ptr(), 2) }
    }
    pub fn is_private_dns_broken(&self) -> bool {
        unsafe { native_network_capabilities_policy_field(self.0.as_ptr(), 3) }
    }
    pub fn has_allowed_uids(&self) -> bool {
        unsafe { native_network_capabilities_policy_field(self.0.as_ptr(), 4) }
    }
    pub fn clear_admin_and_owner_uids(&mut self) {
        unsafe { native_network_capabilities_clear_admin_and_owner(self.0.as_ptr()) };
    }
    /// NetworkCapabilities.setSingleUid under its original owner lock.
    pub fn set_single_uid(&mut self, uid: i32) -> Result<(), Error> {
        result(unsafe { native_network_capabilities_set_single_uid(self.0.as_ptr(), uid) })
    }
    pub fn set_requestor_uid_and_package_name(&mut self, uid: i32, package: Option<&str>) {
        let (pointer, len) =
            package.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
        unsafe { native_network_capabilities_set_requestor(self.0.as_ptr(), uid, pointer, len) };
    }
    pub fn add_foreground_capability(&mut self) {
        unsafe { native_network_capabilities_add_foreground(self.0.as_ptr()) };
    }
    /// Complete NetworkCapabilities CREATOR payload (without Parcel presence marker).
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, Error> {
        let mut value = std::ptr::null();
        result(unsafe {
            native_network_capabilities_read(parcel.as_native().cast_mut().cast(), &mut value)
        })?;
        Ok(Self(
            NonNull::new(value.cast_mut()).expect("successful NetworkCapabilities CREATOR"),
        ))
    }
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), Error> {
        result(unsafe {
            native_network_capabilities_write(self.0.as_ptr(), parcel.as_native_mut().cast())
        })
    }
}

/// Each clone retains the same NetworkRequest. `copy` is the original copy constructor.
pub struct NetworkRequest(NonNull<c_void>);
unsafe impl Send for NetworkRequest {}
unsafe impl Sync for NetworkRequest {}
impl PartialEq for NetworkRequest {
    fn eq(&self, other: &Self) -> bool {
        unsafe { native_network_request_equals(self.0.as_ptr(), other.0.as_ptr()) }
    }
}
impl Eq for NetworkRequest {}
impl Clone for NetworkRequest {
    fn clone(&self) -> Self {
        unsafe { native_network_request_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for NetworkRequest {
    fn drop(&mut self) {
        unsafe { native_network_request_release(self.0.as_ptr()) }
    }
}
impl NetworkRequest {
    /// Original NetworkRequest.toString for the constructor/LISTEN LocalLog producer. Bearer-
    /// specific Parcelable values without their original decoder still return an explicit gate.
    pub fn original_string(&self) -> Result<String, Error> {
        unsafe extern "C" fn emit(context: *mut c_void, data: *const u8, length: usize) {
            *context.cast::<String>() =
                String::from_utf8(std::slice::from_raw_parts(data, length).to_vec())
                    .expect("Connectivity owner emits UTF-8");
        }
        let mut text = String::new();
        result(unsafe {
            native_network_request_to_string(
                self.0.as_ptr(),
                (&mut text as *mut String).cast(),
                emit,
            )
        })?;
        Ok(text)
    }
    pub fn request_id(&self) -> i32 {
        unsafe { native_network_request_metadata(self.0.as_ptr(), 0) }
    }
    pub fn legacy_type(&self) -> i32 {
        unsafe { native_network_request_metadata(self.0.as_ptr(), 1) }
    }
    pub fn type_ordinal(&self) -> i32 {
        unsafe { native_network_request_metadata(self.0.as_ptr(), 2) }
    }
    /// Original service-side `new NetworkRequest(nc, legacyType, requestId, type)` shares `nc`.
    pub fn with_capabilities(
        capabilities: &NetworkCapabilities,
        legacy: i32,
        id: i32,
        kind: i32,
    ) -> Option<Self> {
        let value = unsafe {
            native_network_request_new_with_capabilities(capabilities.0.as_ptr(), legacy, id, kind)
        };
        NonNull::new(value.cast_mut()).map(Self)
    }

    /// Original `new NetworkCapabilities(request.networkCapabilities)`.
    pub fn copy_capabilities(&self) -> NetworkCapabilities {
        NetworkCapabilities(
            NonNull::new(
                unsafe { native_network_request_copy_capabilities(self.0.as_ptr()) }.cast_mut(),
            )
            .expect("NetworkCapabilities copy allocation"),
        )
    }
    /// Borrow this owner's opaque reference for a synchronous cross-DSO C ABI call. The
    /// receiver must retain it before storing it beyond this NetworkRequest's lifetime.
    pub fn as_owner_reference(&self) -> *const c_void {
        self.0.as_ptr()
    }
    /// A retained Parcelable lease to this exact NetworkRequest object.
    pub fn as_parcelable(&self) -> Parcelable {
        unsafe {
            Parcelable::from_owned(native_network_request_parcelable_reference(self.0.as_ptr()))
        }
    }
    /// Owner-table-validated cast after Bundle's untyped getter, not a class-name string cast.
    pub fn from_parcelable(value: &Parcelable) -> Option<Self> {
        let borrowed = value.as_borrowed();
        NonNull::new(unsafe { native_network_request_from_parcelable(&borrowed) }.cast_mut())
            .map(Self)
    }

    /// Retain the exact request object supplied through an owner's narrow C ABI. A null
    /// pointer represents the original nullable required-network value.
    /// # Safety
    /// A non-null reference must come from this Connectivity owner and remain live for this
    /// call. It must point to the owner object, not to a Rust client wrapper.
    pub unsafe fn retain_from_borrowed(reference: *const c_void) -> Option<Self> {
        let reference = NonNull::new(reference.cast_mut())?;
        native_network_request_retain(reference.as_ptr());
        Some(Self(reference))
    }

    pub fn copy(&self) -> Self {
        Self(
            NonNull::new(unsafe { native_network_request_copy(self.0.as_ptr()) }.cast_mut())
                .expect("Connectivity copy allocates a request"),
        )
    }
    fn values(&self, field: i32) -> Vec<i32> {
        let bits = unsafe { native_network_request_bits(self.0.as_ptr(), field) };
        (0..64).filter(|bit| bits & (1u64 << bit) != 0).collect()
    }
    pub fn capabilities(&self) -> Vec<i32> {
        self.values(0)
    }
    pub fn forbidden_capabilities(&self) -> Vec<i32> {
        self.values(1)
    }
    pub fn transport_types(&self) -> Vec<i32> {
        self.values(2)
    }
    pub fn has_capability(&self, capability: i32) -> bool {
        self.capabilities().contains(&capability)
    }
    pub fn has_transport(&self, transport: i32) -> bool {
        self.transport_types().contains(&transport)
    }
    /// The Parcel can contain a nullable set and nullable entries; neither is flattened.
    pub fn uid_ranges(&self) -> Option<Vec<Option<(i32, i32)>>> {
        unsafe extern "C" fn emit(context: *mut c_void, present: bool, start: i32, stop: i32) {
            (*context.cast::<Vec<Option<(i32, i32)>>>()).push(present.then_some((start, stop)));
        }
        let mut ranges = Vec::<Option<(i32, i32)>>::new();
        let present = unsafe {
            native_network_request_uids(
                self.0.as_ptr(),
                (&mut ranges as *mut Vec<Option<(i32, i32)>>).cast(),
                emit,
            )
        };
        present.then_some(ranges)
    }
    /// NetworkRequest.CREATOR payload, excluding any enclosing JobInfo presence marker.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, Error> {
        let mut request = std::ptr::null();
        result(unsafe {
            native_network_request_read(parcel.as_native().cast_mut().cast(), &mut request)
        })?;
        Ok(Self(
            NonNull::new(request.cast_mut()).expect("successful NetworkRequest CREATOR"),
        ))
    }
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), Error> {
        result(unsafe {
            native_network_request_write(self.0.as_ptr(), parcel.as_native_mut().cast())
        })
    }
}

pub struct NetworkRequestBuilder(NonNull<c_void>);
// &mut self serializes builder mutation; aliased capabilities remain locked in their owner.
unsafe impl Send for NetworkRequestBuilder {}
impl Default for NetworkRequestBuilder {
    fn default() -> Self {
        Self::new()
    }
}
impl Drop for NetworkRequestBuilder {
    fn drop(&mut self) {
        unsafe { native_network_request_builder_release(self.0.as_ptr()) }
    }
}
impl NetworkRequestBuilder {
    /// Uses Process.myUid (getuid), never Binder calling UID, for the original default range.
    pub fn new() -> Self {
        Self(
            NonNull::new(unsafe { native_network_request_builder_new() })
                .expect("builder allocation"),
        )
    }
    /// Preserves Android 14 Builder(request)'s shared capabilities until build makes a copy.
    pub fn from_request(request: &NetworkRequest) -> Self {
        Self(
            NonNull::new(unsafe { native_network_request_builder_from(request.0.as_ptr()) })
                .expect("builder allocation"),
        )
    }
    pub fn clear_capabilities(&mut self) -> &mut Self {
        unsafe { native_network_request_builder_clear(self.0.as_ptr()) };
        self
    }
    fn capability(&mut self, capability: i32, operation: i32) -> Result<&mut Self, Error> {
        result(unsafe {
            native_network_request_builder_capability(self.0.as_ptr(), capability, operation)
        })?;
        Ok(self)
    }
    pub fn add_capability(&mut self, capability: i32) -> Result<&mut Self, Error> {
        self.capability(capability, 0)
    }
    pub fn remove_capability(&mut self, capability: i32) -> Result<&mut Self, Error> {
        self.capability(capability, 1)
    }
    pub fn add_forbidden_capability(&mut self, capability: i32) -> Result<&mut Self, Error> {
        self.capability(capability, 2)
    }
    pub fn remove_forbidden_capability(&mut self, capability: i32) -> Result<&mut Self, Error> {
        self.capability(capability, 3)
    }
    pub fn add_transport(&mut self, transport: i32) -> Result<&mut Self, Error> {
        result(unsafe {
            native_network_request_builder_transport(self.0.as_ptr(), transport, true)
        })?;
        Ok(self)
    }
    pub fn remove_transport(&mut self, transport: i32) -> Result<&mut Self, Error> {
        result(unsafe {
            native_network_request_builder_transport(self.0.as_ptr(), transport, false)
        })?;
        Ok(self)
    }
    pub fn set_uids(&mut self, ranges: Option<&[(i32, i32)]>) -> Result<&mut Self, Error> {
        let values: Vec<i32> = ranges
            .unwrap_or_default()
            .iter()
            .flat_map(|(start, stop)| [*start, *stop])
            .collect();
        result(unsafe {
            native_network_request_builder_uids(
                self.0.as_ptr(),
                values.as_ptr(),
                values.len() / 2,
                ranges.is_some(),
            )
        })?;
        Ok(self)
    }
    pub fn build(&self) -> NetworkRequest {
        NetworkRequest(
            NonNull::new(
                unsafe { native_network_request_builder_build(self.0.as_ptr()) }.cast_mut(),
            )
            .expect("build allocates a request"),
        )
    }
}

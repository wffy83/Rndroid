// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Parcel's Binder/descriptor methods on its one original libbinder buffer.
//! Object[] outputs use owned fixed-length Rust storage; mutable array inputs
//! are exclusively borrowed. A native asInterface callback must not recreate a
//! second mutable view of that same array or Parcel through an erased pointer.
//! No current product caller requires that Java alias/reentry pattern.
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use crate::native_parcel_owner::parcel::{
    Parcel, FLAG_IS_REPLY_FROM_BLOCKING_ALLOWED_OBJECT, FLAG_PROPAGATE_ALLOW_BLOCKING,
};
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative, SpIBinder};
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk as throwable;
#[cfg(not(native_framework_libcore))]
use std::ptr::NonNull;
use std::{ffi::c_void, sync::Arc};

extern "C" {
    fn native_parcel_write_interface_token(parcel: *mut c_void, name: *const u16, length: usize);
    fn native_parcel_enforce_interface(
        parcel: *const c_void,
        name: *const u16,
        length: usize,
    ) -> bool;
    fn native_parcel_replace_work_source(parcel: *mut c_void, uid: i32) -> bool;
    fn native_parcel_read_work_source(parcel: *const c_void) -> i32;
    fn native_framework_parcel_read_raw_file_descriptor(parcel: *const c_void) -> *const c_void;
}

/// A retained reference to the original CoreOj FileDescriptor, not another fd
/// owner. Field access and invalidation remain in that original object.
///
/// | Field | Target / relationship / purpose / retirement |
/// |---|---|
/// | original | CoreOj FileDescriptor / owned reference / same fd+owner fields / last handle releases reference, never closes fd |
///
/// As in java.io.FileDescriptor, dropping this reference does not close the OS
/// descriptor. Callers needing explicit close use the original PFD/Os owner.
#[cfg_attr(native_framework_libcore, derive(Clone))]
pub struct FileDescriptor {
    #[cfg(native_framework_libcore)]
    original: crate::native_file_descriptor::FileDescriptor,
    #[cfg(not(native_framework_libcore))]
    original: NonNull<c_void>,
}
impl FileDescriptor {
    /// Adopts one reference from the original FileDescriptor owner.
    /// # Safety
    /// `original` is null or an owned canonical CoreOj descriptor reference.
    pub unsafe fn from_owned_reference(original: *const c_void) -> Option<Self> {
        #[cfg(native_framework_libcore)]
        {
            if original.is_null() { return None; }
            Some(Self { original: unsafe { crate::native_file_descriptor::FileDescriptor::from_owned_raw(original) } })
        }
        #[cfg(not(native_framework_libcore))]
        NonNull::new(original.cast_mut()).map(|original| Self { original })
    }
    /// Borrows the original object at the Parcel language boundary.
    pub fn as_reference(&self) -> *const c_void {
        #[cfg(native_framework_libcore)]
        { self.original.as_raw() }
        #[cfg(not(native_framework_libcore))]
        self.original.as_ptr()
    }

    /// Transfers this same reference without duplicating or detaching its fd.
    pub fn into_owned_reference(self) -> *const c_void {
        #[cfg(native_framework_libcore)]
        { self.original.into_owned_raw() }
        #[cfg(not(native_framework_libcore))]
        std::mem::ManuallyDrop::new(self).original.as_ptr()
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn into_file_descriptor(self) -> crate::native_file_descriptor::FileDescriptor {
        self.original
    }

    /// The descriptor integer from the original synchronized fields.
    #[cfg(native_framework_libcore)]
    pub fn get_int(&self) -> i32 { self.original.get_int() }

    /// Updates only the original integer, leaving its owner tag unchanged.
    #[cfg(native_framework_libcore)]
    pub fn set_int(&self, value: i32) { self.original.set_int(value); }

    /// Original Parcel.readFileDescriptor's PFD construction on the transferred raw result.
    /// This raw Parcel result owns its exclusive CLOEXEC duplicate.
    pub fn into_parcel_file_descriptor(self)
        -> Result<Arc<crate::native_parcel_file_descriptor::ParcelFileDescriptor>, CallbackFailure> {
        #[cfg(native_framework_libcore)]
        { crate::native_parcel_file_descriptor::ParcelFileDescriptor::from_parcel_descriptor(self.original) }
        #[cfg(not(native_framework_libcore))]
        unsafe {
            crate::native_parcel_file_descriptor::ParcelFileDescriptor::
                from_owned_file_descriptor_reference(self.into_owned_reference())
        }
    }
}
#[cfg(not(native_framework_libcore))]
impl Clone for FileDescriptor {
    fn clone(&self) -> Self {
        unsafe {
            native_core_oj::native_file_descriptor::native_file_descriptor_retain(
                self.as_reference(),
            );
        }
        Self {
            original: self.original,
        }
    }
}
#[cfg(not(native_framework_libcore))]
impl Drop for FileDescriptor {
    fn drop(&mut self) {
        unsafe {
            native_core_oj::native_file_descriptor::native_file_descriptor_release_reference(
                self.as_reference(),
            );
        }
    }
}

fn read_raw_descriptor(parcel: &BorrowedParcel<'_>) -> Option<FileDescriptor> {
    unsafe {
        FileDescriptor::from_owned_reference(native_framework_parcel_read_raw_file_descriptor(
            parcel.as_native().cast()))
    }
}

/// Reads this incoming Parcel's nullable CLOEXEC duplicate as the original PFD.
pub fn read_file_descriptor(parcel: &BorrowedParcel<'_>)
    -> Result<Option<Arc<crate::native_parcel_file_descriptor::ParcelFileDescriptor>>, CallbackFailure> {
    read_raw_descriptor(parcel).map(FileDescriptor::into_parcel_file_descriptor).transpose()
}

/// Original IInterface.asBinder virtual operation. A throwing implementation
/// returns its original failure before Parcel writes any Binder object.
pub trait Interface {
    /// Borrows this interface and returns its nullable original Binder.
    fn as_binder(&self) -> Result<Option<SpIBinder>, CallbackFailure>;
}
/// Original nullable Function<IBinder,T>, invoked only after its Binder argument
/// has been read. The callback returns the original interface owner's value.
pub type InterfaceConverter<'a, T> =
    dyn FnMut(Option<SpIBinder>) -> Result<Option<T>, CallbackFailure> + 'a;
/// Original nullable IntFunction<T[]>; the producer supplies its actual array.
pub type InterfaceArrayFactory<'a, T> =
    dyn FnMut(i32) -> Result<Option<Vec<Option<T>>>, CallbackFailure> + 'a;
fn convert<T>(
    converter: &mut Option<&mut InterfaceConverter<'_, T>>,
    binder: Option<SpIBinder>,
) -> Result<Option<T>, CallbackFailure> {
    converter
        .as_deref_mut()
        .ok_or_else(throwable::null_pointer_failure)?(binder)
}
fn array<T>(length: i32) -> Result<Vec<Option<T>>, CallbackFailure> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(length as usize)
        .map_err(|_| throwable::out_of_memory_failure())?;
    values.resize_with(length as usize, || None);
    Ok(values)
}
fn array_length<T>(values: Option<&[T]>) -> i32 {
    values.map_or(-1, |values| values.len() as i32)
}
fn array_mismatch(bad_parcelable: bool) -> CallbackFailure {
    let message: Vec<u16> = "bad array lengths".encode_utf16().collect();
    if bad_parcelable {
        proxy::bad_parcelable_message(Some(&message))
    } else {
        throwable::runtime_exception_message(Some(&message))
    }
}

impl Parcel<'_> {
    /// Original writeInterfaceToken; ignores the same native write status.
    /// The source API requires a nonnull String, as does original StackString.
    pub fn write_interface_token(&mut self, name: &[u16]) {
        self.with_borrowed(|parcel| unsafe {
            native_parcel_write_interface_token(
                parcel.as_native_mut().cast(),
                name.as_ptr(),
                name.len(),
            );
        });
    }
    /// Original native enforceInterface, including its successful policy sync.
    /// A rejected descriptor keeps native header reads/side effects before the
    /// original SecurityException; no identity or policy restoration is added.
    pub fn enforce_interface(&mut self, name: &[u16]) -> Result<(), CallbackFailure> {
        let valid = self.with_borrowed(|parcel| unsafe {
            native_parcel_enforce_interface(parcel.as_native().cast(), name.as_ptr(), name.len())
        });
        if valid {
            Ok(())
        } else {
            Err(throwable::security_message(Some(
                &"Binder invocation to an incorrect interface"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            )))
        }
    }
    /// Original trailing-data check on this same native buffer.
    pub fn enforce_no_data_avail(&mut self) -> Result<(), CallbackFailure> {
        self.with_borrowed(|parcel| crate::native_parcel_owner::enforce_no_data_avail(parcel))
    }
    /// Original request-header update, preserving the cursor on success/failure.
    pub fn replace_calling_work_source_uid(&mut self, uid: i32) -> bool {
        self.with_borrowed(|parcel| unsafe {
            native_parcel_replace_work_source(parcel.as_native_mut().cast(), uid)
        })
    }
    /// Original request-header work source; does not consume the current cursor.
    pub fn read_calling_work_source_uid(&mut self) -> i32 {
        self.with_borrowed(|parcel| unsafe {
            native_parcel_read_work_source(parcel.as_native().cast())
        })
    }
    /// Original writeStrongBinder: libbinder owns the actual object-table root.
    pub fn write_strong_binder(
        &mut self,
        value: Option<&SpIBinder>,
    ) -> Result<(), CallbackFailure> {
        self.with_borrowed(|parcel| proxy::write_strong_binder(parcel, value))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original value-returning read plus the two per-Parcel allowBlocking flags.
    pub fn read_strong_binder(&mut self) -> Option<SpIBinder> {
        let value = self.with_borrowed(|parcel| proxy::read_strong_binder(parcel));
        if self
            .has_flags(FLAG_IS_REPLY_FROM_BLOCKING_ALLOWED_OBJECT | FLAG_PROPAGATE_ALLOW_BLOCKING)
        {
            if let Some(value) = &value {
                native_framework_binder_client::allow_blocking(value);
            }
        }
        value
    }
    /// Original nullable IInterface.asBinder followed by writeStrongBinder.
    pub fn write_strong_interface<T: Interface + ?Sized>(
        &mut self,
        value: Option<&T>,
    ) -> Result<(), CallbackFailure> {
        let binder = value.map(Interface::as_binder).transpose()?.flatten();
        self.write_strong_binder(binder.as_ref())
    }
    /// Original writeFileDescriptor. The source fd is never consumed; mature
    /// Parcel duplicates it and owns that duplicate even on failed writes.
    pub fn write_file_descriptor(
        &mut self,
        value: Option<&FileDescriptor>,
    ) -> Result<(), CallbackFailure> {
        self.with_borrowed(|parcel| unsafe {
            proxy::write_raw_file_descriptor(
                parcel,
                value.map_or(std::ptr::null(), FileDescriptor::as_reference),
            )
        })
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original hidden alias of writeFileDescriptor, including null fd=-1.
    pub fn write_raw_file_descriptor(
        &mut self,
        value: Option<&FileDescriptor>,
    ) -> Result<(), CallbackFailure> {
        self.write_file_descriptor(value)
    }
    /// Original readRawFileDescriptor: owns a CLOEXEC duplicate, never the
    /// Parcel's borrowed fd. Invalid object/fcntl failure returns null.
    pub fn read_raw_file_descriptor(&mut self) -> Option<FileDescriptor> {
        self.with_borrowed(|parcel| read_raw_descriptor(parcel))
    }
    /// Original readFileDescriptor, invoking the real PFD constructor only for
    /// a successful raw read. No wrapped/comm-channel PFD is manufactured.
    pub fn read_file_descriptor(
        &mut self,
    ) -> Result<Option<Arc<crate::native_parcel_file_descriptor::ParcelFileDescriptor>>, CallbackFailure>
    {
        self.read_raw_file_descriptor().map(FileDescriptor::into_parcel_file_descriptor).transpose()
    }
    /// Original length then sequential nullable Binder objects.
    pub fn write_binder_array(
        &mut self,
        values: Option<&[Option<SpIBinder>]>,
    ) -> Result<(), CallbackFailure> {
        self.write_int(array_length(values))?;
        if let Some(values) = values {
            for value in values {
                self.write_strong_binder(value.as_ref())?;
            }
        }
        Ok(())
    }
    /// Original createBinderArray; every negative count returns null.
    pub fn create_binder_array(
        &mut self,
    ) -> Result<Option<Vec<Option<SpIBinder>>>, CallbackFailure> {
        let count = self.read_int();
        if count < 0 {
            return Ok(None);
        }
        let mut values = array(count)?;
        for value in &mut values {
            *value = self.read_strong_binder();
        }
        Ok(Some(values))
    }
    /// Original readBinderArray, including N read before null/length checks.
    pub fn read_binder_array(
        &mut self,
        values: Option<&mut [Option<SpIBinder>]>,
    ) -> Result<(), CallbackFailure> {
        let count = self.read_int();
        let values = values.ok_or_else(throwable::null_pointer_failure)?;
        if count != values.len() as i32 {
            return Err(array_mismatch(false));
        }
        for value in values {
            *value = self.read_strong_binder();
        }
        Ok(())
    }
    /// Original writeInterfaceArray calls each asBinder after the count write.
    pub fn write_interface_array<T: Interface>(
        &mut self,
        values: Option<&[Option<T>]>,
    ) -> Result<(), CallbackFailure> {
        self.write_int(array_length(values))?;
        if let Some(values) = values {
            for value in values {
                self.write_strong_interface(value.as_ref())?;
            }
        }
        Ok(())
    }
    /// Original supplied array factory and asInterface call/store order. A bad
    /// factory length fails at the first out-of-range store, after the read and
    /// conversion. An absent converter is never invoked for an empty array.
    pub fn create_interface_array<T>(
        &mut self,
        new_array: Option<&mut InterfaceArrayFactory<'_, T>>,
        mut as_interface: Option<&mut InterfaceConverter<'_, T>>,
    ) -> Result<Option<Vec<Option<T>>>, CallbackFailure> {
        let count = self.read_int();
        if count < 0 {
            return Ok(None);
        }
        let mut values = new_array.ok_or_else(throwable::null_pointer_failure)?(count)?;
        for index in 0..count {
            let value = convert(&mut as_interface, self.read_strong_binder())?;
            let values = values
                .as_mut()
                .ok_or_else(throwable::null_pointer_failure)?;
            let length = values.len();
            let slot = values.get_mut(index as usize).ok_or_else(|| {
                let message: Vec<u16> = format!("length={length}; index={index}")
                    .encode_utf16()
                    .collect();
                throwable::array_index_out_of_bounds_message(Some(&message))
            })?;
            *slot = value;
        }
        Ok(values)
    }
    /// Original readInterfaceArray length mismatch is BadParcelableException.
    pub fn read_interface_array<T>(
        &mut self,
        values: Option<&mut [Option<T>]>,
        mut as_interface: Option<&mut InterfaceConverter<'_, T>>,
    ) -> Result<(), CallbackFailure> {
        let count = self.read_int();
        let values = values.ok_or_else(throwable::null_pointer_failure)?;
        if count != values.len() as i32 {
            return Err(array_mismatch(true));
        }
        for value in values {
            *value = convert(&mut as_interface, self.read_strong_binder())?;
        }
        Ok(())
    }
    /// Original nullable raw descriptor array and sequential dup writes.
    pub fn write_raw_file_descriptor_array(
        &mut self,
        values: Option<&[Option<FileDescriptor>]>,
    ) -> Result<(), CallbackFailure> {
        self.write_int(array_length(values))?;
        if let Some(values) = values {
            for value in values {
                self.write_raw_file_descriptor(value.as_ref())?;
            }
        }
        Ok(())
    }
    /// Original createRawFileDescriptorArray allocates before reading elements.
    pub fn create_raw_file_descriptor_array(
        &mut self,
    ) -> Result<Option<Vec<Option<FileDescriptor>>>, CallbackFailure> {
        let count = self.read_int();
        if count < 0 {
            return Ok(None);
        }
        let mut values = array(count)?;
        for value in &mut values {
            *value = self.read_raw_file_descriptor();
        }
        Ok(Some(values))
    }
    /// Original readRawFileDescriptorArray consumes N before checking target.
    pub fn read_raw_file_descriptor_array(
        &mut self,
        values: Option<&mut [Option<FileDescriptor>]>,
    ) -> Result<(), CallbackFailure> {
        let count = self.read_int();
        let values = values.ok_or_else(throwable::null_pointer_failure)?;
        if count != values.len() as i32 {
            return Err(array_mismatch(false));
        }
        for value in values {
            *value = self.read_raw_file_descriptor();
        }
        Ok(())
    }
}

use native_core_oj::native_array_list::{ArrayList, Element};

/// The actual original CoreOj ArrayList of nullable Binder objects.
///
/// | Field | Target / relationship / purpose / retirement |
/// |---|---|
/// | original | CoreOj ArrayList / owned shared object / original slots, size and growth / final list reference releases original slots and their Binder loans |
///
/// The private typed view prevents arbitrary non-Binder Element insertion. It
/// does not hold a second value vector or move ArrayList algorithms into Frame.
#[derive(Clone)]
pub struct BinderArrayList {
    original: Arc<ArrayList>,
}
impl BinderArrayList {
    /// Original default ArrayList constructor.
    pub fn new() -> Self {
        Self {
            original: ArrayList::new(),
        }
    }
    fn with_capacity(capacity: i32) -> Result<Self, CallbackFailure> {
        Ok(Self {
            original: ArrayList::with_capacity(capacity)?,
        })
    }
    /// Original live size, without a cached length.
    pub fn size(&self) -> i32 {
        self.original.size()
    }
    fn element(value: Option<SpIBinder>) -> Option<Arc<Element>> {
        value.map(|value| unsafe {
            let identity = native_binder_death::object_identity(&value);
            Element::new_with_original_identity(
                native_framework_binder_client::object_reference(&value),
                identity,
            )
        })
    }
    fn binder(value: Option<Arc<Element>>) -> Option<SpIBinder> {
        value.map(|value| unsafe {
            // Every nonnull slot is installed by element() in this private
            // typed view; callers cannot insert an arbitrary producer profile.
            native_framework_binder_client::binder_from_object_reference(value.as_reference())
        })
    }
    /// Original get with its live Core bounds check and independent Binder loan.
    pub fn get(&self, index: i32) -> Result<Option<SpIBinder>, CallbackFailure> {
        Ok(Self::binder(self.original.get(index)?))
    }
    /// Original set, returning the same retired nullable Binder.
    pub fn set(
        &self,
        index: i32,
        value: Option<SpIBinder>,
    ) -> Result<Option<SpIBinder>, CallbackFailure> {
        Ok(Self::binder(
            self.original.set(index, Self::element(value))?,
        ))
    }
    /// Original add's Core growth/commit sequence, including its failure prefix.
    pub fn add(&self, value: Option<SpIBinder>) -> Result<bool, CallbackFailure> {
        self.original.add(Self::element(value))
    }
    /// Original remove(index), preserving the Core shift and failure sequence.
    pub fn remove(&self, index: i32) -> Result<Option<SpIBinder>, CallbackFailure> {
        Ok(Self::binder(self.original.remove(index)?))
    }
}
impl Default for BinderArrayList {
    fn default() -> Self {
        Self::new()
    }
}
impl Parcel<'_> {
    /// Original writeBinderList captures size once, then performs live get(i).
    pub fn write_binder_list(
        &mut self,
        values: Option<&BinderArrayList>,
    ) -> Result<(), CallbackFailure> {
        let Some(values) = values else {
            return self.write_int(-1);
        };
        let count = values.size();
        self.write_int(count)?;
        for index in 0..count {
            self.write_strong_binder(values.get(index)?.as_ref())?;
        }
        Ok(())
    }
    /// Original readBinderList reads destination size BEFORE wire length. Each
    /// set/add/remove runs in Core; no list lock spans a native read or callback.
    pub fn read_binder_list(
        &mut self,
        values: Option<&BinderArrayList>,
    ) -> Result<(), CallbackFailure> {
        let values = values.ok_or_else(throwable::null_pointer_failure)?;
        let old_size = values.size();
        let count = self.read_int();
        let mut index = 0;
        while index < old_size && index < count {
            values.set(index, self.read_strong_binder())?;
            index += 1;
        }
        while index < count {
            values.add(self.read_strong_binder())?;
            index += 1;
        }
        while index < old_size {
            values.remove(count)?;
            index += 1;
        }
        Ok(())
    }
    /// Original createBinderArrayList uses the actual Core capacity constructor
    /// before reading the first Binder; negative lengths return null.
    pub fn create_binder_array_list(&mut self) -> Result<Option<BinderArrayList>, CallbackFailure> {
        let count = self.read_int();
        if count < 0 {
            return Ok(None);
        }
        let values = BinderArrayList::with_capacity(count)?;
        for _ in 0..count {
            values.add(self.read_strong_binder())?;
        }
        Ok(Some(values))
    }
    /// Original writeInterfaceList on the same actual Core list. `as_binder`
    /// performs the declaring interface's real cast/asBinder operation on the
    /// selected nullable element; its original CF is never converted to text.
    pub fn write_interface_list(
        &mut self,
        values: Option<&ArrayList>,
        mut as_binder: impl FnMut(Option<Arc<Element>>) -> Result<Option<SpIBinder>, CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        let Some(values) = values else {
            return self.write_int(-1);
        };
        let count = values.size();
        self.write_int(count)?;
        for index in 0..count {
            let value = values.get(index)?;
            let binder = if value.is_none() {
                None
            } else {
                as_binder(value)?
            };
            self.write_strong_binder(binder.as_ref())?;
        }
        Ok(())
    }
    /// Original readInterfaceList. `as_interface` supplies the actual interface
    /// owner's nullable Object reference/identity (resident or existing MAIN
    /// capability), not a Binder-shaped envelope for an unrelated interface.
    pub fn read_interface_list(
        &mut self,
        values: Option<&ArrayList>,
        mut as_interface: Option<&mut InterfaceConverter<'_, Arc<Element>>>,
    ) -> Result<(), CallbackFailure> {
        let values = values.ok_or_else(throwable::null_pointer_failure)?;
        let old_size = values.size();
        let count = self.read_int();
        let mut index = 0;
        while index < old_size && index < count {
            let value = convert(&mut as_interface, self.read_strong_binder())?;
            drop(values.set(index, value)?);
            index += 1;
        }
        while index < count {
            let value = convert(&mut as_interface, self.read_strong_binder())?;
            values.add(value)?;
            index += 1;
        }
        while index < old_size {
            drop(values.remove(count)?);
            index += 1;
        }
        Ok(())
    }
    /// Original createInterfaceArrayList, retaining Core's capacity allocation
    /// and add failure prefix. Conversion runs after each Binder read, including
    /// null Binder values; it is not called for negative/zero wire lengths.
    pub fn create_interface_array_list(
        &mut self,
        mut as_interface: Option<&mut InterfaceConverter<'_, Arc<Element>>>,
    ) -> Result<Option<Arc<ArrayList>>, CallbackFailure> {
        let count = self.read_int();
        if count < 0 {
            return Ok(None);
        }
        let values = ArrayList::with_capacity(count)?;
        for _ in 0..count {
            values.add(convert(&mut as_interface, self.read_strong_binder())?)?;
        }
        Ok(Some(values))
    }
}

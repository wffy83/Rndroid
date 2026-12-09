// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/SharedMemory.java
//   Copyright (C) 2017 The Android Open Source Project
// frameworks/base/core/jni/android_os_SharedMemory.cpp
//   Copyright (C) 2017 The Android Open Source Project

//! Complete android.os.SharedMemory.java over the original ashmem, Core FD and NIO owners.
//! Ashmem, canonical FileDescriptor and Core DirectByteBuffer keep their own
//! owners. FD close does not unmap, and explicit unmap invalidates all aliases.

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_shared_memory;
#[cfg(not(native_framework_libcore))]
extern crate native_handler_runtime_owner;
#[cfg(not(native_framework_libcore))]
use native_framework::native_parcel_file_descriptor;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;

#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_libart::native_block_guard_os as os;
use native_core_oj::native_direct_buffer::{ByteBufferView, MappedByteBuffer};
use native_core_oj::native_file_descriptor::FileDescriptor;
use native_direct_buffer_abi::{Cleanup, Failure};
use native_handler_runtime::CallbackFailure;
use crate::native_parcel_file_descriptor::ParcelFileDescriptor;
use crate::native_parcel_owner::parcel::Parcel;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::{
    ffi::{c_char, c_void},
    fs::File,
    os::fd::{AsRawFd, FromRawFd, IntoRawFd},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
type Result<T> = std::result::Result<T, CallbackFailure>;
const PROT_MASK: i32 = libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC | libc::PROT_NONE;
/// Original stateless Parcelable.Creator; no ClassLoader or reflection is used.
pub struct Creator;
/// Original SharedMemory.CREATOR, shared by all callers of this owner.
pub static CREATOR: Creator = Creator;
impl Creator {
    /// Original createFromParcel delegates to the same constructor body.
    pub fn create_from_parcel(
        &self,
        source: Option<&mut Parcel<'_>>,
    ) -> Result<Arc<SharedMemory>> {
        SharedMemory::create_from_parcel(source)
    }
    /// Original newArray delegates to the same nullable-slot allocation.
    pub fn new_array(&self, size: i32) -> Result<Vec<Option<Arc<SharedMemory>>>> {
        SharedMemory::new_array(size)
    }
}
/// Exact create/mmap exception producer; only its Errno variants enter the
/// service's original rethrowAsIOException catch. Policy/Error remain original.
pub enum MemoryError {
    /// Same ErrnoException raised by the original ashmem create JNI operation.
    Create(native_errno_exception_message::ErrnoException),
    /// Same original Os.mmap failure, retaining its actual catch membership.
    Map(os::DescriptorIoFailure),
    /// Original constructor/state/allocation failure outside the Errno catch.
    Other(CallbackFailure),
}
impl From<CallbackFailure> for MemoryError {
    fn from(value: CallbackFailure) -> Self {
        Self::Other(value)
    }
}
impl MemoryError {
    /// Actual ErrnoException producer membership, without constructing another exception.
    pub fn is_errno(&self) -> bool {
        match self {
            Self::Create(_) => true,
            Self::Map(error) => error.errno().is_some(),
            Self::Other(_) => false,
        }
    }
    /// Applies original ErrnoException.rethrowAsIOException only to an actual
    /// Errno producer; every other failure remains outside that catch.
    pub fn rethrow_as_io(&self) -> Option<CallbackFailure> {
        let original = match self {
            Self::Create(error) => Some(error.rethrow_as_io()),
            Self::Map(error) => error.rethrow_as_io(),
            Self::Other(_) => None,
        }?;
        complete(original).err()
    }
    /// Transfers the same uncaught failure without changing its exception type.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Create(error) => errno_failure(error),
            Self::Map(error) => {
                complete(error.into_original()).expect_err("failed original Os operation")
            }
            Self::Other(error) => error,
        }
    }
}
extern "C" {
    fn native_shared_memory_create_region(name: *const c_char, size: i32, error: *mut i32) -> i32;
    fn native_shared_memory_region_size(fd: i32) -> i32;
    fn native_shared_memory_set_protection(fd: i32, prot: i32) -> i32;
    // Existing single-copy ART codec used by GetStringUTFChars/CharsetUtils.
    fn native_platform_string_encoded_length(units: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(units: *const u16, length: usize, output: *mut c_char) -> usize;
}
/// Same original SharedMemory object. MemoryRegistration's VM allocation
/// pressure is absent in Native; FD/mapping lifetimes remain independent.
///
/// Holding table: fd / member / canonical FD and original one-shot Closer snapshot /
/// SharedMemory retirement or explicit close; mappings and escaped descriptor capabilities
/// independently retain the same FD referent. They never retain this SharedMemory object.
#[derive(Debug)]
pub struct SharedMemory {
    fd: Arc<SharedMemoryFd>,
    size: i32,
}
// Original FD referent/Closer lifetime. Each mapped DirectByteBuffer keeps
// this SAME canonical FD alive, even after SharedMemory itself retires or an
// explicit unmap. PFD.dup has a separate descriptor and does not retain this.
/// Holding table: descriptor / member / canonical FileDescriptor reference / final Closer-cap release.
/// closer_fd is the original scalar snapshot, not a second live descriptor or fd owner.
#[derive(Debug)]
struct SharedMemoryFd {
    descriptor: FileDescriptor,
    closer_fd: i32,
    cleaned: AtomicBool,
}
/// Same canonical FileDescriptor plus its original SharedMemory Closer lifetime.
///
/// Holding table: fd / external hold / same FD and Closer, never SharedMemory / last handle.
/// This is Native ownership metadata, not a second Java FD or another OS descriptor.
/// Raw interoperability is synchronous; retaining only a bare Core FD reference while dropping
/// this capability is outside this local lifetime contract. Native callers which let this
/// getter escape keep this handle. Explicit SharedMemory.close still closes every FD alias.
#[derive(Clone, Debug)]
pub struct SharedMemoryDescriptor {
    fd: Arc<SharedMemoryFd>,
}
impl SharedMemoryDescriptor {
    /// Borrows the same original FD for a synchronous Os/Parcel/NDK operation.
    pub fn as_raw(&self) -> *const c_void {
        self.fd.descriptor.as_raw()
    }
    /// Original FileDescriptor.getInt$, including -1 after explicit close.
    pub fn get_int(&self) -> i32 {
        self.fd.descriptor.get_int()
    }
    /// Same original descriptor object, independently of equal numeric descriptors.
    pub fn same_object(&self, other: &Self) -> bool {
        self.fd.descriptor.same_object(&other.fd.descriptor)
    }
}
impl SharedMemory {
    /// Original size guard, optional GetStringUTFChars conversion and ashmem creation.
    /// All UTF-16 code units, embedded NUL and isolated surrogates use the same mature MUTF8
    /// codec; a null name remains a null native pointer, distinct from an empty name.
    pub fn create(name: Option<&[u16]>, size: i32) -> std::result::Result<Arc<Self>, MemoryError> {
        if size <= 0 {
            return Err(argument("Size must be greater than zero").into());
        }
        let name = match name {
            None => None,
            Some(units) => {
                let length =
                    unsafe { native_platform_string_encoded_length(units.as_ptr(), units.len()) };
                let capacity = length
                    .checked_add(1)
                    .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
                let mut bytes = Vec::<u8>::new();
                bytes
                    .try_reserve_exact(capacity)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                bytes.resize(capacity, 0);
                unsafe {
                    native_platform_string_encode(
                        units.as_ptr(),
                        units.len(),
                        bytes.as_mut_ptr().cast(),
                    );
                }
                Some(bytes)
            }
        };
        let mut error = 0;
        let raw = unsafe {
            native_shared_memory_create_region(
                name.as_ref()
                    .map_or(std::ptr::null(), |name| name.as_ptr().cast()),
                size,
                &mut error,
            )
        };
        drop(name); // Original ReleaseStringUTFChars precedes both errno throw and FD construction.
        if raw < 0 {
            return Err(MemoryError::Create(
                native_errno_exception_message::ErrnoException::new("SharedMemory_create", error),
            ));
        }
        Self::from_file(unsafe { File::from_raw_fd(raw) }).map_err(MemoryError::Other)
    }
    /// Native ownership entrance for the existing Binder/font-map transferred descriptor.
    /// As before, failed Native adoption closes its owned raw FD; Java's pre-Cleaner failing
    /// constructor had no FD finalizer. No successful construction borrows an OwnedFd twice.
    pub fn from_file(file: File) -> Result<Arc<Self>> {
        let descriptor = FileDescriptor::new(file.as_raw_fd());
        let result = Self::construct(Some(descriptor))?;
        let _ = file.into_raw_fd();
        Ok(result)
    }
    fn construct(descriptor: Option<FileDescriptor>) -> Result<Arc<Self>> {
        let descriptor = descriptor
            .ok_or_else(|| argument("Unable to create SharedMemory from a null FileDescriptor"))?;
        let raw = descriptor.get_int();
        if raw == -1 {
            return Err(argument(
                "Unable to create SharedMemory from closed FileDescriptor",
            ));
        }
        let size = unsafe { native_shared_memory_region_size(raw) };
        if size <= 0 {
            return Err(argument("FileDescriptor is not a valid ashmem fd"));
        }
        // MemoryRegistration existed solely for VM allocation pressure. No dummy counter or
        // allocation root survives it; the real FD and MemoryRef independently own resources.
        Ok(Arc::new(Self {
            fd: Arc::new(SharedMemoryFd {
                descriptor,
                closer_fd: raw,
                cleaned: AtomicBool::new(false),
            }),
            size,
        }))
    }
    /// Original fromFileDescriptor: allocate the new FD before detachFd, then assign and
    /// validate it. This consumes the actual original PFD, including its comm/guard behavior.
    pub fn from_file_descriptor(value: Option<&ParcelFileDescriptor>) -> Result<Arc<Self>> {
        use std::os::fd::OwnedFd;
        let descriptor = FileDescriptor::new(-1);
        let value = value.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to invoke virtual method 'int android.os.ParcelFileDescriptor.detachFd()' on a null object reference".to_utf16_vec())))?;
        let raw = value.detach_fd()?;
        let transfer = (raw >= 0).then(|| unsafe { OwnedFd::from_raw_fd(raw) });
        descriptor.set_int(raw);
        let result = Self::construct(Some(descriptor))?;
        if let Some(transfer) = transfer {
            let _ = transfer.into_raw_fd();
        }
        Ok(result)
    }
    /// Original same canonical descriptor, with explicit Native Closer preservation on escape.
    pub fn get_file_descriptor(&self) -> SharedMemoryDescriptor {
        SharedMemoryDescriptor {
            fd: self.fd.clone(),
        }
    }
    /// Existing synchronous platform/NDK descriptor loan. Keep this SharedMemory, a returned
    /// descriptor capability or the original mapping attachment alive for the whole loan.
    pub fn file_descriptor(&self) -> *const c_void {
        self.fd.descriptor.as_raw()
    }
    /// Original getFd does not checkOpen, and returns the canonical field even after close.
    pub fn get_fd(&self) -> i32 {
        self.fd.descriptor.get_int()
    }
    /// Original getSize first checks the descriptor, then returns its constructor snapshot.
    pub fn get_size(&self) -> Result<i32> {
        self.check_open()?;
        Ok(self.size)
    }
    fn check_open(&self) -> Result<()> {
        if self.get_fd() == -1 {
            Err(state("SharedMemory is closed"))
        } else {
            Ok(())
        }
    }
    fn validate_prot(prot: i32) -> Result<()> {
        if prot & !PROT_MASK != 0 {
            Err(argument("Invalid prot value"))
        } else {
            Ok(())
        }
    }
    /// Original checkOpen, validateProt and native errno==0 boolean, in that order.
    pub fn set_protect(&self, prot: i32) -> Result<bool> {
        self.check_open()?;
        Self::validate_prot(prot)?;
        Ok(unsafe { native_shared_memory_set_protection(self.get_fd(), prot) } == 0)
    }
    /// Original mapReadWrite reads mSize directly, then invokes the full map method.
    pub fn map_read_write(&self) -> std::result::Result<MappedByteBuffer, MemoryError> {
        self.map(libc::PROT_READ | libc::PROT_WRITE, 0, self.size)
    }
    /// Original mapReadOnly delegates with the constructor size and readonly view flag.
    pub fn map_read_only(&self) -> std::result::Result<MappedByteBuffer, MemoryError> {
        self.map(libc::PROT_READ, 0, self.size)
    }
    /// Full original mapping validation, including Java signed offset+length overflow.
    /// Each success constructs a new real DirectByteBuffer/MemoryRef over the same ashmem.
    pub fn map(
        &self,
        prot: i32,
        offset: i32,
        length: i32,
    ) -> std::result::Result<MappedByteBuffer, MemoryError> {
        self.check_open()?;
        Self::validate_prot(prot)?;
        if offset < 0 {
            return Err(argument("Offset must be >= 0").into());
        }
        if length <= 0 {
            return Err(argument("Length must be > 0").into());
        }
        if offset.wrapping_add(length) > self.size {
            return Err(argument("offset + length must not exceed getSize()").into());
        }
        let address = unsafe {
            os::mmap_descriptor(
                0,
                i64::from(length),
                prot,
                libc::MAP_SHARED,
                self.file_descriptor(),
                i64::from(offset),
            )
        }
        .map_err(MemoryError::Map)?;
        let unmapper = Box::new(Unmapper {
            address,
            size: length,
        });
        Ok(unsafe {
            MappedByteBuffer::from_shared_memory(
                address,
                length,
                Cleanup {
                    context: Box::into_raw(unmapper).cast(),
                    run: unmap,
                },
                self.fd.clone(),
                prot & libc::PROT_WRITE == 0,
                cleaner_failure,
            )
        })
    }
    /// Original PFD.dup of the same canonical descriptor, without checkOpen.
    pub fn get_fd_dup(&self) -> Result<Arc<ParcelFileDescriptor>> {
        unsafe { ParcelFileDescriptor::dup(self.file_descriptor()) }
    }
    /// Original FD invalidation before Cleaner.clean; existing mappings remain valid.
    pub fn close(&self) -> Result<()> {
        self.fd.descriptor.set_int(-1);
        self.fd.clean()
    }
    /// Original Parcelable.CONTENTS_FILE_DESCRIPTOR.
    pub fn describe_contents(&self) -> i32 {
        1
    }
    /// Same original raw-FD wire, no typed presence/header. flags is ignored in this method.
    pub fn write_to_parcel(
        &self,
        dest: Option<&mut Parcel<'_>>,
        _flags: i32,
    ) -> Result<()> {
        self.check_open()?;
        let dest = dest.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to invoke virtual method 'void android.os.Parcel.writeFileDescriptor(java.io.FileDescriptor)' on a null object reference".to_utf16_vec())))?;
        dest.with_borrowed(|parcel| unsafe {
            native_binder_death::proxy::write_raw_file_descriptor(parcel, self.file_descriptor())
        })
        .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Original CREATOR: readRawFileDescriptor first, then the same private constructor.
    pub fn create_from_parcel(
        source: Option<&mut Parcel<'_>>,
    ) -> Result<Arc<Self>> {
        use std::os::fd::OwnedFd;
        let source = source.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to invoke virtual method 'java.io.FileDescriptor android.os.Parcel.readRawFileDescriptor()' on a null object reference".to_utf16_vec())))?;
        let descriptor = source.read_raw_file_descriptor().map(|descriptor| {
            #[cfg(native_framework_libcore)]
            { descriptor.into_file_descriptor() }
            #[cfg(not(native_framework_libcore))]
            unsafe {
                let raw = descriptor.into_owned_reference();
                let descriptor = FileDescriptor::from_borrowed_raw(raw);
                native_core_oj::native_file_descriptor::native_file_descriptor_release_reference(raw);
                descriptor
            }
        });
        let raw = descriptor.as_ref().map_or(-1, FileDescriptor::get_int);
        let transfer = (raw >= 0).then(|| unsafe { OwnedFd::from_raw_fd(raw) });
        let result = Self::construct(descriptor)?;
        if let Some(transfer) = transfer {
            let _ = transfer.into_raw_fd();
        }
        Ok(result)
    }
    /// Original nullable-slot array allocation with its signed negative-size branch.
    pub fn new_array(size: i32) -> Result<Vec<Option<Arc<Self>>>> {
        if size < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &size.to_string().to_utf16_vec(),
            )));
        }
        let mut values = Vec::new();
        values
            .try_reserve_exact(size as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.resize_with(size as usize, || None);
        Ok(values)
    }
    /// Original instanceof DirectByteBuffer check, including null and real heap rejection.
    /// # Safety
    /// No access or duplicate/slice use races this explicit unmap; its invalidated aliases
    /// cannot be used afterward, as required by the original API.
    pub unsafe fn unmap(buffer: Option<ByteBufferView<'_>>) -> Result<()> {
        let Some(ByteBufferView::Direct(buffer)) = buffer else {
            return Err(argument("ByteBuffer wasn't created by #map(int, int, int); can't unmap"));
        };
        buffer
            .clean()
            .map_err(|original| CallbackFailure::from_uncaught(original))
    }
}
impl SharedMemoryFd {
    fn clean(&self) -> Result<()> {
        if !self.cleaned.swap(true, Ordering::SeqCst) {
            let temporary = FileDescriptor::new(self.closer_fd);
            let result = os::close_descriptor(Some(&temporary)).or_else(|error| {
                if error.errno().is_some() { Ok(()) } else { complete(error.into_original()) }
            });
            // Original Cleaner catches ANY Closer Throwable, prints Error with
            // that same cause, then Runtime.exit(1), rather than returning it.
            if let Err(error) = result {
                unsafe {
                    cleaner_outcome(error)?;
                }
            }
        }
        Ok(())
    }
}
impl Drop for SharedMemoryFd {
    fn drop(&mut self) {
        // Original Cleaner referent is mFileDescriptor, not SharedMemory. Mapped
        // ByteBuffers keep it alive. Explicit close already ran this same Closer.
        if let Err(error) = self.clean() {
            unsafe {
                crate::native_handler_runtime_owner::pend_callback_failure(error.into_owned_handle());
            }
        }
    }
}
struct Unmapper {
    address: i64,
    size: i32,
}
// API: M:android.os.SharedMemory#map(int,int,int), M:android.os.SharedMemory#unmap(java.nio.ByteBuffer)
unsafe extern "C" fn unmap(context: *mut c_void) -> Failure {
    let value = Box::from_raw(context.cast::<Unmapper>());
    let outcome = os::native_os_sdk_munmap(value.address, i64::from(value.size));
    if outcome.is_errno {
        drop_original(outcome.original);
        Failure::success()
    } else {
        match complete(outcome.original) {
            Ok(()) => Failure::success(),
            Err(error) => Failure {
                payload: Box::into_raw(Box::new(error)).cast(),
                destroy: Some(release_cleanup_failure),
                describe: Some(describe_cleanup_failure),
            },
        }
    }
}
unsafe fn cleaner_failure(
    failure: Failure,
    drop_context: bool,
) -> Option<native_thread_abi::UncaughtFailure> {
    let error = *Box::from_raw(failure.payload.cast::<CallbackFailure>());
    let outcome = cleaner_result(error);
    if drop_context {
        if let Some(original) = outcome {
            crate::native_handler_runtime_owner::pend_callback_failure(
                CallbackFailure::from_uncaught(original).into_owned_handle(),
            );
        }
        None
    } else {
        outcome
    }
}
unsafe fn cleaner_outcome(error: CallbackFailure) -> Result<()> {
    match cleaner_result(error) {
        Some(original) => Err(CallbackFailure::from_uncaught(original)),
        None => Ok(()),
    }
}
unsafe fn cleaner_result(error: CallbackFailure) -> Option<native_thread_abi::UncaughtFailure> {
    let cause = match error.uncaught() {
        Some(original) => native_throwable_print_abi::Cause {
            context: original.error.payload,
            release: original.error.destroy,
            describe: original.error.describe,
            print_stack: original.print_stack,
            readout: original.readout,
        },
        None => native_throwable_print_abi::Cause {
            context: Box::into_raw(Box::new(error)).cast(),
            release: Some(release_cleanup_failure),
            describe: Some(describe_cleanup_failure),
            print_stack: None,
            readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
        },
    };
    native_core_oj::native_sun_misc_cleaner::failed(cause)
}
// API: M:android.os.SharedMemory#close(), M:android.os.SharedMemory#unmap(java.nio.ByteBuffer)
unsafe extern "C" fn release_cleanup_failure(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<CallbackFailure>()));
}
// API: M:android.os.SharedMemory#close(), M:android.os.SharedMemory#unmap(java.nio.ByteBuffer)
unsafe extern "C" fn describe_cleanup_failure(
    context: *const c_void,
    output: *mut c_void,
    emit: native_throwable_text_abi::Text,
) {
    let message = (*context.cast::<CallbackFailure>()).to_string();
    emit(output, message.as_ptr(), message.len());
}
fn drop_original(mut failure: native_block_guard_abi::Failure) {
    if let Some(release) = failure.destroy.take() {
        unsafe {
            release(failure.payload);
        }
    }
}
fn complete(failure: native_block_guard_abi::Failure) -> Result<()> {
    if failure.payload.is_null() {
        return Ok(());
    }
    let readout = unsafe {
        failure
            .readout
            .cast::<native_throwable_print_abi::BorrowedException>()
            .as_ref()
            .copied()
    }
    .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    Err(unsafe {
        CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: to_thread_failure(failure),
            thread_death: readout.operations.thread_death,
            print_stack: None,
            readout,
        })
    })
}
fn to_thread_failure(failure: native_block_guard_abi::Failure) -> Failure {
    Failure {
        payload: failure.payload,
        destroy: failure.destroy,
        describe: failure.describe,
    }
}
fn errno_failure(error: native_errno_exception_message::ErrnoException) -> CallbackFailure {
    let cause = error.retained_cause();
    // Separate reference to the SAME ErrnoException leaf and original stack.
    // It is not an IOException before the caller's rethrowAsIOException catch.
    unsafe {
        CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: Failure {
                payload: cause.context,
                destroy: cause.release,
                describe: cause.describe,
            },
            thread_death: false,
            print_stack: cause.print_stack,
            readout: cause.readout,
        })
    }
}
fn argument(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}
fn state(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec()))
}

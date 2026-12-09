// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure selected `android.system.Os` calls into the original CoreLibart owner.
//! Descriptor references do not close files; only the explicit Os.close operation does.

use native_block_guard_abi as guard;
use std::{ffi::c_void, fmt, mem::MaybeUninit};

/// One original FileDescriptor reference, with producer-owned reference operations.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DescriptorReference {
    /// Opaque original object, not an operating-system descriptor number.
    pub object: *const c_void,
    /// Retains that same object.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases a reference without closing its descriptor.
    pub release: unsafe extern "C" fn(*const c_void),
}

/// The original fstat fields consumed by the selected readonly mapping.
#[repr(C)]
pub struct Stat {
    /// Original signed st_size, before the MemoryMappedFile constructor validates it.
    pub size: i64,
    /// Original st_mode.
    pub mode: u32,
    /// Original st_ino.
    pub inode: u64,
}

/// Stable operation completion retaining the producer's actual Throwable or policy object.
#[repr(C)]
pub struct Outcome {
    /// True only for an ErrnoException created by the original Os producer.
    pub is_errno: bool,
    /// Linux errno for that exception, otherwise zero.
    pub errno: i32,
    /// Null payload is success; failure transfers its original reference and operations.
    pub original: guard::Failure,
}

/// An owned reference to the original FileDescriptor, never a copied descriptor owner.
pub struct Descriptor(DescriptorReference);
// The original descriptor's fields and reference count are protected in its producer.
unsafe impl Send for Descriptor {}
unsafe impl Sync for Descriptor {}
impl Clone for Descriptor {
    fn clone(&self) -> Self {
        unsafe { (self.0.retain)(self.0.object) };
        Self(self.0)
    }
}
impl Drop for Descriptor {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.object) }; }
}

/// One owned original Os failure; classification is supplied by the producer, not its text.
pub struct Error {
    is_errno: bool,
    errno: i32,
    original: guard::Failure,
}
unsafe impl Send for Error {}
unsafe impl Sync for Error {}
impl Error {
    /// Only the original ErrnoException is caught by ZoneInfoDb.loadData.
    pub fn is_errno(&self) -> bool { self.is_errno }
    /// Source-reader IOException catch: errno is translated by the reader; an
    /// already-original IO failure is recognized only from its producer's readout.
    pub fn is_io(&self)->bool{
        if self.is_errno{return true;}
        let view=unsafe{self.original.readout.cast::<native_throwable_print_abi::BorrowedException>().as_ref()};
        // Same parent-catch rule as the existing canonical Throwable helper.
        use native_throwable_text_abi::CatchMembership::{IOException,EndOfFile};
        matches!(view.and_then(|view|unsafe{view.root()}).and_then(|root|unsafe{root.description.as_ref()})
            .and_then(|description|description.catch_membership()),Some(IOException|EndOfFile))
    }
    /// The producer's errno, absent for a policy, RuntimeException, Error or unknown failure.
    pub fn errno(&self) -> Option<i32> { self.is_errno.then_some(self.errno) }
    /// Transfers the same owned payload and borrowed readout, without constructing an error.
    pub fn into_original(mut self) -> guard::Failure {
        std::mem::replace(&mut self.original, guard::Failure::success())
    }
}
impl Drop for Error {
    fn drop(&mut self) {
        if !self.original.payload.is_null() {
            if let Some(destroy) = self.original.destroy {
                unsafe { destroy(self.original.payload) };
            }
        }
    }
}
// API: M:android.system.Os#open(String,int,int), M:android.system.Os#fstat(java.io.FileDescriptor), M:android.system.Os#close(java.io.FileDescriptor), M:android.system.Os#mmap(long,long,int,int,java.io.FileDescriptor,long), M:android.system.Os#munmap(long,long)
unsafe extern "C" fn receive_text(context: *mut c_void, bytes: *const u8, length: usize) {
    if length != 0 {
        let bytes = std::slice::from_raw_parts(bytes, length);
        (*context.cast::<String>()).push_str(std::str::from_utf8(bytes)
            .expect("producer Os diagnostic is UTF-8"));
    }
}
impl fmt::Display for Error {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut message = String::new();
        if let Some(describe) = self.original.describe {
            unsafe { describe(self.original.payload, (&mut message as *mut String).cast(), receive_text) };
        } else {
            message.push_str("Original Os failure readout unavailable");
        }
        output.write_str(&message)
    }
}
impl fmt::Debug for Error {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, output) }
}
impl std::error::Error for Error {}

fn completed(outcome: Outcome) -> Result<(), Error> {
    if outcome.original.payload.is_null() { Ok(()) }
    else { Err(Error { is_errno: outcome.is_errno, errno: outcome.errno, original: outcome.original }) }
}
fn object(descriptor: Option<&Descriptor>) -> *const c_void {
    descriptor.map_or(std::ptr::null(), |descriptor| descriptor.0.object)
}
extern "C" {
    fn native_os_sdk_open(path: *const u16, length: usize, flags: i32, mode: i32,
        output: *mut DescriptorReference) -> Outcome;
    fn native_os_sdk_fstat(descriptor: *const c_void, output: *mut Stat) -> Outcome;
    fn native_os_sdk_close(descriptor: *const c_void) -> Outcome;
    fn native_os_sdk_mmap(address: i64, byte_count: i64, protection: i32, flags: i32,
        descriptor: *const c_void, offset: i64, output: *mut i64) -> Outcome;
    fn native_os_sdk_munmap(address: i64, byte_count: i64) -> Outcome;
}

/// Os.open at the original call point; null and empty paths remain distinct.
/// This delivery implements the selected O_RDONLY/untagged descriptor path, not other flags.
pub fn open(path: Option<&[u16]>, flags: i32, mode: i32) -> Result<Descriptor, Error> {
    let (path, length) = path.map_or((std::ptr::null(), 0), |units| (units.as_ptr(), units.len()));
    let mut output = MaybeUninit::uninit();
    completed(unsafe { native_os_sdk_open(path, length, flags, mode, output.as_mut_ptr()) })?;
    Ok(Descriptor(unsafe { output.assume_init() }))
}
/// Original fstat policy and syscall on the same original descriptor object.
pub fn fstat(descriptor: Option<&Descriptor>) -> Result<Stat, Error> {
    let mut output = MaybeUninit::uninit();
    completed(unsafe { native_os_sdk_fstat(object(descriptor), output.as_mut_ptr()) })?;
    Ok(unsafe { output.assume_init() })
}
/// Explicit Os.close, distinct from releasing this object's references.
/// Only the selected privately opened, tag-zero descriptor has been admitted here.
pub fn close(descriptor: Option<&Descriptor>) -> Result<(), Error> {
    completed(unsafe { native_os_sdk_close(object(descriptor)) })
}
/// Original mmap64 address/size casts and MAP_FAILED completion; address zero is valid.
pub fn mmap(address: i64, byte_count: i64, protection: i32, flags: i32,
    descriptor: Option<&Descriptor>, offset: i64) -> Result<i64, Error> {
    let mut output = MaybeUninit::uninit();
    completed(unsafe { native_os_sdk_mmap(address, byte_count, protection, flags,
        object(descriptor), offset, output.as_mut_ptr()) })?;
    Ok(unsafe { output.assume_init() })
}
/// Original EINTR-retrying munmap; the caller owns the preceding closed-field update.
pub fn munmap(address: i64, byte_count: i64) -> Result<(), Error> {
    completed(unsafe { native_os_sdk_munmap(address, byte_count) })
}

/// Adopts only the original Os owner's completed operation, inside that producer.
/// # Safety
/// Outcome is issued by this same source owner and transfers its canonical owned failure.
pub unsafe fn source_completed(outcome: Outcome) -> Result<(), Error> { completed(outcome) }
impl Descriptor {
    /// Adopts the original Os.open descriptor reference, in the same producer.
    /// # Safety
    /// reference transfers one live, canonical descriptor reference and resident callbacks.
    pub unsafe fn from_source_reference(reference: DescriptorReference) -> Self { Self(reference) }
    /// Borrows this same original descriptor during a typed source-owner call.
    pub fn source_object(&self) -> *const c_void { self.0.object }
}

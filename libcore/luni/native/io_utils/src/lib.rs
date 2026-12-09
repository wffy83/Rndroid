// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IoUtils.FileReader and its required IoBridge / BlockGuardOs path. The Linux layer and
//! asynchronous-close monitor remain C++ owners. This is not std::fs::read_to_string semantics.
#![allow(missing_docs)]

#[cfg(not(native_core_libart_image))]
extern crate self as native_io_utils;

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
#[cfg(native_framework_libcore)]
use crate::native_io_utils_input_abi;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_block_guard_abi as guard;
use native_block_guard_os_abi as os;
#[cfg(native_framework_libcore)]
use super::native_block_guard_os::{
    close_file as os_close_file, exchange_owner_tag,
    fstat_file, open_path, read_raw, write_raw,
};
#[cfg(not(native_framework_libcore))]
use native_block_guard_os_abi::{
    native_block_guard_os_close_file as os_close_file,
    native_block_guard_os_fstat as fstat_file, native_block_guard_os_read as read_raw,
    native_block_guard_os_write as write_raw,
};
#[cfg(not(native_framework_libcore))]
use native_file_descriptor_abi as descriptor;
pub use native_io_utils_abi::View;
use std::ffi::c_void;
mod io_bridge;
#[cfg(native_framework_libcore)]
pub(crate) use io_bridge::{close_file, close_socket};
mod description;
#[cfg(native_framework_libcore)]
pub(crate) use description::{open_description, read_description, write_description};
mod exception;

extern "C" {
    fn native_string_decode_utf8(bytes: *const i8, length: i32, output: *mut u16) -> i32;
}

// Only the first three failures are IOException-compatible. In particular, policy failures and
// allocation/negative-capacity errors must not cause TimeZone's file-to-GMT fallback.
#[repr(i32)]
#[derive(Clone, Copy)]
enum Kind { NotFound = 1, Io = 2, Interrupted = 3, NegativeCapacity = 4, Allocation = 5, Policy = 6, NullPath = 7 }
#[repr(i32)]
#[derive(Clone, Copy)]
enum Operation { Open = 1, Fstat = 2, Read = 3, Allocate = 4 }
struct PolicyFailure(guard::Failure);
impl Drop for PolicyFailure {
    fn drop(&mut self) {
        if let Some(destroy) = self.0.destroy {
            unsafe { destroy(self.0.payload) }
        }
    }
}
struct Error {
    kind: Kind, operation: Operation, errno: i32, capacity: i32,
    path: Vec<u16>, policy: Option<PolicyFailure>,
    not_found_message: Vec<u16>,
    errno_cause: Option<native_errno_exception_message::ErrnoException>,
    exception: Option<exception::Captured>,
}
impl Error {
    fn new(kind: Kind, operation: Operation, errno: i32) -> Self {
        let errno_cause = matches!(kind, Kind::Io | Kind::NotFound).then(|| {
            let name = match operation {
                Operation::Open => "open", Operation::Fstat => "fstat", Operation::Read => "read",
                Operation::Allocate => unreachable!("allocation has no ErrnoException"),
            };
            native_errno_exception_message::ErrnoException::new(name, errno)
        });
        Self { kind, operation, errno, capacity: 0, path: Vec::new(), policy: None,
            not_found_message: Vec::new(), errno_cause, exception: None }
    }
}
fn os_result(result: os::Error, operation: Operation) -> Result<(), Error> {
    let kind = match result.kind {
        0 => return Ok(()),
        1 => Kind::Io,
        2 => Kind::Interrupted,
        3 => Kind::Allocation,
        4 => Kind::NullPath,
        5 => Kind::Policy,
        _ => unreachable!("BlockGuardOs ABI error kind"),
    };
    let mut error = Error::new(kind, operation, result.errno);
    if result.kind == 5 { error.policy = Some(PolicyFailure(result.policy)); }
    Err(error)
}

fn read_result(error:os::Error,read:i64)->native_io_utils_input_abi::ReadResult{
    use native_io_utils_input_abi::ReadResult;
    match error.kind {
        0 => ReadResult::value(if read == 0 { -1 } else { read as i32 }),
        1 if error.errno == libc::EAGAIN => ReadResult::value(0),
        1 => ReadResult { failure: exception::Captured::errno("read", error.errno).into_failure(),
            ..ReadResult::plain(1, error.errno) },
        2 => ReadResult { failure: exception::Captured::interrupted("read").into_failure(),
            ..ReadResult::plain(2, error.errno) },
        5 => ReadResult { kind: 3, count: 0, errno: 0, failure: error.policy },
        _ => unreachable!("Os.read selected outcomes"),
    }
}
fn write_loop(mut offset:i32,mut remaining:i32,
    mut write:impl FnMut(i32,i32)->Result<i64,os::Error>)->native_io_utils_output_abi::WriteResult{
    use native_io_utils_output_abi::WriteResult;
    while remaining>0{
        let written=match write(offset,remaining){Ok(written)=>written as i32,Err(error)=>return match error.kind{
            1=>WriteResult{failure:exception::Captured::errno("write",error.errno).into_failure(),
                ..WriteResult::plain(1,error.errno)},
            2=>WriteResult{failure:exception::Captured::interrupted("write").into_failure(),
                ..WriteResult::plain(2,error.errno)},
            5=>WriteResult{kind:3,errno:0,failure:error.policy},
            _=>unreachable!("Os.write selected outcomes"),
        }};
        // The original write-all loop retries zero and partial writes; every
        // iteration reenters the same actual policy before the next primitive.
        remaining-=written;offset+=written;
    }WriteResult::plain(0,0)
}

struct FileDescriptor {
    #[cfg(native_framework_libcore)]
    owned: Option<StreamDescriptor>,
    #[cfg(not(native_framework_libcore))]
    owned: *const c_void,
}

#[cfg(native_framework_libcore)]
use crate::native_file_descriptor::FileDescriptor as StreamDescriptor;

#[cfg(native_framework_libcore)]
pub(crate) fn open_stream_descriptor(path: &[u16], append: Option<bool>)
    -> Result<StreamDescriptor, *mut c_void> {
    open_mode(Some(path), append)
        .map(|mut descriptor| {
            // Transfer the existing descriptor before the provisional close guard retires.
            descriptor.owned.take().expect("live FileDescriptor")
        })
        .map_err(|error| open_failure(error, Some(path)))
}

#[cfg(native_framework_libcore)]
pub(crate) fn set_input_stream_owner(descriptor: &StreamDescriptor, identity: u32) -> i32 {
    set_typed_stream_owner(descriptor, identity, 5)
}

#[cfg(native_framework_libcore)]
pub(crate) fn set_output_stream_owner(descriptor: &StreamDescriptor, identity: u32) -> i32 {
    set_typed_stream_owner(descriptor, identity, 6)
}

#[cfg(native_framework_libcore)]
fn set_typed_stream_owner(descriptor: &StreamDescriptor, identity: u32, tag_type: u64) -> i32 {
    let previous = descriptor.owner_id();
    if previous != 0 {
        return 1;
    }
    let owner = (tag_type << 56) | u64::from(identity);
    descriptor.set_owner_id(owner);
    // The original fdsan exchange follows the separately synchronized field assignment.
    unsafe { exchange_owner_tag(descriptor.get_int(), previous, owner) };
    0
}
/// # Safety
/// fd borrows a live shared FileDescriptor. bytes is null or writable for length (<=i32::MAX).
/// The zero-count gate precedes Os/policy calls.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_io_bridge_read(fd: *const c_void, bytes: *mut u8,
    length: usize, offset: i32, count: i32) -> native_io_utils_input_abi::ReadResult {
    read_region(fd, bytes, length, offset, count)
}

/// # Safety
/// fd borrows the original descriptor. bytes is null or writable for length (<=i32::MAX).
pub(crate) unsafe fn read_region(fd: *const c_void, bytes: *mut u8,
    length: usize, offset: i32, count: i32) -> native_io_utils_input_abi::ReadResult {
    use native_io_utils_input_abi::ReadResult;
    if bytes.is_null() { return ReadResult::plain(4, 0); }
    if offset < 0 || count < 0 || offset as usize > length || count as usize > length - offset as usize {
        return ReadResult::plain(5, 0);
    }
    if count == 0 { return ReadResult::value(0); }
    let mut read = 0;
    let error = read_raw(fd, bytes.add(offset as usize), count as usize, &mut read);
    read_result(error,read)
}
/// # Safety
/// fd is a borrowed shared FileDescriptor; bytes is null or readable for length (<= i32::MAX).
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_io_bridge_write(fd: *const c_void, bytes: *const u8,
    length: usize, offset: i32, count: i32) -> native_io_utils_output_abi::WriteResult {
    write_region(fd, bytes, length, offset, count)
}

/// # Safety
/// fd is a borrowed shared FileDescriptor; bytes is null or readable for length (<= i32::MAX).
pub(crate) unsafe fn write_region(fd: *const c_void, bytes: *const u8,
    length: usize, offset: i32, count: i32) -> native_io_utils_output_abi::WriteResult {
    use native_io_utils_output_abi::WriteResult;
    if bytes.is_null() { return WriteResult::plain(4, 0); }
    if offset < 0 || count < 0 || offset as usize > length || count as usize > length - offset as usize {
        return WriteResult::plain(5, 0);
    }
    write_loop(offset,count,|offset,count|{
        let mut written=0;
        let error=write_raw(fd,bytes.add(offset as usize),count as usize,&mut written);
        if error.kind==0{Ok(written)}else{Err(error)}
    })
}
// Typed original array calls preserve the actual canonical thrown object. The
// legacy raw result ABI stays only for its existing private/language buffers.
#[cfg(target_os="android")]
fn array_bounds<'a>(bytes:Option<&'a crate::native_byte_array_storage::ByteArray>,offset:i32,count:i32)
    ->Result<&'a crate::native_byte_array_storage::ByteArray,native_handler_runtime::CallbackFailure>{
    let bytes=bytes.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
        &"Attempt to get length of null array".to_utf16_vec())))?;
    if(offset|count)<0||offset>bytes.len()-count{
        return Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(&format!(
            "length={}; regionStart={offset}; regionLength={count}",bytes.len()).to_utf16_vec())));
    }Ok(bytes)
}
#[cfg(target_os="android")]
fn original_failure(failure:guard::Failure)->native_handler_runtime::CallbackFailure{
    let readout=unsafe{failure.readout.cast::<native_throwable_print_abi::BorrowedException>().as_ref()}
        .copied().unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
    unsafe{native_handler_runtime::CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure{
        error:native_thread_abi::Failure{payload:failure.payload,destroy:failure.destroy,describe:failure.describe},
        thread_death:readout.operations.thread_death,print_stack:None,readout})}
}
#[cfg(target_os="android")]
fn typed_io_error(operation:&'static str,error:os::Error)->super::native_block_guard_os::DescriptorIoFailure{
    match super::native_block_guard_os::descriptor_io_result(operation,error){
        Err(error)=>error,Ok(())=>unreachable!("failed final primitive/policy has a nonzero original status"),
    }
}
#[cfg(target_os="android")]
fn rethrow_io(error:super::native_block_guard_os::DescriptorIoFailure)->native_handler_runtime::CallbackFailure{
    // Only the actual ErrnoException enters the original rethrowAsIOException;
    // policy, interrupted IO and constructor Errors retain their original roots.
    let failure=match error.rethrow_as_io(){Some(original)=>original,None=>return original_failure(error.into_original())};
    drop(error);original_failure(failure)
}
/// Original IoBridge.read: real array checks, zero gate, same Os call and Errno-only catch.
/// # Safety
/// Retain fd and meet the array/receiver Native IO serialization conditions.
#[cfg(target_os="android")]
pub unsafe fn read_array(fd:*const c_void,bytes:Option<&crate::native_byte_array_storage::ByteArray>,
    offset:i32,count:i32)->Result<i32,native_handler_runtime::CallbackFailure>{
    let bytes=array_bounds(bytes,offset,count)?;if count==0{return Ok(0)}
    match super::native_block_guard_os::read_array(fd,bytes,offset,count){
        Ok(read)=>Ok(if read==0{-1}else{read as i32}),
        Err(error)=>{
            let error=typed_io_error("read",error);
            if error.errno()==Some(libc::EAGAIN){drop(error);Ok(0)}else{Err(rethrow_io(error))}
        }
    }
}
/// Original write-all loop; each same Os write has its own policy then primitive loan.
/// # Safety
/// Same retained fd, actual array and Native alias/IO-completion contract as read_array.
#[cfg(target_os="android")]
pub unsafe fn write_array(fd:*const c_void,bytes:Option<&crate::native_byte_array_storage::ByteArray>,
    mut offset:i32,mut count:i32)->Result<(),native_handler_runtime::CallbackFailure>{
    let bytes=array_bounds(bytes,offset,count)?;
    while count>0{
        let written=match super::native_block_guard_os::write_array(fd,bytes,offset,count){
            Ok(written)=>written as i32,Err(error)=>return Err(rethrow_io(typed_io_error("write",error))),
        };
        count-=written;offset+=written;
    }Ok(())
}

impl FileDescriptor {
    fn new(value: i32) -> Self {
        #[cfg(native_framework_libcore)]
        { Self { owned: Some(StreamDescriptor::new(value)) } }
        #[cfg(not(native_framework_libcore))]
        { Self { owned: unsafe { descriptor::native_file_descriptor_create(value) } } }
    }

    fn raw(&self) -> *const c_void {
        #[cfg(native_framework_libcore)]
        { self.owned.as_ref().map_or(std::ptr::null(), StreamDescriptor::as_raw) }
        #[cfg(not(native_framework_libcore))]
        self.owned
    }

    fn get(&self) -> i32 {
        #[cfg(native_framework_libcore)]
        { self.owned.as_ref().expect("live FileDescriptor").get_int() }
        #[cfg(not(native_framework_libcore))]
        unsafe { descriptor::native_file_descriptor_get(self.owned) }
    }

    #[cfg(not(native_framework_libcore))]
    fn into_raw(mut self) -> *const c_void {
        std::mem::replace(&mut self.owned, std::ptr::null())
    }
}
impl Drop for FileDescriptor {
    fn drop(&mut self) {
        // IoUtils.closeQuietly(FileDescriptor) suppresses close IOException.
        #[cfg(native_framework_libcore)]
        if let Some(descriptor) = &self.owned {
            drop(io_bridge::close_released_file(descriptor.release()));
        }
        #[cfg(not(native_framework_libcore))]
        if !self.owned.is_null() {
            unsafe {
                drop(io_bridge::close_and_signal_raw(self.owned));
                descriptor::native_file_descriptor_release_reference(self.owned);
            }
        }
    }
}
/// # Safety
/// object is null or borrowed. identity is stable for the live FileInputStream owner; its
/// Java identityHashCode implementation is folded to a native caller-supplied 32-bit identity.
/// Returns 1 for the original already-owned error, 2 for null, 0 on success.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_io_utils_set_file_input_owner(object: *const c_void, identity: u32) -> i32 {
    set_stream_owner(object, identity, 5)
}
/// # Safety
/// Same descriptor/identity ownership contract as FileInputStream; original FOS fdsan type is 6.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_io_utils_set_file_output_owner(object: *const c_void, identity: u32) -> i32 {
    set_stream_owner(object, identity, 6)
}
#[cfg(not(native_framework_libcore))]
unsafe fn set_stream_owner(object: *const c_void, identity: u32, tag_type: u64) -> i32 {
    if object.is_null() { return 2; }
    let previous = descriptor::native_file_descriptor_owner(object);
    if previous != 0 { return 1; }
    let owner = (tag_type << 56) | u64::from(identity);
    descriptor::native_file_descriptor_set_owner(object, owner);
    os::native_block_guard_os_exchange_owner_tag(descriptor::native_file_descriptor_get(object), previous, owner);
    0
}

/// Original IoUtils.acquireRawFd. Releases the same pair before clearing its fdsan tag.
#[cfg(native_framework_libcore)]
pub fn acquire_raw_fd(descriptor: &StreamDescriptor) -> i32 {
    let old = descriptor.release();
    if old.descriptor != -1 && old.owner != 0 {
        unsafe { exchange_owner_tag(old.descriptor, old.owner, 0) };
    }
    old.descriptor
}

/// Original IoUtils.setBlocking, preserving its two fcntl operations and IOException catch.
#[cfg(native_framework_libcore)]
pub fn set_blocking_descriptor(descriptor: &StreamDescriptor, blocking: bool)
    -> Result<(), native_block_guard_abi::Failure> {
    use super::native_block_guard_os::{fcntl_int_descriptor, DescriptorIoFailure};
    fn original(error: DescriptorIoFailure) -> native_block_guard_abi::Failure {
        error.rethrow_as_io().unwrap_or_else(|| error.into_original())
    }
    let object = descriptor.as_raw();
    let mut flags = unsafe { fcntl_int_descriptor(object, libc::F_GETFL, 0) }.map_err(original)?;
    if blocking { flags &= !libc::O_NONBLOCK; } else { flags |= libc::O_NONBLOCK; }
    unsafe { fcntl_int_descriptor(object, libc::F_SETFL, flags) }.map_err(original)?;
    Ok(())
}

/// Original IoUtils.setFdOwner for a ParcelFileDescriptor's canonical Core descriptor.
#[cfg(native_framework_libcore)]
pub fn set_parcel_file_descriptor_owner(descriptor: &StreamDescriptor, identity: u32)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    if set_typed_stream_owner(descriptor, identity, 8) == 0 {
        Ok(())
    } else {
        Err(native_throwable_sdk::illegal_state_message(Some(
            &"Attempted to take ownership of already-owned FileDescriptor".to_utf16_vec())))
    }
}

/// Original IoUtils.closeQuietly(FileDescriptor), suppressing only IOException.
#[cfg(native_framework_libcore)]
pub fn close_quietly_descriptor(descriptor: &StreamDescriptor)
    -> Option<native_block_guard_abi::Failure> {
    quiet_descriptor_close_result(io_bridge::close_socket(descriptor))
}

#[cfg(target_os = "android")]
fn quiet_descriptor_close_result(result: os::Error) -> Option<native_block_guard_abi::Failure> {
    match result.kind {
        0 => None,
        1 => {
            // Produce the original ErrnoException/IOException at IoBridge's
            // close failure, then honor the original IOException-only catch.
            let ignored = exception::Captured::errno("close", result.errno).into_failure();
            if let Some(destroy) = ignored.destroy { unsafe { destroy(ignored.payload); } }
            None
        },
        5 => Some(result.policy),
        _ => unreachable!("original closeAndSignalBlockedThreads socket completion"),
    }
}

/// A real FD already removed from its canonical fields by IoBridge.release$,
/// whose close was stopped by the original unchecked policy before Linux.close.
/// This is exclusive resource ownership, not a second live descriptor value.
/// fd / member / released native fd and exact fdsan owner / final owner retirement.
#[cfg(target_os = "android")]
pub struct DeferredDescriptorClose {
    fd: Option<std::os::fd::OwnedFd>,
    owner: u64,
}
#[cfg(target_os = "android")]
impl Drop for DeferredDescriptorClose {
    fn drop(&mut self) {
        use std::os::fd::IntoRawFd;
        if let Some(fd) = self.fd.take() {
            // Same mature Linux close/fdsan operation, without re-running a
            // caller's failing policy or retrying close after EINTR. Any close
            // errno is ignored as in the original IoUtils.closeQuietly catch.
            unsafe { os_close_file(fd.into_raw_fd(), self.owner); }
        }
    }
}

/// PFD's same closeQuietly / IoBridge release$ -> signal -> socket-close path,
/// returning ownership of an fd that a policy failure would otherwise orphan.
/// The PFD keeps that close duty until its final legitimate holder retires;
/// its explicit close failure, field commits and observable fd stay unchanged.
/// # Safety
/// The caller holds the close duty for the canonical descriptor.
#[cfg(native_framework_libcore)]
pub unsafe fn close_quietly_descriptor_with_retirement(descriptor: &StreamDescriptor)
    -> (Option<native_block_guard_abi::Failure>, Option<DeferredDescriptorClose>) {
    use std::os::fd::FromRawFd;
    let old = descriptor.release();
    let result = io_bridge::close_released_socket(old);
    // A policy failure stops close before Linux consumes the fd. Errno, including
    // EINTR, already attempted the consuming close and cannot recreate a close duty.
    let deferred = (result.kind == 5).then(|| DeferredDescriptorClose {
        fd: Some(unsafe { std::os::fd::OwnedFd::from_raw_fd(old.descriptor) }),
        owner: old.owner,
    });
    (quiet_descriptor_close_result(result), deferred)
}

/// Final PFD retirement after its original finalize/diagnostic attempt.
/// # Safety
/// The PFD's last legitimate holder has retired. Only the original fdsan owner
/// can retire this descriptor, and no outside owner may replace its fields.
#[cfg(native_framework_libcore)]
pub unsafe fn retire_parcel_file_descriptor(descriptor: &StreamDescriptor, identity: u32) {
    let expected = (8u64 << 56) | u64::from(identity);
    if descriptor.owner_id() == expected {
        io_bridge::retire_released_file(descriptor.release());
    }
}
fn fstat(fd: &FileDescriptor) -> Result<os::Stat, Error> {
    let mut stat = os::Stat { size: 0, mode: 0, inode: 0,
        mtime_seconds: 0, mtime_nanoseconds: 0 };
    os_result(unsafe { fstat_file(fd.get(), &mut stat) }, Operation::Fstat)?;
    Ok(stat)
}
// libc exposes mode_t constants as u16 on Android x86, u32 on the other build targets.
#[allow(clippy::unnecessary_cast)]
fn open_fd(path: Option<&[u16]>, output: Option<bool>) -> Result<FileDescriptor, Error> {
    let mut fd = -1;
    #[cfg(native_framework_libcore)]
    let opened = open_path(path, output, &mut fd);
    #[cfg(not(native_framework_libcore))]
    let opened = unsafe {
        let (pointer, length) = path.map_or((std::ptr::null(), 0), |p| (p.as_ptr(), p.len()));
        match output {
            None => os::native_block_guard_os_open_readonly(pointer, length, &mut fd),
            Some(append) => os::native_block_guard_os_open_output(pointer, length, append, &mut fd),
        }
    };
    os_result(opened, Operation::Open)
        .map_err(|mut error| {
            if matches!(error.kind, Kind::Io) { error.kind = Kind::NotFound; }
            error
        })?;
    let fd = FileDescriptor::new(fd);
    match fstat(&fd) {
        Ok(stat) if stat.mode & libc::S_IFMT as u32 == libc::S_IFDIR as u32 =>
            Err(Error::new(Kind::NotFound, Operation::Open, libc::EISDIR)),
        Ok(_) => Ok(fd),
        Err(mut error) => {
            // IoBridge wraps only ErrnoException, not an arbitrary policy exception.
            if matches!(error.kind, Kind::Io) { error.kind = Kind::NotFound; }
            Err(error)
        }
    }
}
fn open(path: Option<&[u16]>) -> Result<FileDescriptor, Error> {
    open_mode(path, None)
}
fn open_mode(path: Option<&[u16]>, output: Option<bool>) -> Result<FileDescriptor, Error> {
    open_fd(path, output).map_err(|mut error| {
        // open_fd's descriptor has already left scope, preserving IoBridge's ignored close
        // before ErrnoException.getMessage and FileNotFoundException construction.
        if matches!(error.kind, Kind::NotFound) {
            let operation = match error.operation {
                Operation::Open => "open", Operation::Fstat => "fstat",
                _ => unreachable!("IoBridge.open error origin"),
            };
            error.not_found_message.extend_from_slice(path.unwrap_or_default());
            error.not_found_message.extend(": ".encode_utf16());
            error.not_found_message.extend(native_errno_exception_message::message(operation, error.errno).encode_utf16());
            error.exception = Some(exception::Captured::new(
                native_throwable_text_abi::Description::utf16("java.io.FileNotFoundException",
                    Some(&error.not_found_message)), Vec::new(), error.errno_cause.as_ref()));
        }
        error
    })
}
/// # Safety
/// result borrows an IoUtils outcome; the returned metadata remains owned by that result.
#[no_mangle]
pub unsafe extern "C" fn native_io_utils_exception_readout(result: *const c_void) -> *const c_void {
    exception_readout(result)
}

/// # Safety
/// The caller retains the original IoUtils result through use of its readout.
pub(crate) unsafe fn exception_readout(result: *const c_void) -> *const c_void {
    match &*result.cast::<Outcome>() {
        Err(error) => error.exception.as_ref().map_or(std::ptr::null(), exception::Captured::readout),
        Ok(_) => std::ptr::null(),
    }
}
/// # Safety
/// result is the live owned error from IoBridge.open; this readout does not consume it.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_io_bridge_open_error_text(result: *const c_void)
    -> native_throwable_text_abi::TextResult {
    open_error_text(result)
}

/// # Safety
/// result is the live owned error from IoBridge.open; this readout does not consume it.
pub(crate) unsafe fn open_error_text(result: *const c_void) -> native_throwable_text_abi::TextResult {
    use native_throwable_text_abi as text;
    match &*result.cast::<Outcome>() {
        Err(error) if matches!(error.kind, Kind::NotFound) => {
            let class = "java.io.FileNotFoundException";
            text::native_throwable_text_utf16(class.as_ptr(), class.len(),
                error.not_found_message.as_ptr(), error.not_found_message.len(), true)
        }
        _ => text::TextResult::failed(1),
    }
}
/// Original shared IoBridge.open readonly branch, also used internally by FileReader.
/// # Safety
/// path is null or readable UTF-16; output is writable. Success transfers one descriptor
/// reference (caller must close/release); failure transfers the existing IoUtils error result.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_io_bridge_open_readonly(path: *const u16, length: usize,
    output: *mut *const c_void) -> *mut c_void {
    open_descriptor(path, length, None, output)
}
/// # Safety
/// Same result/descriptor ownership contract as open_readonly, with original FOS open flags.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_io_bridge_open_output(path: *const u16, length: usize,
    append: bool, output: *mut *const c_void) -> *mut c_void {
    open_descriptor(path, length, Some(append), output)
}
#[cfg(not(native_framework_libcore))]
unsafe fn open_descriptor(path: *const u16, length: usize, mode: Option<bool>,
    output: *mut *const c_void) -> *mut c_void {
    *output = std::ptr::null();
    let path = if path.is_null() { None } else { Some(std::slice::from_raw_parts(path, length)) };
    match open_mode(path, mode) {
        Ok(fd) => { *output = fd.into_raw(); std::ptr::null_mut() },
        Err(error) => open_failure(error, path),
    }
}

fn open_failure(mut error: Error, path: Option<&[u16]>) -> *mut c_void {
    error.path = path.unwrap_or_default().to_vec();
    let result: Outcome = Err(error);
    Box::into_raw(Box::new(result)).cast()
}

fn buffer(capacity: i32) -> Result<Vec<u8>, Error> {
    let mut error = Error::new(Kind::NegativeCapacity, Operation::Allocate, 0);
    error.capacity = capacity;
    if capacity < 0 { return Err(error); }
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(capacity as usize).is_err() {
        error.kind = Kind::Allocation;
        return Err(error);
    }
    bytes.resize(capacity as usize, 0);
    Ok(bytes)
}
fn read_file(path: Option<&[u16]>) -> Result<Vec<u8>, Error> {
    let fd = open(path)?;
    // A second fstat is intentional: IoBridge's directory test and FileReader's length query
    // are separate original operations and separately observable disk-policy callbacks.
    let mut capacity = fstat(&fd)?.size as i32;
    let unknown_length = capacity == 0;
    if unknown_length { capacity = 8192; }
    let mut bytes = buffer(capacity)?;
    let mut count = 0;
    loop {
        let mut read = 0;
        os_result(unsafe { read_raw(fd.raw(), bytes.as_mut_ptr().add(count),
            bytes.len() - count, &mut read) }, Operation::Read)?;
        if read == 0 { break; }
        count += read as usize;
        if count == bytes.len() {
            if !unknown_length { break; } // Do not observe growth beyond the initial known size.
            capacity = capacity.wrapping_mul(2);
            let mut next = buffer(capacity)?;
            next[..count].copy_from_slice(&bytes);
            bytes = next;
        }
    }
    bytes.truncate(count);
    Ok(bytes) // descriptor is signaled/closed before the caller receives the bytes
}

type Outcome = Result<Vec<u16>, Error>;

fn read_string(path: Option<&[u16]>) -> Outcome {
    let result = (|| {
        let bytes = read_file(path)?; // readFully's finally closes before String decoding.
        let mut text = Vec::new();
        if text.try_reserve_exact(bytes.len()).is_err() {
            let mut error = Error::new(Kind::Allocation, Operation::Allocate, 0);
            error.capacity = bytes.len() as i32;
            return Err(error);
        }
        text.resize(bytes.len(), 0);
        // FileReader capacities are non-negative Java ints; output cannot exceed input length.
        let count = unsafe { native_string_decode_utf8(bytes.as_ptr().cast(),
            bytes.len() as i32, text.as_mut_ptr()) };
        text.truncate(count as usize);
        Ok(text)
    })();
    result.map_err(|mut error| { error.path = path.unwrap_or_default().to_vec(); error })
}
/// IoUtils.readFileAsString UTF-8 path, with original StringFactory replacement semantics.
/// # Safety
/// Non-null path is readable for length UTF-16 units. Release the result once.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_io_utils_read_file_utf16(path: *const u16, length: usize) -> *mut c_void {
    let path = (!path.is_null()).then(|| std::slice::from_raw_parts(path, length));
    Box::into_raw(Box::new(read_string(path))).cast()
}

/// Keeps the original error and the storage borrowed by the TimeZone ABI's error view.
#[cfg(native_framework_libcore)]
pub(crate) struct FileStringError {
    error: Box<Error>,
    view: View,
}

#[cfg(native_framework_libcore)]
impl FileStringError {
    pub(crate) fn is_io_error(&self) -> bool {
        matches!(self.error.kind, Kind::NotFound | Kind::Io | Kind::Interrupted)
    }

    pub(crate) fn view(&self) -> &View { &self.view }
}

#[cfg(native_framework_libcore)]
pub(crate) fn read_file_string(path: &[u16]) -> Result<Vec<u16>, FileStringError> {
    read_string(Some(path)).map_err(|error| {
        let error = Box::new(error);
        let view = result_view(Err(&error));
        FileStringError { error, view }
    })
}

/// # Safety
/// Result is a live acquired handle; output is writable View storage.
#[no_mangle]
pub unsafe extern "C" fn native_io_utils_view(result: *const c_void, output: *mut View) {
    *output = view_result(result);
}

/// # Safety
/// The original IoUtils result outlives the view and its borrowed pointers.
pub(crate) unsafe fn view_result(result: *const c_void) -> View {
    result_view((&*result.cast::<Outcome>()).as_deref())
}

fn result_view(result: Result<&[u16], &Error>) -> View {
    let mut view = View { kind: 0, operation: 0, errno: 0, capacity: 0,
        bytes: std::ptr::null(), length: 0, path: std::ptr::null(), path_length: 0,
        policy: std::ptr::null(), utf16: std::ptr::null(), utf16_length: 0 };
    match result {
        Ok(text) => { view.utf16 = text.as_ptr(); view.utf16_length = text.len(); }
        Err(error) => {
            view.kind = error.kind as i32; view.operation = error.operation as i32;
            view.errno = error.errno; view.capacity = error.capacity;
            view.path = error.path.as_ptr(); view.path_length = error.path.len();
            view.policy = error.policy.as_ref().map_or(std::ptr::null(), |failure| &failure.0);
        }
    }
    view
}
/// # Safety
/// Result owns one unreleased IoBridge outcome or file string.
#[no_mangle]
pub unsafe extern "C" fn native_io_utils_release(result: *mut c_void) {
    release_result(result);
}

/// # Safety
/// The caller transfers its one unreleased IoUtils result.
pub(crate) unsafe fn release_result(result: *mut c_void) {
    drop(Box::from_raw(result.cast::<Outcome>()));
}

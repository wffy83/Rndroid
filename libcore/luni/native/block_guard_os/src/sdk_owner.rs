// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected Os API implementations in the original CoreLibart BlockGuardOs owner.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
#[cfg(native_framework_libcore)]
use crate::native_file_descriptor_abi;
use native_block_guard_abi as guard;
use native_errno_exception_message::ErrnoException;
use native_file_descriptor_abi as descriptor;
use native_os_sdk::{DescriptorReference, Outcome, Stat};
use native_throwable_print_abi::{BorrowedException, LocalExceptionReadout, leaf};
use native_throwable_text_abi::Description;
use native_throwable_reference_sdk as reference;
use std::ffi::c_void;

enum Cause { Errno(ErrnoException), Interrupted(Interrupted), Diagnostic(&'static str) }
struct Interrupted { root: *mut c_void, readout: BorrowedException, message: String }
impl Interrupted {
    fn new(operation: &'static str) -> Self {
        extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
        let trace = unsafe { native_stack_trace_capture() };
        let message = format!("{operation} interrupted");
        let root = unsafe { leaf::native_throwable_leaf_create(
            Description::utf8("java.io.InterruptedIOException", Some(&message))
                .with_catch_membership(native_throwable_text_abi::CatchMembership::IOException), trace) };
        assert!(!root.is_null(), "original interrupted-I/O Throwable");
        let readout = BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
            describe: Some(leaf::native_throwable_leaf_describe_utf8),
            print_stack: Some(leaf::native_throwable_leaf_print),
            leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None,
            get_cause: None, unknown_host: false, dead_system: false, thread_death: false,
            runtime_exception: false, java_error: false,
        } };
        Self { root, readout, message }
    }
}
impl Drop for Interrupted {
    fn drop(&mut self) { unsafe { leaf::native_throwable_leaf_release(self.root); } }
}
struct Captured { cause: Cause, readout: BorrowedException }

// These callbacks accompany an operation's owned failure, not independent private APIs.
// API: M:android.system.Os#open(String,int,int), M:android.system.Os#fstat(java.io.FileDescriptor), M:android.system.Os#close(java.io.FileDescriptor), M:android.system.Os#mmap(long,long,int,int,java.io.FileDescriptor,long), M:android.system.Os#munmap(long,long)
unsafe extern "C" fn release_failure(payload: *mut c_void) {
    drop(Box::from_raw(payload.cast::<Captured>()));
}
// API: M:android.system.Os#open(String,int,int), M:android.system.Os#fstat(java.io.FileDescriptor), M:android.system.Os#close(java.io.FileDescriptor), M:android.system.Os#mmap(long,long,int,int,java.io.FileDescriptor,long), M:android.system.Os#munmap(long,long)
unsafe extern "C" fn describe_failure(payload: *const c_void, context: *mut c_void, text: guard::Text) {
    let captured = &*payload.cast::<Captured>();
    let message = match &captured.cause {
        Cause::Errno(error) => error.to_string(),
        Cause::Interrupted(error) => format!("java.io.InterruptedIOException: {}", error.message),
        Cause::Diagnostic(message) => (*message).to_owned(),
    };
    text(context, message.as_ptr(), message.len());
}
fn success() -> Outcome {
    Outcome { is_errno: false, errno: 0, original: guard::Failure::success() }
}
fn captured(cause: Cause, is_errno: bool, errno: i32) -> Outcome {
    let readout = match &cause {
        Cause::Errno(error) => error.with_readout(|readout| readout),
        Cause::Interrupted(error) => error.readout,
        Cause::Diagnostic(_) => BorrowedException::UNAVAILABLE,
    };
    let runtime_exception = if readout.context.is_null() { 0 }
        else if readout.operations.runtime_exception { 1 } else { 2 };
    let payload = Box::into_raw(Box::new(Captured { cause, readout }));
    Outcome { is_errno, errno, original: guard::Failure {
        payload: payload.cast(), destroy: Some(release_failure), describe: Some(describe_failure),
        runtime_exception, readout: unsafe { (&(*payload).readout as *const BorrowedException).cast() },
    } }
}
fn errno(operation: &'static str, value: i32) -> Outcome {
    captured(Cause::Errno(ErrnoException::new(operation, value)), true, value)
}

/// Actual Os.read/write failure and Java catch membership, with one owned
/// producer payload. Classification is supplied at the syscall failure site;
/// callers must not classify ThreadPolicy from errno or its diagnostic text.
pub struct DescriptorIoFailure { outcome: Outcome, interrupted: bool }
/// Same original Os.mmap operation with its producer-owned ErrnoException.
/// SharedMemory's exact Errno catch retains/rethrows that same cause, never a
/// category inferred from a message or generic transport status.
/// # Safety
/// Canonical borrowed descriptor and original map arguments on its actual caller.
pub unsafe fn mmap_descriptor(address:i64,byte_count:i64,protection:i32,flags:i32,
    object:*const c_void,offset:i64)->Result<i64,DescriptorIoFailure>{
    let mut mapped=0;
    let outcome=native_os_sdk_mmap(address,byte_count,protection,flags,object,offset,&mut mapped);
    if outcome.original.payload.is_null(){Ok(mapped)}
    else{Err(DescriptorIoFailure{outcome,interrupted:false})}
}
// The original guard ABI explicitly permits concurrent readout/final release.
// Captured errno/interrupted Throwable fields are immutable shared leaves.
unsafe impl Send for DescriptorIoFailure {}
unsafe impl Sync for DescriptorIoFailure {}
impl DescriptorIoFailure {
    /// Original ErrnoException errno only, not a policy or asynchronous close.
    pub fn errno(&self) -> Option<i32> {
        self.outcome.is_errno.then_some(self.outcome.errno)
    }
    /// Membership in the original InterruptedIOException catch.
    pub fn is_interrupted(&self) -> bool { self.interrupted }
    /// Original rethrowAsIOException on this error's same ErrnoException cause.
    /// A policy, Error or interrupted-I/O failure does not enter that catch.
    pub fn rethrow_as_io(&self) -> Option<guard::Failure> {
        if !self.outcome.is_errno { return None; }
        match unsafe { &(*self.outcome.original.payload.cast::<Captured>()).cause } {
            Cause::Errno(error) => Some(error.rethrow_as_io()),
            _ => None,
        }
    }
    /// Transfers the same error/Throwable lease without recapture or text loss.
    pub fn into_original(self) -> guard::Failure {
        let this = std::mem::ManuallyDrop::new(self);
        unsafe { std::ptr::read(&this.outcome.original) }
    }
}
impl Drop for DescriptorIoFailure {
    fn drop(&mut self) {
        let failure = &self.outcome.original;
        if let Some(destroy) = failure.destroy { unsafe { destroy(failure.payload); } }
    }
}
impl std::fmt::Display for DescriptorIoFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // API: M:android.system.Os#read(java.io.FileDescriptor,byte[],int,int), M:android.system.Os#write(java.io.FileDescriptor,byte[],int,int)
        unsafe extern "C" fn append(context: *mut c_void, bytes: *const u8, length: usize) {
            if length != 0 { (*context.cast::<Vec<u8>>()).extend_from_slice(
                std::slice::from_raw_parts(bytes, length)); }
        }
        let failure = &self.outcome.original;
        let Some(describe) = failure.describe else {
            return output.write_str("Original Os failure has no diagnostic readout");
        };
        let mut bytes = Vec::new();
        unsafe { describe(failure.payload, (&mut bytes as *mut Vec<u8>).cast(), append); }
        output.write_str(std::str::from_utf8(&bytes).expect("Os producer UTF-8 diagnostic"))
    }
}
impl std::fmt::Debug for DescriptorIoFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::error::Error for DescriptorIoFailure {}
/// Completes the same original Os read/write failure after its primitive loan ends.
pub fn descriptor_io_result(operation: &'static str, result: super::Error)
    -> Result<(), DescriptorIoFailure> {
    if result.kind == 0 { return Ok(()); }
    let interrupted = result.kind == 2;
    let outcome = if interrupted {
        captured(Cause::Interrupted(Interrupted::new(operation)), false, 0)
    } else { failed(operation, result) };
    Err(DescriptorIoFailure { outcome, interrupted })
}

/// Same original Libcore.os.read: one operation, including true zero-byte EOF.
/// # Safety
/// object is the retained original FileDescriptor. No reference ownership
/// transfers; the original BlockGuard policy precedes Linux's dereference.
pub unsafe fn read_descriptor(object: *const c_void, bytes: &mut [u8])
    -> Result<usize, DescriptorIoFailure> {
    let mut count = 0;
    descriptor_io_result("read", super::read_raw(object,
        bytes.as_mut_ptr(), bytes.len(), &mut count))?;
    Ok(count as usize)
}
/// Same original Libcore.os.write, NOT IoBridge's write-all loop.
/// # Safety
/// object is retained through the operation and bytes borrow the same array.
pub unsafe fn write_descriptor(object: *const c_void, bytes: &[u8])
    -> Result<usize, DescriptorIoFailure> {
    let mut count = 0;
    descriptor_io_result("write", super::write_raw(object,
        bytes.as_ptr(), bytes.len(), &mut count))?;
    Ok(count as usize)
}
fn original(result: Result<reference::Throwable, reference::Failure>) -> Outcome {
    let original = match result { Ok(error) => error.into_original(), Err(error) => error.into_original() };
    Outcome { is_errno: false, errno: 0, original }
}
fn diagnostic(message: &'static str) -> Outcome { captured(Cause::Diagnostic(message), false, 0) }
fn failed(operation: &'static str, failure: super::Error) -> Outcome {
    match failure.kind {
        0 => success(),
        1 => errno(operation, failure.errno),
        3 => original(reference::out_of_memory()),
        4 => original(reference::null_pointer()),
        5 => Outcome { is_errno: false, errno: 0, original: failure.policy },
        _ => diagnostic("Native selected Os operation returned an unimplemented completion"),
    }
}

// The object reference callbacks are only companions of Os.open's returned FileDescriptor.
// API: M:android.system.Os#open(String,int,int)
unsafe extern "C" fn retain_descriptor(object: *const c_void) { descriptor::native_file_descriptor_retain(object); }
// API: M:android.system.Os#open(String,int,int)
unsafe extern "C" fn release_descriptor(object: *const c_void) { descriptor::native_file_descriptor_release_reference(object); }

/// Original readonly open policies, path conversion, Linux call and tag-zero FileDescriptor.
/// # Safety
/// Path is null or a borrowed UTF-16 span; output is writable, read only on success.
// API: M:android.system.Os#open(String,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_os_sdk_open(path: *const u16, length: usize, flags: i32,
    mode: i32, output: *mut DescriptorReference) -> Outcome {
    let mut value = -1;
    let result = failed("open", super::open_file_mode(path, length, flags, mode, &mut value));
    if !result.original.payload.is_null() { return result; }
    #[cfg(native_framework_libcore)]
    let object = crate::native_file_descriptor::FileDescriptor::new(value).into_owned_raw();
    #[cfg(not(native_framework_libcore))]
    let object = descriptor::native_file_descriptor_create(value);
    output.write(DescriptorReference { object,
        retain: retain_descriptor, release: release_descriptor });
    result
}

/// Original read policy and fstat on the still-live original descriptor.
/// # Safety
/// A non-null object is a borrowed original FD reference; output is writable on success.
// API: M:android.system.Os#fstat(java.io.FileDescriptor)
#[no_mangle]
pub unsafe extern "C" fn native_os_sdk_fstat(object: *const c_void, output: *mut Stat) -> Outcome {
    // fstat's onReadFromDisk precedes Linux's dereference, including a null descriptor.
    if let Err(error) = super::read_policy() { return failed("fstat", error); }
    let mut stat = super::Stat { size: 0, mode: 0, inode: 0,
        mtime_seconds: 0, mtime_nanoseconds: 0 };
    // Original jniGetFDFromFileDescriptor(null) returns -1. Linux.fstat then
    // produces EBADF, which PFD.getStatSize catches; it does not throw NPE.
    let fd = if object.is_null() { -1 } else { descriptor::native_file_descriptor_get(object) };
    let value = super::native_libcore_io_fstat(fd, &mut stat);
    if value != 0 { return errno("fstat", value); }
    output.write(Stat { size: stat.size, mode: stat.mode, inode: stat.inode });
    success()
}

fn copy_outcome<T>(value: T, outcome: Outcome, interrupted: bool)
    -> Result<T, DescriptorIoFailure> {
    if outcome.original.payload.is_null() { Ok(value) }
    else { Err(DescriptorIoFailure { outcome, interrupted }) }
}

/// Original fstat with its same policy/Throwable, for a same-platform Rust caller.
/// # Safety
/// object is a borrowed original FileDescriptor retained through this call.
pub unsafe fn copy_fstat(object: *const c_void) -> Result<Stat, DescriptorIoFailure> {
    let mut output = std::mem::MaybeUninit::uninit();
    copy_outcome((), native_os_sdk_fstat(object, output.as_mut_ptr()), false)?;
    Ok(output.assume_init())
}

/// Original BlockGuardOs fchmod: write policy before ForwardingOs/Linux.
/// The same borrowed FD is retained by the caller across policy and syscall.
/// # Safety
/// object is null or a borrowed original FileDescriptor through return.
pub unsafe fn fchmod_descriptor(object: *const c_void, mode: i32) -> Result<(), DescriptorIoFailure> {
    if let Err(error) = super::policy(super::thread_operation(guard::Operation::Write)) {
        return copy_outcome((), failed("fchmod", error), false);
    }
    if object.is_null() { return copy_outcome((), original(reference::null_pointer()), false); }
    let error = super::native_libcore_io_fchmod(object, mode);
    copy_outcome((), if error == 0 { success() } else { errno("fchmod", error) }, false)
}

/// Original BlockGuardOs.fsync, including the write policy and Linux EINTR retry.
/// # Safety
/// The caller retains the original FileDescriptor across this call.
pub unsafe fn fsync_descriptor(object: *const c_void) -> Result<(), DescriptorIoFailure> {
    if let Err(error) = super::policy(super::thread_operation(guard::Operation::Write)) {
        return copy_outcome((), failed("fsync", error), false);
    }
    let fd = if object.is_null() { -1 } else { descriptor::native_file_descriptor_get(object) };
    loop {
        if libc::fsync(fd) == 0 { return Ok(()); }
        let error = *libc::__errno();
        if error != libc::EINTR { return copy_outcome((), errno("fsync", error), false); }
    }
}

/// Original BlockGuardOs fchown, with the same policy, nullable FD and errno
/// producer as its original Linux JNI call. Caller retains the canonical FD.
/// # Safety
/// object is null or a borrowed original FileDescriptor through return.
pub unsafe fn fchown_descriptor(object: *const c_void, uid: i32, gid: i32)
    -> Result<(), DescriptorIoFailure> {
    if let Err(error) = super::policy(super::thread_operation(guard::Operation::Write)) {
        return copy_outcome((), failed("fchown", error), false);
    }
    if object.is_null() { return copy_outcome((), original(reference::null_pointer()), false); }
    let error = super::native_libcore_io_fchown(object, uid, gid);
    copy_outcome((), if error == 0 { success() } else { errno("fchown", error) }, false)
}

/// Original ForwardingOs/Linux fcntlInt, including EINTR retry in the mature
/// Linux language implementation, not a new FD/policy authority.
/// # Safety
/// object is null or a borrowed original FileDescriptor through return.
pub unsafe fn fcntl_int_descriptor(object: *const c_void, command: i32, argument: i32)
    -> Result<i32, DescriptorIoFailure> {
    let mut error = 0;
    let value = super::native_libcore_io_fcntl_int(object, command, argument, &mut error);
    copy_outcome(value, if value == -1 { errno("fcntl", error) } else { success() }, false)
}

/// Original sendfile null-offset branch: write policy precedes out-FD then in-FD lookup.
/// # Safety
/// Descriptor objects are borrowed original references retained through this call.
pub unsafe fn copy_sendfile(output_fd: *const c_void, input_fd: *const c_void,
    count: i64) -> Result<i64, DescriptorIoFailure> {
    if let Err(error) = super::policy(super::thread_operation(
        guard::Operation::Write)) { return copy_outcome(0, failed("sendfile", error), false); }
    if output_fd.is_null() || input_fd.is_null() {
        return copy_outcome(0, original(reference::null_pointer()), false);
    }
    let mut error = 0;
    let count = super::native_libcore_io_sendfile(output_fd, input_fd, count, &mut error);
    if count < 0 { return copy_outcome(0, errno("sendfile", error), false); }
    Ok(count)
}

/// Original splice null-offset branch: write policy, read policy, then both Linux monitors.
/// # Safety
/// Descriptor objects are borrowed original references retained through this call.
pub unsafe fn copy_splice(input_fd: *const c_void, output_fd: *const c_void,
    count: i64, flags: i32) -> Result<i64, DescriptorIoFailure> {
    if let Err(error) = super::policy(super::thread_operation(
        guard::Operation::Write)) { return copy_outcome(0, failed("splice", error), false); }
    if let Err(error) = super::read_policy() { return copy_outcome(0, failed("splice", error), false); }
    if input_fd.is_null() || output_fd.is_null() {
        return copy_outcome(0, original(reference::null_pointer()), false);
    }
    let mut error = 0;
    let mut interrupted = false;
    let count = super::native_libcore_io_splice(input_fd, output_fd, count, flags,
        &mut error, &mut interrupted);
    if interrupted {
        return copy_outcome(0, captured(Cause::Interrupted(Interrupted::new("splice")), false, 0), true);
    }
    if count < 0 { return copy_outcome(0, errno("splice", error), false); }
    Ok(count)
}

unsafe fn close_original(object: *const c_void, invalidate: impl FnOnce() -> descriptor::Released)
    -> Outcome {
    if object.is_null() { return close_null_receiver(); }
    let value = descriptor::native_file_descriptor_get(object);
    if super::native_libcore_io_socket_domain_raw(value) == 0 {
        let mut linger = false;
        if super::native_libcore_io_socket_linger_raw(value, &mut linger) == 0 && linger {
            if let Err(error) = super::policy(super::thread_operation(
                guard::Operation::Network)) { return failed("close", error); }
        }
    }
    let released = invalidate();
    // This peer is only fdsan-close; close_file would repeat the probe after invalidation.
    let value = super::native_libcore_io_close_socket(released.descriptor, released.owner);
    if value != 0 { errno("close", value) } else { success() }
}

fn close_null_receiver() -> Outcome {
    // BlockGuardOs.close dereferences isSocket$ BEFORE forwarding to Linux.close.
    // This is neither Linux's "null fd" nor a message-less explicit throw.
    original(reference::null_pointer_message(Some(
        &"Attempt to invoke virtual method 'boolean java.io.FileDescriptor.isSocket$()' on a null object reference"
            .encode_utf16().collect::<Vec<_>>())))
}

/// Original general Os.close: socket/linger policy precedes Linux's actual fd
/// invalidation, owner is retained, and close/fdsan is never retried on EINTR.
#[cfg(native_framework_libcore)]
pub fn close_descriptor(object: Option<&crate::native_file_descriptor::FileDescriptor>)
    -> Result<(), DescriptorIoFailure> {
    let outcome = match object {
        None => close_null_receiver(),
        Some(object) => unsafe { close_original(object.as_raw(), || object.invalidate_for_close()) },
    };
    copy_outcome((), outcome, false)
}

/// Same original close loop for the API's existing private tag-zero descriptor.
/// # Safety
/// Object is null or this API's privately opened tag-zero FD. Such an object
/// has owner=0; its existing release$ adapter therefore preserves that value.
// API: M:android.system.Os#close(java.io.FileDescriptor)
#[no_mangle]
pub unsafe extern "C" fn native_os_sdk_close(object: *const c_void) -> Outcome {
    close_original(object, || {
        #[cfg(native_framework_libcore)]
        { crate::native_file_descriptor::release_raw(object) }
        #[cfg(not(native_framework_libcore))]
        {
            let mut released = descriptor::Released { descriptor: -1, owner: 0 };
            descriptor::native_file_descriptor_take(object, &mut released);
            released
        }
    })
}

/// Original Linux mmap64 casts and MAP_FAILED failure; a successful zero address is preserved.
/// # Safety
/// FD is null or a borrowed original object; output is writable on success.
// API: M:android.system.Os#mmap(long,long,int,int,java.io.FileDescriptor,long)
#[no_mangle]
pub unsafe extern "C" fn native_os_sdk_mmap(address: i64, byte_count: i64, protection: i32,
    flags: i32, object: *const c_void, offset: i64, output: *mut i64) -> Outcome {
    if object.is_null() { return original(reference::null_pointer()); }
    let mapped = libc::mmap64(address as usize as *mut c_void, byte_count as libc::size_t,
        protection, flags, descriptor::native_file_descriptor_get(object), offset as libc::off64_t);
    if mapped == libc::MAP_FAILED { return errno("mmap", *libc::__errno()); }
    output.write(mapped as usize as i64);
    success()
}

/// Original TEMP_FAILURE_RETRY munmap, with no caller-side size or address validation.
/// # Safety
/// The address/count identify the original mapping at its explicit close point.
// API: M:android.system.Os#munmap(long,long)
#[no_mangle]
pub unsafe extern "C" fn native_os_sdk_munmap(address: i64, byte_count: i64) -> Outcome {
    loop {
        if libc::munmap(address as usize as *mut c_void, byte_count as libc::size_t) != -1 {
            return success();
        }
        let value = *libc::__errno();
        if value != libc::EINTR { return errno("munmap", value); }
    }
}

// Original CoreLibart file operations, supplied as checked Rust function items
// to the I18n ReaderSupplier consumer. No source callbacks are globally registered.
/// Original access for the I18n private ReaderSupplier.
// API: M:android.system.Os#access(String,int)
pub fn source_access(path:&[u16], mode:i32)->Result<(),native_os_sdk::Error>{
    let error=unsafe{super::access_raw(path.as_ptr(),path.len(),mode)};
    unsafe{native_os_sdk::source_completed(if error.kind==0{success()}else{failed("access",error)})}
}
/// Original stat for the I18n private ReaderSupplier.
// API: M:android.system.Os#stat(String)
pub fn source_stat(path:&[u16])->Result<Stat,native_os_sdk::Error>{
    let mut stat=super::Stat{size:0,mode:0,inode:0,mtime_seconds:0,mtime_nanoseconds:0};
    let error=unsafe{super::stat_raw(path.as_ptr(),path.len(),&mut stat)};
    unsafe{native_os_sdk::source_completed(if error.kind==0{success()}else{failed("stat",error)})}?;
    Ok(Stat{size:stat.size,mode:stat.mode,inode:stat.inode})
}
/// Original open, retaining the canonical descriptor inside CoreLibart.
// API: M:android.system.Os#open(String,int,int)
pub fn source_open(path:&[u16])->Result<native_os_sdk::Descriptor,native_os_sdk::Error>{
    let mut reference=std::mem::MaybeUninit::uninit();
    unsafe{native_os_sdk::source_completed(native_os_sdk_open(path.as_ptr(),path.len(),0,0,reference.as_mut_ptr()))?;
        Ok(native_os_sdk::Descriptor::from_source_reference(reference.assume_init()))}
}
/// Original read, including errno/interrupted IO and distinct policy/Error failures.
// API: M:android.system.Os#read(java.io.FileDescriptor,byte[],int,int)
pub fn source_read(fd:&native_os_sdk::Descriptor,bytes:&mut [u8])->Result<usize,(bool,native_os_sdk::Error)>{
    match unsafe{read_descriptor(fd.source_object(),bytes)}{
        Ok(count)=>Ok(count),Err(error)=>{
            let is_io=error.errno().is_some()||error.is_interrupted();
            let outcome=Outcome{is_errno:error.errno().is_some(),errno:error.errno().unwrap_or(0),original:error.into_original()};
            let error=unsafe{native_os_sdk::source_completed(outcome)}.unwrap_err();
            Err((is_io||error.is_io(),error))
        }
    }
}
/// Original close; releasing the wrapper's reference does not close a second time.
// API: M:android.system.Os#close(java.io.FileDescriptor)
pub fn source_close(fd:&native_os_sdk::Descriptor)->Result<(),native_os_sdk::Error>{
    unsafe{native_os_sdk::source_completed(native_os_sdk_close(fd.source_object()))}
}

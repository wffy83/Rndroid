// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Libcore.os socket operations over the original shared FileDescriptor object.
//! NetlinkMonitor uses BlockGuardOs read/connect/close; NetworkInterface uses rawOs socket/ioctl.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
use crate::native_core_oj::native_core_libart::{
    native_block_guard_os as os, native_io_utils,
};
use crate::native_file_descriptor::FileDescriptor;
use native_block_guard_abi as guard;
use native_errno_exception_message::ErrnoException;
use native_throwable_print_abi::{BorrowedException, Cause, LocalExceptionReadout, leaf};
use native_throwable_text_abi::{CatchMembership, Description};
use std::{error::Error, ffi::c_void, fmt, ptr::NonNull, sync::Arc};

/// Original `getifaddrs` grouping's fields reached by `NetworkInterface.getByName`.
pub(crate) struct NetworkInterfaceSnapshot {
    /// Index resolved after the original getifaddrs snapshot.
    pub(crate) index: i32,
    /// Last nonzero AF_PACKET address, or none when the interface has no hardware address.
    pub(crate) hardware: Option<Vec<u8>>,
}

/// Query a fresh getifaddrs snapshot, using Java UTF-16 equality, followed by
/// if_nametoindex for a surviving match.
pub(crate) fn find_interface(name: &[u16]) -> Result<Option<NetworkInterfaceSnapshot>, OsError> {
    os::find_interface(name)
        .map(|snapshot| {
            snapshot.map(|snapshot| NetworkInterfaceSnapshot {
                index: snapshot.index,
                hardware: (snapshot.hardware_length != 0)
                    .then(|| snapshot.hardware[..snapshot.hardware_length as usize].to_vec()),
            })
        })
        .map_err(|error| OsError::from_os_error("getifaddrs", error))
}

extern "C" { fn native_stack_trace_capture() -> *mut c_void; }

// The two Linux retry exceptions are created at the original Os failure boundary, retaining
// their producer stack and class for the later Netlink/FdEventsReader catch/log overload.
/// Owned original Linux retry exception; construction and readout stay with the Os owner.
pub struct RetryException { root: NonNull<c_void>, class: &'static str, message: &'static str }
unsafe impl Send for RetryException {}
unsafe impl Sync for RetryException {}
impl RetryException {
    fn new(class: &'static str, message: &'static str) -> Self {
        let trace = unsafe { native_stack_trace_capture() };
        // The two private call sites are Linux's InterruptedIOException and
        // SocketException producers. Both declare IOException as their original
        // parent; this is a producer fact, never classification from message text.
        let root = unsafe { leaf::native_throwable_leaf_create(
            Description::utf8(class, Some(message))
                .with_catch_membership(CatchMembership::IOException), trace) };
        Self { root: NonNull::new(root).expect("Throwable leaf creation"), class, message }
    }
    fn with_readout<R>(&self, consume: impl FnOnce(BorrowedException) -> R) -> R {
        consume(BorrowedException { context: self.root.as_ptr(), operations: LocalExceptionReadout { print_no_args: None,
            describe: Some(leaf::native_throwable_leaf_describe_utf8),
            print_stack: Some(leaf::native_throwable_leaf_print),
            leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None,
            get_cause: None, unknown_host: false, dead_system: false,
            runtime_exception: false, java_error: false, thread_death: false,
        } })
    }
    fn retained_cause(&self) -> Cause {
        unsafe { leaf::native_throwable_leaf_retain(self.root.as_ptr()); }
        self.with_readout(|readout| Cause { context: self.root.as_ptr(),
            release: Some(leaf::native_throwable_leaf_release),
            describe: Some(leaf::native_throwable_leaf_describe_utf8),
            print_stack: Some(leaf::native_throwable_leaf_print), readout })
    }
}
impl Drop for RetryException {
    fn drop(&mut self) { unsafe { leaf::native_throwable_leaf_release(self.root.as_ptr()); } }
}

/// Original ThreadPolicy exception lease transferred across the BlockGuardOs ABI.
pub struct PolicyFailure(guard::Failure);
// The producer ABI explicitly permits concurrent diagnostic reads and final release.
unsafe impl Send for PolicyFailure {}
unsafe impl Sync for PolicyFailure {}
impl Drop for PolicyFailure {
    fn drop(&mut self) {
        if let Some(destroy) = self.0.destroy { unsafe { destroy(self.0.payload); } }
    }
}

/// Original Os error classes. ErrnoExceptions retain their creation-site Throwable lease.
pub enum OsError {
    /// Original android.system.ErrnoException.
    Errno(ErrnoException),
    /// IO_FAILURE_RETRY noticed the asynchronous close on read.
    InterruptedRead(RetryException),
    /// NET_FAILURE_RETRY noticed the asynchronous close on bind/connect.
    SocketClosed(RetryException),
    /// Original BlockGuard ThreadPolicy failure, never classified as an errno.
    Policy(Arc<PolicyFailure>),
}
impl OsError {
    fn from_os_error(operation: &'static str, result: native_block_guard_os_abi::Error) -> Self {
        match result.kind {
            1 => Self::Errno(ErrnoException::new(operation, result.errno)),
            2 => Self::InterruptedRead(RetryException::new(
                "java.io.InterruptedIOException", "read interrupted")),
            5 => Self::Policy(Arc::new(PolicyFailure(result.policy))),
            6 => Self::SocketClosed(RetryException::new(
                "java.net.SocketException", "Socket closed")),
            _ => unreachable!("unexpected BlockGuardOs socket result"),
        }
    }
    /// Original Linux errno, only when the actual producer returned ErrnoException.
    pub fn errno(&self) -> Option<i32> {
        match self { Self::Errno(value) => Some(value.errno()), _ => None }
    }
    /// Whether the original producer proves membership in Java catch(Exception).
    /// An unclassified policy failure is not a caught exception merely because it has text.
    pub fn is_exception(&self) -> bool {
        match self {
            Self::Errno(_) | Self::InterruptedRead(_) | Self::SocketClosed(_) => true,
            Self::Policy(value) => {
                if value.0.readout.is_null() { return value.0.runtime_exception == 1; }
                let readout = unsafe { &*value.0.readout.cast::<BorrowedException>() };
                !readout.operations.java_error && !readout.operations.thread_death
                    && (value.0.runtime_exception == 1 || readout.operations.runtime_exception)
            },
        }
    }
    /// Invokes the retained producer's actual Throwable readout synchronously, if available.
    pub fn with_readout<R>(&self, consume: impl FnOnce(BorrowedException) -> R) -> Option<R> {
        match self {
            Self::Errno(value) => Some(value.with_readout(consume)),
            Self::InterruptedRead(value) | Self::SocketClosed(value) =>
                Some(value.with_readout(consume)),
            Self::Policy(value) if !value.0.readout.is_null() => {
                let readout = unsafe { *value.0.readout.cast::<BorrowedException>() };
                Some(consume(readout))
            },
            _ => None,
        }
    }
    /// Synchronously borrows the same original cause for Log.wtf; no second exception is made.
    pub fn with_cause<R>(&self, consume: impl FnOnce(Cause) -> R) -> Option<R> {
        match self {
            Self::Errno(value) => Some(consume(value.retained_cause())),
            Self::InterruptedRead(value) | Self::SocketClosed(value) =>
                Some(consume(value.retained_cause())),
            Self::Policy(value) if !value.0.readout.is_null() => {
                let readout = unsafe { *value.0.readout.cast::<BorrowedException>() };
                unsafe extern "C" fn release(pointer: *mut c_void) {
                    drop(Arc::from_raw(pointer.cast::<PolicyFailure>()));
                }
                unsafe extern "C" fn describe(pointer: *const c_void, output: *mut c_void,
                    emit: native_throwable_text_abi::Text) {
                    let failure = &(*pointer.cast::<PolicyFailure>()).0;
                    let original = *failure.readout.cast::<BorrowedException>();
                    if let Some(describe) = original.operations.describe {
                        describe(original.context, output, emit);
                    }
                }
                unsafe extern "C" fn print(pointer: *const c_void,
                    target: *const native_throwable_print_abi::PrintStreamOrWriter)
                    -> native_throwable_print_abi::CallResult {
                    let failure = &(*pointer.cast::<PolicyFailure>()).0;
                    let original = *failure.readout.cast::<BorrowedException>();
                    match original.operations.print_stack {
                        Some(print) => print(original.context, target),
                        None => native_throwable_print_abi::CallResult::FormatCode(
                            native_throwable_print_abi::FormatCode::UnsupportedReadout),
                    }
                }
                // A cause can outlive this logging call (RuntimeInit may retain the wrapper).
                // Retain the producer lease, and invoke diagnostics on the original readout
                // context rather than the unrelated ownership payload.
                Some(consume(Cause {
                    context: Arc::into_raw(Arc::clone(value)).cast_mut().cast(),
                    release: Some(release),
                    describe: readout.operations.describe.map(|_| describe as _),
                    print_stack: readout.operations.print_stack.map(|_| print as _), readout,
                }))
            },
            _ => None,
        }
    }
}
impl fmt::Display for OsError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Errno(value) => value.fmt(out),
            Self::InterruptedRead(value) | Self::SocketClosed(value) =>
                write!(out, "{}: {}", value.class, value.message),
            Self::Policy(value) => {
                let mut bytes = Vec::<u8>::new();
                unsafe extern "C" fn collect(context: *mut c_void, ptr: *const u8, len: usize) {
                    (*context.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(ptr, len));
                }
                if let Some(describe) = value.0.describe {
                    unsafe { describe(value.0.payload, (&mut bytes as *mut Vec<u8>).cast(), collect); }
                }
                out.write_str(&String::from_utf8_lossy(&bytes))
            },
        }
    }
}
impl fmt::Debug for OsError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl Error for OsError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self { Self::Errno(value) => Some(value), _ => None }
    }
}

struct SocketOwner(FileDescriptor);
impl Drop for SocketOwner {
    fn drop(&mut self) {
        // Normally closed on FdEventsReader.stop or NetworkInterface's finally. The last
        // reference still releases an orphaned descriptor on an aborted constructor path.
        let result = native_io_utils::close_socket(&self.0);
        if result.kind == 5 { drop(PolicyFailure(result.policy)); }
    }
}

/// One original FileDescriptor identity with IoUtils/IoBridge close ownership.
#[derive(Clone)]
pub struct SocketDescriptor(Arc<SocketOwner>);
impl SocketDescriptor {
    /// Calls Libcore.rawOs.socket, then wraps the returned integer in its sole FileDescriptor.
    pub fn socket_raw(domain: i32, kind: i32, protocol: i32) -> Result<Self, OsError> {
        let fd = os::socket_raw(domain, kind, protocol)
            .map_err(|error| OsError::from_os_error("socket", error))?;
        Ok(Self(Arc::new(SocketOwner(FileDescriptor::new(fd)))))
    }
    /// Same immutable FileDescriptor object, borrowed only during the call.
    fn object(&self) -> &FileDescriptor { &self.0.0 }
    /// Current descriptor integer for MessageQueue's fd registration.
    pub fn raw_fd(&self) -> i32 { self.object().get_int() }
    /// BlockGuardOs.read followed by Linux IO_FAILURE_RETRY over this FileDescriptor.
    pub fn read(&self, bytes: &mut [u8]) -> Result<usize, OsError> {
        os::read_slice(self.object(), bytes)
            .map_err(|error| OsError::from_os_error("read", error))
    }
    /// Original Os.setsockoptInt; no extra policy or local socket cache.
    pub fn setsockopt_int(&self, level: i32, option: i32, value: i32) -> Result<(), OsError> {
        os::setsockopt_int(self.object(), level, option, value)
            .map_err(|error| OsError::from_os_error("setsockopt", error))
    }
    /// Original NetlinkSocketAddress(pid=0, groups) via Linux NET_FAILURE_RETRY.
    pub fn bind_netlink(&self, groups: u32) -> Result<(), OsError> {
        os::bind_netlink(self.object(), groups)
            .map_err(|error| OsError::from_os_error("bind", error))
    }
    /// BlockGuardOs.connect's SO_PROTOCOL probe/onNetwork, then Linux NET_FAILURE_RETRY.
    pub fn connect_netlink_kernel(&self) -> Result<(), OsError> {
        os::connect_netlink(self.object())
            .map_err(|error| OsError::from_os_error("connect", error))
    }
    /// RawOs.ioctlMTU uses original ifreq truncation in Linux; no BlockGuard callback.
    pub(crate) fn ioctl_mtu(&self, name: &[u16]) -> Result<i32, OsError> {
        // The original ScopedUtfChars spelling is copied into ifreq before the syscall.
        os::ioctl_mtu(self.object(), name)
            .map_err(|error| OsError::from_os_error("ioctl", error))
    }
    /// IoUtils.closeQuietly: IOException/errno is ignored, original unchecked policy escapes.
    pub fn close_quietly(&self) -> Result<(), OsError> {
        let result = native_io_utils::close_socket(self.object());
        match result.kind {
            0 | 1 => Ok(()),
            _ => Err(OsError::from_os_error("close", result)),
        }
    }
}

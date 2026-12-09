// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/ParcelFileDescriptor.java
//   Copyright (C) 2006 The Android Open Source Project

//! android.os.ParcelFileDescriptor.java. Descriptor ownership, policy, Binder
//! transport and Looper polling stay in their original Core and native owners.

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
#[cfg(native_framework_libcore)]
use crate::native_system;
#[cfg(not(native_framework_libcore))]
use native_system_sdk as native_system;

#[cfg(native_core_libart_image)]
use crate::native_vm_runtime;
#[cfg(all(target_os = "android", not(native_core_libart_image)))]
use native_framework::native_vm_runtime;
#[cfg(not(target_os = "android"))]
use native_vm_runtime_compat_client as native_vm_runtime;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_parcel_file_descriptor;
#[cfg(not(native_framework_libcore))]
extern crate native_handler_runtime_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_log_wtf;

#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
use native_block_guard_abi as guard;
use native_core_libart::native_close_guard as close_guard;
use native_core_libart::{native_block_guard_os as os, native_io_utils as io};
#[cfg(native_framework_libcore)]
use crate::native_file_descriptor::FileDescriptor;
#[cfg(not(native_framework_libcore))]
use native_framework::native_file_descriptor::FileDescriptor;
use native_handler_runtime::CallbackFailure;
#[cfg(not(native_framework_libcore))]
use crate::native_file_utils_modes as native_file_utils;
use native_throwable_print_abi::BorrowedException;
use native_core_oj::native_file_path_owner::{FilePath, OperationError, QueryError};
use std::os::fd::{AsRawFd, IntoRawFd, OwnedFd};
use std::{ffi::c_void, sync::{Arc, Mutex,
    atomic::{AtomicBool, Ordering}}};
mod auto_close_input;
pub use auto_close_input::AutoCloseInputStream;
mod auto_close_output;
pub use auto_close_output::AutoCloseOutputStream;
mod listener;
pub use listener::{OnCloseListener, LocalOnCloseListener, local_on_close_listener};

/// Original deprecated world-readable creation permission.
pub const MODE_WORLD_READABLE: i32 = 0x00000001;
/// Original deprecated world-writable creation permission.
pub const MODE_WORLD_WRITEABLE: i32 = 0x00000002;
/// Original read-only access mode.
pub const MODE_READ_ONLY: i32 = 0x10000000;
/// Original write-only access mode.
pub const MODE_WRITE_ONLY: i32 = 0x20000000;
/// Original read/write access mode.
pub const MODE_READ_WRITE: i32 = 0x30000000;
/// Original create-if-missing flag.
pub const MODE_CREATE: i32 = 0x08000000;
/// Original truncate-on-open flag.
pub const MODE_TRUNCATE: i32 = 0x04000000;
/// Original append-on-write flag.
pub const MODE_APPEND: i32 = 0x02000000;

const MAX_STATUS: usize = 1024;
const STATUS_DEAD: i32 = -2;
const STATUS_SILENCE: i32 = -1;
const STATUS_OK: i32 = 0;
const STATUS_ERROR: i32 = 1;
const STATUS_DETACHED: i32 = 2;
// FileDescriptorDetachedException's serialVersionUID serves only Java object
// serialization, which is not a Native transport. Its actual IO classification,
// default message and distinct detached-error declaration are retained below.
const STATUS_LEAKED: i32 = 3;
extern "C" {
    // Original Parcel readRawFileDescriptor/writeFileDescriptor JNI receivers;
    // the read transfers one CoreOj FileDescriptor reference, not an OwnedFd.
    fn native_framework_parcel_read_raw_file_descriptor(parcel: *const c_void) -> *const c_void;
    fn native_string_decode_utf8(bytes: *const i8, length: i32, output: *mut u16) -> i32;
}

// Transfer exactly the canonical descriptor reference returned by the native Parcel.
unsafe fn adopt_descriptor(raw: *const c_void) -> Option<FileDescriptor> {
    if raw.is_null() { return None; }
    #[cfg(native_framework_libcore)]
    { Some(unsafe { FileDescriptor::from_owned_raw(raw) }) }
    #[cfg(not(native_framework_libcore))]
    {
        let descriptor = unsafe { FileDescriptor::from_borrowed_raw(raw) };
        unsafe { native_core_oj::native_file_descriptor::native_file_descriptor_release_reference(raw) };
        Some(descriptor)
    }
}

/// Original Status value. message / member / decoded peer message / last status holder.
struct Status { _status: i32, _message: Option<Vec<u16>> }
impl Status {
    #[allow(dead_code)] // Original private diagnostic member; no current caller.
    fn to_string_utf16(&self) -> Vec<u16> {
        let mut value = format!("{{{}: ", self._status).to_utf16_vec();
        value.extend_from_slice(self._message.as_deref().unwrap_or(&[110, 117, 108, 108]));
        value.push(125);
        value
    }
    fn as_io_exception(&self) -> Option<CallbackFailure> {
        let message = match self._status {
            STATUS_OK => return None,
            STATUS_DEAD => "Remote side is dead".to_utf16_vec(),
            STATUS_ERROR => {
                let mut message = "Remote error: ".to_utf16_vec();
                message.extend_from_slice(self._message.as_deref().unwrap_or(&[110, 117, 108, 108]));
                message
            },
            STATUS_LEAKED => "Remote side was leaked".to_utf16_vec(),
            STATUS_DETACHED => return Some(unsafe {
                native_core_oj::native_throwable_sdk::constructor_failure(
                    native_core_oj::native_throwable_sdk_owner::io_subclass_message(
                        "android.os.ParcelFileDescriptor$FileDescriptorDetachedException",
                        Some(&"Remote side is detached".to_utf16_vec())))
            }),
            status => format!("Unknown status: {status}").to_utf16_vec(),
        };
        Some(native_throwable_sdk::io_message(Some(&message)))
    }
}
struct Fields {
    comm_fd: Option<FileDescriptor>,
    status_buffer: Option<Vec<u8>>,
    status: Option<Arc<Status>>,
    deferred_primary: Option<io::DeferredDescriptorClose>,
    deferred_comm: Option<io::DeferredDescriptorClose>,
}

/// Original subclass releaseResources override, owned by that same subclass.
/// Its implementation retains its actual provider/resources, without a strong
/// back-reference to the PFD. Idempotence remains the override's responsibility.
pub trait ReleaseResources: Send + Sync {
    /// Executes this same subclass's original resource-release override.
    fn release_resources(&self) -> Result<(), CallbackFailure>;
}
impl<F> ReleaseResources for F where F: Fn() -> Result<(), CallbackFailure> + Send + Sync {
    fn release_resources(&self) -> Result<(), CallbackFailure> { self() }
}

/// The original PFD, including its delegating constructor.
///
/// descriptor / member / canonical Core descriptor, no dup / explicit close or detach.
/// fields.comm_fd / member / reliable status endpoint / write status finally, then close.
/// wrapped / member / exact wrapped PFD, no copied descriptor / last wrapper hold.
/// fields.status_buffer / member / original lazy shared scratch / PFD retirement.
/// fields.status / member / cached peer status and message / replacement or retirement.
/// guard / member / shared Core CloseGuard allocation record / close or retirement.
/// resources / member / actual subclass override and resources / last subclass hold.
/// fields.deferred_primary / member / unclosed primary duty returned after canonical release / final PFD retirement.
/// fields.deferred_comm / member / unclosed comm duty returned after canonical release / final PFD retirement.
///
/// Java FinalizerDaemon scheduling is replaced by final legitimate Rust hold
/// retirement on that holder's releasing thread. Explicit APIs stay on their
/// caller; OnCloseListener stays on its original Handler's Looper.
/// A wrapper keeps its wrapped PFD alive; a borrowed canonical descriptor alone
/// does not retain the PFD, matching Android's removed FD parent-reference model.
/// Explicit close/detach remain separate operations and close aliases immediately.
/// Newly created private FDs stay in OwnedFd guards until accepted by that same
/// owner. Failed construction retires these otherwise unexposed resources;
/// Java's delayed finalization or orphaned raw-FD cleanup is not reproduced.
/// No operation closes a caller's borrowed FD on a successful dup or getter.
/// An explicit close failure keeps its original commits/error and never adds a
/// finally close of the data FD. At final PFD retirement only, remaining owned
/// canonical/deferred FDs close without a second policy or business callback.
/// Thus a failed reporter/comm/policy cannot permanently orphan the OS fd. A
/// reporter failure that prevented LEAKED from being sent now gives the peer
/// actual EOF/DEAD at retirement, rather than an indefinitely open orphan.
pub struct ParcelFileDescriptor {
    descriptor: Option<FileDescriptor>,
    fields: Mutex<Fields>,
    wrapped: Option<Arc<Self>>,
    resources: Option<Arc<dyn ReleaseResources>>,
    // Issued once for the actual fdsan owner. Keep the issued value if safe
    // Rust Arc::try_unwrap later moves this resource owner to another address.
    owner_identity: u32,
    closed: AtomicBool,
    guard: close_guard::CloseGuard,
}
impl ParcelFileDescriptor {
    /// Original target-SDK conditional flags use Android's same shared metadata.
    fn if_at_least_q(value: i32) -> i32 {
        if native_vm_runtime::target_sdk_version() >= 29 { value } else { 0 }
    }
    fn dup_command() -> i32 {
        if native_vm_runtime::target_sdk_version() >= 29 {
            libc::F_DUPFD_CLOEXEC
        } else { libc::F_DUPFD }
    }
    /// Original FileUtils parser, including accepted repeated mode characters.
    pub fn parse_mode(mode: Option<&[u16]>) -> Result<i32, CallbackFailure> {
        crate::native_file_utils::translate_mode_posix_to_pfd(
            crate::native_file_utils::translate_mode_string_to_posix(mode)?)
    }
    /// Original direct-file open. The path and permissions retain their original owners.
    pub fn open(file: Option<&FilePath>, mode: i32) -> Result<Arc<Self>, CallbackFailure> {
        Self::adopt_fd(Self::open_internal(file, mode)?)
    }
    fn open_internal(file: Option<&FilePath>, mode: i32) -> Result<OwnedFd, CallbackFailure> {
        if mode & MODE_WRITE_ONLY != 0 && mode & MODE_APPEND == 0
            && mode & MODE_TRUNCATE == 0 && mode & MODE_READ_ONLY == 0 {
            if let Some(file) = file {
                let exists = file.exists().map_err(path_query_failure)?;
                if exists {
                    let mut message = format!("ParcelFileDescriptor.open is called with w without t or a or r, \
                        which will have a different behavior beginning in Android Q.\nMode: {mode}\nFilename: ")
                        .to_utf16_vec();
                    message.extend_from_slice(file.as_utf16());
                    crate::native_log_wtf::wtf_quiet(Some(&"ParcelFileDescriptor".to_utf16_vec()),
                        Some(&message), true).map_err(|error| error.into_callback_failure())?;
                }
            }
        }
        let flags = crate::native_file_utils::translate_mode_pfd_to_posix(mode)?
            | Self::if_at_least_q(libc::O_CLOEXEC);
        let mut permissions = 0o770;
        if mode & MODE_WORLD_READABLE != 0 { permissions |= 0o004; }
        if mode & MODE_WORLD_WRITEABLE != 0 { permissions |= 0o002; }
        let file = file.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        os::open_descriptor(Some(file.as_utf16()), flags, permissions).map_err(|error| {
            if let Some(errno) = error.errno() {
                let message = native_errno_exception_message::message("open", errno).to_utf16_vec();
                unsafe { native_core_oj::native_throwable_sdk::constructor_failure(
                    native_core_oj::native_throwable_sdk_owner::io_subclass_message(
                        "java.io.FileNotFoundException", Some(&message))) }
            } else { original_failure(error.into_original()) }
        })
    }
    /// Original ParcelFileDescriptor(ParcelFileDescriptor), including null.
    pub fn wrapped(wrapped: Option<Arc<Self>>) -> Arc<Self> {
        Self::wrapped_with_resources(wrapped, None)
    }
    /// Same original subclass constructor; no second FD ownership is acquired.
    pub fn wrapped_with_resources(wrapped: Option<Arc<Self>>,
        resources: Option<Arc<dyn ReleaseResources>>) -> Arc<Self> {
        Arc::new(Self { descriptor: None,
            fields: Mutex::new(Fields { comm_fd: None, status_buffer: None, status: None,
                deferred_primary: None, deferred_comm: None }),
            wrapped, resources, owner_identity: 0,
            closed: AtomicBool::new(true), guard: close_guard::CloseGuard::get() })
    }
    /// Original empty base method or the same subclass's actual override.
    pub fn release_resources(&self) -> Result<(), CallbackFailure> {
        self.resources.as_ref().map_or(Ok(()), |resources| resources.release_resources())
    }
    /// Original detachFd for this real non-wrapped PFD family. acquireRawFd invalidates the
    /// same canonical descriptor before the DETACHED comm status, closed flag and guard.
    /// Native cleanup closes a detached raw fd if a later unchecked comm failure aborts the
    /// transfer; Java lost that numeric fd on that exceptional path. No successful return,
    /// original CF, comm finally or field-commit order is changed by this local RAII boundary.
    pub fn detach_fd(&self) -> Result<i32, CallbackFailure> {
        if let Some(wrapped) = &self.wrapped { return wrapped.detach_fd(); }
        use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd};
        if self.closed.load(Ordering::SeqCst) {
            return Err(native_throwable_sdk::illegal_state_message(Some(&"Already closed".to_utf16_vec())));
        }
        let descriptor = self.descriptor.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let raw = io::acquire_raw_fd(descriptor);
        let transfer = (raw >= 0).then(|| unsafe { OwnedFd::from_raw_fd(raw) });
        self.write_comm_status_and_close(STATUS_DETACHED)?;
        self.closed.store(true, Ordering::SeqCst);
        self.guard.close();
        self.release_resources()?;
        Ok(transfer.map_or(raw, IntoRawFd::into_raw_fd))
    }
    /// Original API-34 ParcelFileDescriptor.dup(FileDescriptor). The new original
    /// descriptor is allocated before fcntl; the copied FD is then assigned and
    /// passed to this same owner constructor/CloseGuard/ownership path.
    /// # Safety
    /// original is null or a borrowed producer-issued descriptor through return.
    pub unsafe fn dup(original: *const c_void) -> Result<Arc<Self>, CallbackFailure> {
        let descriptor = FileDescriptor::new(-1);
        let value = os::fcntl_int_descriptor(original, Self::dup_command(), 0).map_err(|error| {
            match error.rethrow_as_io() {
                Some(cause) => original_failure(cause),
                None => original_failure(error.into_original()),
            }
        })?;
        descriptor.set_int(value);
        Self::construct(Some(descriptor), None)
    }
    /// Original instance dup delegates without copying the reliable comm channel.
    pub fn duplicate(&self) -> Result<Arc<Self>, CallbackFailure> {
        if let Some(wrapped) = &self.wrapped { return wrapped.duplicate(); }
        unsafe { Self::dup(self.file_descriptor()) }
    }
    /// Original fromFd(int); the input stays borrowed even on failure.
    pub fn from_fd(raw: i32) -> Result<Arc<Self>, CallbackFailure> {
        let original = FileDescriptor::new(raw);
        unsafe { Self::dup(original.as_raw()) }
    }
    /// Original fromSocket body after the actual socket owner's
    /// getFileDescriptor$ call. Null Socket evaluation belongs to that caller;
    /// a null returned descriptor remains a successful null PFD. The original
    /// socket keeps its close duty; only the duplicate is adopted here.
    /// # Safety
    /// descriptor is null or the actual socket owner's canonical Core FD,
    /// borrowed through return (including its original closed/-1 state).
    pub unsafe fn from_socket_descriptor(descriptor: *const c_void)
        -> Result<Option<Arc<Self>>, CallbackFailure> {
        if descriptor.is_null() { return Ok(None); }
        match Self::dup(descriptor) {
            Ok(pfd) => Ok(Some(pfd)),
            Err(error) if is_io_exception(&error) => Err(
                native_throwable_sdk::runtime_exception_declared_cause("java.io.UncheckedIOException", &error)),
            Err(error) => Err(error),
        }
    }
    /// Original fromDatagramSocket has the identical nullable-getter/dup/catch
    /// body and uses the original datagram socket owner's borrowed descriptor.
    /// # Safety
    /// Same canonical descriptor contract as from_socket_descriptor.
    pub unsafe fn from_datagram_socket_descriptor(descriptor: *const c_void)
        -> Result<Option<Arc<Self>>, CallbackFailure> {
        Self::from_socket_descriptor(descriptor)
    }
    /// Native owned form of original adoptFd. The returned PFD has the whole
    /// close duty; no OwnedFd is left to close the same numeric descriptor.
    pub fn adopt_fd(owned: std::os::fd::OwnedFd) -> Result<Arc<Self>, CallbackFailure> {
        Self::from_owned_native_fds(owned, None)
    }
    fn from_owned_native_fds(owned: OwnedFd, comm: Option<OwnedFd>)
        -> Result<Arc<Self>, CallbackFailure> {
        let descriptor = FileDescriptor::new(owned.as_raw_fd());
        let comm_descriptor = comm.as_ref().map(|comm| FileDescriptor::new(comm.as_raw_fd()));
        let _raw = owned.into_raw_fd();
        Self::construct_with_comm_guard(Some(descriptor), comm_descriptor, comm)
    }
    /// Original data pipe, preserving independent close duties and a shared cursor on dup.
    pub fn create_pipe() -> Result<[Arc<Self>; 2], CallbackFailure> {
        let [read, write] = os::pipe2(Self::if_at_least_q(libc::O_CLOEXEC)).map_err(io_failure)?;
        Ok([Self::adopt_fd(read)?, Self::adopt_fd(write)?])
    }
    /// Original comm pair precedes data pipe allocation.
    pub fn create_reliable_pipe() -> Result<[Arc<Self>; 2], CallbackFailure> {
        let [comm0, comm1] = Self::create_comm_socket_pair()?;
        let [read, write] = os::pipe2(Self::if_at_least_q(libc::O_CLOEXEC)).map_err(io_failure)?;
        Ok([Self::from_owned_native_fds(read, Some(comm0))?,
            Self::from_owned_native_fds(write, Some(comm1))?])
    }
    /// Original connected stream-socket pair.
    pub fn create_socket_pair() -> Result<[Arc<Self>; 2], CallbackFailure> {
        Self::create_socket_pair_with_type(libc::SOCK_STREAM)
    }
    /// Original hidden type overload; AF_UNIX and protocol zero remain fixed.
    pub fn create_socket_pair_with_type(kind: i32) -> Result<[Arc<Self>; 2], CallbackFailure> {
        let [first, second] = os::unix_socket_pair(kind | Self::if_at_least_q(libc::SOCK_CLOEXEC))
            .map_err(io_failure)?;
        Ok([Self::adopt_fd(first)?, Self::adopt_fd(second)?])
    }
    /// Original connected stream-socket pair with reliable close/error status.
    pub fn create_reliable_socket_pair() -> Result<[Arc<Self>; 2], CallbackFailure> {
        Self::create_reliable_socket_pair_with_type(libc::SOCK_STREAM)
    }
    /// Original hidden reliable-socket type overload, with the same AF_UNIX domain.
    pub fn create_reliable_socket_pair_with_type(kind: i32)
        -> Result<[Arc<Self>; 2], CallbackFailure> {
        let [comm0, comm1] = Self::create_comm_socket_pair()?;
        let [first, second] = os::unix_socket_pair(kind | Self::if_at_least_q(libc::SOCK_CLOEXEC))
            .map_err(io_failure)?;
        Ok([Self::from_owned_native_fds(first, Some(comm0))?,
            Self::from_owned_native_fds(second, Some(comm1))?])
    }
    fn create_comm_socket_pair() -> Result<[OwnedFd; 2], CallbackFailure> {
        let pair = os::unix_socket_pair(libc::SOCK_SEQPACKET | Self::if_at_least_q(libc::SOCK_CLOEXEC))
            .map_err(io_failure)?;
        for comm in &pair {
            let reference = FileDescriptor::new(comm.as_raw_fd());
            io::set_blocking_descriptor(&reference, false).map_err(original_failure)?;
        }
        Ok(pair)
    }
    /// Original adoptFd(int), including its invalid-fd behavior.
    /// # Safety
    /// The caller transfers exclusive close duty for raw, and must no longer
    /// close it or construct another owner. -1 is the original invalid value.
    pub unsafe fn adopt_raw_fd(raw: i32) -> Result<Arc<Self>, CallbackFailure> {
        Self::construct(Some(FileDescriptor::new(raw)), None)
    }
    #[cfg(native_framework_libcore)]
    pub(crate) fn from_parcel_descriptor(descriptor: crate::native_file_descriptor::FileDescriptor)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::construct(Some(descriptor), None)
    }

    /// Original hidden ParcelFileDescriptor(FileDescriptor), used by AssetManager.
    /// Adopts the one shared descriptor reference without duplicating its fd.
    /// # Safety
    /// `descriptor` is null or one owned reference from FileDescriptor. Its
    /// ownership transfers even if the original constructor throws.
    pub unsafe fn from_owned_file_descriptor_reference(descriptor: *const c_void)
        -> Result<Arc<Self>, CallbackFailure> {
        Self::construct(adopt_descriptor(descriptor), None)
    }
    /// Original hidden (FileDescriptor, FileDescriptor) constructor.
    /// # Safety
    /// Each non-null argument transfers one canonical Core reference and its
    /// close responsibility, as in from_owned_file_descriptor_reference.
    pub unsafe fn from_owned_descriptor_references(descriptor: *const c_void,
        comm: *const c_void) -> Result<Arc<Self>, CallbackFailure> {
        Self::construct(adopt_descriptor(descriptor), adopt_descriptor(comm))
    }
    /// Original describeContents delegates through the same wrapper chain.
    pub fn describe_contents(&self) -> i32 {
        self.wrapped.as_ref().map_or(1, |wrapped| wrapped.describe_contents())
    }
    /// CREATOR.newArray: real nullable slots, including the original negative-size failure.
    pub fn new_array(size: i32) -> Result<Vec<Option<Arc<Self>>>, CallbackFailure> {
        if size < 0 { return Err(native_throwable_sdk::negative_array_size_message(
            Some(&size.to_string().to_utf16_vec()))); }
        let mut array = Vec::new();
        array.try_reserve_exact(size as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        array.resize_with(size as usize, || None);
        Ok(array)
    }
    /// Original wrapper delegation and PFD delimiters. FileDescriptor's removed
    /// Object.toString machinery is represented by its actual Native allocation;
    /// no Java class or identity hash is fabricated for diagnostics.
    pub fn to_string_utf16(&self) -> Vec<u16> {
        if let Some(wrapped) = &self.wrapped { return wrapped.to_string_utf16(); }
        match &self.descriptor {
            Some(descriptor) => format!("{{ParcelFileDescriptor: Native FileDescriptor {:p}}}",
                descriptor.as_raw()).to_utf16_vec(),
            None => "{ParcelFileDescriptor: null}".to_utf16_vec(),
        }
    }
    /// Original CREATOR order: hasComm, raw FD, optional raw comm FD, constructor.
    /// Both raw reads happen before the constructor checks a null primary FD.
    pub fn read_from_parcel(parcel: BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let has_comm = native_binder_death::proxy::read_int(&parcel) != 0;
        let descriptor = unsafe { adopt_descriptor(
            native_framework_parcel_read_raw_file_descriptor(parcel.as_native().cast())) };
        let comm = if has_comm { unsafe { adopt_descriptor(
            native_framework_parcel_read_raw_file_descriptor(parcel.as_native().cast())) } }
            else { None };
        Self::construct(descriptor, comm)
    }
    fn construct(descriptor: Option<FileDescriptor>, comm: Option<FileDescriptor>)
        -> Result<Arc<Self>, CallbackFailure> {
        // CREATOR and the owned-reference constructor transfer a freshly read,
        // unowned comm descriptor even when the primary descriptor is null.
        // Keep that private close duty until the original mCommFd assignment.
        // An already-owned argument remains with its original owner until the
        // constructor reaches and reports the actual setFdOwner failure.
        let comm_guard = comm.as_ref().and_then(|comm| unsafe {
            let raw = comm.get_int();
            (raw >= 0 && comm.owner_id() == 0)
                .then(|| std::os::fd::FromRawFd::from_raw_fd(raw))
        });
        Self::construct_with_comm_guard(descriptor, comm, comm_guard)
    }
    fn construct_with_comm_guard(descriptor: Option<FileDescriptor>, comm: Option<FileDescriptor>,
        comm_guard: Option<OwnedFd>) -> Result<Arc<Self>, CallbackFailure> {
        // Field initializer CloseGuard.get is before constructor body/null check.
        let object = Arc::new_cyclic(|same: &std::sync::Weak<Self>| Self {
            descriptor, fields: Mutex::new(Fields {
            comm_fd: None, status_buffer: None, status: None,
            deferred_primary: None, deferred_comm: None }),
            wrapped: None, resources: None, owner_identity: same.as_ptr() as usize as u32,
            closed: AtomicBool::new(false), guard: close_guard::CloseGuard::get() });
        let descriptor = object.descriptor.as_ref().ok_or_else(||
            native_throwable_sdk::null_pointer_message(Some(&
                "FileDescriptor must not be null".to_utf16_vec())))?;
        let identity = object.owner_identity;
        io::set_parcel_file_descriptor_owner(descriptor, identity)?;
        {
            object.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).comm_fd = comm;
        }
        // Until mCommFd is actually assigned, a private newly-created comm fd
        // still belongs to construction. A failed primary-owner assignment
        // must not orphan it; after assignment the same PFD owns all cleanup.
        if let Some(comm_guard) = comm_guard { let _raw = comm_guard.into_raw_fd(); }
        let comm = object.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .comm_fd.clone();
        if let Some(comm) = comm {
            io::set_parcel_file_descriptor_owner(&comm, identity)?;
        }
        if let Err(error) = object.guard.open_literal(close_guard::Closer::Close, None) {
            return Err(if error == -12 { native_throwable_sdk::out_of_memory_failure() }
                else { CallbackFailure::new(CaptureFailure(error)) });
        }
        Ok(object)
    }
    /// Original getFileDescriptor: borrow the same object, without getFd's
    /// additional closed-state check or duplicating its cursor/ownership.
    /// This ParcelFileDescriptor retains it throughout the synchronous borrow.
    pub fn file_descriptor(&self) -> *const c_void {
        self.file_descriptor_ref().map_or(std::ptr::null(), FileDescriptor::as_raw)
    }

    pub(crate) fn file_descriptor_ref(&self) -> Option<&FileDescriptor> {
        if let Some(wrapped) = &self.wrapped { return wrapped.file_descriptor_ref(); }
        self.descriptor.as_ref()
    }
    /// Original getStatSize catches only ErrnoException; policy/other failures escape.
    pub fn stat_size(&self) -> Result<i64, CallbackFailure> {
        if let Some(wrapped) = &self.wrapped { return wrapped.stat_size(); }
        let stat = unsafe { os::copy_fstat(self.file_descriptor()) };
        match stat {
            Ok(stat) if is_mode(stat.mode, libc::S_IFREG as u32)
                || is_mode(stat.mode, libc::S_IFLNK as u32) => Ok(stat.size),
            Ok(_) => Ok(-1),
            Err(error) if error.errno().is_some() => {
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "ParcelFileDescriptor",
                    &format!("fstat() failed: {error}"));
                Ok(-1)
            },
            Err(error) => Err(original_failure(error.into_original())),
        }
    }
    /// Original hidden seekTo, sharing the underlying open-file-description offset.
    pub fn seek_to(&self, position: i64) -> Result<i64, CallbackFailure> {
        if let Some(wrapped) = &self.wrapped { return wrapped.seek_to(position); }
        unsafe { os::lseek_descriptor(self.file_descriptor(), position, libc::SEEK_SET) }
            .map_err(io_failure)
    }
    /// Original getFile resolves the descriptor link, then checks the actual path.
    /// The second stat occurs only when the first stat was not a regular file.
    /// # Safety
    /// descriptor is null or a canonical Core descriptor retained through this call.
    pub unsafe fn get_file(descriptor: *const c_void) -> Result<FilePath, CallbackFailure> {
        if descriptor.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        let raw = unsafe { FileDescriptor::from_borrowed_raw(descriptor) }.get_int();
        let path = os::read_link(&format!("/proc/self/fd/{raw}").to_utf16_vec()).map_err(io_failure)?;
        let regular = is_mode(os::stat_path(&path).map_err(io_failure)?.mode, libc::S_IFREG as u32);
        if regular || is_mode(os::stat_path(&path).map_err(io_failure)?.mode, libc::S_IFCHR as u32) {
            return FilePath::new(Some(&path)).map_err(|error| match error {
                native_core_oj::native_file_path_owner::PathError::Allocation(_) =>
                    native_throwable_sdk::out_of_memory_failure(),
                original => CallbackFailure::new(OperationError::from(original)),
            });
        }
        let mut message = "Not a regular file or character device: ".to_utf16_vec();
        message.extend_from_slice(&path);
        Err(native_throwable_sdk::io_message(Some(&message)))
    }

    /// Original getFd: volatile closed check BEFORE FileDescriptor.getInt$.
    pub fn fd(&self) -> Result<i32, CallbackFailure> {
        if let Some(wrapped) = &self.wrapped { return wrapped.fd(); }
        if self.closed.load(Ordering::SeqCst) {
            return Err(native_throwable_sdk::illegal_state_message(Some(&
                "Already closed".to_utf16_vec())));
        }
        let descriptor = self.descriptor.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(descriptor.get_int())
    }
    /// Original non-wrapped canDetectErrors: only an actual comm descriptor.
    pub fn can_detect_errors(&self) -> bool {
        if let Some(wrapped) = &self.wrapped { return wrapped.can_detect_errors(); }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).comm_fd.is_some()
    }
    /// Original checkError, caching the actual status and retaining its comm
    /// channel for the later close reply. Native IO failures retain their owners.
    pub fn check_error(&self) -> Result<(), CallbackFailure> {
        if let Some(wrapped) = &self.wrapped { return wrapped.check_error(); }
        let (cached, comm) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.status.clone(), fields.comm_fd.clone())
        };
        if cached.is_none() {
            let Some(comm) = comm else {
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "ParcelFileDescriptor",
                    "Peer didn't provide a comm channel; unable to check for errors");
                return Ok(());
            };
            let status = self.read_comm_status(&comm)?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status = status;
        }
        let status = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status.clone();
        status.and_then(|status| status.as_io_exception()).map_or(Ok(()), Err)
    }

    /// Original base close. Closed is not a new ready/state flag or a CAS lock:
    /// concurrent callers can pass the original volatile read as in Java.
    pub fn close(&self) -> Result<(), CallbackFailure> {
        if let Some(wrapped) = &self.wrapped {
            let body = wrapped.close();
            self.release_resources()?;
            return body;
        }
        self.close_with_status(STATUS_OK)
    }
    /// Original closeWithError; null validation follows wrapper delegation and
    /// still runs on an already closed base object.
    pub fn close_with_error(&self, message: Option<&[u16]>) -> Result<(), CallbackFailure> {
        if let Some(wrapped) = &self.wrapped {
            let body = wrapped.close_with_error(message);
            self.release_resources()?;
            return body;
        }
        let message = message.ok_or_else(|| native_throwable_sdk::illegal_argument_message(
            Some(&"Message must not be null".to_utf16_vec())))?;
        self.close_with_status_message(STATUS_ERROR, Some(message))
    }
    fn close_with_status(&self, status: i32) -> Result<(), CallbackFailure> {
        self.close_with_status_message(status, None)
    }
    fn close_with_status_message(&self, status: i32, message: Option<&[u16]>)
        -> Result<(), CallbackFailure> {
        if self.closed.load(Ordering::SeqCst) { return Ok(()); }
        self.closed.store(true, Ordering::SeqCst);
        self.guard.close();
        // The original close does NOT put FD close in finally. If communication
        // or its finally close throws unchecked, the primary FD close is skipped.
        self.write_comm_status_message_and_close(status, message)?;
        self.close_descriptor(self.descriptor.as_ref(), false)?;
        self.release_resources()
    }
    fn close_descriptor(&self, descriptor: Option<&FileDescriptor>, comm: bool)
        -> Result<(), CallbackFailure> {
        let Some(descriptor) = descriptor else { return Ok(()); };
        let (failure, deferred) = unsafe { io::close_quietly_descriptor_with_retirement(descriptor) };
        if let Some(deferred) = deferred {
            let old = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let slot = if comm { &mut fields.deferred_comm } else { &mut fields.deferred_primary };
                // The canonical atomic release can issue each duty only once.
                std::mem::replace(slot, Some(deferred))
            };
            drop(old);
        }
        original_result(failure)
    }
    fn status_buffer(&self) -> Result<Vec<u8>, CallbackFailure> {
        // Allocate outside the short field guard, preserving the original
        // shared status array and a fallible synchronous read/write scratch.
        let mut snapshot=Vec::new();
        snapshot.try_reserve_exact(MAX_STATUS).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        snapshot.resize(MAX_STATUS,0);
        let missing=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).status_buffer.is_none();
        let mut initial=if missing {
            let mut bytes=Vec::new();
            bytes.try_reserve_exact(MAX_STATUS).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            bytes.resize(MAX_STATUS,0);
            Some(bytes)
        } else { None };
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.status_buffer.is_none() { fields.status_buffer=initial.take(); }
        snapshot.copy_from_slice(fields.status_buffer.as_ref().expect("original status buffer publication"));
        Ok(snapshot)
    }
    fn commit_buffer_prefix(&self, buffer: &[u8], length: usize) {
        // Only a short field guard; no policy, Os, log, callbacks or releases
        // run under it. The original shared buffer retains unread trailing bytes.
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let destination = fields.status_buffer.as_mut().expect("status_buffer precedes each comm operation");
        destination[..length].copy_from_slice(&buffer[..length]);
    }
    fn read_comm_status(&self, comm: &FileDescriptor) -> Result<Option<Arc<Status>>, CallbackFailure> {
        let mut buffer = self.status_buffer()?;
        read_comm_status_into(comm, &mut buffer,
            |bytes, count| self.commit_buffer_prefix(bytes, count))
    }
    fn write_comm_status_and_close(&self, status: i32) -> Result<(), CallbackFailure> {
        self.write_comm_status_message_and_close(status, None)
    }
    fn write_comm_status_message_and_close(&self, status: i32, message: Option<&[u16]>)
        -> Result<(), CallbackFailure> {
        let comm = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .comm_fd.clone();
        let Some(comm) = comm else {
            if let Some(message) = message {
                let mut warning = "Unable to inform peer: ".to_utf16_vec();
                warning.extend_from_slice(message);
                crate::native_log_output::record_utf16(crate::native_log_output::MAIN, 5,
                    &"ParcelFileDescriptor".to_utf16_vec(), &warning);
            }
            return Ok(());
        };
        if status == STATUS_DETACHED {
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "ParcelFileDescriptor",
                "Peer expected signal when closed; unable to deliver after detach");
        }
        let result = (|| {
            if status == STATUS_SILENCE { return Ok(()); }
            let remote_status = self.read_comm_status(&comm)?;
            let skip_write = remote_status.is_some();
            let previous = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                std::mem::replace(&mut fields.status, remote_status)
            };
            drop(previous);
            if skip_write { return Ok(()); }
            let mut buffer = self.status_buffer()?;
            buffer[..4].copy_from_slice(&status.to_be_bytes());
            let mut length = 4;
            if let Some(message) = message {
                // Android's default charset is UTF-8; retain String.getBytes'
                // shared CharsetUtils codec, malformed-surrogate replacement
                // and the original Core allocation failure.
                let bytes = native_core_libart::native_charset_utils::to_utf8_bytes(message)
                    .map_err(|error| {
                        let cause = error.into_cause();
                        unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                            error: native_thread_abi::Failure { payload: cause.context,
                                destroy: cause.release, describe: cause.describe },
                            thread_death: cause.readout.operations.thread_death,
                            print_stack: cause.print_stack, readout: cause.readout,
                        }) }
                    })?;
                let count = bytes.len().min(MAX_STATUS - length);
                buffer[length..length + count].copy_from_slice(&bytes[..count]);
                length += count;
            }
            self.commit_buffer_prefix(&buffer, length);
            // The original single Os.write is not a write-all or checked short write.
            let current = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .comm_fd.clone();
            match unsafe { os::write_descriptor(
                current.as_ref().map_or(std::ptr::null(), FileDescriptor::as_raw), &buffer[..length]) } {
                Ok(_) => Ok(()),
                Err(error) if error.errno().is_some() || error.is_interrupted() => {
                    crate::native_log_output::warning_record(crate::native_log_output::MAIN,
                        "ParcelFileDescriptor", &format!("Failed to report status: {error}"));
                    Ok(())
                },
                Err(error) => Err(original_failure(error.into_original())),
            }
        })();
        // Java finally rereads mCommFd, not the earlier local/snapshot. A
        // concurrent close may already have cleared it. No guard spans policy.
        let current = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .comm_fd.clone();
        self.close_descriptor(current.as_ref(), true)?;
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .comm_fd.take();
        drop(previous);
        result
    }
    /// Original writeToParcel: write the comm flag and both same descriptor
    /// objects, then apply return-value SILENCE close only after all writes.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        if let Some(wrapped) = &self.wrapped {
            let body = wrapped.write_to_parcel(parcel, flags);
            self.release_resources()?;
            return body;
        }
        let comm = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .comm_fd.clone();
        native_binder_death::proxy::write_int(parcel, i32::from(comm.is_some()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        self.write_descriptor(parcel, self.descriptor.as_ref())?;
        if comm.is_some() {
            // Same original live field reread for the second write.
            let current = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .comm_fd.clone();
            self.write_descriptor(parcel, current.as_ref())?;
        }
        if flags & 1 != 0 && !self.closed.load(Ordering::SeqCst) {
            self.close_with_status(STATUS_SILENCE)?;
        }
        Ok(())
    }
    fn write_descriptor(&self, parcel: &mut BorrowedParcel<'_>, descriptor: Option<&FileDescriptor>)
        -> Result<(), CallbackFailure> {
        unsafe { native_binder_death::proxy::write_raw_file_descriptor(parcel,
            descriptor.map_or(std::ptr::null(), FileDescriptor::as_raw)) }
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn finalize(&self) -> Result<(), CallbackFailure> {
        if self.wrapped.is_some() { self.release_resources()?; }
        let failure = self.guard.warn_if_open().err()
            .map_or_else(close_guard::Failure::success, close_guard::ReportFailure::into_abi);
        if !failure.payload.is_null() {
            if !failure.callback_failure.is_null() {
                let original = unsafe { CallbackFailure::from_borrowed_handle(failure.callback_failure) };
                drop(ReporterFailure(failure));
                return Err(original);
            }
            return Err(CallbackFailure::new(ReporterFailure(failure)));
        }
        if !self.closed.load(Ordering::SeqCst) { self.close_with_status(STATUS_LEAKED)?; }
        Ok(())
    }
}
impl Drop for ParcelFileDescriptor {
    fn drop(&mut self) {
        // Fold only the removed VM finalizer scheduling mechanism. Preserve
        // warn-before-close, stopping after warn failure, and the actual
        // Android FinalizerDaemon's Throwable catch/System.logE report.
        if let Err(failure) = self.finalize() {
            report_finalizer_failure(failure);
        }
        // This boundary is after every original finalize/diagnostic attempt,
        // not an extra finally inside explicit close. Retire comm first, then
        // data. Successful detach reset the canonical owner and has no deferred
        // duty, so a transferred native FD is never closed by this fallback.
        let (comm, deferred_comm, deferred_primary) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.comm_fd.clone(), fields.deferred_comm.take(), fields.deferred_primary.take())
        };
        let identity = self.owner_identity;
        if let Some(comm) = &comm {
            unsafe { io::retire_parcel_file_descriptor(comm, identity) };
        }
        drop(deferred_comm);
        if let Some(descriptor) = &self.descriptor {
            unsafe { io::retire_parcel_file_descriptor(descriptor, identity) };
        }
        drop(deferred_primary);
    }
}

fn report_finalizer_failure(failure: CallbackFailure) {
    let original = failure.uncaught();
    let readout = original.as_ref().map_or(BorrowedException::UNAVAILABLE, |value| value.readout);
    let result = unsafe { native_system::log_error_with_exception(&
        "Uncaught exception thrown by finalizer".to_utf16_vec(), readout) };
    if result.is_err() {
        // An explicitly opaque Native reporter has no Java Throwable readout.
        // Keep its real failure through this Native diagnostic.
        native_system::log_error_record(&format!(
            "Native finalizer original exception readout unavailable: {failure}").to_utf16_vec());
    }
    if let Some(original) = original { unsafe {
        original.error.destroy.expect("original finalizer lease")(original.error.payload);
    } }
}

#[derive(Debug)]
struct CaptureFailure(i32);
impl std::fmt::Display for CaptureFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Original CloseGuard Native capture failed: {}", self.0)
    }
}
impl std::error::Error for CaptureFailure {}
struct ReporterFailure(close_guard::Failure);
unsafe impl Send for ReporterFailure {}
unsafe impl Sync for ReporterFailure {}
impl Drop for ReporterFailure {
    fn drop(&mut self) { unsafe {
        self.0.destroy.expect("original CloseGuard reporter lease")(self.0.payload);
    } }
}
impl std::fmt::Display for ReporterFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Some(describe) = self.0.describe else {
            return output.write_str("Original CloseGuard reporter has no Throwable readout");
        };
        let length = unsafe { describe(self.0.payload, std::ptr::null_mut(), 0) };
        let mut bytes = vec![0; length];
        unsafe { describe(self.0.payload, bytes.as_mut_ptr(), length); }
        output.write_str(std::str::from_utf8(&bytes).expect("original reporter diagnostic"))
    }
}
impl std::fmt::Debug for ReporterFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::error::Error for ReporterFailure {}
struct OpaqueFailure(guard::Failure);
// Same original guard ABI cross-thread immutable-readout/final-release contract.
unsafe impl Send for OpaqueFailure {}
unsafe impl Sync for OpaqueFailure {}
impl Drop for OpaqueFailure {
    fn drop(&mut self) {
        if let Some(destroy) = self.0.destroy { unsafe { destroy(self.0.payload); } }
    }
}
impl std::fmt::Display for OpaqueFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Original PFD operation failure has no Throwable readout")
    }
}
impl std::fmt::Debug for OpaqueFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, output)
    }
}
impl std::error::Error for OpaqueFailure {}
fn original_failure(failure: guard::Failure) -> CallbackFailure {
    let readout = unsafe { failure.readout.cast::<BorrowedException>().as_ref().copied() };
    let Some(readout) = readout.filter(|readout| !readout.context.is_null()) else {
        return CallbackFailure::new(OpaqueFailure(failure));
    };
    unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: failure.payload, destroy: failure.destroy,
            describe: failure.describe }, thread_death: readout.operations.thread_death,
        print_stack: None, readout,
    }) }
}
fn original_result(failure: Option<guard::Failure>) -> Result<(), CallbackFailure> {
    failure.map_or(Ok(()), |failure| Err(original_failure(failure)))
}
fn io_failure(error: os::DescriptorIoFailure) -> CallbackFailure {
    match error.rethrow_as_io() {
        Some(cause) => original_failure(cause),
        None => original_failure(error.into_original()),
    }
}
fn path_query_failure(error: QueryError) -> CallbackFailure {
    if matches!(error, QueryError::Allocation(_)) {
        return native_throwable_sdk::out_of_memory_failure();
    }
    match OperationError::from(error).into_policy_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}
fn is_mode(mode: u32, kind: u32) -> bool { mode & libc::S_IFMT as u32 == kind }
fn is_io_exception(error: &CallbackFailure) -> bool {
    native_throwable_sdk::has_catch_membership(error, native_throwable_sdk::CatchMembership::IOException)
}

fn read_comm_status_into(comm: &FileDescriptor, buffer: &mut [u8],
    did_read: impl FnOnce(&[u8], usize)) -> Result<Option<Arc<Status>>, CallbackFailure> {
    let count = match unsafe { os::read_descriptor(comm.as_raw(), buffer) } {
        Ok(count) => count,
        Err(error) if error.errno() == Some(libc::EAGAIN) => return Ok(None),
        Err(error) if error.errno().is_some() || error.is_interrupted() => {
            crate::native_log_output::debug_record(crate::native_log_output::MAIN, "ParcelFileDescriptor",
                &format!("Failed to read status; assuming dead: {error}"));
            return Ok(Some(Arc::new(Status { _status: STATUS_DEAD, _message: None })));
        },
        Err(error) => return Err(original_failure(error.into_original())),
    };
    did_read(buffer, count);
    if count == 0 { return Ok(Some(Arc::new(Status { _status: STATUS_DEAD, _message: None }))); }
    // Like Memory.peekInt, this sees the previous buffer tail on a short packet.
    let status = i32::from_be_bytes(buffer[..4].try_into().expect("original MAX_STATUS buffer"));
    let message = if status == STATUS_ERROR {
        let length = (count as i32).wrapping_sub(4);
        if length < 0 {
            return Err(native_throwable_sdk::string_index_out_of_bounds_message(Some(&
                format!("length={MAX_STATUS}; regionStart=4; regionLength={length}").to_utf16_vec())));
        }
        let bytes = &buffer[4..count];
        let mut message = Vec::new();
        message.try_reserve_exact(bytes.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        message.resize(bytes.len(), 0);
        let used = unsafe { native_string_decode_utf8(bytes.as_ptr().cast(),
            bytes.len() as i32, message.as_mut_ptr()) };
        message.truncate(used as usize);
        Some(message)
    } else { None };
    Ok(Some(Arc::new(Status { _status: status, _message: message })))
}

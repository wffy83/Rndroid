// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Bounded Rust use of the same FileInputStream owner, without its SDK/client bridge.
use super::*;

/// - stream / shared original owner / fd, cursor, policy and close state / last holder.
/// Local lifetime boundary: Java finalization ran after the last Java reference;
/// the last Rust Arc now runs that same owner's cleanup on its releasing thread.
/// AtomicFile and EventLog keep explicit close at their original finally boundary.
#[derive(Clone)]
pub struct FileInputStream(Arc<Stream>);
impl std::fmt::Debug for FileInputStream {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_tuple("FileInputStream").field(&self.as_raw()).finish()
    }
}
impl FileInputStream {
    /// Original hidden FileInputStream(FileDescriptor,true), used by UNIXProcess
    /// pipe streams. The actual descriptor/close/async-close/fdsan owners remain
    /// here; this constructor does not open CloseGuard, just as in the source.
    pub fn from_owned_fd(owned: std::os::fd::OwnedFd) -> Self {
        use std::os::fd::{AsRawFd, IntoRawFd};
        #[cfg(native_framework_libcore)]
        let descriptor = ManuallyDrop::new(FileDescriptor::new(owned.as_raw_fd()));
        #[cfg(not(native_framework_libcore))]
        let descriptor = unsafe { fd::native_file_descriptor_create(owned.as_raw_fd()) };
        let stream = Arc::new(Stream {
            fd: descriptor,
            _path: None,
            is_fd_owner: true,
            is_standard_input: false,
            _this_monitor: Monitor::new(),
            close_lock: Monitor::new(),
            closed: AtomicBool::new(false),
            tracker: IoTracker::default(),
            channel: AtomicPtr::new(std::ptr::null_mut()),
            #[cfg(not(native_framework_libcore))]
            channel_operations: UnsafeCell::new(MaybeUninit::uninit()),
            guard: guard::CloseGuard::get(),
        });
        // The complete original Stream now owns final cleanup.
        let _descriptor = owned.into_raw_fd();
        let identity = Arc::as_ptr(&stream) as usize as u32;
        #[cfg(native_framework_libcore)]
        assert_eq!(native_core_libart::native_io_utils::set_input_stream_owner(&stream.fd, identity), 0);
        #[cfg(not(native_framework_libcore))]
        assert_eq!(unsafe { io::native_io_utils_set_file_input_owner(descriptor, identity) }, 0);
        Self(stream)
    }
    pub fn open(path: &[u16]) -> Result<Self, Error> {
        open_stream(path).map(Self).map_err(Error::Open)
    }
    /// Original FileInputStream(File) on the retained File's canonical path.
    pub fn open_file(source: &native_file_path_client::FilePath)
        -> Result<Self, native_file_path_client::Failure> {
        Self::open(source.as_utf16()).map_err(file_failure)
    }
    /// # Safety
    /// A non-null source is a live descriptor issued by the original File API.
    pub unsafe fn from_file_reference(source: *const SdkFile)
        -> Result<Self, native_file_path_client::Failure> {
        let result = open_file_reference(source);
        if result.code == 0 { Ok(Self::from_owned_handle(result.stream)) }
        else { Err(file_failure(Error::Open(result))) }
    }
    /// Original FileInputStream(FileDescriptor), sharing the descriptor without owning its fd.
    /// # Safety
    /// A non-null descriptor is a live reference issued by the original FileDescriptor owner.
    pub unsafe fn from_borrowed_descriptor(descriptor: *const c_void) -> Result<Self, Error> {
        let result = native_file_input_stream_borrowed(descriptor);
        if result.code == 0 { Ok(Self::from_owned_handle(result.stream)) }
        else { Err(Error::Open(result)) }
    }
    #[cfg(native_framework_libcore)]
    pub(crate) fn from_descriptor(descriptor: Option<&FileDescriptor>) -> Result<Self, Error> {
        let descriptor = descriptor.ok_or_else(|| Error::Open(failed(5, std::ptr::null_mut())))?;
        Ok(Self(borrow_descriptor(descriptor.clone())))
    }
    /// # Safety
    /// Takes an independent reference to a live stream issued by this owner.
    pub(crate) unsafe fn retain_handle(stream: *const c_void) -> Self {
        Arc::increment_strong_count(stream.cast::<Stream>());
        Self::from_owned_handle(stream)
    }
    /// # Safety
    /// Consumes one reference issued by this same owner.
    pub unsafe fn from_owned_handle(stream: *const c_void) -> Self {
        Self(Arc::from_raw(stream.cast::<Stream>()))
    }
    pub fn into_owned_handle(self) -> *const c_void { Arc::into_raw(self.0).cast() }
    pub fn as_raw(&self) -> *const c_void { Arc::as_ptr(&self.0).cast() }
    pub fn borrowed_descriptor(&self) -> *const c_void { self.0.raw_descriptor() }
    pub unsafe fn read_region(&self, bytes: *mut u8, length: usize, offset: i32, count: i32)
        -> Result<i32, Error> {
        Self::count(super::read_region(&self.0, bytes, length, offset, count))
    }
    pub fn read(&self, bytes: &mut [u8]) -> Result<i32, Error> {
        let count = i32::try_from(bytes.len()).map_err(|_| Error::ArrayLength)?;
        unsafe { self.read_region(bytes.as_mut_ptr(), bytes.len(), 0, count) }
    }
    fn count(result: ReadResult) -> Result<i32, Error> {
        if result.kind == 0 { Ok(result.count) } else { Err(Error::Read(result)) }
    }
    /// The original cached FileChannel. This external lease keeps the same stream alive.
    #[cfg(native_framework_libcore)]
    pub(crate) fn channel(&self) -> Result<crate::native_core_oj::native_file_channel::FileChannel, Error> {
        let channel = unsafe { channel::get_channel(Arc::as_ptr(&self.0)) }
            .map_err(|_| Error::Allocation)?;
        Ok(unsafe { crate::native_core_oj::native_file_channel::FileChannel::from_owned(channel) })
    }

    /// ProcFileReader's original getChannel().position(0) on this same stream.
    /// The temporary channel reference is released after the operation; the cached
    /// channel and parent close state remain in their original Core owners.
    #[cfg(target_os = "android")]
    pub fn rewind(&mut self) -> std::io::Result<()> {
        #[cfg(native_framework_libcore)]
        let channel = self.channel().map_err(Error::into_io)?;
        #[cfg(not(native_framework_libcore))]
        let channel = {
            let mut allocation_error = 0;
            let raw = unsafe { native_file_input_stream_channel(self.as_raw(), &mut allocation_error) };
            if raw.is_null() { return Err(Error::Allocation.into_io()); }
            unsafe { crate::native_core_oj::native_file_channel::FileChannel::from_owned(raw) }
        };
        channel.rewind().map(|_| ()).map_err(|error|
            std::io::Error::new(std::io::ErrorKind::Other, error))
    }
    pub fn available(&self) -> Result<i32, Error> {
        Self::count(super::available(&self.0))
    }
    pub fn close(&self) -> Result<(), Error> {
        let failure = self.0.close();
        if failure.payload.is_null() { Ok(()) } else { Err(Error::Close(failure)) }
    }
    pub fn skip(&self, count: i64) -> Result<i64, Error> {
        match self.try_seek_skip(count)? {
            Some(skipped) => Ok(skipped),
            None if count <= 0 => Ok(0),
            None => {
                let size = count.min(2048) as usize;
                let mut buffer = Vec::new();
                buffer.try_reserve_exact(size).map_err(|_| Error::Allocation)?;
                buffer.resize(size, 0);
                let mut remaining = count;
                while remaining > 0 {
                    let length = remaining.min(size as i64) as usize;
                    let read = self.read(&mut buffer[..length])?;
                    if read < 0 { break; }
                    remaining -= i64::from(read);
                }
                Ok(count - remaining)
            }
        }
    }

    /// A pipe asks the caller to use the original virtual read/discard fallback.
    pub(crate) fn try_seek_skip(&self, count: i64) -> Result<Option<i64>, Error> {
        let result = super::skip(&self.0, count);
        match result.kind {
            0 => Ok(Some(result.count)),
            1 => Ok(None),
            _ => Err(Error::Skip(result)),
        }
    }
}
/// Preserves the public File failure categories and the same Throwable lease.
pub fn file_failure(error: Error) -> native_file_path_client::Failure {
    // sdk_error transfers one owning reference to the retained error.
    unsafe { native_file_path_client::Failure::from_owned(sdk_error(error)) }
}
impl std::io::Read for FileInputStream {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        FileInputStream::read(self, bytes).map(|n| n.max(0) as usize).map_err(Error::into_io)
    }
}
/// - stream / owned close duty / original finally or caller scope / explicit close or drop.
/// AtomicFile's Native callers give this scope the close duty. Unlike Java GC,
/// scope exit closes even if a plain stream alias escaped; such an alias retains
/// the same closed stream and must not assume a longer open-file lifetime.
#[derive(Debug)]
pub struct ScopedInput(pub FileInputStream);
impl ScopedInput {
    /// Returns the original stream with close duty transferred to its next holder.
    pub fn into_stream(self) -> FileInputStream {
        let scoped = std::mem::ManuallyDrop::new(self);
        // The original owned reference moves to the caller. The scope must not run its close.
        unsafe { std::ptr::read(&scoped.0) }
    }
    pub fn close(&self) -> Result<(), Error> { self.0.close() }
    pub fn skip(&mut self, count: i64) -> std::io::Result<i64> {
        self.0.skip(count).map_err(Error::into_io)
    }
}
impl std::io::Read for ScopedInput {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        std::io::Read::read(&mut self.0, bytes)
    }
}
impl Drop for ScopedInput {
    fn drop(&mut self) { let _ = self.0.close(); }
}

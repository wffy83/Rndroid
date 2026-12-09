// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Rust ownership of the original FileOutputStream, with the same descriptor/policy state.
#[cfg(native_framework_libcore)]
use crate::native_file_output_stream_abi;
use super::*;
pub use native_file_output_stream_abi::Error;
/// - stream / shared original owner / same fd, cursor and closed state / last holder.
/// Java GC finalization becomes the same owner's cleanup on the last Rust Arc's
/// releasing thread; explicit AtomicFile finish/fail still closes before rename/delete.
#[derive(Clone)]
pub struct FileOutputStream(Arc<Stream>);
impl std::fmt::Debug for FileOutputStream {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_tuple("FileOutputStream").field(&self.as_raw()).finish()
    }
}
impl FileOutputStream {
    /// # Safety
    /// Borrows the canonical descriptor during construction; this stream retains
    /// that same descriptor metadata and never takes ownership of the OS fd.
    pub unsafe fn borrowed_descriptor(descriptor: *const c_void) -> Result<Self, Error> {
        let stream = native_file_output_stream_borrowed(descriptor);
        if stream.is_null() { Err(Error::NullDescriptor) }
        else { Ok(Self::from_owned_handle(stream)) }
    }
    /// The stream retains the same descriptor and has no close duty for its operating-system fd.
    #[cfg(native_framework_libcore)]
    pub(crate) fn from_descriptor(descriptor: &crate::native_file_descriptor::FileDescriptor) -> Self {
        Self(Stream::borrowed(descriptor.clone()))
    }

    pub fn open(path: &[u16], append: bool) -> Result<Self, Error> {
        open_stream(path, append).map(Self).map_err(Error::Open)
    }
    /// Original pathname constructor with its complete SDK Throwable classification.
    #[cfg(native_framework_libcore)]
    pub fn open_file(source: &native_file_path_client::FilePath)
        -> Result<Self, native_file_path_client::Failure> {
        Self::open(source.as_utf16(), false)
            .map_err(api_failure)
    }

    /// Original FileOutputStream(File), including an actual null File argument.
    /// # Safety
    /// A non-null source is a live descriptor issued by the original File API.
    #[cfg(native_framework_libcore)]
    pub unsafe fn from_file_reference(source: *const SdkFile)
        -> Result<Self, native_file_path_client::Failure> {
        let result = unsafe { open_file_reference(source) };
        if result.code == 0 { Ok(unsafe { Self::from_owned_handle(result.stream) }) }
        else { Err(api_failure(Error::Open(result))) }
    }

    /// The caller retains this live byte array through the original policy and write.
    #[cfg(native_framework_libcore)]
    pub(crate) unsafe fn write_raw(&self, bytes: *const u8, length: usize, offset: i32, count: i32)
        -> WriteResult {
        write_region(&self.0, bytes, length, offset, count)
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn close_raw(&self) -> WriteResult { self.0.close() }

    /// # Safety
    /// Consumes one original reference, never a copied or reopened descriptor.
    pub unsafe fn from_owned_handle(stream: *const c_void) -> Self {
        Self(Arc::from_raw(stream.cast::<Stream>()))
    }
    /// # Safety
    /// The same owner's stream is retained throughout this call.
    pub unsafe fn from_borrowed_handle(stream: *const c_void) -> Self {
        Arc::increment_strong_count(stream.cast::<Stream>());
        Self::from_owned_handle(stream)
    }
    pub fn into_owned_handle(self) -> *const c_void { Arc::into_raw(self.0).cast() }
    pub fn as_raw(&self) -> *const c_void { Arc::as_ptr(&self.0).cast() }
    /// Original getFD: borrows the same canonical descriptor without dup/open.
    pub fn file_descriptor(&self) -> *const c_void { self.0.raw_descriptor() }
    pub fn write(&self, bytes: &[u8]) -> Result<(), Error> {
        let count = i32::try_from(bytes.len()).map_err(|_| Error::ArrayLength)?;
        Error::written(unsafe {
            write_region(&self.0, bytes.as_ptr(), bytes.len(), 0, count)
        })
    }
    pub fn sync(&self) -> bool {
        #[cfg(native_framework_libcore)]
        { self.0.descriptor.sync() }
        #[cfg(all(target_os = "android", not(native_framework_libcore)))]
        { unsafe { crate::native_file_descriptor::FileDescriptor::from_borrowed_raw(self.0.descriptor) }.sync() }
        #[cfg(not(target_os = "android"))]
        { unsafe { fd::native_file_descriptor_sync(self.0.descriptor) } }
    }
    #[cfg(native_framework_libcore)]
    pub fn sync_result(&self) -> Result<(), native_file_path_client::Failure> {
        if self.sync() { Ok(()) } else { Err(native_file_path_client::Failure::sync_failed()) }
    }
    pub fn sync_all(&self) -> std::io::Result<()> {
        if self.sync() { Ok(()) } else { Err(Error::Sync.into_io()) }
    }
    pub fn close(&self) -> Result<(), Error> { Error::written(self.0.close()) }
}
impl std::io::Write for FileOutputStream {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        FileOutputStream::write(self, bytes).map(|()| bytes.len()).map_err(Error::into_io)
    }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}
impl std::os::unix::io::AsRawFd for FileOutputStream {
    fn as_raw_fd(&self) -> std::os::unix::io::RawFd {
        #[cfg(native_framework_libcore)]
        { self.0.descriptor.get_int() }
        #[cfg(not(native_framework_libcore))]
        { unsafe { fd::native_file_descriptor_get(self.0.descriptor) } }
    }
}
/// - stream / owned close duty / same open attempt / finish, fail or last scope exit.
/// AtomicFile's Native callers own this bounded close duty. Scope exit closes
/// even when a plain stream alias escapes; the alias retains that same closed
/// stream. This local RAII constraint replaces Java's implicit GC retention.
#[derive(Debug)]
pub struct ScopedOutput(pub FileOutputStream);
impl ScopedOutput {
    pub fn close(&self) -> Result<(), Error> { self.0.close() }
    pub fn sync(&self) -> bool { self.0.sync() }
    pub fn sync_all(&self) -> std::io::Result<()> { self.0.sync_all() }
}
impl std::io::Write for ScopedOutput {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        std::io::Write::write(&mut self.0, bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}
impl std::os::unix::io::AsRawFd for ScopedOutput {
    fn as_raw_fd(&self) -> std::os::unix::io::RawFd {
        std::os::unix::io::AsRawFd::as_raw_fd(&self.0)
    }
}
impl Drop for ScopedOutput {
    fn drop(&mut self) { let _ = self.0.close(); }
}

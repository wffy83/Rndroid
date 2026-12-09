// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected UnixPath / Files / Unix(Secure)DirectoryStream in their original CoreOj owner.
//! Filesystem state and directory descriptors are never copied into a Provider image.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_core_libart::native_close_guard as guard;
use native_handler_runtime::CallbackFailure;
use std::{ffi::{c_void, CStr, CString}, sync::{Arc, Mutex}};
#[cfg(target_os = "android")]
mod read;
#[cfg(target_os = "android")]
pub use read::{read_all_bytes, with_utf8_reads};
/// UnixPath constructor normalization, retained without constructing a Java Path hierarchy.
pub fn normalized_path(units: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
    let path = Path { bytes: encoded(units)? };
    Ok(display(&path).encode_utf16().collect())
}

struct Path { bytes: Vec<u8> }
fn copy(bytes: &[u8]) -> Result<Vec<u8>, CallbackFailure> {
    let mut result = Vec::new();
    result.try_reserve_exact(bytes.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    result.extend_from_slice(bytes);
    Ok(result)
}
fn display(path: &Path) -> String { String::from_utf8_lossy(&path.bytes).into_owned() }
fn encoded(units: &[u16]) -> Result<Vec<u8>, CallbackFailure> {
    // UnixPath.normalizeAndCheck and its UTF-8 CharsetEncoder(REPORT), not File's
    // replacement encoding. Android's UnixFileSystem.normalizeNativePath is identity.
    fn invalid(input: &[u16], reason: &str) -> CallbackFailure {
        // InvalidPathException(input,reason) uses index=-1. getMessage appends the
        // original UTF-16 input verbatim; it is neither scalar-normalized nor lossy.
        let mut message: Vec<u16> = reason.to_utf16_vec();
        message.extend([58, 32]);
        message.extend_from_slice(input);
        native_throwable_sdk::runtime_exception_declared_message("java.nio.file.InvalidPathException", Some(&message))
    }
    if units.contains(&0) { return Err(invalid(units, "Nul character not allowed")); }
    // normalizeAndCheck runs BEFORE encode. A malformed encoder error therefore
    // contains its normalized String, while a checkNotNul error contains original input.
    let mut normalized = Vec::new();
    normalized.try_reserve_exact(units.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for unit in units {
        if *unit != 47 || normalized.last() != Some(&47) { normalized.push(*unit); }
    }
    if normalized.len() > 1 && normalized.last() == Some(&47) { normalized.pop(); }
    let string = String::from_utf16(&normalized).map_err(|_| invalid(&normalized,
        "Malformed input or input contains unmappable characters"))?;
    let bytes = string.as_bytes();
    let mut result = Vec::new();
    result.try_reserve_exact(bytes.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for byte in bytes {
        if *byte != b'/' || result.last() != Some(&b'/') { result.push(*byte); }
    }
    if result.len() > 1 && result.last() == Some(&b'/') { result.pop(); }
    Ok(result)
}
impl Path {
    fn syscalls(&self) -> CString {
        // UnixPath.getByteArrayForSysCalls maps an empty path to '.', without changing toString.
        CString::new(if self.bytes.is_empty() { &b"."[..] } else { &self.bytes }).unwrap()
    }
    fn resolve(&self, child: &[u8]) -> Result<Self, CallbackFailure> {
        if child.first() == Some(&b'/') || self.bytes.is_empty() { return Ok(Self { bytes: copy(child)? }); }
        if child.is_empty() { return Ok(Self { bytes: copy(&self.bytes)? }); }
        let separator = usize::from(self.bytes != b"/");
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(self.bytes.len() + separator + child.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        bytes.extend_from_slice(&self.bytes);
        if separator != 0 { bytes.push(b'/'); }
        bytes.extend_from_slice(child);
        Ok(Self { bytes })
    }
    fn is_directory(&self) -> bool {
        let path = self.syscalls();
        loop {
            let mut result = std::mem::MaybeUninit::<libc::stat64>::uninit();
            if unsafe { libc::stat64(path.as_ptr(), result.as_mut_ptr()) } == 0 {
                return u64::from(unsafe { result.assume_init() }.st_mode)
                    & u64::from(libc::S_IFMT) == u64::from(libc::S_IFDIR);
            }
            if errno() != libc::EINTR { return false; } // Files.isDirectory catches IOException only.
        }
    }
}
fn errno() -> i32 { std::io::Error::last_os_error().raw_os_error().unwrap_or(0) }
fn strerror(code: i32) -> String {
    unsafe { CStr::from_ptr(libc::strerror(code)) }.to_string_lossy().into_owned()
}
fn io_error(path: &Path, code: i32) -> CallbackFailure {
    // UnixException.translateToIOException's actual errno branches. These constructor
    // declarations are known here, not inferred later from formatted exceptions.
    let (class, reason) = match code {
        libc::EACCES => ("java.nio.file.AccessDeniedException", None),
        libc::ENOENT => ("java.nio.file.NoSuchFileException", None),
        libc::EEXIST => ("java.nio.file.FileAlreadyExistsException", None),
        libc::ELOOP => ("java.nio.file.FileSystemException", Some(format!("{} or unable to access attributes of symbolic link", strerror(code)))),
        _ => ("java.nio.file.FileSystemException", Some(strerror(code))),
    };
    let mut message = display(path);
    if let Some(reason) = reason { message.push_str(": "); message.push_str(&reason); }
    io_subclass(class, &message)
}
fn io_subclass(class: &str, message: &str) -> CallbackFailure {
    unsafe { native_throwable_sdk::constructor_failure(native_core_oj::native_throwable_sdk_owner::io_subclass_message(
        class, Some(&message.to_utf16_vec()))) }
}
fn iterator_error(original: CallbackFailure) -> DirectoryVisitError {
    if native_throwable_sdk::has_catch_membership(&original, native_throwable_sdk::CatchMembership::IOException) {
        if let Some(cause) = native_throwable_sdk::retained_cause(&original) {
            // Only a completed original constructor is DirectoryIteratorException.
            // A failed cause.toString/capture/allocation remains its actual failure.
            return match unsafe { native_throwable_sdk::runtime_exception_declared_cause_owned(
                "java.nio.file.DirectoryIteratorException", cause) } {
                Ok(error) => DirectoryVisitError::Iterator(error.into_callback_failure()),
                Err(error) => DirectoryVisitError::Failure(error),
            };
        }
    }
    DirectoryVisitError::Failure(original)
}
fn unix_error(code: i32) -> CallbackFailure {
    unsafe { native_throwable_sdk::constructor_failure(native_core_oj::native_throwable_text::exception_no_capture(
        Some(&strerror(code).to_utf16_vec()), "sun.nio.fs.UnixException")) }
}
fn close_fd(fd: i32) -> Result<(), CallbackFailure> {
    if unsafe { libc::close(fd) } == -1 {
        let code = errno();
        if code != libc::EINTR { return Err(unix_error(code)); }
    }
    Ok(())
}
fn report_finalizer(original: &CallbackFailure) {
    let message = native_throwable_sdk::callback_failure_to_string(original)
        .unwrap_or_else(|_| "NIO finalizer original Throwable could not be printed".to_utf16_vec());
    let text = format!("Uncaught exception thrown by finalizer: {}", String::from_utf16_lossy(&message));
    let text = CString::new(text.replace('\0', "\\0")).unwrap();
    unsafe {
        extern "C" { fn __android_log_write(priority: i32, tag: *const libc::c_char, message: *const libc::c_char) -> i32; }
        __android_log_write(6, b"System\0".as_ptr().cast(), text.as_ptr());
    }
}
fn warn_guard(guard: &guard::CloseGuard) -> bool {
    let Err(failure) = guard.warn_if_open() else { return true; };
    // A reporter exception exits the finalizer's warning step before closing the resource.
    let original = failure.callback_failure();
    if !original.is_null() {
        let original = unsafe { CallbackFailure::from_borrowed_handle(original) };
        report_finalizer(&original);
    }
    false
}
struct StreamState { dp: *mut libc::DIR, dfd: i32, closed: bool, iterator: bool, eof: bool }
unsafe impl Send for StreamState {}
struct DirectoryStream {
    path: Arc<Path>, state: Mutex<StreamState>,
    directory_guard: guard::CloseGuard, secure_guard: guard::CloseGuard,
}
impl DirectoryStream {
    fn open(path: Arc<Path>) -> Result<Arc<Self>, CallbackFailure> {
        let spelling = path.syscalls();
        let first = loop {
            let fd = unsafe { libc::open(spelling.as_ptr(), libc::O_RDONLY) };
            if fd >= 0 { break fd; }
            let code = errno();
            if code != libc::EINTR { return Err(if code == libc::ENOTDIR {
                io_subclass("java.nio.file.NotDirectoryException", &display(&path))
            } else { io_error(&path, code) }); }
        };
        let second = loop {
            let fd = unsafe { libc::dup(first) };
            if fd >= 0 { break fd; }
            let code = errno();
            if code != libc::EINTR { close_fd(first)?; return Err(io_error(&path, code)); }
        };
        let dp = unsafe { libc::fdopendir(first) };
        if dp.is_null() {
            let code = errno();
            close_fd(first)?;
            close_fd(second)?;
            return Err(if code == libc::ENOTDIR { io_subclass("java.nio.file.NotDirectoryException", &display(&path)) }
                else { io_error(&path, code) });
        }
        let stream = Arc::new(Self { path, state: Mutex::new(StreamState {
            dp, dfd: second, closed: false, iterator: false, eof: false }),
            directory_guard: guard::CloseGuard::get(), secure_guard: guard::CloseGuard::get() });
        stream.directory_guard.open_literal(guard::Closer::Close, None)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        stream.secure_guard.open_literal(guard::Closer::Close, None)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        Ok(stream)
    }
    fn begin(&self) -> Result<(), CallbackFailure> {
        let mut state = self.state.lock().unwrap();
        if state.closed { return Err(native_throwable_sdk::illegal_state_message(Some(
            &"Directory stream is closed".to_utf16_vec()))); }
        if state.iterator { return Err(native_throwable_sdk::illegal_state_message(Some(
            &"Iterator already obtained".to_utf16_vec()))); }
        state.iterator = true;
        Ok(())
    }
    fn next_entry(&self) -> Result<Option<Arc<Path>>, DirectoryVisitError> {
        loop {
            // Readdir and its borrowed dirent are protected against close. No foreign
            // filter/action or last APP reference release occurs under this short lock.
            let name = {
                let mut state = self.state.lock().unwrap();
                if state.eof { return Ok(None); }
                if state.closed { state.eof = true; return Ok(None); }
                unsafe { *libc::__errno() = 0; }
                let entry = unsafe { libc::readdir64(state.dp) };
                if entry.is_null() {
                    let code = errno();
                    if code == 0 { state.eof = true; return Ok(None); }
                    drop(state);
                    return Err(iterator_error(io_error(&self.path, code)));
                }
                let bytes = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }.to_bytes();
                copy(bytes).map_err(DirectoryVisitError::Failure)?
            };
            if name != b"." && name != b".." { return self.path.resolve(&name).map(|path| Some(Arc::new(path)))
                .map_err(DirectoryVisitError::Failure); }
        }
    }
    fn next(&self) -> Result<Option<Arc<Path>>, CallbackFailure> {
        self.next_entry().map_err(DirectoryVisitError::into_failure)
    }
    fn close_impl(&self, state: &mut StreamState) -> Result<bool, CallbackFailure> {
        if !state.closed {
            state.closed = true; // Original closeImpl commits before closedir, even on failure.
            if unsafe { libc::closedir(state.dp) } != 0 {
                let code = errno();
                if code != libc::EINTR {
                    return Err(native_throwable_sdk::io_message(Some(&strerror(code).to_utf16_vec())));
                }
            }
            self.directory_guard.close();
            Ok(true)
        } else { Ok(false) }
    }
    fn close(&self) -> Result<(), CallbackFailure> {
        let mut state = self.state.lock().unwrap();
        if self.close_impl(&mut state)? {
            close_fd(state.dfd)?; // Native dispatcher ignores EINTR, but retains other UnixException.
        }
        drop(state);
        self.secure_guard.close();
        Ok(())
    }
}
impl Drop for DirectoryStream {
    fn drop(&mut self) {
        if warn_guard(&self.secure_guard) {
            if let Err(original) = self.close() { report_finalizer(&original); }
        }
        if warn_guard(&self.directory_guard) {
            // UnixDirectoryStream.finalize closes only its own dp, not the outer
            // UnixSecureDirectoryStream's duplicate fd or CloseGuard.
            let result = {
                let mut state = self.state.lock().unwrap();
                self.close_impl(&mut state)
            };
            if let Err(original) = result { report_finalizer(&original); }
        }
    }
}

/// Native traversal retains the original distinction between checked open/close/action
/// failures and DirectoryIteratorException from readdir. No Java Files/Path/iterator
/// object escapes, and no exception class-name matching is used by native consumers.
pub enum DirectoryVisitError {
    /// The original readdir IOException wrapped as DirectoryIteratorException.
    Iterator(CallbackFailure),
    /// The unchanged open/close/action or non-IO allocation failure.
    Failure(CallbackFailure),
}
impl DirectoryVisitError {
    /// Transfers the original retained failure at a consumer's uncaught boundary.
    pub fn into_failure(self) -> CallbackFailure {
        match self { Self::Iterator(error) | Self::Failure(error) => error }
    }
}
/// Scoped native directory operation in the original Core IO owner. Entry paths and
/// basenames borrow only this call, in readdir order; callback failures are not wrapped.
/// UnixNativeDispatcher directory syscalls do not invoke BlockGuard disk-read policy.
/// File contents still use their existing Core readers and original policy boundaries.
pub fn for_each_directory_entry(path: &[u16], action: &mut dyn FnMut(&[u16], &[u16])
    -> Result<(), CallbackFailure>) -> Result<(), DirectoryVisitError> {
    let path = Path { bytes: encoded(path).map_err(DirectoryVisitError::Failure)? };
    let stream = DirectoryStream::open(Arc::new(path)).map_err(DirectoryVisitError::Failure)?;
    let result = (|| {
        stream.begin().map_err(DirectoryVisitError::Failure)?;
        while let Some(path) = stream.next_entry()? {
            let name = path.bytes.rsplit(|byte| *byte == b'/').next().unwrap_or(&[]);
            let name: Vec<u16> = String::from_utf8_lossy(name).encode_utf16().collect();
            let path: Vec<u16> = display(&path).encode_utf16().collect();
            action(&path, &name).map_err(DirectoryVisitError::Failure)?;
        }
        Ok(())
    })();
    match (result, stream.close()) {
        (result, Ok(())) => result,
        (Ok(()), Err(close)) => Err(DirectoryVisitError::Failure(close)),
        (Err(DirectoryVisitError::Iterator(primary)), Err(close)) => {
            if let Some(readout) = native_throwable_sdk::borrowed_readout(&primary) {
                if let Some(cause) = native_throwable_sdk::retained_cause(&close) {
                    return Err(match unsafe { native_throwable_sdk::add_suppressed(readout, cause) } {
                        Ok(()) => DirectoryVisitError::Iterator(primary),
                        Err(error) => DirectoryVisitError::Failure(error),
                    });
                }
            }
            Err(DirectoryVisitError::Failure(native_throwable_sdk::suppress_close(primary, close)))
        }
        (Err(DirectoryVisitError::Failure(primary)), Err(close)) =>
            Err(DirectoryVisitError::Failure(native_throwable_sdk::suppress_close(primary, close))),
    }
}
// API: M:java.io.File#toPath()
unsafe extern "C" fn retain_path(value: *const c_void) { Arc::increment_strong_count(value.cast::<Path>()); }
// API: M:java.io.File#toPath()
unsafe extern "C" fn release_path(value: *const c_void) { drop(Arc::from_raw(value.cast::<Path>())); }
// API: M:java.nio.file.Files#newDirectoryStream(java.nio.file.Path)
unsafe extern "C" fn retain_stream(value: *const c_void) { Arc::increment_strong_count(value.cast::<DirectoryStream>()); }
// API: M:java.nio.file.Files#newDirectoryStream(java.nio.file.Path)
unsafe extern "C" fn release_stream(value: *const c_void) { drop(Arc::from_raw(value.cast::<DirectoryStream>())); }
fn path_reference(value: Arc<Path>) -> Reference { unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(), retain_path, release_path) } }
fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    match result { Ok(()) => std::ptr::null_mut(), Err(original) => original.into_owned_handle() }
}

/// File.toPath's actual UnixPath construction, not a second File normalization algorithm.
/// # Safety
/// text is a readable String span; output is writable.
// API: M:java.io.File#toPath()
#[no_mangle]
pub unsafe extern "C" fn native_nio_file_to_path(text: *const u16, length: usize, output: *mut Reference) -> *mut c_void {
    let units = if length == 0 { &[][..] } else { std::slice::from_raw_parts(text, length) };
    complete(encoded(units).map(|bytes| output.write(path_reference(Arc::new(Path { bytes })))))
}
/// Original UnixPath.resolve(String).
/// # Safety
/// owner is a live Path; present child spans length units; output is writable.
// API: M:java.nio.file.Path#resolve(String)
#[no_mangle]
pub unsafe extern "C" fn native_nio_path_resolve(owner: *const c_void, child: *const u16,
    length: usize, present: bool, output: *mut Reference) -> *mut c_void {
    complete((|| {
        if !present { return Err(native_throwable_sdk::null_pointer_failure()); }
        let units = if length == 0 { &[][..] } else { std::slice::from_raw_parts(child, length) };
        let child = encoded(units)?;
        output.write(path_reference(Arc::new((*owner.cast::<Path>()).resolve(&child)?)));
        Ok(())
    })())
}
/// Original Files.isDirectory with default follow-links, including IOException→false.
/// # Safety
/// owner borrows a live Path.
// API: M:java.nio.file.Files#isDirectory(java.nio.file.Path,java.nio.file.LinkOption...)
#[no_mangle]
pub unsafe extern "C" fn native_nio_path_is_directory(owner: *const c_void) -> bool { (*owner.cast::<Path>()).is_directory() }
/// Original createDirectory with no FileAttribute arguments (mode0777 subject to umask).
/// # Safety
/// owner borrows a live Path.
// API: M:java.nio.file.Files#createDirectory(java.nio.file.Path,java.nio.file.attribute.FileAttribute<?>...)
#[no_mangle]
pub unsafe extern "C" fn native_nio_path_create_directory(owner: *const c_void) -> *mut c_void {
    let path = &*owner.cast::<Path>();
    let spelling = path.syscalls();
    loop {
        if libc::mkdir(spelling.as_ptr(), 0o777) == 0 { return std::ptr::null_mut(); }
        let code = errno();
        if code != libc::EINTR { return io_error(path, if code == libc::EISDIR { libc::EEXIST } else { code }).into_owned_handle(); }
    }
}
/// Original actual UnixSecureDirectoryStream allocation, preserving both owned descriptors.
/// # Safety
/// owner is a live Path and output is writable.
// API: M:java.nio.file.Files#newDirectoryStream(java.nio.file.Path)
#[no_mangle]
pub unsafe extern "C" fn native_nio_directory_stream_open(owner: *const c_void, output: *mut Reference) -> *mut c_void {
    Arc::increment_strong_count(owner.cast::<Path>());
    complete(DirectoryStream::open(Arc::from_raw(owner.cast::<Path>())).map(|stream| {
        output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(stream).cast(), retain_stream, release_stream) });
    }))
}
/// Original once-only DirectoryStream.iterator gate.
/// # Safety
/// owner borrows a live directory stream.
// API: M:java.lang.Iterable#iterator()
#[no_mangle]
pub unsafe extern "C" fn native_nio_directory_stream_begin(owner: *const c_void) -> *mut c_void {
    complete((*owner.cast::<DirectoryStream>()).begin())
}
/// Original iterator read, before the caller's filter callback (outside the stream read lock).
/// # Safety
/// owner is live and begin succeeded; present/output are writable.
// API: M:java.util.Iterator#hasNext(), M:java.util.Iterator#next()
#[no_mangle]
pub unsafe extern "C" fn native_nio_directory_stream_next(owner: *const c_void,
    output: *mut Reference, present: *mut bool) -> *mut c_void {
    complete((*owner.cast::<DirectoryStream>()).next().map(|value| {
        *present = value.is_some();
        if let Some(value) = value { output.write(path_reference(value)); }
    }))
}
/// Original explicit stream close; failures retain their real IOException and prefix.
/// # Safety
/// owner borrows a live directory stream.
// API: M:java.io.Closeable#close()
#[no_mangle]
pub unsafe extern "C" fn native_nio_directory_stream_close(owner: *const c_void) -> *mut c_void {
    complete((*owner.cast::<DirectoryStream>()).close())
}

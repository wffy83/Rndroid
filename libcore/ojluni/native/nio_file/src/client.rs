// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! java.nio.file selected API reader. No filesystem engine/descriptors/state live in the APP.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
/// Original immutable UnixPath capability.
#[derive(Clone)]
pub struct Path(Reference);
/// Original UnixSecureDirectoryStream, with explicit close and same-owner finalization.
#[derive(Clone)]
pub struct DirectoryStream(Reference);
extern "C" {
    fn native_nio_file_to_path(text: *const u16, length: usize, output: *mut Reference) -> *mut c_void;
    fn native_nio_path_resolve(owner: *const c_void, child: *const u16, length: usize,
        present: bool, output: *mut Reference) -> *mut c_void;
    fn native_nio_path_is_directory(owner: *const c_void) -> bool;
    fn native_nio_path_create_directory(owner: *const c_void) -> *mut c_void;
    fn native_nio_directory_stream_open(owner: *const c_void, output: *mut Reference) -> *mut c_void;
    fn native_nio_directory_stream_begin(owner: *const c_void) -> *mut c_void;
    fn native_nio_directory_stream_next(owner: *const c_void, output: *mut Reference, present: *mut bool) -> *mut c_void;
    fn native_nio_directory_stream_close(owner: *const c_void) -> *mut c_void;
}
fn checked(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
impl Path {
    /// Original File.toPath, retaining File.getPath's exact UTF-16 input.
    pub fn from_file(file: &native_file_path_client::FilePath) -> Result<Self, CallbackFailure> {
        let units = file.as_utf16();
        let mut output = std::mem::MaybeUninit::uninit();
        checked(unsafe { native_nio_file_to_path(units.as_ptr(), units.len(), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original resolve(String), not File(File,String) (absolute child keeps its own path).
    pub fn resolve(&self, child: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        checked(unsafe { native_nio_path_resolve(self.0.as_ptr(), child.map_or(std::ptr::null(), <[u16]>::as_ptr),
            child.map_or(0, <[u16]>::len), child.is_some(), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original default-follow-links Files.isDirectory, with its IOException→false branch.
    pub fn is_directory(&self) -> Result<bool, CallbackFailure> { Ok(unsafe { native_nio_path_is_directory(self.0.as_ptr()) }) }
    /// Original Files.createDirectory with no attributes; EEXIST is not a false success.
    pub fn create_directory(&self) -> Result<(), CallbackFailure> { checked(unsafe { native_nio_path_create_directory(self.0.as_ptr()) }) }
}
impl DirectoryStream {
    /// Open the real directory. No materialized File.list array or synthetic empty result.
    pub fn open(path: &Path) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        checked(unsafe { native_nio_directory_stream_open(path.0.as_ptr(), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Selected original filtered iteration. Only checked IOException from filter.accept
    /// is wrapped as DirectoryIteratorException; the action's exceptions are not wrapped.
    /// The actual source callbacks execute after readdir's read lock has been released.
    pub fn for_each_filtered(&self, mut filter: impl FnMut(&Path) -> Result<bool, CallbackFailure>,
        mut accept: impl FnMut(&Path) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        checked(unsafe { native_nio_directory_stream_begin(self.0.as_ptr()) })?;
        loop {
            let mut present = false;
            let mut output = std::mem::MaybeUninit::uninit();
            checked(unsafe { native_nio_directory_stream_next(self.0.as_ptr(), output.as_mut_ptr(), &mut present) })?;
            if !present { return Ok(()); }
            let entry = Path(unsafe { output.assume_init() });
            let accepted = filter(&entry).map_err(|original| {
                if native_throwable_sdk::has_catch_membership(&original, native_throwable_sdk::CatchMembership::IOException) {
                    native_throwable_sdk::runtime_exception_declared_cause("java.nio.file.DirectoryIteratorException", &original)
                } else { original }
            })?;
            if accepted { accept(&entry)?; }
        }
    }
    /// Same explicit close, independent from this SDK Reference's final drop.
    pub fn close(&self) -> Result<(), CallbackFailure> { checked(unsafe { native_nio_directory_stream_close(self.0.as_ptr()) }) }
    /// Original try-with-resources around exactly the selected iteration. Suppression mutates
    /// the original primary Throwable; neither error is recreated from its display text.
    pub fn with_filtered_entries(path: &Path,
        filter: impl FnMut(&Path) -> Result<bool, CallbackFailure>,
        accept: impl FnMut(&Path) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        let stream = Self::open(path)?;
        let result = stream.for_each_filtered(filter, accept);
        let close = stream.close();
        match (result, close) {
            (Ok(()), result) => result,
            (Err(primary), Ok(())) => Err(primary),
            (Err(primary), Err(close)) => {
                match (native_throwable_sdk::borrowed_readout(&primary), native_throwable_sdk::retained_cause(&close)) {
                    (Some(primary_view), Some(close_cause)) => {
                        unsafe { native_throwable_sdk::add_suppressed(primary_view, close_cause)?; }
                        Err(primary)
                    }
                    _ => Err(CallbackFailure::new(UnpairedSuppression { primary, close })),
                }
            }
        }
    }
}
#[derive(Debug)]
struct UnpairedSuppression { primary: CallbackFailure, close: CallbackFailure }
impl std::fmt::Display for UnpairedSuppression {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let _ = &self.close;
        output.write_str("NIO try-with-resources original opaque failure cannot expose Throwable suppression")
    }
}
impl std::error::Error for UnpairedSuppression {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.primary) }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow C client for the single AndroidX core FileProvider owner DSO.
//!
//! Settings provides only its same-Context reverse calls. The DSO owns the one Java-equivalent
//! `sCache`, each instance/path strategy and every attach error/cause until explicit release.

use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlResourceParser;
use std::error::Error;
use std::ffi::c_void;
use std::fmt::{self, Display};
use std::os::unix::ffi::OsStrExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::ptr::NonNull;

type ResolveReply =
    unsafe extern "C" fn(*mut c_void, u32, *mut c_void, *mut c_void, u32, *const u8, usize);
type ResolveCallback = unsafe extern "C" fn(
    *mut c_void,
    *const u8,
    usize,
    *const u8,
    usize,
    *mut c_void,
    ResolveReply,
);
type CacheReply = unsafe extern "C" fn(*mut c_void, u32, *const u8, usize, *mut c_void, u32);
type CacheCallback = unsafe extern "C" fn(*mut c_void, bool, *mut c_void, CacheReply);
type StringSink = unsafe extern "C" fn(*mut c_void, *const u8, usize);

extern "C" {
    fn native_androidx_file_provider_new() -> *mut c_void;
    fn native_androidx_file_provider_on_create(instance: *mut c_void) -> bool;
    fn native_androidx_file_provider_after_super_attach(
        instance: *mut c_void,
        exported: bool,
        grant_uri_permissions: bool,
        authority: *const u8,
        authority_len: usize,
        context: *mut c_void,
        resolve_callback: Option<ResolveCallback>,
        cache_callback: Option<CacheCallback>,
    ) -> *mut c_void;
    fn native_androidx_file_provider_result_kind(result: *const c_void) -> u32;
    fn native_androidx_file_provider_result_source_operation(result: *const c_void) -> u32;
    fn native_androidx_file_provider_result_failure_clone(result: *const c_void) -> *mut c_void;
    fn native_androidx_file_provider_result_message(
        result: *const c_void,
        context: *mut c_void,
        sink: StringSink,
    );
    fn native_androidx_file_provider_result_cause(
        result: *const c_void,
        context: *mut c_void,
        sink: StringSink,
    ) -> bool;
    fn native_androidx_file_provider_result_release(result: *mut c_void);
    fn native_androidx_file_provider_release(instance: *mut c_void);
}

/// The two nullable results and transferred parser returned by original PM/XML operations.
pub enum PathsDocument {
    /// `resolveContentProvider(GET_META_DATA)` returned null.
    MissingProvider,
    /// `ProviderInfo.loadXmlMetaData` returned null.
    MissingXml,
    /// One owned original Resources XML cursor; transfer to the DSO exactly once.
    Parser(XmlResourceParser),
}

/// The exact reverse-Context producer failure, or an explicitly unpaired Host error.
#[derive(Debug)]
pub enum SourceFailure {
    /// The original producer's retained failure and its operation position. The operation is
    /// evidence of where it arose, never an inferred exception class.
    Original {
        operation: u32,
        failure: CallbackFailure,
    },
    /// Existing Host ERROR carried only text; original Throwable metadata is not available.
    UnpairedHost { operation: u32, diagnostic: String },
    /// A malformed narrow callback boundary, not an Android exception.
    Bridge(&'static str),
}

impl Display for SourceFailure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original { failure, .. } => Display::fmt(failure, out),
            Self::UnpairedHost { diagnostic, .. } => out.write_str(diagnostic),
            Self::Bridge(diagnostic) => out.write_str(diagnostic),
        }
    }
}
impl Error for SourceFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Original { failure, .. } => Some(failure),
            _ => None,
        }
    }
}

/// Only original FileProvider's reached Context callbacks. The image adapter must call its
/// attached Provider Context, not an Application/Host-created replacement Context.
pub trait FileProviderContext {
    /// Actual Context PM resolve → second getter → `ProviderInfo.loadXmlMetaData` sequence.
    fn resolve_paths_xml(
        &mut self,
        authority: &str,
        key: &str,
    ) -> Result<PathsDocument, SourceFailure>;
    /// Original `Context.getCacheDir` only at a `<cache-path>` start tag.
    fn get_cache_dir(&mut self) -> Result<PathBuf, SourceFailure>;
    /// Original Context.getFilesDir only at a `<files-path>` START_TAG.
    fn get_files_dir(&mut self) -> Result<Option<PathBuf>, SourceFailure>;
}

fn decode_utf8(pointer: *const u8, length: usize) -> Result<String, &'static str> {
    if length == 0 {
        return Ok(String::new());
    }
    if pointer.is_null() {
        return Err("FileProvider callback string is null");
    }
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(pointer, length) })
        .map(str::to_owned)
        .map_err(|_| "FileProvider callback string is not UTF-8")
}

// SAFETY: The owner calls this synchronously before after-super attach returns. The borrowed
// context is a live `&mut C`; the reply copies message bytes or adopts the transferred parser
// immediately. Panic is converted to an explicit bridge failure, never unwound across C.
unsafe extern "C" fn resolve<C: FileProviderContext>(
    context: *mut c_void,
    authority: *const u8,
    authority_len: usize,
    key: *const u8,
    key_len: usize,
    reply_context: *mut c_void,
    reply: ResolveReply,
) {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        if context.is_null() {
            return Err(SourceFailure::Bridge("FileProvider Context is null"));
        }
        let authority = decode_utf8(authority, authority_len).map_err(SourceFailure::Bridge)?;
        let key = decode_utf8(key, key_len).map_err(SourceFailure::Bridge)?;
        (&mut *context.cast::<C>()).resolve_paths_xml(&authority, &key)
    }));
    match outcome {
        Ok(Ok(PathsDocument::MissingProvider)) => reply(
            reply_context,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            0,
        ),
        Ok(Ok(PathsDocument::MissingXml)) => reply(
            reply_context,
            1,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            0,
        ),
        Ok(Ok(PathsDocument::Parser(parser))) => reply(
            reply_context,
            2,
            parser.into_raw(),
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            0,
        ),
        Ok(Err(SourceFailure::Original { operation, failure })) => reply(
            reply_context,
            3,
            std::ptr::null_mut(),
            failure.into_owned_handle(),
            operation,
            std::ptr::null(),
            0,
        ),
        Ok(Err(SourceFailure::UnpairedHost {
            operation,
            diagnostic,
        })) => {
            let diagnostic = format!(
                "Provider Host reverse operation {operation} returned untyped error: {diagnostic}"
            );
            reply(
                reply_context,
                4,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                diagnostic.as_ptr(),
                diagnostic.len(),
            );
        }
        Ok(Err(SourceFailure::Bridge(diagnostic))) => {
            reply(
                reply_context,
                4,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                diagnostic.as_ptr(),
                diagnostic.len(),
            );
        }
        Err(_) => {
            let error = b"FileProvider Context XML callback panicked";
            reply(
                reply_context,
                4,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
                error.as_ptr(),
                error.len(),
            );
        }
    }
}

// SAFETY: Same synchronous callback contract; raw path bytes preserve non-UTF-8 filenames and
// are borrowed only during the owner's immediate reply copy.
unsafe extern "C" fn cache_dir<C: FileProviderContext>(
    context: *mut c_void,
    files: bool,
    reply_context: *mut c_void,
    reply: CacheReply,
) {
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        if context.is_null() {
            return Err(SourceFailure::Bridge("FileProvider Context is null"));
        }
        let context = &mut *context.cast::<C>();
        if files { context.get_files_dir() } else { context.get_cache_dir().map(Some) }
    }));
    match outcome {
        Ok(Ok(Some(path))) => {
            let bytes = path.as_os_str().as_bytes();
            reply(
                reply_context,
                0,
                bytes.as_ptr(),
                bytes.len(),
                std::ptr::null_mut(),
                0,
            );
        }
        Ok(Ok(None)) => reply(reply_context, 3, std::ptr::null(), 0, std::ptr::null_mut(), 0),
        Ok(Err(SourceFailure::Original { operation, failure })) => reply(
            reply_context,
            1,
            std::ptr::null(),
            0,
            failure.into_owned_handle(),
            operation,
        ),
        Ok(Err(SourceFailure::UnpairedHost {
            operation,
            diagnostic,
        })) => {
            let diagnostic = format!(
                "Provider Host reverse operation {operation} returned untyped error: {diagnostic}"
            );
            reply(
                reply_context,
                2,
                diagnostic.as_ptr(),
                diagnostic.len(),
                std::ptr::null_mut(),
                0,
            );
        }
        Ok(Err(SourceFailure::Bridge(diagnostic))) => {
            reply(
                reply_context,
                2,
                diagnostic.as_ptr(),
                diagnostic.len(),
                std::ptr::null_mut(),
                0,
            );
        }
        Err(_) => {
            let error = b"FileProvider Context cache-dir callback panicked";
            reply(
                reply_context,
                2,
                error.as_ptr(),
                error.len(),
                std::ptr::null_mut(),
                0,
            );
        }
    }
}

/// Original AndroidX error category retained by the DSO outcome lease.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureKind {
    /// Original `SecurityException` for exported ProviderInfo.
    Exported,
    /// Original `SecurityException` when grantUriPermissions is false.
    NoGrantUriPermissions,
    /// Original `IllegalArgumentException` for null resolved ProviderInfo.
    MissingProvider,
    /// Original `IllegalArgumentException` for null XML metadata.
    MissingXml,
    /// Original `IllegalArgumentException` for empty configured root name.
    EmptyRootName,
    /// Original `IllegalArgumentException` wrapping canonical-path IOException.
    CanonicalPath,
    /// Original `IllegalArgumentException` wrapping XmlPullParserException.
    XmlSyntax,
    /// Actual Context/Package/Resources callback failure; not a missing-provider null.
    Source,
    /// Resources cursor owner error outside FileProvider's parser catch boundary.
    XmlResource,
    /// Newly reached path kind whose original Context producer is not paired.
    UnsupportedPathTag,
    /// File pathname construction failed before canonical I/O; no IOException wrapping.
    FilePath,
    /// Canonical failure outside the IOException catch; policy failures retain original readout.
    CanonicalOutsideCatch,
    /// Native Context path bytes could not reproduce the original Java File pathname.
    NonUnicodeContextPath,
    /// Native bridge invariant, not an Android exception equivalence.
    Bridge,
    /// Native owner panic, not an Android exception equivalence.
    Panic,
    /// Unrecognized same-version owner/client result code; no compatibility fallback.
    Unknown,
}

fn kind(value: u32) -> FailureKind {
    match value {
        1 => FailureKind::Exported,
        2 => FailureKind::NoGrantUriPermissions,
        3 => FailureKind::MissingProvider,
        4 => FailureKind::MissingXml,
        5 => FailureKind::EmptyRootName,
        6 => FailureKind::CanonicalPath,
        7 => FailureKind::XmlSyntax,
        8 => FailureKind::Source,
        9 => FailureKind::XmlResource,
        10 => FailureKind::UnsupportedPathTag,
        11 => FailureKind::Bridge,
        12 => FailureKind::Panic,
        13 => FailureKind::FilePath,
        14 => FailureKind::CanonicalOutsideCatch,
        15 => FailureKind::NonUnicodeContextPath,
        _ => FailureKind::Unknown,
    }
}

unsafe extern "C" fn receive_string(context: *mut c_void, value: *const u8, length: usize) {
    if context.is_null() {
        return;
    }
    let output = &mut *context.cast::<String>();
    *output = if length == 0 {
        String::new()
    } else if value.is_null() {
        "FileProvider owner returned a null string pointer".to_owned()
    } else {
        match std::str::from_utf8(std::slice::from_raw_parts(value, length)) {
            Ok(value) => value.to_owned(),
            Err(_) => "FileProvider owner returned non-UTF-8 string bytes".to_owned(),
        }
    };
}

/// One owned error result; its original canonical/XML cause remains in the DSO until drop.
pub struct FileProviderFailure {
    result: NonNull<c_void>,
    failure: CallbackFailure,
}

impl FileProviderFailure {
    /// Returns the original error class boundary or explicit Native gap category.
    pub fn kind(&self) -> FailureKind {
        kind(unsafe { native_androidx_file_provider_result_kind(self.result.as_ptr()) })
    }
    /// Original reverse-Context operation: 0 for a local FileProvider branch or Native gap.
    pub fn source_operation(&self) -> u32 {
        unsafe { native_androidx_file_provider_result_source_operation(self.result.as_ptr()) }
    }
    /// Clone the retained failure. Original Context failures keep their same Handler lease,
    /// uncaught readout and cause; FileProvider-created errors retain their owner error object.
    pub fn failure(&self) -> &CallbackFailure {
        &self.failure
    }
    /// Original exception message, or an explicit Native bridge diagnostic.
    pub fn message(&self) -> String {
        let mut value = String::new();
        unsafe {
            native_androidx_file_provider_result_message(
                self.result.as_ptr(),
                (&mut value as *mut String).cast(),
                receive_string,
            );
        }
        value
    }
    /// Formatted diagnostic for a FileProvider-wrapped canonical/XML cause, if any. This is
    /// not `Throwable.getMessage`; the typed source and its lifetime remain in `failure()`.
    pub fn cause_diagnostic(&self) -> Option<String> {
        let mut value = String::new();
        let present = unsafe {
            native_androidx_file_provider_result_cause(
                self.result.as_ptr(),
                (&mut value as *mut String).cast(),
                receive_string,
            )
        };
        present.then_some(value)
    }
}

impl fmt::Debug for FileProviderFailure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("FileProviderFailure")
            .field("kind", &self.kind())
            .field("message", &self.message())
            .finish()
    }
}
impl Display for FileProviderFailure {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.message())
    }
}
impl Error for FileProviderFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.failure)
    }
}
impl Drop for FileProviderFailure {
    fn drop(&mut self) {
        unsafe {
            native_androidx_file_provider_result_release(self.result.as_ptr());
        }
    }
}

/// Client-side failure of the owner boundary itself; no original exception is claimed.
#[derive(Debug)]
pub enum ClientError {
    /// DSO constructor or attach did not produce its required owned result.
    MissingLease,
    /// Exact owner-reported AndroidX or explicit Native-gap error.
    Attach(FileProviderFailure),
}
impl Display for ClientError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingLease => out.write_str("FileProvider owner did not return a lease"),
            Self::Attach(error) => Display::fmt(error, out),
        }
    }
}
impl Error for ClientError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Attach(failure) => Some(failure),
            Self::MissingLease => None,
        }
    }
}

/// One AndroidX FileProvider instance; clone is deliberately unsupported.
pub struct FileProvider(NonNull<c_void>);

impl FileProvider {
    /// Construct the original default FileProvider before its base attach call.
    pub fn new() -> Result<Self, ClientError> {
        NonNull::new(unsafe { native_androidx_file_provider_new() })
            .map(Self)
            .ok_or(ClientError::MissingLease)
    }

    /// Default `onCreate`, invoked *inside* `ContentProvider.attachInfo` before override checks.
    pub fn on_create_during_super_attach(&self) -> bool {
        unsafe { native_androidx_file_provider_on_create(self.0.as_ptr()) }
    }

    /// Tail of original FileProvider.attachInfo, only after base attach/onCreate has run.
    /// `context` must be the same retained Provider Context from the ATTACH host pair.
    pub fn after_super_attach<C: FileProviderContext>(
        &mut self,
        exported: bool,
        grant_uri_permissions: bool,
        authority: &str,
        context: &mut C,
    ) -> Result<(), ClientError> {
        let raw = unsafe {
            native_androidx_file_provider_after_super_attach(
                self.0.as_ptr(),
                exported,
                grant_uri_permissions,
                authority.as_ptr(),
                authority.len(),
                (context as *mut C).cast(),
                Some(resolve::<C>),
                Some(cache_dir::<C>),
            )
        };
        let result = NonNull::new(raw).ok_or(ClientError::MissingLease)?;
        if unsafe { native_androidx_file_provider_result_kind(result.as_ptr()) } == 0 {
            unsafe {
                native_androidx_file_provider_result_release(result.as_ptr());
            }
            Ok(())
        } else {
            let handle =
                unsafe { native_androidx_file_provider_result_failure_clone(result.as_ptr()) };
            let Some(handle) = NonNull::new(handle) else {
                unsafe { native_androidx_file_provider_result_release(result.as_ptr()) };
                return Err(ClientError::MissingLease);
            };
            Err(ClientError::Attach(FileProviderFailure {
                result,
                failure: unsafe { CallbackFailure::from_owned_handle(handle.as_ptr()) },
            }))
        }
    }
}
impl Drop for FileProvider {
    fn drop(&mut self) {
        unsafe {
            native_androidx_file_provider_release(self.0.as_ptr());
        }
    }
}

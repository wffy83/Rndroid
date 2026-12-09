// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Single process-shared AndroidX core FileProvider owner for Native APP images.
//!
//! Only the reached attach/path-strategy path is exported. Its Java `sCache` is one DSO static;
//! APP images link a narrow C client and never statically copy this owner or its roots.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod owner;

use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlResourceParser;
use owner::{AttachError, FileProvider, PathsDocument};
use std::error::Error;
use std::ffi::{c_void, OsString};
use std::fmt::Display;
use std::os::unix::ffi::OsStringExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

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

enum Failure {
    Original(AttachError<SourceError>),
    Bridge(String),
    Panic,
}

struct Outcome {
    kind: u32,
    source_operation: u32,
    failure: Option<CallbackFailure>,
    cause_diagnostic: Option<String>,
}

#[derive(Debug)]
enum SourceError {
    Original {
        operation: u32,
        failure: CallbackFailure,
    },
    Unpaired {
        operation: u32,
        diagnostic: String,
    },
}
impl SourceError {
    fn bridge(diagnostic: impl Into<String>) -> Self {
        Self::Unpaired {
            operation: 0,
            diagnostic: diagnostic.into(),
        }
    }
}
impl Display for SourceError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Original { failure, .. } => Display::fmt(failure, out),
            Self::Unpaired { diagnostic, .. } => out.write_str(diagnostic),
        }
    }
}
impl Error for SourceError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Original { failure, .. } => Some(failure),
            Self::Unpaired { .. } => None,
        }
    }
}

struct XmlReplyState {
    result: Option<Result<PathsDocument, SourceError>>,
    invalid: bool,
}

// SAFETY: The APP callback invokes this synchronously while XmlReplyState is live. Every owned
// parser handle is adopted immediately, including malformed/duplicate responses, so later
// transport errors cannot leak it. No Rust panic crosses the callback ABI.
unsafe extern "C" fn receive_xml(
    context: *mut c_void,
    state: u32,
    parser_raw: *mut c_void,
    failure_raw: *mut c_void,
    operation: u32,
    error: *const u8,
    error_len: usize,
) {
    let parser = XmlResourceParser::adopt(parser_raw);
    let failure = if failure_raw.is_null() {
        None
    } else {
        Some(CallbackFailure::from_owned_handle(failure_raw))
    };
    if context.is_null() {
        drop(parser);
        drop(failure);
        return;
    }
    let output = &mut *context.cast::<XmlReplyState>();
    let result = match (state, parser, failure) {
        (0, None, None) if error_len == 0 && operation == 0 => {
            Some(Ok(PathsDocument::MissingProvider))
        }
        (1, None, None) if error_len == 0 && operation == 0 => Some(Ok(PathsDocument::MissingXml)),
        (2, Some(parser), None) if error_len == 0 && operation == 0 => {
            Some(Ok(PathsDocument::Parser(parser)))
        }
        (3, None, Some(failure)) if error_len == 0 && (1..=5).contains(&operation) => {
            Some(Err(SourceError::Original { operation, failure }))
        }
        (4, None, None) if error_len == 0 && operation == 0 => Some(Err(SourceError::Unpaired {
            operation,
            diagnostic: String::new(),
        })),
        (4, None, None) if !error.is_null() && operation == 0 => Some(Err(SourceError::Unpaired {
            operation,
            diagnostic: String::from_utf8_lossy(std::slice::from_raw_parts(error, error_len))
                .into_owned(),
        })),
        (_, parser, failure) => {
            drop(parser);
            drop(failure);
            None
        }
    };
    if output.result.is_some() {
        output.invalid = true;
    }
    if let Some(result) = result {
        output.result = Some(result);
    } else {
        output.invalid = true;
    }
}

fn resolve(
    context: *mut c_void,
    callback: ResolveCallback,
    authority: &str,
    key: &str,
) -> Result<PathsDocument, SourceError> {
    let mut reply = XmlReplyState {
        result: None,
        invalid: false,
    };
    unsafe {
        callback(
            context,
            authority.as_ptr(),
            authority.len(),
            key.as_ptr(),
            key.len(),
            (&mut reply as *mut XmlReplyState).cast(),
            receive_xml,
        );
    }
    if reply.invalid {
        return Err(SourceError::bridge(
            "FileProvider XML callback violated transfer protocol".to_owned(),
        ));
    }
    reply
        .result
        .ok_or_else(|| SourceError::bridge("FileProvider XML callback omitted its result"))?
}

struct PathReplyState {
    result: Option<Result<Option<PathBuf>, SourceError>>,
    invalid: bool,
}

// SAFETY: Same synchronous callback contract as XML; path/error bytes are copied before return.
unsafe extern "C" fn receive_cache(
    context: *mut c_void,
    state: u32,
    data: *const u8,
    len: usize,
    failure_raw: *mut c_void,
    operation: u32,
) {
    let failure = if failure_raw.is_null() {
        None
    } else {
        Some(CallbackFailure::from_owned_handle(failure_raw))
    };
    if context.is_null() {
        drop(failure);
        return;
    }
    let output = &mut *context.cast::<PathReplyState>();
    let result = match (state, failure) {
        (0, None) if !data.is_null() && operation == 0 => Some(Ok(Some(PathBuf::from(
            OsString::from_vec(std::slice::from_raw_parts(data, len).to_vec()),
        )))),
        (3, None) if data.is_null() && len == 0 && operation == 0 => Some(Ok(None)),
        (1, Some(failure)) if len == 0 && (1..=5).contains(&operation) => {
            Some(Err(SourceError::Original { operation, failure }))
        }
        (2, None) if len == 0 && operation == 0 => Some(Err(SourceError::Unpaired {
            operation,
            diagnostic: String::new(),
        })),
        (2, None) if !data.is_null() && operation == 0 => Some(Err(SourceError::Unpaired {
            operation,
            diagnostic: String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned(),
        })),
        _ => None,
    };
    if output.result.is_some() {
        output.invalid = true;
    }
    if let Some(result) = result {
        output.result = Some(result);
    } else {
        output.invalid = true;
    }
}

fn context_directory(context: *mut c_void, files: bool, callback: CacheCallback) -> Result<Option<PathBuf>, SourceError> {
    let mut reply = PathReplyState {
        result: None,
        invalid: false,
    };
    unsafe {
        callback(
            context,
            files,
            (&mut reply as *mut PathReplyState).cast(),
            receive_cache,
        );
    }
    if reply.invalid {
        return Err(SourceError::bridge(
            "FileProvider cache-dir callback violated protocol".to_owned(),
        ));
    }
    reply
        .result
        .ok_or_else(|| SourceError::bridge("FileProvider cache-dir callback omitted its result"))?
}

/// # Safety
/// Returns one owned FileProvider instance; the client must release it exactly once.
#[no_mangle]
pub unsafe extern "C" fn native_androidx_file_provider_new() -> *mut c_void {
    Box::into_raw(Box::new(FileProvider::new())).cast()
}

/// # Safety
/// `instance` is one live owner instance. This method has no Context side effects.
#[no_mangle]
pub unsafe extern "C" fn native_androidx_file_provider_on_create(instance: *mut c_void) -> bool {
    instance
        .cast::<FileProvider>()
        .as_ref()
        .map(FileProvider::on_create_during_super_attach)
        .unwrap_or(false)
}

/// # Safety
/// `instance` is one live owner instance; `authority` addresses `authority_len` bytes for this
/// call; callbacks and their Context remain valid through the synchronous call. The APP has
/// already run `ContentProvider.attachInfo` and its virtual `onCreate` at the original point.
/// Returns an owned result lease, released with `native_androidx_file_provider_result_release`.
#[no_mangle]
pub unsafe extern "C" fn native_androidx_file_provider_after_super_attach(
    instance: *mut c_void,
    exported: bool,
    grant_uri_permissions: bool,
    authority: *const u8,
    authority_len: usize,
    context: *mut c_void,
    resolve_callback: Option<ResolveCallback>,
    cache_callback: Option<CacheCallback>,
) -> *mut c_void {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let provider = instance
            .cast::<FileProvider>()
            .as_mut()
            .ok_or_else(|| Failure::Bridge("FileProvider instance is null".to_owned()))?;
        let authority = if authority_len == 0 {
            ""
        } else {
            if authority.is_null() {
                return Err(Failure::Bridge("FileProvider authority is null".to_owned()));
            }
            std::str::from_utf8(std::slice::from_raw_parts(authority, authority_len))
                .map_err(|_| Failure::Bridge("FileProvider authority is not UTF-8".to_owned()))?
        };
        provider
            .after_super_attach(
                exported,
                grant_uri_permissions,
                authority,
                |authority, key| {
                    let callback = resolve_callback.ok_or_else(|| {
                        SourceError::bridge("FileProvider XML callback is missing")
                    })?;
                    resolve(context, callback, authority, key)
                },
                |files| {
                    let callback = cache_callback.ok_or_else(|| {
                        SourceError::bridge("FileProvider cache-dir callback is missing")
                    })?;
                    context_directory(context, files, callback)
                },
            )
            .map_err(Failure::Original)
    }));
    let outcome = match result {
        Ok(Ok(())) => Outcome {
            kind: 0,
            source_operation: 0,
            failure: None,
            cause_diagnostic: None,
        },
        Ok(Err(failure)) => outcome_from_failure(failure),
        Err(_) => outcome_from_failure(Failure::Panic),
    };
    Box::into_raw(Box::new(outcome)).cast()
}

fn failure_kind(failure: &Failure) -> u32 {
    match failure {
        Failure::Original(AttachError::Exported) => 1,
        Failure::Original(AttachError::NoGrantUriPermissions) => 2,
        Failure::Original(AttachError::MissingProvider(_)) => 3,
        Failure::Original(AttachError::MissingXml) => 4,
        Failure::Original(AttachError::EmptyRootName) => 5,
        Failure::Original(AttachError::CanonicalPath { .. }) => 6,
        Failure::Original(AttachError::XmlSyntax(_)) => 7,
        Failure::Original(AttachError::Source(_)) => 8,
        Failure::Original(AttachError::Environment(_)) => 8,
        Failure::Original(AttachError::XmlResource(_)) => 9,
        Failure::Original(AttachError::UnsupportedPathTag(_)) => 10,
        Failure::Original(AttachError::FilePath(_)) => 13,
        Failure::Original(AttachError::CanonicalOutsideCatch(_)) => 14,
        Failure::Original(AttachError::NonUnicodeContextPath) => 15,
        Failure::Bridge(_) => 11,
        Failure::Panic => 12,
    }
}

#[derive(Debug)]
struct NativeBoundaryError(String);
impl Display for NativeBoundaryError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.0)
    }
}
impl Error for NativeBoundaryError {}

fn outcome_from_failure(failure: Failure) -> Outcome {
    let kind = failure_kind(&failure);
    let source_operation = match &failure {
        Failure::Original(AttachError::Source(SourceError::Original { operation, .. })) => {
            *operation
        }
        _ => 0,
    };
    let cause_diagnostic = match &failure {
        Failure::Original(AttachError::CanonicalPath { cause, .. }) => Some(cause.to_string()),
        Failure::Original(AttachError::XmlSyntax(cause)) => Some(cause.to_string()),
        _ => None,
    };
    // An original reverse-Context failure crosses this owner unchanged. Other variants are
    // created at the original FileProvider throw point and retain their owned error/cause in
    // Handler's existing failure lease; no Rust vtable is passed through the C interface.
    let retained = match failure {
        Failure::Original(AttachError::Source(SourceError::Original { failure, .. })) => failure,
        Failure::Original(AttachError::Environment(original)) => original,
        Failure::Original(AttachError::Exported) => native_throwable_sdk::security_message(
            Some(&"Provider must not be exported".to_utf16_vec())),
        Failure::Original(AttachError::NoGrantUriPermissions) => native_throwable_sdk::security_message(
            Some(&"Provider must grant uri permissions".to_utf16_vec())),
        Failure::Original(AttachError::MissingProvider(authority)) =>
            native_throwable_sdk::illegal_argument_message(Some(
                &format!("Couldn't find meta-data for provider with authority {authority}")
                    .to_utf16_vec())),
        Failure::Original(AttachError::MissingXml) => native_throwable_sdk::illegal_argument_message(
            Some(&"Missing android.support.FILE_PROVIDER_PATHS meta-data".to_utf16_vec())),
        Failure::Original(AttachError::EmptyRootName) => native_throwable_sdk::illegal_argument_message(
            Some(&"Name must not be empty".to_utf16_vec())),
        Failure::Original(AttachError::FilePath(error)) => file_failure(error.into()),
        Failure::Original(AttachError::CanonicalPath { path, cause }) => {
            let mut message = "Failed to resolve canonical path for ".to_utf16_vec();
            message.extend_from_slice(path.as_utf16());
            let original = file_failure(cause);
            match native_throwable_sdk::retained_cause(&original) {
                Some(cause) => native_throwable_sdk::illegal_argument_message_cause(Some(&message), cause),
                None => original,
            }
        },
        Failure::Original(AttachError::CanonicalOutsideCatch(error)) => file_failure(error),
        Failure::Original(error) => CallbackFailure::new(error),
        Failure::Bridge(message) => CallbackFailure::new(NativeBoundaryError(message)),
        Failure::Panic => CallbackFailure::new(NativeBoundaryError(
            "Native FileProvider owner panicked".to_owned(),
        )),
    };
    Outcome {
        kind,
        source_operation,
        failure: Some(retained),
        cause_diagnostic,
    }
}

fn file_failure(error: native_file_path_client::OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}

/// # Safety
/// `result` is a live lease from after-super attach, not yet released.
#[no_mangle]
pub unsafe extern "C" fn native_androidx_file_provider_result_kind(result: *const c_void) -> u32 {
    match result.cast::<Outcome>().as_ref() {
        Some(outcome) => outcome.kind,
        None => 11,
    }
}

/// # Safety
/// `result` is a live lease; 0 means this error was created by FileProvider itself or the
/// Native bridge. Nonzero is only the original reverse-Context producer position.
#[no_mangle]
pub unsafe extern "C" fn native_androidx_file_provider_result_source_operation(
    result: *const c_void,
) -> u32 {
    result
        .cast::<Outcome>()
        .as_ref()
        .map_or(0, |outcome| outcome.source_operation)
}

/// # Safety
/// `result` is a live error lease. Returns one independently owned shared Handler failure
/// reference; the caller must adopt/release it exactly once. A source failure is the *same*
/// original lease, not a newly captured exception.
#[no_mangle]
pub unsafe extern "C" fn native_androidx_file_provider_result_failure_clone(
    result: *const c_void,
) -> *mut c_void {
    result
        .cast::<Outcome>()
        .as_ref()
        .and_then(|outcome| outcome.failure.as_ref())
        .map_or(std::ptr::null_mut(), |failure| {
            failure.clone().into_owned_handle()
        })
}

/// # Safety
/// `result` is a live lease; the sink consumes a borrowed UTF-8 view synchronously and must not
/// retain its pointer. Original canonical/XML cause remains owned by the result until release.
#[no_mangle]
pub unsafe extern "C" fn native_androidx_file_provider_result_message(
    result: *const c_void,
    context: *mut c_void,
    sink: StringSink,
) {
    let message = result
        .cast::<Outcome>()
        .as_ref()
        .and_then(|outcome| outcome.failure.as_ref())
        .map_or_else(
            || "FileProvider result lease has no failure".to_owned(),
            ToString::to_string,
        );
    sink(context, message.as_ptr(), message.len());
}

/// # Safety
/// Same result/sink rules as `result_message`. This is a formatted diagnostic, not the cause's
/// `Throwable.getMessage`; the actual typed cause stays retained in the shared failure lease.
/// Returns false without invoking the sink only when FileProvider did not wrap a cause.
#[no_mangle]
pub unsafe extern "C" fn native_androidx_file_provider_result_cause(
    result: *const c_void,
    context: *mut c_void,
    sink: StringSink,
) -> bool {
    if let Some(message) = result
        .cast::<Outcome>()
        .as_ref()
        .and_then(|outcome| outcome.cause_diagnostic.as_ref())
    {
        sink(context, message.as_ptr(), message.len());
        true
    } else {
        false
    }
}

/// # Safety
/// `result` is an owned lease returned by after-super attach, released exactly once.
#[no_mangle]
pub unsafe extern "C" fn native_androidx_file_provider_result_release(result: *mut c_void) {
    if !result.is_null() {
        drop(Box::from_raw(result.cast::<Outcome>()));
    }
}

/// # Safety
/// `instance` is one owned FileProvider instance, released exactly once after all callbacks.
#[no_mangle]
pub unsafe extern "C" fn native_androidx_file_provider_release(instance: *mut c_void) {
    if !instance.is_null() {
        drop(Box::from_raw(instance.cast::<FileProvider>()));
    }
}

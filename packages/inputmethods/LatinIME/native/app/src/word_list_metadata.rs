// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/dictionarypack/WordListMetadata.java
// Copyright (C) 2011 The Android Open Source Project

//! The APP's original immutable WordListMetadata and completion of the same
//! incoming ContentValues. No Framework map or SQL state is copied here.
use native_content_values_client::ContentValues;
use native_handler_runtime::CallbackFailure;

pub(crate) enum MetadataFailure {
    BadFormat(CallbackFailure),
    Other(CallbackFailure),
}
impl From<CallbackFailure> for MetadataFailure {
    fn from(value: CallbackFailure) -> Self { Self::Other(value) }
}
fn units(value: &str) -> Vec<u16> { value.encode_utf16().collect() }

pub(crate) fn complete_with_defaults(values: &ContentValues) -> Result<(), MetadataFailure> {
    // Original get(id)==null || get(locale)==null short-circuit, not getAsString
    // or containsKey. An existing null receives a default just like an absent key.
    if values.is_null(Some(&units("id")))? || values.is_null(Some(&units("locale")))? {
        return Err(MetadataFailure::BadFormat(bad_format()));
    }
    enum DefaultValue { Integer(i32), Text(&'static str) }
    use DefaultValue::{Integer, Text};
    for (key, value) in [("pendingid", Integer(0)), ("type", Integer(2)),
        ("status", Integer(3)), ("description", Text("")), ("filename", Text("_")),
        ("url", Text("")), ("date", Integer(0)), ("rawChecksum", Text("")),
        ("remainingRetries", Integer(2)), ("checksum", Text("")),
        ("filesize", Integer(0)), ("version", Integer(1)),
        ("formatversion", Integer(86_736_212)), ("flags", Integer(0))] {
        let key = units(key);
        if values.is_null(Some(&key))? {
            match value {
                Integer(value) => values.put_integer(Some(&key), Some(value))?,
                Text(value) => values.put_string(Some(&key), Some(&units(value)))?,
            }
        }
    }
    Ok(())
}

pub(crate) struct WordListMetadata {
    pub(crate) id: Vec<u16>,
    // Original downloadable metadata/type selection is read by the positive
    // installation branch, which this packaged raw-metadata-absent path does not enter.
    #[allow(dead_code)]
    pub(crate) kind: i32,
    pub(crate) description: Vec<u16>,
    pub(crate) last_update: i64,
    pub(crate) file_size: i64,
    pub(crate) raw_checksum: Option<Vec<u16>>,
    pub(crate) checksum: Vec<u16>,
    pub(crate) retry_count: i32,
    pub(crate) local_filename: Vec<u16>,
    pub(crate) remote_filename: Vec<u16>,
    pub(crate) version: i32,
    pub(crate) format_version: i32,
    #[allow(dead_code)]
    pub(crate) flags: i32,
    pub(crate) locale: Vec<u16>,
}
impl WordListMetadata {
    pub(crate) fn from_values(values: &ContentValues) -> Result<Self, CallbackFailure> {
        // Preserve every read and the original retryCount unboxing failure
        // before the later local/remote/version/flags/locale reads and check.
        let id = values.get_as_string(Some(&units("id")))?;
        let kind = values.get_as_integer(Some(&units("type")))?;
        let description = values.get_as_string(Some(&units("description")))?;
        let last_update = values.get_as_long(Some(&units("date")))?;
        let file_size = values.get_as_long(Some(&units("filesize")))?;
        let raw_checksum = values.get_as_string(Some(&units("rawChecksum")))?;
        let checksum = values.get_as_string(Some(&units("checksum")))?;
        let retry_count = values.get_as_integer(Some(&units("remainingRetries")))?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let local_filename = values.get_as_string(Some(&units("filename")))?;
        let remote_filename = values.get_as_string(Some(&units("url")))?;
        let version = values.get_as_integer(Some(&units("version")))?;
        let format_version = values.get_as_integer(Some(&units("formatversion")))?;
        let flags = values.get_as_integer(Some(&units("flags")))?;
        let locale = values.get_as_string(Some(&units("locale")))?;
        match (id, kind, description, last_update, file_size, checksum,
            local_filename, remote_filename, version, format_version, flags, locale) {
            (Some(id), Some(kind), Some(description), Some(last_update), Some(file_size),
                Some(checksum), Some(local_filename), Some(remote_filename), Some(version),
                Some(format_version), Some(flags), Some(locale)) => Ok(Self { id, kind,
                    description, last_update, file_size, raw_checksum, checksum, retry_count,
                    local_filename, remote_filename, version, format_version, flags, locale }),
            _ => Err(native_throwable_sdk::illegal_argument_message(None)),
        }
    }
}

fn bad_format() -> CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    use native_throwable_text_abi::{CatchMembership, Description};
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    // BadFormatException() calls the real shared Exception constructor. Only
    // its APP class identity is supplied here, with an external resident root.
    let trace = unsafe { native_stack_trace_capture() };
    let root = unsafe { leaf::native_throwable_leaf_create(Description::utf16(
        "com.android.inputmethod.dictionarypack.BadFormatException", None)
        .with_catch_membership(CatchMembership::Other).with_parcel_exception_code(0), trace) };
    let readout = BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
        describe: None, print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        unknown_host: false, dead_system: false, thread_death: false,
        runtime_exception: false, java_error: false,
    } };
    unsafe { native_throwable_sdk::constructor_failure(ConstructorResult {
        reference: ThrowableReference { data: root, retain: leaf::native_throwable_leaf_retain,
            release: leaf::native_throwable_leaf_release, readout },
        failure: std::ptr::null_mut(),
    }) }
}

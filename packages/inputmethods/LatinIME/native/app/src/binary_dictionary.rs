// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/BinaryDictionary.java
// Copyright (C) 2008 The Android Open Source Project

//! Original BinaryDictionary fields and selected loading/flush/close calls.
//! All binary formats, mmap buffers, native policies and dictionary algorithms
//! remain in the existing libjni_latinime; this APP owns only its original handle.
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use std::{ffi::{c_char, c_void, CString}, ptr::NonNull, sync::Mutex};

#[repr(C)]
struct AttributeView { key: *const c_char, value: *const c_char }
extern "C" {
    fn native_latinime_binary_dictionary_open(path: *const c_char,
        offset: i64, length: i64, updatable: bool) -> *mut c_void;
    fn native_latinime_binary_dictionary_create_memory(format: i64, locale: *const c_char,
        attributes: *const AttributeView, count: usize) -> *mut c_void;
    fn native_latinime_binary_dictionary_info(dictionary: *const c_void,
        output: *mut c_char, capacity: i32);
    fn native_latinime_binary_dictionary_close(dictionary: *mut c_void);
    fn native_latinime_binary_dictionary_format_version(dictionary: *const c_void) -> i32;
    fn native_latinime_binary_dictionary_header_info(dictionary: *const c_void,
        size: *mut i32, version: *mut i32, context: *mut c_void,
        attribute: unsafe extern "C" fn(*mut c_void, *const i32, usize, *const i32, usize));
    fn native_latinime_binary_dictionary_flush(dictionary: *mut c_void,
        path: *const c_char, gc: bool) -> bool;
    fn native_latinime_binary_dictionary_needs_gc(dictionary: *mut c_void, minds_blocking: bool) -> bool;
    fn native_latinime_binary_dictionary_add_unigram(dictionary: *mut c_void,
        word: *const i32, count: i32, probability: i32, beginning: bool,
        not_word: bool, offensive: bool, timestamp: i32) -> bool;
    fn native_latinime_binary_dictionary_migrate(dictionary: *mut c_void,
        path: *const c_char, format: i64, log_context: *mut c_void,
        log: unsafe extern "C" fn(*mut c_void, *const c_char)) -> bool;
    // Existing platform String language boundary, with the original Android 14
    // GetStringUTFRegion/NewStringUTF algorithms and shared malformed-input log.
    fn native_platform_string_encoded_length(input: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(input: *const u16, length: usize, output: *mut c_char) -> usize;
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
}

struct Engine(NonNull<c_void>);
// Original ExpandableBinaryDictionary's reader/writer lock and Keyboard executor
// order the engine; BinaryDictionary's narrow field guard never escapes here.
unsafe impl Send for Engine {}
impl Drop for Engine {
    fn drop(&mut self) { unsafe { native_latinime_binary_dictionary_close(self.0.as_ptr()); } }
}
struct Fields { engine: Option<Engine>, has_updated: bool }
pub(crate) struct BinaryDictionary {
    fields: Mutex<Fields>,
    pub(crate) path: Vec<u16>,
    // Original Dictionary metadata and suggestion/edit-distance consumers.
    // Opening/loading/closing still retain these constructor values unchanged.
    #[allow(dead_code)]
    pub(crate) locale: Option<LocaleValue>,
    #[allow(dead_code)]
    pub(crate) dictionary_type: &'static str,
    #[allow(dead_code)]
    pub(crate) size: i64,
    #[allow(dead_code)]
    pub(crate) use_full_edit_distance: bool,
    updatable: bool,
}
impl BinaryDictionary {
    pub(crate) fn open(path: Vec<u16>, offset: i64, length: i64,
        full_edit_distance: bool, locale: Option<LocaleValue>, dictionary_type: &'static str,
        updatable: bool) -> Result<Self, CallbackFailure> {
        let encoded = utf16_to_native(&path);
        let engine = unsafe { receive_engine(native_latinime_binary_dictionary_open(
            encoded.as_ptr(), offset, length, updatable))? };
        Ok(Self { fields: Mutex::new(Fields { engine, has_updated: false }),
            path, locale, dictionary_type, size: length,
            use_full_edit_distance: full_edit_distance, updatable })
    }
    pub(crate) fn create_memory(path: Vec<u16>, full_edit_distance: bool,
        locale: Option<LocaleValue>, dictionary_type: &'static str, format: i64,
        attributes: &[(Vec<u16>, Vec<u16>)]) -> Result<Self, CallbackFailure> {
        let locale_text = locale.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .locale_string().map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, error)))?;
        let encoded = utf16_to_native(&locale_text);
        let text: Vec<_> = attributes.iter().map(|(key, value)|
            (utf16_to_native(key), utf16_to_native(value))).collect();
        let views: Vec<_> = text.iter().map(|(key, value)| AttributeView {
            key: key.as_ptr(), value: value.as_ptr() }).collect();
        let engine = unsafe { receive_engine(native_latinime_binary_dictionary_create_memory(
            format, encoded.as_ptr(), views.as_ptr(), views.len()))? };
        Ok(Self { fields: Mutex::new(Fields { engine, has_updated: false }),
            path, locale, dictionary_type, size: 0,
            use_full_edit_distance: full_edit_distance, updatable: true })
    }
    pub(crate) fn valid(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).engine.is_some()
    }
    pub(crate) fn format_version(&self) -> i32 {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        unsafe { native_latinime_binary_dictionary_format_version(raw(&fields)) }
    }
    pub(crate) fn header(&self)
        -> Result<Option<super::dictionary_header::DictionaryHeader>,
            super::dictionary_header::HeaderFailure> {
        // ABI-INTEROP: latinime_BinaryDictionary_getHeaderInfo
        unsafe extern "C" fn receive(context: *mut c_void, key: *const i32, key_length: usize,
            value: *const i32, value_length: usize) {
            // A zero-length original vector can have a null data pointer. Its
            // JNI counterpart was a distinct empty int[], not a null array.
            let key = if key_length == 0 { Vec::new() }
                else { std::slice::from_raw_parts(key, key_length).to_vec() };
            let value = if value_length == 0 { Vec::new() }
                else { std::slice::from_raw_parts(value, value_length).to_vec() };
            (*context.cast::<Vec<(Vec<i32>, Vec<i32>)>>()).push((key, value));
        }
        let mut size = 0;
        let mut version = 0;
        let mut attributes: Vec<(Vec<i32>, Vec<i32>)> = Vec::new();
        {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.engine.is_none() { return Ok(None); }
            // The original call first produces all int[] entries. Conversion
            // to String/DictionaryHeader follows after this synchronous borrow,
            // with no engine/storage guard spanning Throwable construction.
            unsafe { native_latinime_binary_dictionary_header_info(raw(&fields), &mut size,
                &mut version, (&mut attributes as *mut Vec<(Vec<i32>, Vec<i32>)>).cast(), receive); }
        }
        super::dictionary_header::DictionaryHeader::from_code_points(size, version,
            attributes).map(Some)
    }
    pub(crate) fn close(&self) {
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .engine.take();
        // The original close is synchronous and does not flush. No storage
        // guard spans engine destruction or its mmap/file releases.
        drop(retired);
    }
    pub(crate) fn needs_gc(&self, minds_blocking: bool) -> bool {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        unsafe { native_latinime_binary_dictionary_needs_gc(raw(&fields), minds_blocking) }
    }
    pub(crate) fn add_unigram(&self, word: &[u16], probability: i32,
        beginning: bool, not_word: bool, offensive: bool, timestamp: i32) -> bool {
        if word.is_empty() { return false; }
        let points = code_points(word);
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !unsafe { native_latinime_binary_dictionary_add_unigram(raw(&fields),
            points.as_ptr(), points.len() as i32, probability, beginning,
            not_word, offensive, timestamp) } { return false; }
        fields.has_updated = true;
        true
    }
    pub(crate) fn flush_if_updated(&self, with_gc: bool) -> Result<bool, CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let updated = fields.has_updated;
        if !with_gc && fields.engine.is_none() { return Ok(false); }
        drop(fields);
        if !updated { return Ok(true); }
        self.flush(with_gc)
    }
    pub(crate) fn flush(&self, with_gc: bool) -> Result<bool, CallbackFailure> {
        let path = utf16_to_native(&self.path);
        {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !unsafe { native_latinime_binary_dictionary_flush(raw(&fields), path.as_ptr(), with_gc) } {
                return Ok(false);
            }
        }
        // Original reopen closes first, then File/getAbsolutePath/length, then
        // resets hasUpdated before native open. Any failure preserves that prefix.
        self.close();
        let file = native_file_path_client::FilePath::new(Some(&self.path))
            .map_err(|error| file_failure(error.into()))?;
        let absolute = file.absolute_file().map_err(|error| file_failure(error.into()))?;
        let length = file.length().map_err(|error| file_failure(error.into()))?;
        let absolute = utf16_to_native(absolute.as_utf16());
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_updated = false;
        let engine = unsafe { receive_engine(native_latinime_binary_dictionary_open(
            absolute.as_ptr(), 0, length, self.updatable))? };
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).engine = engine;
        Ok(true)
    }
    pub(crate) fn migrate_to(&self, format: i32) -> Result<bool, CallbackFailure> {
        if !self.valid() { return Ok(false); }
        let mut migrating_path = self.path.clone();
        migrating_path.extend(".migrating".encode_utf16());
        let migrating = file(&migrating_path)?;
        if migrating.exists().map_err(|error| file_failure(error.into()))? {
            migrating.delete().map_err(|error| file_failure(error.into()))?;
            let mut text: Vec<u16> = "Previous migration attempt failed probably due to a crash. Giving up using the old dictionary ("
                .encode_utf16().collect();
            text.extend_from_slice(&self.path);
            text.extend(").".encode_utf16());
            log_error(&text)?;
            return Ok(false);
        }
        if !migrating.mkdir().map_err(|error| file_failure(error.into()))? {
            let mut text: Vec<u16> = "Cannot create a dir (".encode_utf16().collect();
            text.extend_from_slice(migrating.absolute_file()
                .map_err(|error| file_failure(error.into()))?.as_utf16());
            text.extend(") to record migration.".encode_utf16());
            log_error(&text)?;
            return Ok(false);
        }
        let result = (|| {
            let mut temporary_path = self.path.clone();
            temporary_path.extend(".migrate".encode_utf16());
            let encoded = utf16_to_native(&temporary_path);
            // ABI-INTEROP: latinime_BinaryDictionary_migrateNative
            unsafe extern "C" fn log(output: *mut c_void, text: *const c_char) {
                let length = native_string_utf_length(text);
                let mut message = vec![0_u16; length];
                native_platform_string_decode(text, message.as_mut_ptr());
                let failure = &mut *output.cast::<Option<CallbackFailure>>();
                if failure.is_none() {
                    *failure = native_log_output::info_nullable(native_log_output::MAIN,
                        Some(&"LatinIME:LogUtils".encode_utf16().collect::<Vec<_>>()),
                        Some(&message)).err();
                }
            }
            let mut failure: Option<CallbackFailure> = None;
            let migrated = {
                // The actual ExpandableBinaryDictionary caller holds its original
                // write lock; no dictionary callback is made by this diagnostic.
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                unsafe { native_latinime_binary_dictionary_migrate(raw(&fields), encoded.as_ptr(),
                    format as i64, (&mut failure as *mut Option<CallbackFailure>).cast(), log) }
            };
            if let Some(failure) = failure { return Err(failure); }
            if !migrated { return Ok(false); }
            self.close();
            let original = file(&self.path)?;
            let temporary = file(&temporary_path)?;
            if !delete_recursively(&original)? { return Ok(false); }
            if !rename_dictionary(&temporary, &original)? { return Ok(false); }
            let absolute = original.absolute_file().map_err(|error| file_failure(error.into()))?;
            let length = original.length().map_err(|error| file_failure(error.into()))?;
            let encoded = utf16_to_native(absolute.as_utf16());
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_updated = false;
            let engine = unsafe { receive_engine(native_latinime_binary_dictionary_open(
                encoded.as_ptr(), 0, length, self.updatable))? };
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).engine = engine;
            Ok(true)
        })();
        // Original finally: deletion runs on success/false/Throwable and may
        // replace that earlier result if the File operation itself throws.
        migrating.delete().map_err(|error| file_failure(error.into()))?;
        result
    }
}
pub(crate) fn file(path: &[u16]) -> Result<native_file_path_client::FilePath, CallbackFailure> {
    native_file_path_client::FilePath::new(Some(path)).map_err(|error| file_failure(error.into()))
}
pub(crate) fn delete_recursively(file: &native_file_path_client::FilePath) -> Result<bool, CallbackFailure> {
    if file.is_directory().map_err(|error| file_failure(error.into()))? {
        if let Some(children) = file.list_files().map_err(|error| file_failure(error.into()))? {
            for child in children { delete_recursively(&child)?; }
        }
    }
    file.delete().map_err(|error| file_failure(error.into()))
}
fn rename_dictionary(from: &native_file_path_client::FilePath,
    to: &native_file_path_client::FilePath) -> Result<bool, CallbackFailure> {
    if from.is_file().map_err(|error| file_failure(error.into()))? {
        return from.rename_to(to).map_err(|error| file_failure(error.into()));
    } else if from.is_directory().map_err(|error| file_failure(error.into()))? {
        let name = from.name();
        let new_name = to.name();
        if to.exists().map_err(|error| file_failure(error.into()))? { return Ok(false); }
        let children = from.list_files().map_err(|error| file_failure(error.into()))?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for child in children {
            if !child.is_file().map_err(|error| file_failure(error.into()))? { continue; }
            let old = child.name();
            // Pattern.quote/Matcher.quoteReplacement make this exact UTF-16
            // first-literal substitution; neither argument is a regex program.
            let match_at = if name.is_empty() { Some(0) } else {
                old.windows(name.len()).position(|part| part == name)
            };
            let replacement = if let Some(start) = match_at {
                let mut text = old[..start].to_vec();
                text.extend_from_slice(new_name);
                text.extend_from_slice(&old[start + name.len()..]);
                text
            } else { old.to_vec() };
            let target = from.child(Some(&replacement)).map_err(|error| file_failure(error.into()))?;
            if !child.rename_to(&target).map_err(|error| file_failure(error.into()))? { return Ok(false); }
        }
        return from.rename_to(to).map_err(|error| file_failure(error.into()));
    }
    Ok(false)
}
pub(crate) fn log_error(text: &[u16]) -> Result<(), CallbackFailure> {
    native_log_output::error_nullable(native_log_output::MAIN,
        Some(&"BinaryDictionary".encode_utf16().collect::<Vec<_>>()), Some(text)).map(|_| ())
}
fn raw(fields: &Fields) -> *mut c_void {
    fields.engine.as_ref().map_or(std::ptr::null_mut(), |engine| engine.0.as_ptr())
}
pub(crate) fn file_failure(error: native_file_path_client::OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(native) => CallbackFailure::new(native),
    }
}
unsafe fn receive_engine(raw: *mut c_void) -> Result<Option<Engine>, CallbackFailure> {
    let Some(pointer) = NonNull::new(raw) else { return Ok(None); };
    let engine = Engine(pointer);
    // The original three capped header strings make this message shorter than
    // 256 bytes. Preserve the original constructor log before exposing the handle.
    let mut output = [0 as c_char; 256];
    native_latinime_binary_dictionary_info(pointer.as_ptr(), output.as_mut_ptr(), 256);
    let length = native_string_utf_length(output.as_ptr());
    let mut text = vec![0_u16; length];
    native_platform_string_decode(output.as_ptr(), text.as_mut_ptr());
    native_log_output::info_nullable(native_log_output::MAIN,
        Some(&"LatinIME:LogUtils".encode_utf16().collect::<Vec<_>>()), Some(&text))?;
    Ok(Some(engine))
}

/// Original Android 14 JNI String boundary: the shared codec retains unpaired
/// surrogates and modified NUL, but encodes supplementary pairs in four bytes.
fn utf16_to_native(value: &[u16]) -> CString {
    let length = unsafe { native_platform_string_encoded_length(value.as_ptr(), value.len()) };
    let mut bytes = vec![0_u8; length + 1];
    unsafe { native_platform_string_encode(value.as_ptr(), value.len(), bytes.as_mut_ptr().cast()); }
    bytes.truncate(length);
    CString::new(bytes).expect("modified UTF-8 has no literal NUL")
}
fn code_points(value: &[u16]) -> Vec<i32> {
    let mut result = Vec::new();
    let mut position = 0;
    while position < value.len() {
        let first = value[position];
        position += 1;
        if (0xd800..=0xdbff).contains(&first) && position < value.len()
            && (0xdc00..=0xdfff).contains(&value[position]) {
            let second = value[position];
            position += 1;
            result.push(0x10000 + (((first as i32 - 0xd800) << 10) | (second as i32 - 0xdc00)));
        } else { result.push(first as i32); }
    }
    result
}

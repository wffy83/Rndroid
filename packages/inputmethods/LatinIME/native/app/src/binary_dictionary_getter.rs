// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/BinaryDictionaryGetter.java
// Copyright (C) 2011 The Android Open Source Project

//! BinaryDictionaryGetter's original cache selection, DictPackSettings and
//! resource fallback. DictionaryPack acquisition remains its actual consumer.
use super::{asset_file_address::AssetFileAddress,
    latin_ime::{LatinContext, LatinIME}, binary_dictionary::file_failure};
use native_file_path_client::FilePath;
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use std::collections::HashMap;
use std::sync::Arc;

struct FileAndMatchLevel { file: FilePath, match_level: i32 }

pub(crate) fn cached_word_lists(locale: &[u16], context: &LatinContext)
    -> Result<Vec<FilePath>, CallbackFailure> {
    let directories = super::dictionary_info::cached_directories(context)?;
    let Some(directories) = directories else { return Ok(Vec::new()); };
    // Original private HashMap: category uses String equality (including null),
    // and values have no insertion-order contract. Equal matches retain the
    // first actual directory/file encountered; only a closer match replaces it.
    let mut selected: HashMap<Option<Vec<u16>>, FileAndMatchLevel> = HashMap::new();
    for directory in directories {
        if !directory.is_directory().map_err(|error| file_failure(error.into()))? { continue; }
        let directory_locale = super::dictionary_info::word_list_id(directory.name())?;
        let level = super::dictionary_info::locale_match(Some(&directory_locale), Some(locale));
        if level < 10 { continue; }
        let words = directory.list_files().map_err(|error| file_failure(error.into()))?;
        let Some(words) = words else { continue; };
        for word in words {
            let category = super::dictionary_info::category(word.name())?;
            if selected.get(&category).map_or(true, |previous| previous.match_level < level) {
                selected.insert(category, FileAndMatchLevel { file: word, match_level: level });
            }
        }
    }
    Ok(selected.into_values().map(|selected| selected.file).collect())
}

struct DictPackSettings { preferences: Option<native_shared_preferences_client::NativeSharedPreferences> }
impl DictPackSettings {
    fn new(context: Option<&LatinContext>) -> Result<Self, CallbackFailure> {
        // This is the original named MODE_MULTI_PROCESS cache, not Settings'
        // default preferences nor an APP-owned enablement map.
        let preferences = match context {
            None => None,
            Some(context) => Some(context.object.base()?.shared_preferences(
                &"LatinImeDictPrefs".encode_utf16().collect::<Vec<_>>(), 4)?),
        };
        Ok(Self { preferences })
    }
    fn active(&self, id: &[u16]) -> Result<bool, CallbackFailure> {
        let Some(preferences) = &self.preferences else { return Ok(true); };
        // Existing SharedPreferences SDK accepts UTF-8 keys. Do not turn an
        // unpaired malformed transport value into an absent/default preference.
        let id = String::from_utf16(id).map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, error)))?;
        preferences.get_boolean(&id, true)
    }
}

pub(crate) fn dictionary_files(locale: &LocaleValue, context: &LatinContext,
    notify_dictionary_pack: bool) -> Result<Vec<AssetFileAddress>, CallbackFailure> {
    if notify_dictionary_pack {
        let resources = context.object.base()?.resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let has_default = super::dictionary_info::main_resource_if_available(&resources, locale)? != 0;
        super::binary_dictionary_file_dumper::download_dict_if_never_requested(
            locale, context, has_default)?;
        super::dictionary_info::move_staging_files_if_exists(context)?;
    }
    let locale_text = locale.locale_string().map_err(|error| CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Other, error)))?;
    let cached = cached_word_lists(&locale_text, context)?;
    let main_id = super::dictionary_info::main_dictionary_id(locale)?;
    let settings = DictPackSettings::new(Some(context))?;
    let mut found_main = false;
    let mut addresses = Vec::new();
    for cached in cached {
        let id = super::dictionary_info::word_list_id(cached.name())?;
        let can_use = cached.can_read().map_err(|error| file_failure(error.into()))?
            && can_use_dictionary_file(&cached, context)?;
        // Original main-file discovery precedes and is independent of whether
        // the user disabled that word list. Do not enable a fallback afterward.
        if can_use && super::dictionary_info::is_main_word_list_id(&id) { found_main = true; }
        if !settings.active(&id)? { continue; }
        if can_use {
            if let Some(address) = AssetFileAddress::from_filename(Some(cached.as_utf16()))? {
                addresses.push(address);
            }
        } else {
            let text = locale.locale_string().map_err(|error| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, error)))?;
            let mut message: Vec<u16> = "Found a cached dictionary file for ".encode_utf16().collect();
            message.extend_from_slice(&text);
            message.extend(" but cannot read or use it".encode_utf16());
            native_log_output::error_nullable(native_log_output::MAIN,
                Some(&"BinaryDictionaryGetter".encode_utf16().collect::<Vec<_>>()), Some(&message))?;
        }
    }
    if !found_main && settings.active(&main_id)? {
        let resources = context.object.base()?.resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let fallback_id = super::dictionary_info::main_resource(&resources, locale)?;
        if let Some(address) = load_fallback_resource(&context.object, fallback_id)? {
            addresses.push(address);
        }
    }
    Ok(addresses)
}

/// Original cached-file version gate. DecoderSpecificConstants enables it in
/// this product; the header still comes from the actual native dictionary file.
pub(crate) fn can_use_dictionary_file(file: &native_file_path_client::FilePath,
    context: &super::latin_ime::LatinContext) -> Result<bool, CallbackFailure> {
    use super::dictionary_header::{read_file, HeaderFailure};
    let header = match read_file(file, context) {
        Ok(header) => header,
        Err(HeaderFailure::Io(failure)) | Err(HeaderFailure::UnsupportedFormat(failure)) => {
            drop(failure);
            return Ok(false);
        },
        Err(HeaderFailure::Other(failure)) => return Err(failure),
    };
    let Some(version) = header.attribute(&"version".encode_utf16().collect::<Vec<_>>())
        else { return Ok(false); };
    match native_integer_client::parse_int(Some(version)) {
        Ok(version) => Ok(version >= 18),
        Err(failure) if native_throwable_sdk::has_catch_membership(&failure,
            native_throwable_sdk::CatchMembership::NumberFormat) => Ok(false),
        Err(failure) => Err(failure),
    }
}

fn error(message: &str) -> Result<(), CallbackFailure> {
    native_log_output::error_nullable(native_log_output::MAIN,
        Some(&"BinaryDictionaryGetter".encode_utf16().collect::<Vec<_>>()),
        Some(&message.encode_utf16().collect::<Vec<_>>()))?;
    Ok(())
}
pub(crate) fn load_fallback_resource(context: &Arc<LatinIME>, id: u32)
    -> Result<Option<AssetFileAddress>, CallbackFailure> {
    let resources = context.base()?.resources()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let descriptor = match resources.open_raw_resource_fd(id) {
        Ok(descriptor) => descriptor,
        Err(failure) if native_throwable_sdk::borrowed_readout(&failure)
            .map_or(false, |readout| readout.operations.runtime_exception) => {
            // Only the original RuntimeException catch, not Native/checked/Error.
            error(&format!("Resource not found: {}", id as i32))?;
            return Ok(None);
        },
        Err(failure) => return Err(failure),
    };
    let result = (|| {
        // Preserve Java argument order: ApplicationInfo.sourceDir first, then
        // getStartOffset and getLength, then the actual File.isFile predicate.
        let filename = context.base()?.application_source_directory()?;
        let offset = descriptor.start_offset();
        let length = descriptor.length();
        AssetFileAddress::from_filename_and_offset(filename.as_deref(), offset, length)
    })();
    // Original finally runs even after sourceDir/File failure; an unchecked
    // close failure replaces that result. This actual Resources producer always
    // returns the nonwrapped PFD whose close delegates IoUtils.closeQuietly:
    // checked IOException is consumed there, not reclassified from Native text.
    // Wrapped/other AFD producers require their original IOException catch fact
    // before they may be accepted by this selected constructor path.
    descriptor.close()?;
    result
}

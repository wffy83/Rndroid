// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DictionaryInfoUtils' original APP file naming and locale-match algorithms.
//! Filesystem access remains in the shared File owner, not std::fs in this APP.
use super::{binary_dictionary::{file, file_failure}, latin_ime::LatinContext};
use native_file_path_client::FilePath;
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use native_content_values_client::ContentValues;

fn locale_text(locale: &LocaleValue) -> Result<Vec<u16>, CallbackFailure> {
    locale.locale_string().map_err(|error| CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Other, error)))
}
/// Original getMainDictId's no-argument lower uses the process's real default
/// Locale, not the ROOT used by the separate raw-resource name lookup.
pub(crate) fn main_dictionary_id(locale: &LocaleValue) -> Result<Vec<u16>, CallbackFailure> {
    let text = locale_text(locale)?;
    let lowered = native_string_case_client::lowercase_default(&text)?;
    let mut id: Vec<u16> = "main:".encode_utf16().collect();
    id.extend_from_slice(lowered.as_deref().unwrap_or(&text));
    Ok(id)
}
fn raw_identifier(resources: &native_system_resources_client::Resources, name: &[u16])
    -> Result<u32, CallbackFailure> {
    // The actual selected resource names are valid UTF-16. The pre-existing
    // getIdentifier SDK takes UTF-8; malformed UTF-16 is an unpaired transport
    // boundary, not silently repaired or treated as an absent dictionary.
    let name = String::from_utf16(name).map_err(|error| CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::InvalidData, error)))?;
    resources.named_identifier(&name, "raw", "com.android.inputmethod.latin")
        .map_err(|error| error.into_callback_failure())
}
pub(crate) fn main_resource_if_available(resources: &native_system_resources_client::Resources,
    locale: &LocaleValue) -> Result<u32, CallbackFailure> {
    if !locale.country().map_err(CallbackFailure::new)?.is_empty() {
        let text = locale_text(locale)?;
        let root = LocaleValue::root();
        let lowered = native_string_case_client::lowercase_locale(&text, Some(&root))?;
        let mut name: Vec<u16> = "main_".encode_utf16().collect();
        name.extend_from_slice(lowered.as_deref().unwrap_or(&text));
        // DecoderSpecificConstants.DECODER_DICT_SUFFIX is the original empty suffix.
        let id = raw_identifier(resources, &name)?;
        if id != 0 { return Ok(id); }
    }
    let mut name: Vec<u16> = "main_".encode_utf16().collect();
    name.extend(locale.language().map_err(CallbackFailure::new)?);
    raw_identifier(resources, &name)
}
pub(crate) fn main_resource(resources: &native_system_resources_client::Resources,
    locale: &LocaleValue) -> Result<u32, CallbackFailure> {
    let id = main_resource_if_available(resources, locale)?;
    if id != 0 { return Ok(id); }
    raw_identifier(resources, &"main".encode_utf16().collect::<Vec<_>>())
}

fn code_point(text: &[u16], index: usize) -> (i32, usize) {
    let first = text[index];
    if (0xd800..=0xdbff).contains(&first) && index + 1 < text.len()
        && (0xdc00..=0xdfff).contains(&text[index + 1]) {
        (0x10000 + ((i32::from(first) - 0xd800) << 10)
            + i32::from(text[index + 1]) - 0xdc00, 2)
    } else { (i32::from(first), 1) }
}
fn append_code_point(output: &mut Vec<u16>, point: i32) -> Result<(), CallbackFailure> {
    if (0..=0xffff).contains(&point) { output.push(point as u16); }
    else if (0x10000..=0x10ffff).contains(&point) {
        let supplementary = (point - 0x10000) as u32;
        output.push((0xd800 + (supplementary >> 10)) as u16);
        output.push((0xdc00 + (supplementary & 0x3ff)) as u16);
    } else {
        return Err(native_throwable_sdk::illegal_argument_message(Some(&
            format!("Not a valid Unicode code point: 0x{:X}", point as u32)
                .encode_utf16().collect::<Vec<_>>())));
    }
    Ok(())
}
pub(crate) fn safe_filename(name: &[u16]) -> Vec<u16> {
    let mut result = Vec::new();
    let mut index = 0;
    while index < name.len() {
        let (point, width) = code_point(name, index);
        if (0x30..=0x39).contains(&point) || (0x41..=0x5a).contains(&point)
            || (0x61..=0x7a).contains(&point) || point == 0x5f {
            result.push(point as u16);
        } else {
            result.extend(format!("%{point:06x}").encode_utf16());
        }
        index += width;
    }
    result
}
pub(crate) fn word_list_id(filename: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
    let mut result = Vec::new();
    let mut index = 0;
    while index < filename.len() {
        let (point, width) = code_point(filename, index);
        if point != '%' as i32 {
            append_code_point(&mut result, point)?;
            index += width;
        } else {
            let begin = index + 1;
            let end = begin + 6;
            if end > filename.len() {
                return Err(native_throwable_sdk::string_index_out_of_bounds_message(Some(&
                    format!("begin {begin}, end {end}, length {}", filename.len())
                        .encode_utf16().collect::<Vec<_>>())));
            }
            let point = native_integer_client::parse_int_radix(Some(&filename[begin..end]), 16)?;
            append_code_point(&mut result, point)?;
            index = end;
        }
    }
    Ok(result)
}
fn category_parts(id: &[u16]) -> Vec<&[u16]> {
    // String.split(":") uses limit=0 and drops trailing empty entries. A
    // nonmatching empty String still returns its one empty element.
    let mut parts: Vec<_> = id.split(|unit| *unit == ':' as u16).collect();
    if parts.len() != 1 {
        while parts.last().map_or(false, |part| part.is_empty()) { parts.pop(); }
    }
    parts
}
pub(crate) fn category(filename: &[u16]) -> Result<Option<Vec<u16>>, CallbackFailure> {
    let id = word_list_id(filename)?;
    let parts = category_parts(&id);
    Ok(if parts.len() == 2 { Some(parts[0].to_vec()) } else { None })
}
pub(crate) fn is_main_word_list_id(id: &[u16]) -> bool {
    let parts = category_parts(id);
    parts.len() == 2 && parts[0] == "main".encode_utf16().collect::<Vec<_>>()
}
fn original_locale_parts(text: &[u16]) -> Vec<&[u16]> {
    // The positive limit=3 preserves trailing empty strings and leaves further
    // underscores inside the variant, exactly as LocaleUtils.getMatchLevel.
    text.splitn(3, |unit| *unit == '_' as u16).collect()
}
pub(crate) fn locale_match(reference: Option<&[u16]>, tested: Option<&[u16]>) -> i32 {
    let reference = match reference {
        None | Some([]) => return if tested.map_or(true, <[u16]>::is_empty) { 30 } else { 10 },
        Some(reference) => reference,
    };
    let Some(tested) = tested else { return 0; };
    let reference = original_locale_parts(reference);
    let tested = original_locale_parts(tested);
    if reference[0] != tested[0] { return 0; }
    if reference.len() == 1 { return if tested.len() == 1 { 30 } else { 15 }; }
    if tested.len() == 1 || reference[1] != tested[1] { return 3; }
    if reference.len() == 2 { return if tested.len() == 3 { 20 } else { 30 }; }
    if tested.len() == 2 || reference[2] != tested[2] { 6 } else { 30 }
}
pub(crate) fn top_directory(context: &LatinContext, name: &str)
    -> Result<FilePath, CallbackFailure> {
    // Original getFilesDir().toString + File.separator + child, not a second
    // Context directory lookup or a Native executable/resource path.
    let mut parent = context.object.base()?.files_directory_path()?;
    parent.push('/' as u16);
    parent.extend(name.encode_utf16());
    file(&parent)
}
pub(crate) fn cached_directories(context: &LatinContext)
    -> Result<Option<Vec<FilePath>>, CallbackFailure> {
    top_directory(context, "dicts")?.list_files().map_err(|error| file_failure(error.into()))
}
pub(crate) fn cache_directory(locale: &[u16], context: &LatinContext)
    -> Result<FilePath, CallbackFailure> {
    let directory = top_directory(context, "dicts")?.child(Some(&safe_filename(locale)))
        .map_err(|error| file_failure(error.into()))?;
    if !directory.exists().map_err(|error| file_failure(error.into()))?
        && !directory.mkdirs().map_err(file_failure)? {
        let mut message: Vec<u16> = "Could not create the directory for locale".encode_utf16().collect();
        message.extend_from_slice(locale);
        error(&message)?;
    }
    Ok(directory)
}
// Original BinaryDictionaryFileDumper cache destination on a real downloaded
// dictionary; currently only enumeration/notification and existing-file loading run.
#[allow(dead_code)]
pub(crate) fn cache_filename(id: &[u16], locale: &[u16], context: &LatinContext)
    -> Result<Vec<u16>, CallbackFailure> {
    // Argument order: escape id before entering getCacheDirectoryForLocale.
    let escaped_id = safe_filename(id);
    let directory = cache_directory(locale, context)?;
    let mut filename = directory.as_utf16().to_vec();
    filename.push('/' as u16);
    filename.extend_from_slice(&escaped_id);
    Ok(filename)
}
pub(crate) fn move_staging_files_if_exists(context: &LatinContext) -> Result<(), CallbackFailure> {
    let files = top_directory(context, "staging")?.list_files()
        .map_err(|error| file_failure(error.into()))?;
    let Some(files) = files else { return Ok(()); };
    for staging in files {
        let name = staging.name();
        let delimiter = ['_' as u16; 3];
        if !name.windows(3).any(|window| window == delimiter) {
            error(&"Staging file does not have ___ substring.".encode_utf16().collect::<Vec<_>>())?;
            continue;
        }
        let parts = split_staging_name(name);
        if parts.len() != 2 {
            let absolute = staging.absolute_file().map_err(|error| file_failure(error.into()))?;
            let mut message: Vec<u16> = "malformed staging file ".encode_utf16().collect();
            message.extend_from_slice(absolute.as_utf16());
            message.extend(". Deleting.".encode_utf16());
            error(&message)?;
            staging.delete().map_err(|error| file_failure(error.into()))?;
            continue;
        }
        let directory = cache_directory(parts[0], context)?;
        let cache = directory.child(Some(parts[1])).map_err(|error| file_failure(error.into()))?;
        // Original FileUtils.renameTo: destination delete first (bool ignored).
        cache.delete().map_err(|error| file_failure(error.into()))?;
        if !staging.rename_to(&cache).map_err(|error| file_failure(error.into()))? {
            let from = staging.absolute_file().map_err(|error| file_failure(error.into()))?;
            let to = cache.absolute_file().map_err(|error| file_failure(error.into()))?;
            let mut message: Vec<u16> = "Failed to rename from ".encode_utf16().collect();
            message.extend_from_slice(from.as_utf16());
            message.extend(" to ".encode_utf16());
            message.extend_from_slice(to.as_utf16());
            message.push('.' as u16);
            error(&message)?;
        }
    }
    Ok(())
}
fn split_staging_name(name: &[u16]) -> Vec<&[u16]> {
    let mut parts = Vec::new();
    let mut begin = 0;
    let mut index = 0;
    while index + 3 <= name.len() {
        if name[index..index + 3] == ['_' as u16; 3] {
            parts.push(&name[begin..index]);
            index += 3;
            begin = index;
        } else { index += 1; }
    }
    parts.push(&name[begin..]);
    while parts.last().map_or(false, |part| part.is_empty()) { parts.pop(); }
    parts
}
fn error(message: &[u16]) -> Result<(), CallbackFailure> {
    native_log_output::error_nullable(native_log_output::MAIN,
        Some(&"DictionaryInfoUtils".encode_utf16().collect::<Vec<_>>()), Some(message))?;
    Ok(())
}

/// Original APP DictionaryInfo values, not the database's Cursor state.
pub(crate) struct DictionaryInfo {
    id: Vec<u16>,
    locale: LocaleValue,
    description: Option<Vec<u16>>,
    filename: Option<Vec<u16>>,
    filesize: i64,
    modified_millis: i64,
    version: i32,
}
impl DictionaryInfo {
    pub(crate) fn id(&self) -> &[u16] { &self.id }
    pub(crate) fn values(&self) -> Result<ContentValues, CallbackFailure> {
        let values = ContentValues::new()?;
        values.put_string(Some(&"id".encode_utf16().collect::<Vec<_>>()), Some(&self.id))?;
        values.put_string(Some(&"locale".encode_utf16().collect::<Vec<_>>()),
            Some(&locale_text(&self.locale)?))?;
        values.put_string(Some(&"description".encode_utf16().collect::<Vec<_>>()),
            self.description.as_deref())?;
        values.put_string(Some(&"filename".encode_utf16().collect::<Vec<_>>()),
            Some(self.filename.as_deref().unwrap_or(&[])))?;
        values.put_long(Some(&"date".encode_utf16().collect::<Vec<_>>()),
            Some(self.modified_millis / 1_000))?;
        values.put_long(Some(&"filesize".encode_utf16().collect::<Vec<_>>()), Some(self.filesize))?;
        values.put_integer(Some(&"version".encode_utf16().collect::<Vec<_>>()), Some(self.version))?;
        Ok(values)
    }
    pub(crate) fn spelling(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mut value: Vec<u16> = "DictionaryInfo : Id = '".encode_utf16().collect();
        value.extend_from_slice(&self.id);
        value.extend("' : Locale=".encode_utf16());
        value.extend(locale_text(&self.locale)?);
        value.extend(format!(" : Version={}", self.version).encode_utf16());
        Ok(value)
    }
}

fn content_version(address: Option<&super::asset_file_address::AssetFileAddress>,
    context: &LatinContext) -> Result<i32, CallbackFailure> {
    use super::dictionary_header::{HeaderFailure, read_file_range};
    let address = address.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let header = match read_file_range(&file(&address.filename)?, address.offset,
        address.length, context) {
        Ok(header) => Some(header),
        // Original getDictionaryFileHeaderOrNull catches exactly these two;
        // getContentVersion then dereferences header, rather than inventing -1.
        Err(HeaderFailure::Io(failure)) | Err(HeaderFailure::UnsupportedFormat(failure)) => {
            drop(failure); None
        }
        Err(HeaderFailure::Other(failure)) => return Err(failure),
    };
    let header = header.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    native_integer_client::parse_int(Some(&header.version_string))
}
fn from_address(address: Option<&super::asset_file_address::AssetFileAddress>,
    locale: LocaleValue, uncached: bool, context: &LatinContext)
    -> Result<Option<DictionaryInfo>, CallbackFailure> {
    let id = main_dictionary_id(&locale)?;
    let version = content_version(address, context)?;
    let address = address.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if uncached && version == -1 {
        address.delete_underlying_file()?;
        return Ok(None);
    }
    let description = super::subtype_locale::SubtypeLocaleUtils::locale_display_name(&locale_text(&locale)?)?;
    let original = file(&address.filename)?;
    let filename = if uncached { Some(original.name().to_vec()) } else { None };
    let modified_millis = original.last_modified().map_err(|error| file_failure(error.into()))?;
    Ok(Some(DictionaryInfo { id, locale, description: Some(description), filename,
        filesize: address.length, modified_millis, version }))
}
fn from_locale(locale: LocaleValue) -> Result<DictionaryInfo, CallbackFailure> {
    let id = main_dictionary_id(&locale)?;
    let description = super::subtype_locale::SubtypeLocaleUtils::locale_display_name(&locale_text(&locale)?)?;
    Ok(DictionaryInfo { id, locale, description: Some(description), filename: None,
        filesize: 0, modified_millis: 0, version: -1 })
}
fn add_or_update(list: &mut Vec<DictionaryInfo>, new: DictionaryInfo) {
    let mut index = 0;
    while index < list.len() {
        if list[index].locale == new.locale {
            if new.version <= list[index].version { return; }
            list.remove(index);
        } else { index += 1; }
    }
    list.push(new);
}
pub(crate) fn current_dictionary_info(context: &LatinContext)
    -> Result<Vec<DictionaryInfo>, CallbackFailure> {
    use super::asset_file_address::AssetFileAddress;
    let mut result = Vec::new();
    if let Some(directories) = cached_directories(context)? {
        for directory in directories {
            let locale = word_list_id(directory.name())?;
            let words = super::binary_dictionary_getter::cached_word_lists(&locale, context)?;
            for word in words {
                let id = word_list_id(word.name())?;
                if !is_main_word_list_id(&id) { continue; }
                let locale = super::rich_subtype::locale_from_string(&locale);
                let address = AssetFileAddress::from_file(&word)?;
                if let Some(info) = from_address(address.as_ref(), locale.clone(), false, context)? {
                    if info.locale == locale { add_or_update(&mut result, info); }
                }
            }
        }
    }
    let unused = file(&context.object.base()?.files_directory_path()?)?.list_files()
        .map_err(|error| file_failure(error.into()))?;
    if let Some(unused) = unused {
        for word in unused {
            let name = word.name();
            // Original FilenameFilter, followed by the caller's own indexOf.
            if name.is_empty() || !name.ends_with(&".dict".encode_utf16().collect::<Vec<_>>()) {
                continue;
            }
            let Some(index) = name.windows(3).position(|part| part == ['_' as u16; 3])
                else { continue; };
            let locale = super::rich_subtype::locale_from_string(&name[..index]);
            let address = AssetFileAddress::from_file(&word)?;
            if let Some(info) = from_address(address.as_ref(), locale, true, context)? {
                add_or_update(&mut result, info);
            }
        }
    }
    let resources = context.object.base()?.resources()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let assets = resources.assets()?;
    for locale in assets.locales()? {
        let locale = super::rich_subtype::locale_from_string(&locale);
        // Original loop queries context.getResources again at this point.
        let resources = context.object.base()?.resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let id = main_resource_if_available(&resources, &locale)?;
        if id == 0 { continue; }
        let address = super::binary_dictionary_getter::load_fallback_resource(&context.object, id)?;
        if let Some(info) = from_address(address.as_ref(), locale.clone(), false, context)? {
            if info.locale == locale { add_or_update(&mut result, info); }
        }
    }
    super::rich_imm::RichIMM::init(&context.object)?;
    let subtypes = super::rich_imm::RichIMM::get_instance()?.my_enabled(true)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    for subtype in subtypes {
        let subtype = subtype.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let locale = subtype.locale().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let info = from_locale(super::rich_subtype::locale_from_string(&locale))?;
        add_or_update(&mut result, info);
    }
    Ok(result)
}

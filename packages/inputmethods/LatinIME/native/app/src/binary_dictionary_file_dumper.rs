// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/BinaryDictionaryFileDumper.java
// Copyright (C) 2011 The Android Open Source Project

//! Original BinaryDictionaryFileDumper's APP results. Provider acquisition,
//! Cursor position/window state and close remain in their shared SDK owners;
//! this list is only the original Latin WordListInfo immutable result objects.
use native_database_cursor_client::{Cursor, CursorError};
use native_content_resolver_sdk::ContentProviderClient;
use native_handler_runtime::CallbackFailure;
use native_uri_client::{Uri, UriBuilder};
use super::latin_ime::LatinContext;

const TAG: &str = "BinaryDictionaryFileDumper";
const PROTOCOL: &[u16] = &[0x70, 0x72, 0x6f, 0x74, 0x6f, 0x63, 0x6f, 0x6c];
const V2: &[u16] = &[0x32];

/// APP-local catch evidence acquired from each actual producer, retaining the
/// same failure. It does not introduce an exception class or a new authority.
pub(crate) struct QueryFailure {
    original: CallbackFailure,
    remote: bool,
    exception: bool,
}
impl QueryFailure {
    pub(crate) fn original(original: CallbackFailure) -> Self {
        let exception = native_throwable_sdk::borrowed_readout(&original).map_or(false,
            |readout| !readout.context.is_null() && readout.operations.runtime_exception
                && !readout.operations.java_error && !readout.operations.thread_death);
        Self { original, remote: false, exception }
    }
}
impl From<CallbackFailure> for QueryFailure {
    fn from(original: CallbackFailure) -> Self { Self::original(original) }
}
impl From<CursorError> for QueryFailure {
    fn from(original: CursorError) -> Self {
        let remote = original.is_remote_exception();
        let exception = original.is_java_exception();
        Self { original: original.into_callback_failure(), remote, exception }
    }
}

pub(crate) fn provider_uri_builder(path: Option<&[u16]>) -> UriBuilder {
    let mut builder = UriBuilder::new();
    builder.scheme(Some(&"content".encode_utf16().collect::<Vec<_>>()))
        .authority(Some(&super::dictionary_pack_provider::AUTHORITY.encode_utf16().collect::<Vec<_>>()))
        .append_path(path);
    builder
}
fn content_uri_builder_for_type(client_id: &[u16], client: &ContentProviderClient,
    query_path_type: &[u16], extra_path: &[u16]) -> Result<UriBuilder, QueryFailure> {
    let mut builder = provider_uri_builder(Some(client_id));
    builder.append_path(Some(query_path_type)).append_path(Some(extra_path))
        .append_query_parameter(Some(PROTOCOL), Some(V2));
    if client.get_type(&builder.build())?.is_some() { return Ok(builder); }
    // Only an actual successful MIME null selects the original V1 fallback.
    Ok(provider_uri_builder(Some(extra_path)))
}

/// Original 148-204's complete query/retry/catch/finally control flow. The
/// caller supplies the actual same-APP reinitialization body, never a no-op.
pub(crate) fn word_list_infos(locale: &native_locale_client::LocaleValue,
    context: &LatinContext, has_default: bool,
    reinitialize: impl FnOnce(&LatinContext, &ContentProviderClient, &[u16])
        -> Result<(), QueryFailure>) -> Result<Vec<WordListInfo>, CallbackFailure> {
    // These two Context reads are before try and therefore outside its catches.
    let client_id = context.object.base()?.resources()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .string(super::resource_ids::DICTIONARY_PACK_CLIENT_ID)
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
        .encode_utf16().collect::<Vec<_>>();
    let resolver = context.object.base()?.content_resolver()?;
    let client = resolver.acquire_content_provider_client(&provider_uri_builder(Some(&[])).build())
        .map_err(|error| error.into_callback_failure())?;
    let Some(client) = client else { return Ok(Vec::new()); };
    let mut cursor = None;
    let result: Result<Vec<WordListInfo>, QueryFailure> = (|| {
        let locale = locale.locale_string().map_err(|message| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, message)))?;
        let mut builder = content_uri_builder_for_type(&client_id, &client,
            &"dict".encode_utf16().collect::<Vec<_>>(), &locale)?;
        if !has_default {
            builder.append_query_parameter(Some(&"mayPrompt".encode_utf16().collect::<Vec<_>>()),
                Some(&"true".encode_utf16().collect::<Vec<_>>()));
        }
        let query_uri: Uri = builder.build();
        let protocol_v2 = query_uri.query_parameter(Some(PROTOCOL))?.as_deref() == Some(V2);
        let names: Vec<Vec<u16>> = ["id", "locale", "rawChecksum"].iter()
            .map(|name| name.encode_utf16().collect()).collect();
        let projection: Vec<_> = names.iter().map(|name| Some(name.as_slice())).collect();
        cursor = client.query(&query_uri, Some(&projection), None, None, None)?;
        if protocol_v2 && cursor.is_none() {
            reinitialize(context, &client, &client_id)?;
            cursor = client.query(&query_uri, Some(&projection), None, None, None)?;
        }
        match &cursor { None => Ok(Vec::new()),
            Some(cursor) => read_word_list_infos(cursor).map_err(QueryFailure::from) }
    })();
    let result = match result {
        Ok(list) => Ok(list),
        Err(error) if error.remote => log_caught(error.original,
            "RemoteException: communication with the dictionary pack cut").map(|()| Vec::new()),
        Err(error) if error.exception => log_caught(error.original,
            "Unexpected exception communicating with the dictionary pack").map(|()| Vec::new()),
        Err(error) => Err(error.original),
    };
    // Original finally runs after either catch and overrides its result on a
    // failure. In particular, a throwing close prevents client.release; do not
    // replace this sequence with two independent always-run RAII cleanups.
    if let Some(cursor) = &cursor { cursor.close().map_err(CursorError::into_callback_failure)?; }
    client.release().map_err(|error| error.into_callback_failure())?;
    result
}
fn log_caught(original: CallbackFailure, message: &str) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::failure_throwable(&original)
        .ok_or_else(|| original.clone())?;
    // SAFETY: the unchanged original failure owns the readout/cause code and
    // fields for this synchronous Log.e call, including a throwing formatter.
    native_log_output::write_failure_throwable(native_log_output::MAIN, 6,
        &TAG.encode_utf16().collect::<Vec<_>>(), &message.encode_utf16().collect::<Vec<_>>(), &readout)?;
    Ok(())
}

pub(crate) fn download_dict_if_never_requested(locale: &native_locale_client::LocaleValue,
    context: &LatinContext, has_default: bool) -> Result<(), CallbackFailure> {
    // The original notification only queries/initializes; it does not install
    // files or start the separate download/UI path.
    let _ = word_list_infos(locale, context, has_default, reinitialize_client)?;
    Ok(())
}

/// Original DictionaryFactory.killDictionary's physical-file notification.
/// Its caller has already deleted the file. This original method has no
/// explicit client.release/finally tail; do not add a second operation here.
pub(crate) fn report_broken_physical_file(context: &LatinContext, filename: &[u16])
    -> Result<(), CallbackFailure> {
    let client = match (|| {
        context.object.base()?.content_resolver()?
            .acquire_content_provider_client(&provider_uri_builder(Some(&[])).build())
            .map_err(|error| error.into_callback_failure())
    })() {
        Ok(client) => client,
        Err(original) if native_throwable_sdk::has_catch_membership(&original,
            native_throwable_sdk::CatchMembership::Security) => {
            log_caught_with_tag(original, "DictionaryFactory",
                "No permission to communicate with the dictionary provider")?;
            return Ok(());
        }
        Err(original) => return Err(original),
    };
    let Some(client) = client else {
        native_log_output::error_nullable(native_log_output::MAIN,
            Some(&"DictionaryFactory".encode_utf16().collect::<Vec<_>>()),
            Some(&"Can't establish communication with the dictionary provider".encode_utf16().collect::<Vec<_>>()))?;
        return Ok(());
    };
    let file = super::binary_dictionary::file(filename)?;
    let wordlist_id = super::dictionary_info::word_list_id(file.name())?;
    let client_id = context.object.base()?.resources()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .string(super::resource_ids::DICTIONARY_PACK_CLIENT_ID)
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
        .encode_utf16().collect::<Vec<_>>();
    report_broken_to_provider(&client, &client_id, &wordlist_id)?;
    Ok(())
}

fn report_broken_to_provider(client: &ContentProviderClient, client_id: &[u16],
    wordlist_id: &[u16]) -> Result<bool, CallbackFailure> {
    let result: Result<(), QueryFailure> = (|| {
        let mut builder = content_uri_builder_for_type(client_id, client,
            &"datafile".encode_utf16().collect::<Vec<_>>(), wordlist_id)?;
        builder.append_query_parameter(Some(&"result".encode_utf16().collect::<Vec<_>>()),
            Some(&"failure".encode_utf16().collect::<Vec<_>>()));
        if client.delete(&builder.build(), None, None)? <= 0 {
            native_log_output::error_nullable(native_log_output::MAIN,
                Some(&TAG.encode_utf16().collect::<Vec<_>>()),
                Some(&"Unable to delete a word list.".encode_utf16().collect::<Vec<_>>()))?;
        }
        Ok(())
    })();
    match result {
        Err(error) if error.remote => {
            log_caught(error.original, "Communication with the dictionary provider was cut")?;
            Ok(false)
        }
        Err(error) => Err(error.original),
        Ok(()) => Ok(true),
    }
}

fn log_caught_with_tag(original: CallbackFailure, tag: &str, message: &str)
    -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::failure_throwable(&original)
        .ok_or_else(|| original.clone())?;
    // SAFETY: the same failure owns the borrowed cause for the synchronous Log.e.
    native_log_output::write_failure_throwable(native_log_output::MAIN, 6,
        &tag.encode_utf16().collect::<Vec<_>>(), &message.encode_utf16().collect::<Vec<_>>(), &readout)?;
    Ok(())
}
fn log_info(message: &[u16]) -> Result<(), CallbackFailure> {
    native_log_output::info_nullable(native_log_output::MAIN,
        Some(&TAG.encode_utf16().collect::<Vec<_>>()), Some(message))?;
    Ok(())
}
fn reinitialize_client(context: &LatinContext, client: &ContentProviderClient, id: &[u16])
    -> Result<(), QueryFailure> {
    use native_content_values_client::ContentValues;
    let resources = context.object.base()?.resources()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let metadata_uri = resources.string(super::resource_ids::DICTIONARY_PACK_METADATA_URI)
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
    let mut message: Vec<u16> = "reinitializeClientRecordInDictionaryContentProvider() : MetadataFileUri = "
        .encode_utf16().collect();
    message.extend(metadata_uri.encode_utf16());
    log_info(&message)?;
    // This tree's MetadataFileUriGetter.getMetadataAdditionalId returns the
    // actual literal empty string; it is not a missing resource default.
    let mut builder = provider_uri_builder(Some(id));
    builder.append_path(Some(&"metadata".encode_utf16().collect::<Vec<_>>()))
        .append_query_parameter(Some(PROTOCOL), Some(V2));
    let metadata = builder.build();
    client.delete(&metadata, None, None)?;
    let values = ContentValues::new()?;
    values.put_string(Some(&"clientid".encode_utf16().collect::<Vec<_>>()), Some(id))?;
    values.put_string(Some(&"uri".encode_utf16().collect::<Vec<_>>()),
        Some(&metadata_uri.encode_utf16().collect::<Vec<_>>()))?;
    values.put_string(Some(&"additionalid".encode_utf16().collect::<Vec<_>>()), Some(&[]))?;
    client.insert(&metadata, Some(&values))?;
    let mut builder = provider_uri_builder(Some(id));
    builder.append_path(Some(&"dict".encode_utf16().collect::<Vec<_>>()))
        .append_query_parameter(Some(PROTOCOL), Some(V2));
    let base = builder.build();
    let dictionaries = super::dictionary_info::current_dictionary_info(context)?;
    // Original captures size once. This APP-private local list has no escaping
    // mutable alias during its synchronous Provider callbacks.
    let length = dictionaries.len();
    for info in dictionaries.iter().take(length) {
        let mut message: Vec<u16> = "reinitializeClientRecordInDictionaryContentProvider() : Insert "
            .encode_utf16().collect();
        message.extend(info.spelling()?);
        log_info(&message)?;
        // Java evaluates the URI argument before toContentValues.
        let uri = base.with_appended_path(Some(info.id()));
        let values = info.values()?;
        client.insert(&uri, Some(&values))?;
    }
    let resources = context.object.base()?.resources()?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let metadata = resources.named_identifier("metadata", "raw", "com.android.inputmethod.latin")
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
    if metadata == 0 {
        native_log_output::warning_nullable(native_log_output::MAIN,
            Some(&TAG.encode_utf16().collect::<Vec<_>>()),
            Some(&"Missing metadata.json resource".encode_utf16().collect::<Vec<_>>()))?;
        return Ok(());
    }
    // The packaged base resources currently have no raw/metadata. The real
    // positive resource branch is not substituted by an empty JSON stream.
    Err(QueryFailure::original(CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Other, "DictionaryPack raw metadata parser receiver is not paired"))))
}

pub(crate) struct WordListInfo {
    // Original immutable query results are consumed by positive file download/
    // checksum loading. Keep every Cursor read/result while that branch is unpaired.
    #[allow(dead_code)]
    pub(crate) id: Vec<u16>,
    #[allow(dead_code)]
    pub(crate) locale: Option<Vec<u16>>,
    #[allow(dead_code)]
    pub(crate) raw_checksum: Option<Vec<u16>>,
}

fn read_word_list_infos(cursor: &Cursor) -> Result<Vec<WordListInfo>, CursorError> {
    // Original short circuit: forced getCount precedes moveToFirst. This does
    // not infer an empty result from a provider's null or failed query.
    if cursor.count()? <= 0 || !cursor.move_to_first()? { return Ok(Vec::new()); }
    let mut list = Vec::new();
    loop {
        // Even an empty/null ID reads the other two original columns before
        // continuing. Keep this order and the Cursor's actual current row.
        let id = cursor.string(0)?;
        let locale = cursor.string(1)?;
        let raw_checksum = cursor.string(2)?;
        if let Some(id) = id.filter(|id| !id.is_empty()) {
            list.push(WordListInfo { id, locale, raw_checksum });
        }
        if !cursor.move_to_next()? { break; }
    }
    Ok(list)
}

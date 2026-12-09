// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/DictionaryFactory.java
// Copyright (C) 2011 The Android Open Source Project

//! Original DictionaryFactory's main-list construction and failed-file cleanup.
//! DictionaryPack is the actual same-APP Provider, not a missing-provider fallback.
use super::{asset_file_address::AssetFileAddress,
    binary_dictionary::{file, file_failure}, dictionary_collection::DictionaryCollection,
    dictionary_facilitator::Dictionary, latin_ime::LatinContext,
    read_only_binary_dictionary::ReadOnlyBinaryDictionary};
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use std::sync::Arc;

pub(crate) fn create_main_dictionary(context: &LatinContext, locale: Option<&LocaleValue>)
    -> Result<Arc<DictionaryCollection>, CallbackFailure> {
    let Some(locale) = locale else {
        log_error(&"No locale defined for dictionary".encode_utf16().collect::<Vec<_>>())?;
        let fallback = create_read_only_dictionary(context, None)?;
        let dictionaries = fallback.into_iter().map(|dictionary|
            dictionary as Arc<dyn Dictionary>).collect();
        return Ok(Arc::new(DictionaryCollection::new(None, dictionaries)));
    };
    let mut dictionaries: Vec<Arc<dyn Dictionary>> = Vec::new();
    // Original factory always requests notification here. The getter must keep
    // its real acquire/query/reinitialize/finally path before cache selection.
    let addresses = super::binary_dictionary_getter::dictionary_files(locale, context, true)?;
    for address in addresses {
        let dictionary = Arc::new(ReadOnlyBinaryDictionary::new(address.filename.clone(),
            address.offset, address.length, false, Some(locale.clone()), "main")?);
        if dictionary.valid() {
            dictionaries.push(dictionary);
        } else {
            // A failing close prevents kill, just as the original loop. Neither
            // path turns an invalid binary into a successfully initialized entry.
            dictionary.close()?;
            kill_dictionary(context, &address)?;
        }
    }
    // The actual empty list means the main dictionary was not selected, e.g.
    // disabled in DictPackSettings; do not manufacture a built-in main here.
    Ok(Arc::new(DictionaryCollection::new(Some(locale.clone()), dictionaries)))
}

pub(crate) fn kill_dictionary(context: &LatinContext, address: &AssetFileAddress)
    -> Result<(), CallbackFailure> {
    if address.points_to_physical_file() {
        address.delete_underlying_file()?;
        // This APP helper contains the original acquire/Security-only catch,
        // filename-id/getString argument order, protocol probe and delete. Its
        // original killDictionary call deliberately has no client.release tail.
        super::binary_dictionary_file_dumper::report_broken_physical_file(
            context, &address.filename)?;
    }
    Ok(())
}

fn create_read_only_dictionary(context: &LatinContext, locale: Option<&LocaleValue>)
    -> Result<Option<Arc<ReadOnlyBinaryDictionary>>, CallbackFailure> {
    let mut descriptor: Option<native_system_resources_client::AssetFileDescriptor> = None;
    let result = (|| {
        // getResources precedes the helper's locale.getCountry null receiver.
        let resources = context.object.base()?.resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let locale = locale.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let id = super::dictionary_info::main_resource_if_available(&resources, locale)?;
        if id == 0 { return Ok(None); }
        // The sealed current System/Package Resources producers return a real
        // AFD or throw: compressed assets throw Resources.NotFoundException in
        // the original AssetManager. No synthetic nullable result is introduced.
        descriptor = Some(resources.open_raw_resource_fd(id)?);
        let filename = context.object.base()?.application_source_directory()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package = file(&filename)?;
        if !package.is_file().map_err(|error| file_failure(error.into()))? {
            let mut message: Vec<u16> = "sourceDir is not a file: ".encode_utf16().collect();
            message.extend_from_slice(&filename);
            log_error(&message)?;
            return Ok(None);
        }
        let descriptor = descriptor.as_ref().expect("original AFD assignment completed");
        Ok(Some(Arc::new(ReadOnlyBinaryDictionary::new(filename,
            descriptor.start_offset(), descriptor.length(), false, Some(locale.clone()), "main")?)))
    })();
    // The catch runs before finally. Only the real Resources producer-declared
    // fact is accepted; RuntimeException/class-name text is not that catch.
    let result = match result {
        Err(failure) if native_throwable_sdk::has_catch_membership(&failure,
            native_throwable_sdk::CatchMembership::ResourcesNotFound) => {
            log_error(&"Could not find the resource".encode_utf16().collect::<Vec<_>>())
                .map(|()| None)
        },
        result => result,
    };
    if let Some(descriptor) = descriptor {
        match descriptor.close() {
            Ok(()) => {},
            Err(failure) if native_throwable_sdk::has_catch_membership(&failure,
                native_throwable_sdk::CatchMembership::IOException) => {},
            Err(failure) => return Err(failure),
        }
    }
    result
}

fn log_error(message: &[u16]) -> Result<(), CallbackFailure> {
    native_log_output::error_nullable(native_log_output::MAIN,
        Some(&"DictionaryFactory".encode_utf16().collect::<Vec<_>>()), Some(message))
        .map(|_| ())
}

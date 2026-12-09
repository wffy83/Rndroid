// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/personalization/UserHistoryDictionary.java
// Copyright (C) 2013 The Android Open Source Project

//! Original UserHistoryDictionary and PersonalizationHelper's same per-language
//! cache. No prediction, sync/account service or dictionary engine is moved here.
use super::{dictionary_facilitator::Dictionary,
    expandable_dictionary::{self, Expandable, ExpandableBinaryDictionary}, latin_ime::LatinContext};
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use std::{cell::RefCell, collections::HashMap, sync::{Arc, Weak}};
use once_cell::sync::OnceCell;

pub(crate) struct UserHistoryDictionary {
    base: ExpandableBinaryDictionary,
    same: Weak<Self>,
}
type Cache = parking_lot::ReentrantMutex<RefCell<HashMap<Vec<u16>, Weak<UserHistoryDictionary>>>>;
fn cache() -> &'static Cache {
    static CACHE: OnceCell<Cache> = OnceCell::new();
    CACHE.get_or_init(|| parking_lot::ReentrantMutex::new(RefCell::new(HashMap::new())))
}
impl UserHistoryDictionary {
    fn new(context: LatinContext, locale: LocaleValue) -> Result<Arc<Self>, CallbackFailure> {
        // This tree's ENABLE_PER_ACCOUNT_USER_HISTORY_DICTIONARY is the original
        // compile-time false; the cache key still includes the caller's account.
        let name = expandable_dictionary::dictionary_name(
            &"UserHistoryDictionary".encode_utf16().collect::<Vec<_>>(), Some(&locale), None)?;
        let base = ExpandableBinaryDictionary::new(context, name, Some(locale.clone()),
            "history", None)?;
        let dictionary = Arc::new_cyclic(|same| Self { base, same: same.clone() });
        if locale.locale_string().map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error)))?.len() > 1 {
            ExpandableBinaryDictionary::reload_dictionary_if_required(dictionary.clone())?;
        }
        Ok(dictionary)
    }
    pub(crate) fn get(context: LatinContext, locale: &LocaleValue,
        account: Option<&[u16]>) -> Result<Arc<Self>, CallbackFailure> {
        let mut lookup = locale.locale_string().map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error)))?;
        if let Some(account) = account { lookup.push('.' as u16); lookup.extend_from_slice(account); }
        let _monitor = cache().lock();
        let cached = _monitor.borrow().get(&lookup).and_then(Weak::upgrade);
        if let Some(dictionary) = cached {
            ExpandableBinaryDictionary::reload_dictionary_if_required(dictionary.clone())?;
            return Ok(dictionary);
        }
        let dictionary = Self::new(context, locale.clone())?;
        // The old SoftReference is a VM retention mechanism, not an Android
        // authority. Same identity is retained by original groups and accepted
        // work; this cache does not add a permanent Service/context strong cycle.
        _monitor.borrow_mut().insert(lookup, Arc::downgrade(&dictionary));
        Ok(dictionary)
    }
    pub(crate) fn remove_all(context: &LatinContext) -> Result<(), CallbackFailure> {
        let monitor = cache().lock();
        // The original cache monitor remains held through clear submission and
        // filesystem work. The actual Keyboard factory never calls this cache;
        // don't hold a RefCell borrow through the original executor callbacks.
        let live: Vec<_> = monitor.borrow().values().filter_map(Weak::upgrade).collect();
        for dictionary in live {
            ExpandableBinaryDictionary::async_clear(dictionary)?;
        }
        monitor.borrow_mut().clear();
        let files = super::binary_dictionary::file(&context.object.base()?.files_directory_path()?)?;
        let deleted = delete_history_files(&files)?;
        if !deleted {
            let mut message: Vec<u16> = "Cannot remove dictionary files. filesDir: ".encode_utf16().collect();
            let absolute = files.absolute_file()
                .map_err(|error| super::binary_dictionary::file_failure(error.into()))?;
            message.extend_from_slice(absolute.as_utf16());
            message.extend(", dictNamePrefix: UserHistoryDictionary".encode_utf16());
            native_log_output::error_nullable(native_log_output::MAIN,
                Some(&"PersonalizationHelper".encode_utf16().collect::<Vec<_>>()), Some(&message))?;
        }
        Ok(())
    }
}
fn delete_history_files(directory: &native_file_path_client::FilePath) -> Result<bool, CallbackFailure> {
    use super::binary_dictionary::{delete_recursively, file_failure};
    if !directory.is_directory().map_err(|error| file_failure(error.into()))? { return Ok(false); }
    let Some(names) = directory.list().map_err(|error| file_failure(error.into()))? else {
        return Ok(false);
    };
    let prefix: Vec<u16> = "UserHistoryDictionary".encode_utf16().collect();
    let mut files = Vec::new();
    // Original listFiles(FilenameFilter) evaluates the name filter before
    // constructing each selected File, and finishes the array before deletion.
    for index in 0..names.view().count {
        let name = names.name(index).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if name.starts_with(&prefix) {
            files.push(directory.child(Some(name)).map_err(|error| file_failure(error.into()))?);
        }
    }
    let mut deleted_all = true;
    for file in files {
        if !delete_recursively(&file)? { deleted_all = false; }
    }
    Ok(deleted_all)
}
impl Expandable for UserHistoryDictionary {
    fn base(&self) -> &ExpandableBinaryDictionary { &self.base }
    fn load_initial_contents_locked(&self) -> Result<(), CallbackFailure> {
        // This concrete subclass's original override has genuinely no contents.
        Ok(())
    }
    fn header_attributes(&self) -> Result<Vec<(Vec<u16>, Vec<u16>)>, CallbackFailure> {
        let mut attributes = self.base.header_attributes()?;
        attributes.push(("USES_FORGETTING_CURVE".encode_utf16().collect(), vec!['1' as u16]));
        attributes.push(("HAS_HISTORICAL_INFO".encode_utf16().collect(), vec!['1' as u16]));
        Ok(attributes)
    }
}
impl Dictionary for UserHistoryDictionary {
    fn close(&self) -> Result<(), CallbackFailure> {
        let dictionary = self.same.upgrade().ok_or_else(|| super::latin_ime::invariant(
            "UserHistoryDictionary lost its same active allocation"))?;
        // Two original FIFO Keyboard submissions, not one combined job: the
        // first enqueue's failure prevents super.close from being submitted.
        ExpandableBinaryDictionary::async_flush(dictionary.clone())?;
        ExpandableBinaryDictionary::async_close(dictionary)
    }
}

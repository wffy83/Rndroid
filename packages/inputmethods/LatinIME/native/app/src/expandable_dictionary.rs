// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ExpandableBinaryDictionary's selected construction, Keyboard write
//! tasks, reload, GC and close. Prediction/read-lock APIs are not substituted.
use super::{binary_dictionary::{self, BinaryDictionary}, dictionary_facilitator::Dictionary,
    latin_ime::LatinContext};
use native_file_path_client::FilePath;
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};

const FORMAT_VERSION: i32 = 403;

/// The original concrete subclass and its own superclass allocation. Accepted
/// work holds the complete subclass; the base never owns its virtual receiver.
pub(crate) trait Expandable: Dictionary {
    fn base(&self) -> &ExpandableBinaryDictionary;
    fn load_initial_contents_locked(&self) -> Result<(), CallbackFailure>;
    fn header_attributes(&self) -> Result<Vec<(Vec<u16>, Vec<u16>)>, CallbackFailure>;
}

pub(crate) struct ExpandableBinaryDictionary {
    pub(crate) context: LatinContext,
    pub(crate) locale: Option<LocaleValue>,
    pub(crate) name: Vec<u16>,
    pub(crate) dictionary_type: &'static str,
    pub(crate) file: FilePath,
    binary: Mutex<Option<Arc<BinaryDictionary>>>,
    is_reloading: AtomicBool,
    needs_recreate: AtomicBool,
    // Only the original writeLock paths are admitted by these consumers. Keep
    // write reentrancy; no reader is silently replaced by this exclusive lock.
    write_lock: parking_lot::ReentrantMutex<()>,
}
impl ExpandableBinaryDictionary {
    pub(crate) fn new(context: LatinContext, name: Vec<u16>, locale: Option<LocaleValue>,
        dictionary_type: &'static str, supplied_file: Option<FilePath>) -> Result<Self, CallbackFailure> {
        let file = match supplied_file {
            Some(file) => file,
            None => {
                let parent = binary_dictionary::file(&context.object.base()?.files_directory_path()?)?;
                let mut child = name.clone();
                child.extend(".dict".encode_utf16());
                parent.child(Some(&child)).map_err(|error| binary_dictionary::file_failure(error.into()))?
            }
        };
        Ok(Self { context, locale, name, dictionary_type, file,
            binary: Mutex::new(None), is_reloading: AtomicBool::new(false),
            needs_recreate: AtomicBool::new(false), write_lock: parking_lot::ReentrantMutex::new(()) })
    }
    pub(crate) fn binary(&self) -> Option<Arc<BinaryDictionary>> {
        self.binary.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    fn assign_binary(&self, dictionary: Arc<BinaryDictionary>) {
        let previous = self.binary.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(dictionary);
        drop(previous);
    }
    pub(crate) fn set_needs_recreate(&self) { self.needs_recreate.store(true, Ordering::SeqCst); }
    pub(crate) fn header_attributes(&self) -> Result<Vec<(Vec<u16>, Vec<u16>)>, CallbackFailure> {
        let locale = self.locale.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let locale = locale.locale_string().map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error)))?;
        // Original TimeUnit.MILLISECONDS.toSeconds(System.currentTimeMillis()).
        let version = native_system_time_client::current_time_millis() / 1000;
        Ok(vec![("dictionary".encode_utf16().collect(), self.name.clone()),
            ("locale".encode_utf16().collect(), locale),
            ("version".encode_utf16().collect(), version.to_string().encode_utf16().collect())])
    }
    fn close_binary_locked(&self) {
        if let Some(binary) = self.binary() {
            binary.close();
            let previous = self.binary.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(previous);
        }
    }
    fn remove_binary_locked(&self) -> Result<(), CallbackFailure> {
        self.close_binary_locked();
        if self.file.exists().map_err(|error| binary_dictionary::file_failure(error.into()))?
            && !binary_dictionary::delete_recursively(&self.file)? {
            let mut message: Vec<u16> = "Can't remove a file: ".encode_utf16().collect();
            message.extend_from_slice(self.file.name());
            log_error(&message)?;
        }
        Ok(())
    }
    fn open_binary_locked(&self) -> Result<(), CallbackFailure> {
        let absolute = self.file.absolute_file().map_err(|error| binary_dictionary::file_failure(error.into()))?;
        let length = self.file.length().map_err(|error| binary_dictionary::file_failure(error.into()))?;
        let dictionary = Arc::new(BinaryDictionary::open(absolute.as_utf16().to_vec(),
            0, length, true, self.locale.clone(), self.dictionary_type, true)?);
        self.assign_binary(dictionary);
        Ok(())
    }
    fn create_memory_locked(&self, owner: &dyn Expandable) -> Result<(), CallbackFailure> {
        let absolute = self.file.absolute_file().map_err(|error| binary_dictionary::file_failure(error.into()))?;
        let attributes = owner.header_attributes()?;
        let dictionary = Arc::new(BinaryDictionary::create_memory(absolute.as_utf16().to_vec(),
            true, self.locale.clone(), self.dictionary_type, FORMAT_VERSION as i64, &attributes)?);
        self.assign_binary(dictionary);
        Ok(())
    }
    fn load_binary_locked(&self) -> Result<(), CallbackFailure> {
        let previous = self.binary();
        self.open_binary_locked()?;
        if let Some(previous) = previous { previous.close(); }
        let binary = self.binary().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if binary.valid() && binary.format_version() == 402 && !binary.migrate_to(FORMAT_VERSION)? {
            let mut message: Vec<u16> = "Dictionary migration failed: ".encode_utf16().collect();
            message.extend_from_slice(&self.name);
            log_error(&message)?;
            self.remove_binary_locked()?;
        }
        Ok(())
    }
    fn create_new_locked(&self, owner: &dyn Expandable) -> Result<(), CallbackFailure> {
        self.remove_binary_locked()?;
        self.create_memory_locked(owner)?;
        owner.load_initial_contents_locked()?;
        self.binary().ok_or_else(native_throwable_sdk::null_pointer_failure)?.flush_if_updated(true)?;
        Ok(())
    }
    pub(crate) fn run_gc_locked(&self, minds_blocking: bool) -> Result<(), CallbackFailure> {
        let binary = self.binary().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if binary.needs_gc(minds_blocking) { binary.flush(true)?; }
        Ok(())
    }
    pub(crate) fn add_unigram_locked(&self, word: &[u16], probability: i32,
        not_word: bool, offensive: bool, timestamp: i32) -> Result<(), CallbackFailure> {
        let binary = self.binary().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !binary.add_unigram(word, probability, false, not_word, offensive, timestamp) {
            let mut message: Vec<u16> = "Cannot add unigram entry. word: ".encode_utf16().collect();
            message.extend_from_slice(word);
            log_error(&message)?;
        }
        Ok(())
    }
    pub(crate) fn reload_dictionary_if_required(owner: Arc<dyn Expandable>) -> Result<(), CallbackFailure> {
        let base = owner.base();
        if base.binary().is_some() && !base.needs_recreate.load(Ordering::SeqCst) { return Ok(()); }
        if base.is_reloading.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return Ok(());
        }
        let context = base.context.clone();
        // CAS is before original execute; submission failure does not roll it
        // back. Only the original accepted Runnable's finally clears this field.
        super::executor_utils::execute_keyboard(context, move || {
            let base = owner.base();
            let _write = base.write_lock.lock();
            let result = (|| {
                if !base.file.exists().map_err(|error| binary_dictionary::file_failure(error.into()))?
                    || base.needs_recreate.load(Ordering::SeqCst) {
                    base.create_new_locked(owner.as_ref())?;
                } else if base.binary().is_none() {
                    base.load_binary_locked()?;
                    if let Some(binary) = base.binary() {
                        if !(binary.valid() && binary.format_version() == FORMAT_VERSION) {
                            base.create_new_locked(owner.as_ref())?;
                        }
                    }
                }
                base.needs_recreate.store(false, Ordering::SeqCst);
                Ok(())
            })();
            base.is_reloading.store(false, Ordering::SeqCst);
            result
        })
    }
    pub(crate) fn async_flush(owner: Arc<dyn Expandable>) -> Result<(), CallbackFailure> {
        super::executor_utils::execute_keyboard(owner.base().context.clone(), move || {
            let base = owner.base();
            let _write = base.write_lock.lock();
            let Some(binary) = base.binary() else { return Ok(()); };
            if binary.needs_gc(false) {
                // Original flushWithGC is unconditional once GC is required.
                binary.flush(true)?;
            } else {
                // Original flush checks validity before mHasUpdated; an unchanged
                // dictionary is neither written nor closed/reopened.
                binary.flush_if_updated(false)?;
            }
            Ok(())
        })
    }
    pub(crate) fn async_clear(owner: Arc<dyn Expandable>) -> Result<(), CallbackFailure> {
        // Original clear does not load initial contents or flush. It submits
        // the same concrete dictionary to the same Keyboard/writeLock path.
        super::executor_utils::execute_keyboard(owner.base().context.clone(), move || {
            let base = owner.base();
            let _write = base.write_lock.lock();
            base.remove_binary_locked()?;
            base.create_memory_locked(owner.as_ref())
        })
    }
    pub(crate) fn async_close(owner: Arc<dyn Expandable>) -> Result<(), CallbackFailure> {
        super::executor_utils::execute_keyboard(owner.base().context.clone(), move || {
            let base = owner.base();
            let _write = base.write_lock.lock();
            base.close_binary_locked();
            Ok(())
        })
    }
}
pub(crate) fn dictionary_name(name: &[u16], locale: Option<&LocaleValue>,
    file: Option<&FilePath>) -> Result<Vec<u16>, CallbackFailure> {
    if let Some(file) = file { return Ok(file.name().to_vec()); }
    let mut value = name.to_vec();
    value.push('.' as u16);
    value.extend(locale.ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .locale_string().map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error)))?);
    Ok(value)
}
fn log_error(message: &[u16]) -> Result<(), CallbackFailure> {
    native_log_output::error_nullable(native_log_output::MAIN,
        Some(&"ExpandableBinaryDictionary".encode_utf16().collect::<Vec<_>>()), Some(message)).map(|_| ())
}

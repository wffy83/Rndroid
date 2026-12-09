// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The actual UserBinaryDictionary instance, observer and original close prefix.
//! Query/SQLite Cursor transport remains in Framework, not an APP rows projection.
use super::{dictionary_facilitator::Dictionary,
    expandable_dictionary::{self, Expandable, ExpandableBinaryDictionary}, latin_ime::{invariant, LatinContext}};
use native_context_content_sdk::{ContentUri, NativeContentObserverTransport};
use native_file_path_client::FilePath;
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use std::sync::{Arc, Mutex, Weak};
use once_cell::sync::OnceCell;

static WORDS_QUERY_URI: OnceCell<native_uri_client::Uri> = OnceCell::new();
fn words_query_uri() -> Result<&'static native_uri_client::Uri, CallbackFailure> {
    // The original Words.CONTENT_URI is one static StringUri, not a newly
    // parsed object for every reload of the dictionary.
    WORDS_QUERY_URI.get_or_try_init(|| native_uri_client::Uri::parse(Some(&
        "content://user_dictionary/words".encode_utf16().collect::<Vec<_>>())))
}

pub(crate) struct UserDictionary {
    base: ExpandableBinaryDictionary,
    locale_string: Vec<u16>,
    also_use_more_restrictive_locales: bool,
    observer: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    // Original synchronized close uses this same object's monitor. The base's
    // separate dictionary writeLock still belongs only to its queued work.
    original_monitor: parking_lot::ReentrantMutex<()>,
    same: Weak<Self>,
}

impl UserDictionary {
    pub(crate) fn get(context: LatinContext, locale: &LocaleValue,
        file: Option<FilePath>, prefix: &[u16], _account: Option<&[u16]>)
        -> Result<Arc<Self>, CallbackFailure> {
        let mut name = prefix.to_vec();
        name.extend("userunigram".encode_utf16());
        let name = expandable_dictionary::dictionary_name(&name, Some(locale), file.as_ref())?;
        let base = ExpandableBinaryDictionary::new(context, name, Some(locale.clone()), "user", file)?;
        // The original subclass reads locale.toString only after the superclass
        // constructor (including the actual File/Context lookup) returned.
        let mut locale_string = locale.locale_string().map_err(|error| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error)))?;
        if locale_string == "zz".encode_utf16().collect::<Vec<_>>() { locale_string.clear(); }
        let dictionary = Arc::new_cyclic(|same| Self { base, locale_string,
            also_use_more_restrictive_locales: false, observer: Mutex::new(None),
            original_monitor: parking_lot::ReentrantMutex::new(()), same: same.clone() });
        // Original context.getContentResolver precedes ContentObserver(null).
        let resolver = dictionary.base.context.object.base()?.content_resolver()?;
        let inward = Arc::downgrade(&dictionary);
        let factory = Arc::new(move || {
            let dictionary = inward.upgrade().ok_or_else(|| invariant(
                "User dictionary observer generation lost its whole original object"))?;
            let callback: Arc<dyn Fn(native_context_content_sdk::ContentObserverChange)
                -> Result<(), CallbackFailure> + Send + Sync> = Arc::new(move |_| {
                // Both onChange overloads end here. No Handler is supplied and
                // the accepted direct Binder call holds this whole dictionary.
                dictionary.base.set_needs_recreate();
                Ok(())
            });
            Ok(callback)
        });
        let observer = NativeContentObserverTransport::new_fallible_direct_rooted(factory,
            dictionary.base.context.application_source()?)
            .map_err(|error| error.into_callback_failure())?;
        *dictionary.observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            = Some(observer.clone());
        let resolver = native_context_content_sdk::ContentResolver::from_sdk_reference(&resolver);
        let uri = words_uri()?;
        resolver.register_content_observer(&uri, true, observer)
            .map_err(|error| error.into_callback_failure())?;
        // The concrete load/SQLite-only catch consumes the actual Framework
        // Cursor; that paired implementation is supplied with the final query
        // SDK, before this still-isolated dictionary cohort is deliverable.
        ExpandableBinaryDictionary::reload_dictionary_if_required(dictionary.clone())?;
        Ok(dictionary)
    }

    fn request(&self) -> Result<UserWordsRequest, CallbackFailure> {
        let mut elements: Vec<Vec<u16>> = if self.locale_string.is_empty() { Vec::new() }
            else { self.locale_string.splitn(3, |unit| *unit == '_' as u16)
                .map(<[u16]>::to_vec).collect() };
        let mut selection: Vec<u16> = "(locale is NULL)".encode_utf16().collect();
        let mut prefix = Vec::new();
        for element in &mut elements {
            let mut joined = prefix.clone();
            joined.extend_from_slice(element);
            *element = joined;
            prefix = element.clone();
            prefix.push('_' as u16);
            selection.extend(" or (locale=?)".encode_utf16());
        }
        if self.also_use_more_restrictive_locales && elements.len() < 3 {
            selection.extend(" or (locale like ?)".encode_utf16());
            // The actual factory's field is false. A protected-constructor
            // empty/true case is outside that producer's selected scope;
            // never turn its original negative-index failure into empty SQL.
            let mut restrictive = elements.last().ok_or_else(|| invariant(
                "User dictionary protected empty/restrictive index failure is not paired"))?.clone();
            restrictive.extend("_%".encode_utf16());
            elements.push(restrictive);
        }
        Ok(UserWordsRequest { selection, arguments: elements })
    }

    fn add_words_locked(&self, cursor: Option<&native_database_cursor_client::Cursor>)
        -> Result<(), UserLoadFailure> {
        let Some(cursor) = cursor else { return Ok(()); };
        let first = cursor.move_to_first()?;
        native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag",
            &format!("cursor={:p} first={first}", cursor.as_c_reference().data));
        if first {
            let word_column = cursor.column_index(&"word".encode_utf16().collect::<Vec<_>>())?;
            let frequency_column = cursor.column_index(&"frequency".encode_utf16().collect::<Vec<_>>())?;
            while !cursor.is_after_last()? {
                let word = cursor.string(word_column)?;
                let frequency = cursor.int(frequency_column)?;
                let frequency = adjusted_frequency(frequency);
                // Original word.length null failure is after getInt/scaling,
                // not a cursor-null or null-string-as-empty substitute.
                let word = word.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if word.len() <= 48 {
                    self.base.run_gc_locked(true)?;
                    self.base.add_unigram_locked(&word, frequency, false, false, -1)?;
                }
                cursor.move_to_next()?;
            }
        }
        Ok(())
    }
}

/// Scalar SQL arguments, not serialized Cursor rows or another resolver owner.
struct UserWordsRequest {
    selection: Vec<u16>,
    arguments: Vec<Vec<u16>>,
}
enum UserLoadFailure {
    Cursor(native_database_cursor_client::CursorError),
    Original(CallbackFailure),
}
impl From<native_database_cursor_client::CursorError> for UserLoadFailure {
    fn from(error: native_database_cursor_client::CursorError) -> Self { Self::Cursor(error) }
}
impl From<CallbackFailure> for UserLoadFailure {
    fn from(error: CallbackFailure) -> Self { Self::Original(error) }
}
fn report_sqlite_failure(failure: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_throwable_sdk::failure_throwable(failure).ok_or_else(|| failure.clone())?;
    // The producer's original SQLite readout/cause remains rooted through the
    // one actual Log.e overload, including a secondary printing failure.
    native_log_output::write_failure_throwable(native_log_output::MAIN, 6,
        &"ExpandableBinaryDictionary".encode_utf16().collect::<Vec<_>>(),
        &"SQLiteException in the remote User dictionary process.".encode_utf16().collect::<Vec<_>>(), &readout).map(|_| ())
}
fn words_uri() -> Result<ContentUri, CallbackFailure> {
    ContentUri::parse("content://user_dictionary/words")
        .map_err(|error| error.into_callback_failure())
}
fn adjusted_frequency(frequency: i32) -> i32 {
    if frequency > i32::MAX / 160 { (frequency / 250).wrapping_mul(160) }
    else { frequency.wrapping_mul(160) / 250 }
}

impl Dictionary for UserDictionary {
    fn close(&self) -> Result<(), CallbackFailure> {
        let _original = self.original_monitor.lock();
        let observer = self.observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(observer) = observer {
            let resolver = self.base.context.object.base()?.content_resolver()?;
            let resolver = native_context_content_sdk::ContentResolver::from_sdk_reference(&resolver);
            resolver.unregister_content_observer(&observer)
                .map_err(|error| error.into_callback_failure())?;
            // Original assignment is normal-only after unregister, even though
            // the shared release operation may already have retired transport.
            let retired = self.observer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
            drop(retired);
        }
        ExpandableBinaryDictionary::async_close(self.same.upgrade().ok_or_else(|| invariant(
            "User dictionary close lost its same whole allocation"))?)
    }
}

impl Expandable for UserDictionary {
    fn base(&self) -> &ExpandableBinaryDictionary { &self.base }
    fn header_attributes(&self) -> Result<Vec<(Vec<u16>, Vec<u16>)>, CallbackFailure> {
        // UserBinaryDictionary does not override the original base's header.
        self.base.header_attributes()
    }
    fn load_initial_contents_locked(&self) -> Result<(), CallbackFailure> {
        let request = self.request()?;
        native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag", "load query enter");
        let mut cursor: Option<native_database_cursor_client::Cursor> = None;
        let result: Result<(), UserLoadFailure> = (|| {
            // Original mContext.getContentResolver occurs inside the SQL-only
            // catch. This is the inherited same Context resolver capability,
            // not a query against a Provider-specific or newly allocated cache.
            let resolver = self.base.context.object.base()?.content_resolver()?;
            let uri = words_query_uri()?;
            let word: Vec<u16> = "word".encode_utf16().collect();
            let frequency: Vec<u16> = "frequency".encode_utf16().collect();
            let projection = [Some(word.as_slice()), Some(frequency.as_slice())];
            let arguments: Vec<_> = request.arguments.iter()
                .map(|argument| Some(argument.as_slice())).collect();
            cursor = resolver.query(uri, Some(&projection), Some(&request.selection),
                Some(&arguments), None)?;
            native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag",
                &format!("query returned cursor={:p}", cursor.as_ref().map_or(std::ptr::null(),
                    |cursor| cursor.as_c_reference().data)));
            let result = self.add_words_locked(cursor.as_ref());
            native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag",
                if result.is_ok() { "query body returned" } else { "query body failed" });
            result
        })();
        let result = match result {
            Ok(()) => Ok(()),
            Err(UserLoadFailure::Cursor(error)) if error.is_sqlite_exception() => {
                native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag", "query SQL failure caught");
                report_sqlite_failure(&error.into_callback_failure())
            }
            Err(UserLoadFailure::Cursor(error)) => {
                native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag", "query Cursor failure");
                Err(error.into_callback_failure())
            },
            Err(UserLoadFailure::Original(original)) => {
                native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag", "query original failure");
                Err(original)
            },
        };
        // A throwing catch log still runs this finally. SQLite close failures
        // are independently logged/caught; other close/log failures replace the
        // pending result, exactly as the original nested finally catch does.
        if let Some(cursor) = cursor {
            native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag",
                &format!("cursor close enter cursor={:p}", cursor.as_c_reference().data));
            match cursor.close() {
                Ok(()) => { native_log_output::warning_record(native_log_output::MAIN,
                    "NativeUserDictDiag", &format!("cursor close returned cursor={:p}", cursor.as_c_reference().data)); }
                Err(error) if error.is_sqlite_exception() => {
                    native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag", "cursor close SQL failure caught");
                    report_sqlite_failure(&error.into_callback_failure())?;
                }
                Err(error) => {
                    native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag", "cursor close failure");
                    return Err(error.into_callback_failure());
                },
            }
        }
        native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag",
            if result.is_ok() { "load finally returned" } else { "load finally returning original failure" });
        result
    }
}

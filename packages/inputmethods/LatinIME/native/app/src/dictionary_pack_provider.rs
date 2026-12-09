// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The APP's original DictionaryProvider selection and concrete
//! ResourcePathCursor subclass data. SQLite/AbstractCursor position, close and
//! observer state are not copied here and cross-process results are real Cursor
//! capabilities, never a serialization of database rows.
use super::{dictionary_pack_context::DictionaryPackContext,
    metadata_db_helper::{MetadataDbHelper, STATUS_AVAILABLE, STATUS_INSTALLED}};
use native_handler_runtime::CallbackFailure;
use native_database_cursor_client::{AbstractCursorConstructor, Cursor, CursorDispatch,
    CursorError, Failure, PositionReference, Text, TextArrayReceiver, TextReceiver};
use std::collections::HashMap;
use std::ffi::c_void;
use native_uri_client::{Uri, UriMatcher};
use once_cell::sync::OnceCell;
use native_content_values_client::ContentValues;

const MAIN_CATEGORY: &str = "main";
pub(crate) const AUTHORITY: &str = "com.android.inputmethod.dictionarypack.aosp";
const PROTOCOL: &[u16] = &[0x70, 0x72, 0x6f, 0x74, 0x6f, 0x63, 0x6f, 0x6c];
const V2: &[u16] = &[0x32];

struct Globals {
    // Original static CONTENT_URI and the two static Matcher allocations are
    // strong class fields. Only their owner-issued SDK capabilities live here.
    _content_uri: Uri,
    v1: UriMatcher,
    v2: UriMatcher,
}
static GLOBALS: OnceCell<Globals> = OnceCell::new();
fn globals() -> Result<&'static Globals, CallbackFailure> {
    GLOBALS.get_or_try_init(|| {
        let content_uri = Uri::parse(Some(&format!("content://{AUTHORITY}")
            .encode_utf16().collect::<Vec<_>>()))?;
        // Original field declarations construct both Matchers before the
        // static block performs any addURI mutation.
        let mut v1 = UriMatcher::new(0);
        let mut v2 = UriMatcher::new(0);
        let authority: Vec<u16> = AUTHORITY.encode_utf16().collect();
        for (path, code) in [("list", 1), ("*", 2)] {
            v1.add_uri(Some(&authority), Some(&path.encode_utf16().collect::<Vec<_>>()), code)?;
        }
        for (path, code) in [("*/metadata", 3), ("*/list", 4), ("*/dict/*", 5),
            ("*/datafile/*", 6)] {
            v2.add_uri(Some(&authority), Some(&path.encode_utf16().collect::<Vec<_>>()), code)?;
        }
        Ok(Globals { _content_uri: content_uri, v1, v2 })
    })
}

/// The actual APP ContentProvider object, with its receipt's original Context.
pub(crate) struct DictionaryProvider {
    // Original ContentProvider superclass owns attachInfo, attribution TLS and
    // its AppOps checks. The APP subclass does not duplicate these fields.
    superclass: native_content_provider_client::ContentProvider,
    context: OnceCell<DictionaryPackContext>,
}
impl DictionaryProvider {
    pub(crate) fn new() -> Result<Self, CallbackFailure> {
        globals()?;
        let superclass = native_content_provider_client::ContentProvider::new()?;
        Ok(Self { superclass, context: OnceCell::new() })
    }
    pub(crate) fn attach(&self, context: &native_application_abi::Context,
        application: &native_application_abi::Reference) -> Result<(), CallbackFailure> {
        // The framework's original attachInfo prefix has already attached this
        // same Context. Publish the receipt before the actual onCreate call;
        // construction itself must not wait for a Context or run onCreate.
        self.context.set(DictionaryPackContext::from_receipt(context, application))
            .map_err(|_| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "DictionaryProvider receipt was attached twice")))?;
        self.on_create();
        Ok(())
    }
    fn context(&self) -> Result<&DictionaryPackContext, CallbackFailure> {
        self.context.get().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn superclass_reference(&self) -> native_content_provider_abi::Reference {
        self.superclass.as_reference()
    }
    // This is the original onCreate body, after the real Provider constructor
    // and attachInfo receipt. It does not replace any framework initialization.
    pub(crate) fn on_create(&self) -> bool { true }
    fn match_uri(&self, uri: &Uri) -> Result<i32, CallbackFailure> {
        let protocol = uri.query_parameter(Some(PROTOCOL))?;
        let globals = globals()?;
        if protocol.as_deref() == Some(V2) { globals.v2.matches(uri) }
        else { globals.v1.matches(uri) }
    }
    fn client_id(&self, uri: &Uri) -> Result<Option<Vec<u16>>, CallbackFailure> {
        if uri.query_parameter(Some(PROTOCOL))?.as_deref() != Some(V2) { return Ok(None); }
        // Original PathSegments.get(0) throws instead of manufacturing an
        // empty client ID when a protocol-2 URI has no path segments.
        uri.path_segments()?.into_iter().next().map(Some)
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
    }
    pub(crate) fn get_type(&self, uri: &Uri) -> Result<Option<Vec<u16>>, CallbackFailure> {
        // PrivateLog.DEBUG=false skips its body, not this original concatenation
        // argument's Uri.toString evaluation.
        let _spelling = uri.spelling()?;
        let mime = match self.match_uri(uri)? {
            1 | 2 | 4 | 5 => Some("vnd.android.cursor.item/vnd.google.dictionarylist"),
            6 => Some("vnd.android.cursor.item/vnd.google.dictionary"),
            _ => None,
        };
        Ok(mime.map(|mime| mime.encode_utf16().collect()))
    }
    pub(crate) fn insert(&self, uri: Option<&Uri>, values: Option<&ContentValues>)
        -> Result<Option<Uri>, CallbackFailure> {
        let (Some(uri), Some(values)) = (uri, values) else { return Ok(None); };
        let _spelling = uri.spelling()?;
        let client = self.client_id(uri)?;
        match self.match_uri(uri)? {
            3 => MetadataDbHelper::update_client_info(self.context()?, client.as_deref(), values)?,
            5 => {
                let context = self.context()?;
                use super::word_list_metadata::{complete_with_defaults, MetadataFailure,
                    WordListMetadata};
                match complete_with_defaults(values) {
                    Ok(()) => {
                        // createFromContentValues' IAE/NPE are outside the
                        // BadFormatException catch, although still inside try.
                        let word = WordListMetadata::from_values(values)?;
                        MetadataDbHelper::mark_preinstalled(context, client.as_deref(), &word)?;
                    }
                    Err(MetadataFailure::BadFormat(failure)) => {
                        let readout = native_throwable_sdk::failure_throwable(&failure)
                            .ok_or_else(|| failure.clone())?;
                        // Original message evaluates ContentValues.toString
                        // before Log.w. The shared same-map formatter is used.
                        let mut message: Vec<u16> = "Not enough information to insert this dictionary "
                            .encode_utf16().collect();
                        message.extend(values.spelling()?);
                        // SAFETY: failure retains the same checked Throwable
                        // and APP class/code until this synchronous call returns.
                        native_log_output::write_failure_throwable(native_log_output::MAIN, 5, &"DictionaryProvider".encode_utf16().collect::<Vec<_>>(), &message, &readout)?;
                    }
                    Err(MetadataFailure::Other(failure)) => return Err(failure),
                }
                super::dictionary_pack_updates::publish_update_metadata_completed(context, true)?;
            }
            1 | 2 => {
                let _spelling = uri.spelling()?;
                return Err(native_throwable_sdk::unsupported_operation_message(Some(&
                    "Insertion in the dictionary is not supported in this version"
                        .encode_utf16().collect::<Vec<_>>())));
            }
            _ => {}
        }
        // Original returns its incoming Uri object, including unsupported
        // match codes. Retain that same capability, not parse its spelling.
        Ok(Some(uri.clone()))
    }
    // Original public ContentProvider.update override; the current selected V3
    // receipt has query/getType/insert/delete consumers, not an update sender.
    #[allow(dead_code)]
    pub(crate) fn update(&self, uri: Option<&Uri>) -> Result<i32, CallbackFailure> {
        // String concatenation is null-tolerant, but reads a present object's
        // original toString before throwing the same unsupported-operation error.
        if let Some(uri) = uri { let _ = uri.spelling()?; }
        Err(native_throwable_sdk::unsupported_operation_message(Some(&
            "Updating dictionary words is not supported".encode_utf16().collect::<Vec<_>>())))
    }
    pub(crate) fn delete(&self, uri: &Uri) -> Result<i32, CallbackFailure> {
        match self.match_uri(uri)? {
            2 | 6 => self.delete_data_file(uri),
            3 => {
                let client = self.client_id(uri)?;
                MetadataDbHelper::delete_client(self.context()?, client.as_deref())
                    .map(i32::from)
                    .map_err(native_sqlite_runtime_client::DatabaseError::into_callback_failure)
            }
            _ => Ok(0),
        }
    }
    fn delete_data_file(&self, uri: &Uri) -> Result<i32, CallbackFailure> {
        let id = uri.last_path_segment()?;
        let client = self.client_id(uri)?;
        let context = self.context()?;
        if id.as_ref().map_or(true, Vec::is_empty) { return Ok(0); }
        let database = MetadataDbHelper::database(context, client.as_deref())
            .map_err(native_sqlite_runtime_client::DatabaseError::into_callback_failure)?;
        let Some(word) = MetadataDbHelper::installed_or_deleting_by_id(&database, id.as_deref())?
            else { return Ok(0); };
        let status = word.get_as_integer(Some(&"status".encode_utf16().collect::<Vec<_>>()))?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Original version unboxing follows status even in the INSTALLED path.
        let _version = word.get_as_integer(Some(&"version".encode_utf16().collect::<Vec<_>>()))?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if status == super::metadata_db_helper::STATUS_DELETING {
            return Err(super::latin_ime::invariant(
                "DictionaryProvider positive MarkAsDeleted metadata action is not paired"));
        }
        if status == STATUS_INSTALLED {
            let result = uri.query_parameter(Some(&"result".encode_utf16().collect::<Vec<_>>()))?;
            if result.as_deref() == Some(&"failure".encode_utf16().collect::<Vec<_>>()) {
                return Err(super::latin_ime::invariant(
                    "DictionaryProvider positive broken-dictionary retry action is not paired"));
            }
            let filename = word.get_as_string(Some(&"filename".encode_utf16().collect::<Vec<_>>()))?;
            let file = context.file_stream_path(filename.as_deref())?;
            return file.delete().map(i32::from)
                .map_err(|error| super::binary_dictionary::file_failure(error.into()));
        }
        native_log_output::error_nullable(native_log_output::MAIN,
            Some(&"DictionaryProvider".encode_utf16().collect::<Vec<_>>()),
            Some(&format!("Attempt to delete a file whose status is {status}")
                .encode_utf16().collect::<Vec<_>>()))?;
        Ok(0)
    }
    pub(crate) fn query(&self, uri: &Uri) -> Result<Option<Cursor>, CallbackFailure> {
        // DebugLogUtils.DEBUG_ENABLED is false in this original product. Its
        // Uri object argument is still evaluated; PrivateLog's concatenation
        // additionally reads toString before getClientId and matchUri.
        let _spelling = uri.spelling()?;
        let client = self.client_id(uri)?;
        match self.match_uri(uri)? {
            1 | 4 => {
                let cursor = MetadataDbHelper::query_dictionaries(self.context()?, client.as_deref())
                    .map_err(native_sqlite_runtime_client::DatabaseError::into_callback_failure)?;
                // Both log-call argument expressions evaluate getCount even
                // when their original debug logging bodies are disabled.
                cursor.count().map_err(CursorError::into_callback_failure)?;
                cursor.count().map_err(CursorError::into_callback_failure)?;
                Ok(Some(cursor))
            }
            matched @ (2 | 5) => {
                if matched == 5 && !MetadataDbHelper::is_client_known(self.context()?, client.as_deref())
                    .map_err(native_sqlite_runtime_client::DatabaseError::into_callback_failure)? {
                    return Ok(None);
                }
                let locale = uri.last_path_segment()?;
                let context = self.context()?;
                let words = word_lists_for_locale(context, client.as_deref(), locale.as_deref())?;
                super::dictionary_pack_updates::update_now_if_not_updated_in_a_very_long_time(
                    context)?;
                ResourcePathCursor::create_cursor(words, context)
                    .map(Some).map_err(CursorError::into_callback_failure)
            }
            // These are the original unsupported query URI cases, not a
            // stand-in for a missing Provider or a failed SQLite query.
            _ => Ok(None),
        }
    }
}

pub(crate) struct WordListInfo {
    id: Vec<u16>,
    locale: Option<Vec<u16>>,
    raw_checksum: Option<Vec<u16>>,
    match_level: i32,
}

/// Actual ResourcePathCursor's immutable WordListInfo[] field. The Framework
/// AbstractCursor calls these overrides with its own live mPos, initially zero
/// for this concrete subclass, rather than giving the APP another mPos field.
pub(crate) struct ResourcePathCursor { word_lists: Vec<WordListInfo> }
impl ResourcePathCursor {
    pub(crate) fn create_cursor(word_lists: Vec<WordListInfo>, context: &DictionaryPackContext)
        -> Result<Cursor, CursorError> {
        // The collection is a constructor argument, not a preconstructed
        // subclass. Framework runs AbstractCursor's original -1/CloseGuard
        // prefix before the body moves these same WordListInfo references into
        // its final array and assigns the superclass mPos to zero.
        let mut arguments = Some(word_lists);
        let constructor = AbstractCursorConstructor {
            context: (&mut arguments as *mut Option<Vec<WordListInfo>>).cast(),
            construct: construct_resource_path_cursor,
        };
        // SAFETY: arguments outlive the synchronous constructor. The issued
        // dispatch owns one immutable APP allocation; Framework separately
        // retains this receipt's actual Application until its release returns.
        unsafe { Cursor::new_abstract_cursor(&constructor, Some(context.application.as_reference())) }
    }
    pub(crate) fn count(&self) -> i32 { self.word_lists.len() as i32 }
    pub(crate) fn column_names(&self) -> [&'static [u16]; 3] {
        // The original static names are borrowed through the SDK receiver,
        // not rebuilt via an allocating String conversion on each override.
        [&[0x69, 0x64], &[0x6c, 0x6f, 0x63, 0x61, 0x6c, 0x65],
            &[0x72, 0x61, 0x77, 0x43, 0x68, 0x65, 0x63, 0x6b, 0x73, 0x75, 0x6d]]
    }
    // These overrides really return zero regardless of position/column in the
    // original class; they are not SQLite conversion defaults or missing I/O.
    pub(crate) fn int(&self, _column: i32) -> i32 { 0 }
    pub(crate) fn long(&self, _column: i32) -> i64 { 0 }
    pub(crate) fn short(&self, _column: i32) -> i16 { 0 }
    pub(crate) fn float(&self, _column: i32) -> f32 { 0.0 }
    pub(crate) fn double(&self, _column: i32) -> f64 { 0.0 }
    pub(crate) fn string(&self, position: i32, column: i32)
        -> Result<Option<&[u16]>, CallbackFailure> {
        if !(0..=2).contains(&column) { return Ok(None); }
        let word = self.word_lists.get(position as usize).ok_or_else(|| {
            // Original array access's Android-visible error, not a Rust panic.
            // No array dereference occurs for an unsupported column.
            native_throwable_sdk::array_index_out_of_bounds_message(Some(&
                format!("length={}; index={position}", self.word_lists.len())
                    .encode_utf16().collect::<Vec<_>>()))
        })?;
        Ok(match column {
            0 => Some(word.id.as_slice()),
            1 => word.locale.as_deref(),
            2 => word.raw_checksum.as_deref(),
            _ => unreachable!(),
        })
    }
    pub(crate) fn is_null(&self, position: i32, column: i32) -> bool {
        // Preserve the unusual original implementation: a negative mPos does
        // not trigger an array read, and every column except id is reported null.
        position >= self.word_lists.len() as i32 || column != 0
    }
}

// These are the actual ResourcePathCursor overrides, not another cursor state
// implementation. The resident superclass supplies the live inherited mPos to
// each call, and retains the APP code while invoking/releasing this dispatch.
// API: C:android.database.AbstractCursor#<init>()
unsafe extern "C" fn construct_resource_path_cursor(arguments: *mut c_void,
    position: *const PositionReference, output: *mut CursorDispatch) -> Failure {
    let word_lists = (*arguments.cast::<Option<Vec<WordListInfo>>>()).take()
        .expect("synchronous ResourcePathCursor constructor invoked once");
    let cursor = Box::new(ResourcePathCursor { word_lists });
    let position = &*position;
    (position.set)(position.data, 0);
    *output = CursorDispatch {
        context: Box::into_raw(cursor).cast(),
        release: release_resource_path_cursor,
        count: resource_path_count,
        columns: resource_path_columns,
        long: resource_path_long,
        int: resource_path_int,
        short: resource_path_short,
        double: resource_path_double,
        float: resource_path_float,
        is_null: resource_path_is_null,
        string: resource_path_string,
    };
    Failure::success()
}
// API: C:android.database.AbstractCursor#<init>()
unsafe extern "C" fn release_resource_path_cursor(context: *const c_void) {
    drop(Box::from_raw(context.cast_mut().cast::<ResourcePathCursor>()));
}
// API: M:android.database.Cursor#getCount()
unsafe extern "C" fn resource_path_count(context: *const c_void, output: *mut i32) -> Failure {
    *output = (*context.cast::<ResourcePathCursor>()).count();
    Failure::success()
}
// API: M:android.database.Cursor#getColumnNames()
unsafe extern "C" fn resource_path_columns(context: *const c_void, output: *mut c_void,
    receive: TextArrayReceiver) -> Failure {
    let names = (*context.cast::<ResourcePathCursor>()).column_names();
    let names = names.map(|name| Text { data: name.as_ptr(), length: name.len() });
    receive(output, names.as_ptr(), names.len());
    Failure::success()
}
// API: M:android.database.Cursor#getLong(int)
unsafe extern "C" fn resource_path_long(context: *const c_void, _position: i32,
    column: i32, output: *mut i64) -> Failure {
    *output = (*context.cast::<ResourcePathCursor>()).long(column);
    Failure::success()
}
// API: M:android.database.Cursor#getInt(int)
unsafe extern "C" fn resource_path_int(context: *const c_void, _position: i32,
    column: i32, output: *mut i32) -> Failure {
    *output = (*context.cast::<ResourcePathCursor>()).int(column);
    Failure::success()
}
// API: M:android.database.Cursor#getShort(int)
unsafe extern "C" fn resource_path_short(context: *const c_void, _position: i32,
    column: i32, output: *mut i16) -> Failure {
    *output = (*context.cast::<ResourcePathCursor>()).short(column);
    Failure::success()
}
// API: M:android.database.Cursor#getDouble(int)
unsafe extern "C" fn resource_path_double(context: *const c_void, _position: i32,
    column: i32, output: *mut f64) -> Failure {
    *output = (*context.cast::<ResourcePathCursor>()).double(column);
    Failure::success()
}
// API: M:android.database.Cursor#getFloat(int)
unsafe extern "C" fn resource_path_float(context: *const c_void, _position: i32,
    column: i32, output: *mut f32) -> Failure {
    *output = (*context.cast::<ResourcePathCursor>()).float(column);
    Failure::success()
}
// API: M:android.database.Cursor#isNull(int)
unsafe extern "C" fn resource_path_is_null(context: *const c_void, position: i32,
    column: i32, output: *mut bool) -> Failure {
    *output = (*context.cast::<ResourcePathCursor>()).is_null(position, column);
    Failure::success()
}
// API: M:android.database.Cursor#getString(int)
unsafe extern "C" fn resource_path_string(context: *const c_void, position: i32,
    column: i32, output: *mut c_void, receive: TextReceiver) -> Failure {
    match (*context.cast::<ResourcePathCursor>()).string(position, column) {
        Ok(text) => {
            let span = Text { data: text.map_or(std::ptr::null(), |text| text.as_ptr()),
                length: text.map_or(0, <[u16]>::len) };
            receive(output, span);
            Failure::success()
        }
        Err(failure) => native_database_cursor_client::dispatch_failure(failure),
    }
}

pub(crate) fn word_lists_for_locale(context: &DictionaryPackContext,
    client_id: Option<&[u16]>, locale: Option<&[u16]>) -> Result<Vec<WordListInfo>, CallbackFailure> {
    let cursor = MetadataDbHelper::installed_deleting_or_available(context, client_id)
        .map_err(native_sqlite_runtime_client::DatabaseError::into_callback_failure)?;
    let result = (|| {
        let mut selected: HashMap<Vec<u16>, WordListInfo> = HashMap::new();
        let id_index = cursor.column_index(&"id".encode_utf16().collect::<Vec<_>>())
            .map_err(|error| error.into_callback_failure())?;
        let locale_index = cursor.column_index(&"locale".encode_utf16().collect::<Vec<_>>())
            .map_err(|error| error.into_callback_failure())?;
        let filename_index = cursor.column_index(&"filename".encode_utf16().collect::<Vec<_>>())
            .map_err(|error| error.into_callback_failure())?;
        let checksum_index = cursor.column_index(&"rawChecksum".encode_utf16().collect::<Vec<_>>())
            .map_err(|error| error.into_callback_failure())?;
        let status_index = cursor.column_index(&"status".encode_utf16().collect::<Vec<_>>())
            .map_err(|error| error.into_callback_failure())?;
        if cursor.move_to_first().map_err(|error| error.into_callback_failure())? {
            loop {
                let id = cursor.string(id_index).map_err(|error| error.into_callback_failure())?;
                if let Some(id) = id.filter(|id| !id.is_empty()) {
                    // Original TextUtils.split(nonempty, ":")/String.split limit
                    // zero drops trailing empty segments, but keeps leading ones.
                    let mut parts: Vec<_> = id.split(|unit| *unit == ':' as u16).collect();
                    while parts.last().map_or(false, |part| part.is_empty()) { parts.pop(); }
                    let category = if parts.len() == 2 { parts[0].to_vec() }
                        else { MAIN_CATEGORY.encode_utf16().collect() };
                    let row_locale = cursor.string(locale_index)
                        .map_err(|error| error.into_callback_failure())?;
                    let filename = cursor.string(filename_index)
                        .map_err(|error| error.into_callback_failure())?;
                    let raw_checksum = cursor.string(checksum_index)
                        .map_err(|error| error.into_callback_failure())?;
                    let status = cursor.int(status_index).map_err(|error| error.into_callback_failure())?;
                    let level = super::dictionary_info::locale_match(row_locale.as_deref(), locale);
                    if level >= 10 {
                        let keep = if status == STATUS_INSTALLED {
                            context.file_stream_path(filename.as_deref())?.is_file()
                                .map_err(|error| super::binary_dictionary::file_failure(error.into()))?
                        } else if status == STATUS_AVAILABLE {
                            super::dictionary_pack_updates::install_if_never_requested(
                                context, client_id, &id)?;
                            false
                        } else { true };
                        if keep && selected.get(&category).map_or(true, |previous|
                            previous.match_level < level) {
                            selected.insert(category, WordListInfo {
                                id, locale: row_locale, raw_checksum, match_level: level,
                            });
                        }
                    }
                }
                if !cursor.move_to_next().map_err(|error| error.into_callback_failure())? { break; }
            }
        }
        // The original private HashMap's values have no insertion/sort-order
        // contract. Selection ties preserve the first row of the ORDER BY locale
        // cursor; do not sort or deduplicate its database rows inside the APP.
        Ok(selected.into_values().collect())
    })();
    // Original finally: close runs after selection failure as well and a close
    // error takes precedence. No database object or query bindings escape here.
    cursor.close().map_err(|error| error.into_callback_failure())?;
    result
}

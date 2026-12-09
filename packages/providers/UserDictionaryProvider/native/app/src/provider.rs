// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original UserDictionaryProvider fields and startup query override.
//! Shared Context/IMM/SQLite/Uri/Cursor are accessed only through their issued SDK references.
use native_application_abi::Reference;
use native_backup_manager_client::BackupManager;
use native_content_provider_client::ContentProvider;
use native_context_sdk::{Context, TextServicesManager};
use native_database_cursor_client::Cursor;
use native_handler_runtime::CallbackFailure;
use native_input_method_manager_client::InputMethodManager;
use native_sqlite_runtime_client::{Database, DatabaseError, OpenHelper, OpenHelperCallbacks, QueryBuilder, WalMode};
use native_uri_client::{Uri, UriMatcher};
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex};

pub(crate) const CLASS: &str = "com.android.providers.userdictionary.UserDictionaryProvider";
const TAG: &[u16] = &[85,115,101,114,68,105,99,116,105,111,110,97,114,121,80,114,111,118,105,100,101,114];
struct Globals { matcher: UriMatcher, projection: Vec<Vec<u16>> }
static GLOBALS: OnceCell<Result<Globals, CallbackFailure>> = OnceCell::new();
fn units(value: &str) -> Vec<u16> { value.encode_utf16().collect() }
fn hash(value: &[u16]) -> i32 {
    value.iter().fold(0_i32, |hash, value| hash.wrapping_mul(31).wrapping_add(i32::from(*value)))
}
fn globals() -> Result<&'static Globals, CallbackFailure> {
    GLOBALS.get_or_init(|| {
        let mut matcher = UriMatcher::new(-1);
        let authority = units("user_dictionary");
        matcher.add_uri(Some(&authority), Some(&units("words")), 1)?;
        matcher.add_uri(Some(&authority), Some(&units("words/#")), 2)?;
        // Original ArrayMap.keyAt order is signed String.hashCode, with insertion
        // order inside a collision. This APP owns this one process-static map.
        let mut projection: Vec<_> = ["_id", "word", "frequency", "locale", "appid", "shortcut"]
            .into_iter().map(units).collect();
        projection.sort_by_key(|value| hash(value));
        Ok(Globals { matcher, projection })
    }).as_ref().map_err(Clone::clone)
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
fn argument(mut message: Vec<u16>, suffix: Option<&[u16]>) -> CallbackFailure {
    message.extend_from_slice(suffix.unwrap_or(&[110,117,108,108]));
    native_throwable_sdk::illegal_argument_message(Some(&message))
}
struct DatabaseHelper { context: Context }
impl OpenHelperCallbacks for DatabaseHelper {
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, DatabaseError> {
        self.context.database_path(name).map(|file| file.as_utf16().to_vec())
            .map_err(|error| DatabaseError::from_context(error.into_callback_failure()))
    }
    fn on_create(&self, database: &Database) -> Result<(), DatabaseError> {
        database.execute_schema(&units("CREATE TABLE words (_id INTEGER PRIMARY KEY,word TEXT,frequency INTEGER,locale TEXT,appid INTEGER,shortcut TEXT);"))
    }
    fn on_upgrade(&self, database: &Database, old: i32, new: i32) -> Result<(), DatabaseError> {
        if old == 1 && new == 2 {
            let message = units(&format!("Upgrading database from version {old} to version 2: adding shortcut column"));
            native_log_output::info_nullable(native_log_output::MAIN, Some(TAG), Some(&message))
                .map_err(DatabaseError::from_context)?;
            database.execute_schema(&units("ALTER TABLE words ADD shortcut TEXT;"))
        } else {
            let message = units(&format!("Upgrading database from version {old} to {new}, which will destroy all old data"));
            native_log_output::warning_nullable(native_log_output::MAIN, Some(TAG), Some(&message))
                .map_err(DatabaseError::from_context)?;
            database.execute_schema(&units("DROP TABLE IF EXISTS words"))?;
            self.on_create(database)
        }
    }
}
#[derive(Default)]
struct Fields {
    context: Option<Context>,
    helper: Option<Arc<OpenHelper>>,
    backup: Option<BackupManager>,
    ime: Option<InputMethodManager>,
    text: Option<TextServicesManager>,
}
pub(crate) struct UserDictionaryProvider { base: ContentProvider, fields: Mutex<Fields> }
impl UserDictionaryProvider {
    pub(crate) fn new() -> Result<Self, CallbackFailure> {
        globals()?; // Class static initialization precedes the same superclass constructor.
        let base = ContentProvider::new()?;
        Ok(Self { base, fields: Mutex::new(Fields::default()) })
    }
    pub(crate) fn superclass_reference(&self) -> native_content_provider_abi::Reference {
        self.base.as_reference()
    }
    pub(crate) fn attach(&self, context: &native_application_abi::Context,
        code_source: &Reference) -> Result<(), CallbackFailure> {
        let context = Context::from_borrowed(context);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).context = Some(context.clone());
        // Preserve original onCreate assignment order and partial commits. The resident
        // helper retains the actual LoadedApk/image code root outside its callback
        // allocation until release returns; it is not an Application business object.
        let helper = OpenHelper::new_with_source(&units("user_dict.db"), 2,
            WalMode::Default, 30_000, DatabaseHelper { context: context.clone() }, Some(code_source))
            .map_err(DatabaseError::into_callback_failure)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).helper = Some(Arc::new(helper));
        let backup = BackupManager::new(Some(context.as_abi()));
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).backup = Some(backup);
        let ime = context.input_method_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime = ime;
        let text = context.text_services_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text = text;
        Ok(())
    }
    fn can_access(&self) -> Result<bool, CallbackFailure> {
        extern "C" { fn native_binder_process_get_calling_uid() -> i32; }
        let uid = unsafe { native_binder_process_get_calling_uid() };
        if uid % 100_000 == 1000 || uid == 0 || uid == unsafe { libc::getuid() } as i32 {
            native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag",
                &format!("access granted uid={uid} via=privileged_or_self"));
            return Ok(true);
        }
        let package = self.base.calling_package()?;
        let ime = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(infos) = ime.enabled_input_method_list()? {
            for info in infos {
                let info = info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if info.service_application_uid() == uid && package.as_deref() == Some(info.package_name().as_slice()) {
                    native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag",
                        &format!("access granted uid={uid} via=enabled_ime"));
                    return Ok(true);
                }
            }
        }
        let text = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let _same_manager = text.as_reference();
        // Current admitted Latin caller is accepted by the real enabled-IME list.
        // A non-null TSM positive branch is not an empty spell-checker result.
        Err(boundary("UserProvider enabled spell-checker query is not paired"))
    }
    fn empty_cursor(&self, projection: Option<&[Option<Vec<u16>>]>) -> Result<Cursor, CallbackFailure> {
        let map = &globals()?.projection;
        let names = match projection {
            Some(projection) => {
                for column in projection {
                    if !column.as_ref().map_or(false, |column| map.contains(column)) {
                        return Err(argument(units("Unknown column: "), column.as_deref()));
                    }
                }
                projection.to_vec()
            },
            None => map.iter().cloned().map(Some).collect(),
        };
        let borrowed: Vec<_> = names.iter().map(|name| name.as_deref()).collect();
        Cursor::new_matrix_cursor(Some(&borrowed), 0).map_err(|error| error.into_callback_failure())
    }
    pub(crate) fn query(&self, uri: &Uri, projection: Option<&[Option<Vec<u16>>]>,
        selection: Option<&[u16]>, arguments: Option<&[Option<Vec<u16>>]>, order: Option<&[u16]>)
        -> Result<Option<Cursor>, CallbackFailure> {
        if !self.can_access()? {
            native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag", "query permission empty Cursor");
            return self.empty_cursor(projection).map(Some);
        }
        let mut builder = QueryBuilder::new().map_err(|error| error.into_callback_failure())?;
        match globals()?.matcher.matches(uri)? {
            code @ (1 | 2) => {
                let table = units("words");
                builder.set_tables(Some(&table));
                let map: Vec<_> = globals()?.projection.iter().map(|key| (Some(key.as_slice()), Some(key.as_slice()))).collect();
                builder.set_projection_map(Some(&map));
                if code == 2 {
                    let segments = uri.path_segments()?;
                    let segment = segments.get(1).ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
                    let mut where_clause = units("_id="); where_clause.extend_from_slice(segment);
                    builder.append_where(Some(&where_clause)).map_err(|error| error.into_callback_failure())?;
                }
            },
            _ => return Err(argument(units("Unknown URI "), Some(&uri.spelling()?))),
        }
        let default_order = units("frequency DESC");
        let order = order.filter(|order| !order.is_empty()).unwrap_or(&default_order);
        let (helper, context) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.helper.clone(), fields.context.clone())
        };
        let database = helper.ok_or_else(native_throwable_sdk::null_pointer_failure)?.readable()
            .map_err(DatabaseError::into_callback_failure)?;
        let projection: Option<Vec<_>> = projection.map(|values| values.iter().map(|value| value.as_deref()).collect());
        let arguments: Option<Vec<_>> = arguments.map(|values| values.iter().map(|value| value.as_deref()).collect());
        native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag", "provider SQL query enter");
        let cursor = builder.query(Some(&database), projection.as_deref(), selection, arguments.as_deref(), Some(order))
            .map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        context.content_resolver().map_err(native_context_sdk::Error::into_callback_failure)?
            .set_cursor_notification_uri(&cursor, uri).map_err(|error| error.into_callback_failure())?;
        native_log_output::warning_record(native_log_output::MAIN, "NativeUserDictDiag", "provider SQL Cursor returned");
        Ok(Some(cursor))
    }
    pub(crate) fn get_type(&self, uri: &Uri) -> Result<Option<Vec<u16>>, CallbackFailure> {
        match globals()?.matcher.matches(uri)? {
            1 => Ok(Some(units("vnd.android.cursor.dir/vnd.google.userword"))),
            2 => Ok(Some(units("vnd.android.cursor.item/vnd.google.userword"))),
            _ => Err(argument(units("Unknown URI "), Some(&uri.spelling()?))),
        }
    }
}

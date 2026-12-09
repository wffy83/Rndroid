// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BlockedNumberProvider's class initialization and onCreate. Database, backup,
//! Context and AppOps remain their original shared Framework owners.
use native_application_abi::Reference;
use native_backup_manager_client::BackupManager;
use native_content_provider_client::ContentProvider;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_sqlite_runtime_client::{Database, DatabaseError, OpenHelper, OpenHelperCallbacks, WalMode};
use native_uri_client::{Uri, UriMatcher};
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex};

pub(crate) const CLASS: &str = "com.android.providers.blockednumber.BlockedNumberProvider";
fn units(value: &str) -> Vec<u16> { value.encode_utf16().collect() }
struct Globals { matcher: UriMatcher, _columns: Vec<Vec<u16>> }
static GLOBALS: OnceCell<Result<Globals, CallbackFailure>> = OnceCell::new();
fn globals() -> Result<&'static Globals, CallbackFailure> {
    GLOBALS.get_or_init(|| {
        let mut matcher = UriMatcher::new(0);
        let authority = units("com.android.blockednumber");
        matcher.add_uri(Some(&authority), Some(&units("blocked")), 1000)?;
        matcher.add_uri(Some(&authority), Some(&units("blocked/#")), 1001)?;
        let mut columns: Vec<_> = ["_id", "original_number", "e164_number"].into_iter().map(units).collect();
        // ProjectionMap inherits ArrayMap's signed String hash order.
        columns.sort_by_key(|s| s.iter().fold(0_i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(*c))));
        Ok(Globals { matcher, _columns: columns })
    }).as_ref().map_err(Clone::clone)
}
struct HelperCallbacks { context: Context }
impl OpenHelperCallbacks for HelperCallbacks {
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, DatabaseError> {
        self.context.database_path(name).map(|file| file.as_utf16().to_vec())
            .map_err(|error| DatabaseError::from_context(error.into_callback_failure()))
    }
    fn on_create(&self, db: &Database) -> Result<(), DatabaseError> {
        db.execute_schema(&units("CREATE TABLE blocked (_id INTEGER PRIMARY KEY AUTOINCREMENT,original_number TEXT NOT NULL UNIQUE,e164_number TEXT)"))?;
        db.execute_schema(&units("CREATE INDEX blocked_number_idx_original ON blocked (original_number);"))?;
        db.execute_schema(&units("CREATE INDEX blocked_number_idx_e164 ON blocked (e164_number);"))
    }
    fn on_upgrade(&self, db: &Database, old: i32, _new: i32) -> Result<(), DatabaseError> {
        if old < 2 { db.execute_schema(&units("DROP TABLE IF EXISTS blocked"))?; self.on_create(db)?; }
        Ok(())
    }
}
// Original synchronized BlockedNumberDatabaseHelper.sInstance, in this APP image
// only. Constructing SQLiteOpenHelper does not open/create the database.
static HELPER: OnceCell<Arc<OpenHelper>> = OnceCell::new();
#[derive(Default)]
struct Fields {
    helper: Option<Arc<OpenHelper>>,
    backup: Option<BackupManager>,
    app_ops: Option<Reference>,
}
pub(crate) struct BlockedNumberProvider { base: ContentProvider, fields: Mutex<Fields> }
impl BlockedNumberProvider {
    pub(crate) fn new() -> Result<Self, CallbackFailure> {
        globals()?;
        Ok(Self { base: ContentProvider::new()?, fields: Mutex::new(Fields::default()) })
    }
    pub(crate) fn superclass_reference(&self) -> native_content_provider_abi::Reference {
        self.base.as_reference()
    }
    pub(crate) fn attach(&self, _context: &native_application_abi::Context,
        code_source: &Reference) -> Result<(), CallbackFailure> {
        // Original getContext returns the SAME superclass's already committed
        // Context; no Application lookup or other acore package's Context.
        let context = self.base.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = Context::from_borrowed(&context);
        let helper = HELPER.get_or_try_init(|| OpenHelper::new_with_source(
            &units("blockednumbers.db"), 2, WalMode::Default, 30_000,
            HelperCallbacks { context: context.clone() }, Some(code_source))
                .map(Arc::new).map_err(DatabaseError::into_callback_failure))?.clone();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).helper = Some(helper);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).backup =
            Some(BackupManager::new(Some(context.as_abi())));
        // Parent getAppOpsManager is a captured-field read, including true null;
        // never re-query Context or reconstruct a manager/permission authority.
        let app_ops = self.base.app_ops_manager();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app_ops = app_ops;
        Ok(())
    }
    pub(crate) fn get_type(&self, uri: &Uri) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let value = match globals()?.matcher.matches(uri)? {
            1000 => "vnd.android.cursor.dir/blocked_number",
            1001 => "vnd.android.cursor.item/blocked_number",
            _ => {
                let mut message = units("Unsupported URI: "); message.extend(uri.spelling()?);
                return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
            }
        };
        Ok(Some(units(value)))
    }
}

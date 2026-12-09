// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CalendarDatabaseHelper: the APP singleton and its original SQLiteOpenHelper callbacks.
use crate::schema::{self, tables, DATABASE_NAME, DATABASE_VERSION};
use native_application_abi::Reference;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_sqlite_runtime_client::{Database, DatabaseError, InsertHelper, OpenHelper, OpenHelperCallbacks, WalMode};
use native_sync_state_helper::SyncStateContentProviderHelper;
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex};

const TAG: &str = "CalendarDatabaseHelper";
struct Singleton { monitor: Monitor, value: Mutex<Option<Arc<CalendarDatabaseHelper>>> }
static SINGLETON: Lazy<Singleton> = Lazy::new(|| Singleton {
    monitor: Monitor::new(), value: Mutex::new(None),
});
#[derive(Default)]
struct Inserters {
    calendars: Option<Arc<InsertHelper>>, colors: Option<Arc<InsertHelper>>,
    events: Option<Arc<InsertHelper>>, raw_times: Option<Arc<InsertHelper>>,
    instances: Option<Arc<InsertHelper>>, attendees: Option<Arc<InsertHelper>>,
    reminders: Option<Arc<InsertHelper>>, alerts: Option<Arc<InsertHelper>>,
    extended: Option<Arc<InsertHelper>>,
}
/// One process singleton, as in the original Calendar APP, not a Framework database singleton.
pub struct CalendarDatabaseHelper {
    inserters: Arc<Mutex<Inserters>>,
    sync_state: Arc<SyncStateContentProviderHelper>,
    // Resident Frame retains the actual APP source through final callback destruction.
    open_helper: OpenHelper,
}
#[derive(Debug)]
struct UnpairedVersion { old: i32, new: i32 }
impl std::fmt::Display for UnpairedVersion {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "CalendarDatabaseHelper historical version path {} -> {} is not implemented", self.old, self.new)
    }
}
impl std::error::Error for UnpairedVersion {}
struct Callbacks {
    inserters: Arc<Mutex<Inserters>>,
    sync_state: Arc<SyncStateContentProviderHelper>,
    context: Context,
}
impl CalendarDatabaseHelper {
    /// Original class-monitor singleton. Construction is lazy and does not open calendar.db.
    pub fn get_instance(context: &Context, source: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        let _class = SINGLETON.monitor.enter();
        if let Some(value) = SINGLETON.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            crate::diagnostic(|| format!("helper.get_instance.return result=reused helper_local={:p}",
                Arc::as_ptr(&value)));
            return Ok(value);
        }
        crate::diagnostic(|| format!("helper.new.enter requested_schema={DATABASE_VERSION}"));
        let inserters = Arc::new(Mutex::new(Inserters::default()));
        let sync_state = Arc::new(SyncStateContentProviderHelper::new());
        let callbacks = Callbacks { inserters: inserters.clone(), sync_state: sync_state.clone(), context: context.clone() };
        // OpenParams.Builder's original timeout is unset (-1), not an explicit zero timeout.
        let open_helper = OpenHelper::new_with_source(&DATABASE_NAME.encode_utf16().collect::<Vec<_>>(),
            DATABASE_VERSION, WalMode::Default, -1, callbacks, Some(source))
            .map_err(DatabaseError::into_callback_failure)?;
        let helper = Arc::new(Self { inserters, sync_state, open_helper });
        *SINGLETON.value.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(helper.clone());
        crate::diagnostic(|| format!("helper.new.return helper_local={:p} requested_schema={DATABASE_VERSION}",
            Arc::as_ptr(&helper)));
        Ok(helper)
    }
    /// Original synchronized getWritableDatabase delegates to this same OpenHelper.
    pub fn writable(&self) -> Result<Database, DatabaseError> { self.open_helper.writable() }
    /// The inherited getReadableDatabase uses the original write-first/read-only fallback.
    pub fn readable(&self) -> Result<Database, DatabaseError> { self.open_helper.readable() }
    /// Original inherited close. It does not close/reset the nine Inserter fields itself.
    pub fn close(&self) -> Result<(), DatabaseError> {
        crate::diagnostic(|| format!("helper.close.enter helper_local={:p}", self));
        let result = self.open_helper.close();
        crate::diagnostic(|| format!("helper.close.return helper_local={:p} result={}",
            self, if result.is_ok() { "ok" } else { "error" }));
        result
    }
    /// Returns this helper's same original SyncState component, not a second database/cache.
    pub fn get_sync_state(&self) -> &SyncStateContentProviderHelper { &self.sync_state }
    fn insert(&self, values: &native_content_values_client::ContentValues,
        select: fn(&Inserters) -> &Option<Arc<InsertHelper>>, replace: bool) -> Result<i64, DatabaseError> {
        // Capture the actual receiver under only the short Rust storage loan. Its original
        // transaction, policy callbacks, and final release all run outside this field lock.
        let inserter = select(&self.inserters.lock().unwrap_or_else(std::sync::PoisonError::into_inner)).clone();
        let inserter = inserter
            .ok_or_else(|| DatabaseError::from_context(native_throwable_sdk::null_pointer_failure()))?;
        if replace { inserter.replace(values) } else { inserter.insert(values) }
    }
}
macro_rules! insert_method {
    ($name:ident, $field:ident, $replace:literal) => {
        impl CalendarDatabaseHelper {
            #[doc = concat!("Original CalendarDatabaseHelper ", stringify!($name), " delegation to its same InsertHelper.")]
            pub fn $name(&self, values: &native_content_values_client::ContentValues) -> Result<i64, DatabaseError> {
                self.insert(values, |fields| &fields.$field, $replace)
            }
        }
    };
}
insert_method!(calendars_insert, calendars, false);
insert_method!(colors_insert, colors, false);
insert_method!(events_insert, events, false);
insert_method!(events_raw_times_insert, raw_times, false);
insert_method!(events_raw_times_replace, raw_times, true);
insert_method!(instances_insert, instances, false);
insert_method!(instances_replace, instances, true);
insert_method!(attendees_insert, attendees, false);
insert_method!(reminders_insert, reminders, false);
insert_method!(calendar_alerts_insert, alerts, false);
insert_method!(extended_properties_insert, extended, false);

impl OpenHelperCallbacks for Callbacks {
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, DatabaseError> {
        self.context.database_path(name).map(|file| file.as_utf16().to_vec())
            .map_err(|error| DatabaseError::from_context(error.into_callback_failure()))
    }
    fn on_open(&self, database: &Database) -> Result<(), DatabaseError> {
        // Callback receiver is this original retained helper callback object, not a
        // database wrapper address. version() would add a PRAGMA, so do not call it.
        crate::diagnostic(|| format!("helper.on_open.enter callback_local={:p} requested_schema={DATABASE_VERSION} actual_version=unobserved", self));
        let result: Result<(), DatabaseError> = (|| {
        self.sync_state.on_database_opened(database)?;
        macro_rules! publish {
            ($field:ident, $table:expr) => {{
                let inserter = Arc::new(InsertHelper::new(database, &$table.encode_utf16().collect::<Vec<_>>()));
                let old = self.inserters.lock().unwrap_or_else(std::sync::PoisonError::into_inner).$field.replace(inserter);
                drop(old);
            }};
        }
        publish!(calendars, tables::CALENDARS);
        publish!(colors, tables::COLORS);
        publish!(events, tables::EVENTS);
        publish!(raw_times, tables::EVENTS_RAW_TIMES);
        publish!(instances, tables::INSTANCES);
        publish!(attendees, tables::ATTENDEES);
        publish!(reminders, tables::REMINDERS);
        publish!(alerts, tables::CALENDAR_ALERTS);
        publish!(extended, tables::EXTENDED_PROPERTIES);
        Ok(())
        })();
        crate::diagnostic(|| format!("helper.on_open.return callback_local={:p} result={}",
            self, if result.is_ok() { "ok" } else { "error" }));
        result
    }
    fn on_create(&self, database: &Database) -> Result<(), DatabaseError> {
        crate::diagnostic(|| format!("helper.on_create.enter callback_local={:p} requested_schema={DATABASE_VERSION}", self));
        let result: Result<(), DatabaseError> = (|| {
        native_log_output::info_nullable(native_log_output::MAIN,
            Some(&TAG.encode_utf16().collect::<Vec<_>>()),
            Some(&"Bootstrapping database".encode_utf16().collect::<Vec<_>>()))
            .map_err(DatabaseError::from_context)?;
        self.sync_state.create_database(database)?;
        for statement in schema::BEFORE_CACHE { execute(database, statement)?; }
        cache_insert(database, true, "timezoneDatabaseVersion", "2009s")?;
        cache_insert(database, false, "timezoneType", "auto")?;
        let default_zone = native_time_zone_client::TimeZone::get_default()
            .map_err(|error| DatabaseError::from_context(error.into_callback_failure()))?.id();
        cache_insert(database, false, "timezoneInstances", &default_zone)?;
        cache_insert(database, false, "timezoneInstancesPrevious", &default_zone)?;
        for statement in schema::AFTER_CACHE { execute(database, statement)?; }
        execute(database, schema::DROP_EVENTS_VIEW)?;
        execute(database, schema::CREATE_EVENTS_VIEW)?;
        for statement in schema::FINAL_TRIGGERS { execute(database, statement)?; }
        crate::sync::schedule_sync(None, false, None).map_err(DatabaseError::from_context)
        })();
        crate::diagnostic(|| format!("helper.on_create.return callback_local={:p} result={}",
            self, if result.is_ok() { "ok" } else { "error" }));
        result
    }
    fn on_upgrade(&self, _database: &Database, old: i32, new: i32) -> Result<(), DatabaseError> {
        // The reference User0 input is schema 601. Unported historical migrations must
        // neither return success nor acquire SQLException membership and erase user data.
        crate::diagnostic(|| format!("helper.on_upgrade.enter callback_local={:p} old={old} new={new} result=unpaired", self));
        Err(DatabaseError::from_context(CallbackFailure::new(UnpairedVersion { old, new })))
    }
    fn on_downgrade(&self, _database: &Database, old: i32, new: i32) -> Result<(), DatabaseError> {
        crate::diagnostic(|| format!("helper.on_downgrade.enter callback_local={:p} old={old} new={new} result=unpaired", self));
        Err(DatabaseError::from_context(CallbackFailure::new(UnpairedVersion { old, new })))
    }
}
fn execute(database: &Database, sql: &str) -> Result<(), DatabaseError> {
    database.execute_schema(&sql.encode_utf16().collect::<Vec<_>>())
}
fn cache_insert(database: &Database, replace: bool, key: &str, value: &str) -> Result<(), DatabaseError> {
    let id = key.encode_utf16().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)));
    // Original bootstrap uses execSQL's literal spelling, not ContentValues/replace's catch.
    execute(database, &format!("INSERT {}INTO CalendarCache (_id, key, value) VALUES ({id},'{key}','{value}');",
        if replace { "OR REPLACE " } else { "" }))
}

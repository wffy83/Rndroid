// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Settings' generated Battery database/DAO constructors and lazy SlicesDatabaseHelper.
//! This bind-time group neither opens a database nor substitutes results for unreached queries.
use native_application_client::ApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};
use once_cell::sync::OnceCell;

static BATTERY: Mutex<Option<Arc<BatteryStateDatabase>>> = Mutex::new(None);
struct DaoState {
    _database: Weak<BatteryStateDatabase>,
    // Original insertion adapter and two SharedSQLiteStatements all start unlocked/uncompiled.
    _statements: [native_androidx_room::SharedSQLiteStatement; 3],
}
#[derive(Clone, Copy)]
pub enum DaoKind { BatteryState, AppUsageEvent, BatteryEvent }
pub struct DaoLease {
    _database: Arc<BatteryStateDatabase>,
    _dao: Arc<DaoState>,
}
struct DaoSlots { battery_state: Option<Arc<DaoState>>, app_usage_event: Option<Arc<DaoState>>,
    battery_event: Option<Arc<DaoState>> }
pub struct BatteryStateDatabase {
    _room: Arc<native_androidx_room::RoomDatabase>,
    monitor: native_monitor_client::Monitor,
    daos: Mutex<DaoSlots>,
}
impl BatteryStateDatabase {
    pub fn get_instance(context: &Context) -> Result<Arc<Self>, CallbackFailure> {
        // Original getter is not synchronized. Lock only field access; do not serialize
        // the actual builder or move its publication/log ahead of a possible failure.
        if let Some(database) = BATTERY.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            return Ok(database);
        }
        let room = native_androidx_room::Builder::new(context.clone(), "battery-usage-db-v8")?
            .allow_main_thread_queries().fallback_to_destructive_migration()
            .build(native_androidx_room::GeneratedConstructor {
                version: 1, tables: &["AppUsageEventEntity", "BatteryEventEntity", "BatteryState"],
                identity_hash: "5dd9521ee6c64dfabe18d13749110a4b",
                legacy_identity_hash: "7634778bca85aae6e53d1c760463156c",
            })?;
        let database = Arc::new(Self { _room: room, monitor: native_monitor_client::Monitor::new(),
            daos: Mutex::new(DaoSlots { battery_state: None, app_usage_event: None, battery_event: None }) });
        *BATTERY.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&database));
        native_log_output::debug_record(native_log_output::MAIN, "BatteryStateDatabase", "initialize battery states database");
        Ok(database)
    }
    pub fn dao(self: &Arc<Self>, kind: DaoKind) -> DaoLease {
        let select = |slots: &DaoSlots| match kind {
            DaoKind::BatteryState => slots.battery_state.clone(),
            DaoKind::AppUsageEvent => slots.app_usage_event.clone(),
            DaoKind::BatteryEvent => slots.battery_event.clone(),
        };
        let current = { select(&self.daos.lock().unwrap_or_else(std::sync::PoisonError::into_inner)) };
        if let Some(dao) = current { return DaoLease { _database: Arc::clone(self), _dao: dao }; }
        let _monitor = self.monitor.enter();
        let mut slots = self.daos.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let slot = match kind { DaoKind::BatteryState => &mut slots.battery_state,
            DaoKind::AppUsageEvent => &mut slots.app_usage_event, DaoKind::BatteryEvent => &mut slots.battery_event };
        let dao = Arc::clone(slot.get_or_insert_with(|| Arc::new(DaoState {
            _database: Arc::downgrade(self),
            _statements: [native_androidx_room::SharedSQLiteStatement::new(&self._room),
                native_androidx_room::SharedSQLiteStatement::new(&self._room),
                native_androidx_room::SharedSQLiteStatement::new(&self._room)],
        })));
        DaoLease { _database: Arc::clone(self), _dao: dao }
    }
}

pub struct SlicesDatabaseAccessor { _context: Context, _helper: Arc<SlicesDatabaseHelper> }
struct SlicesDatabaseHelper { _application: Option<ApplicationContext>,
    _helper: native_sqlite_runtime_client::OpenHelper }
static SLICES: OnceCell<native_monitor_client::Monitor> = OnceCell::new();
static SLICE_HELPER: Mutex<Option<Arc<SlicesDatabaseHelper>>> = Mutex::new(None);
struct SliceCallbacks { context: Option<ApplicationContext> }
impl native_sqlite_runtime_client::OpenHelperCallbacks for SliceCallbacks {
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, native_sqlite_runtime_client::DatabaseError> {
        let context = self.context.as_ref().ok_or_else(|| native_sqlite_runtime_client::DatabaseError::from_context(
            native_throwable_sdk::null_pointer_failure()))?;
        Context::from(context).database_path(name).map(|file| file.as_utf16().to_vec())
            .map_err(|error| native_sqlite_runtime_client::DatabaseError::from_context(error.into_callback_failure()))
    }
    fn on_create(&self, _: &native_sqlite_runtime_client::Database)
        -> Result<(), native_sqlite_runtime_client::DatabaseError> {
        Err(native_sqlite_runtime_client::DatabaseError::from_context(super::boundary(
            "SlicesDatabaseHelper schema/open path is not migrated")))
    }
    fn on_upgrade(&self, _: &native_sqlite_runtime_client::Database, _: i32, _: i32)
        -> Result<(), native_sqlite_runtime_client::DatabaseError> {
        Err(native_sqlite_runtime_client::DatabaseError::from_context(super::boundary(
            "SlicesDatabaseHelper upgrade path is not migrated")))
    }
}
impl SlicesDatabaseAccessor {
    pub fn new(context: &Context, source: &native_application_abi::Reference) -> Result<Self, CallbackFailure> {
        let _monitor = SLICES.get_or_init(native_monitor_client::Monitor::new).enter();
        let existing = SLICE_HELPER.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let helper = match existing {
            Some(helper) => helper,
            None => {
                // Exactly the original first getInstance call's getApplicationContext. The
                // SQLiteOpenHelper constructor is lazy; preserve nullable Context until use.
                let application = context.application_context();
                let helper = native_sqlite_runtime_client::OpenHelper::new_with_source(
                    &"slices_index.db".encode_utf16().collect::<Vec<_>>(), 9,
                    native_sqlite_runtime_client::WalMode::Default, -1,
                    SliceCallbacks { context: application.clone() }, Some(source))
                    .map_err(native_sqlite_runtime_client::DatabaseError::into_callback_failure)?;
                let helper = Arc::new(SlicesDatabaseHelper { _application: application, _helper: helper });
                *SLICE_HELPER.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&helper));
                helper
            }
        };
        Ok(Self { _context: context.clone(), _helper: helper })
    }
}

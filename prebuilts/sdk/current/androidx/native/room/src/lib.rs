// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Room 2.5.0-alpha01's reached databaseBuilder/build/RoomDatabase.init constructor path.
//! Generated entity/DAO business stays in the original APP. No database is opened, schema
//! validated, task posted, or query declared successful by this constructor-only component.
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_androidx_arch_task_executor::IoThreadExecutor;
use native_androidx_sqlite_framework::{Callback, FrameworkSQLiteOpenHelper};
use std::{collections::HashMap, sync::{Arc, Mutex, RwLock, Weak,
    atomic::AtomicBool}};

/// Original generated createInvalidationTracker/createOpenHelper constructor facts.
pub struct GeneratedConstructor {
    pub version: i32,
    pub tables: &'static [&'static str],
    pub identity_hash: &'static str,
    pub legacy_identity_hash: &'static str,
}
/// Original Room.databaseBuilder configuration owned by its caller, not a DB singleton.
pub struct Builder {
    context: Context,
    name: String,
    allow_main_thread_queries: bool,
    require_migration: bool,
}
impl Builder {
    pub fn new(context: Context, name: &str) -> Result<Self, CallbackFailure> {
        if name.trim_matches(|character| character <= '\u{0020}').is_empty() {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Cannot build a database with null or empty name. If you are trying to create an in memory database, use Room.inMemoryDatabaseBuilder".encode_utf16().collect::<Vec<_>>())));
        }
        Ok(Self { context, name: name.to_owned(), allow_main_thread_queries: false,
            require_migration: true })
    }
    pub fn allow_main_thread_queries(mut self) -> Self {
        self.allow_main_thread_queries = true; self
    }
    pub fn fallback_to_destructive_migration(mut self) -> Self {
        self.require_migration = false; self
    }
    /// Original default executors/factory, AUTOMATIC journal decision, generated constructor,
    /// then init. The Context is the actual attached Provider Context passed to Room.
    pub fn build(self, generated: GeneratedConstructor) -> Result<Arc<RoomDatabase>, CallbackFailure> {
        let query = native_androidx_arch_task_executor::io_thread_executor();
        let transaction = Arc::clone(&query);
        let manager = self.context.activity_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let wal = !manager.is_low_ram_device()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        // This generated database requires no converters/specs/migrations; its constructor
        // first creates InvalidationTracker, then init constructs its lazy SQLite wrapper.
        Ok(Arc::new_cyclic(|database| {
            let tracker = InvalidationTracker::new(database.clone(), generated.tables);
            let callback: Arc<dyn Callback> = Arc::new(RoomOpenHelper {
                _database: database.clone(), _configuration_context: self.context.clone(),
                version: generated.version, _identity_hash: generated.identity_hash,
                _legacy_identity_hash: generated.legacy_identity_hash,
            });
            let helper = FrameworkSQLiteOpenHelper::new(self.context.clone(), self.name, callback);
            helper.configure_before_open(wal);
            RoomDatabase { _context: self.context, _helper: helper, _invalidation_tracker: tracker,
                _query_executor: query, _transaction_executor: TransactionExecutor {
                    _executor: transaction, _queue: Mutex::new(Vec::new()), _active: Mutex::new(None),
                }, _allow_main_thread_queries: self.allow_main_thread_queries,
                _write_ahead_logging_enabled: wal, _require_migration: self.require_migration,
                _allow_destructive_migration_on_downgrade: false, _close_lock: RwLock::new(()),
                _type_converters: HashMap::new(), _auto_migration_specs: HashMap::new() }
        }))
    }
}
/// Original RoomDatabase state; unentered open/query/transaction APIs remain unimplemented.
pub struct RoomDatabase {
    _context: Context,
    _helper: FrameworkSQLiteOpenHelper,
    _invalidation_tracker: InvalidationTracker,
    _query_executor: Arc<IoThreadExecutor>,
    _transaction_executor: TransactionExecutor,
    _allow_main_thread_queries: bool,
    _write_ahead_logging_enabled: bool,
    _require_migration: bool,
    _allow_destructive_migration_on_downgrade: bool,
    _close_lock: RwLock<()>,
    _type_converters: HashMap<String, ()>,
    _auto_migration_specs: HashMap<String, ()>,
}
/// Original SharedSQLiteStatement constructor state, including the SAME RoomDatabase.
/// Generated insertion/statement subclasses remain in the APP; acquire/SQL is unentered.
pub struct SharedSQLiteStatement {
    // The generated database owns its DAO; outward DAO leases retain that database. This
    // internal backedge is collectible rather than forming a new native reference cycle.
    _database: Weak<RoomDatabase>,
    _locked: AtomicBool,
    _statement: Option<()>,
}
impl SharedSQLiteStatement {
    /// Original SharedSQLiteStatement(RoomDatabase), preserving this exact database backedge.
    pub fn new(database: &Arc<RoomDatabase>) -> Self {
        Self { _database: Arc::downgrade(database), _locked: AtomicBool::new(false),
            _statement: None }
    }
}
struct TransactionExecutor {
    _executor: Arc<IoThreadExecutor>,
    _queue: Mutex<Vec<()>>,
    _active: Mutex<Option<()>>,
}
struct RoomOpenHelper {
    // Weak backedges replace only collectible owner cycles; the APP singleton/outward DAO
    // leases keep the real database alive, and no alternate database is constructed.
    _database: Weak<RoomDatabase>,
    _configuration_context: Context,
    version: i32,
    _identity_hash: &'static str,
    _legacy_identity_hash: &'static str,
}
impl Callback for RoomOpenHelper { fn version(&self) -> i32 { self.version } }
struct InvalidationTracker {
    _database: Weak<RoomDatabase>,
    _table_id_lookup: HashMap<String, usize>,
    _table_names: Vec<String>,
    _pending_refresh: AtomicBool,
    _initialized: bool,
    _observed_table_counts: Mutex<Vec<i64>>,
    _trigger_states: Mutex<Vec<bool>>,
    _observer_map: Mutex<Vec<()>>,
}
impl InvalidationTracker {
    fn new(database: Weak<RoomDatabase>, tables: &[&str]) -> Self {
        // Generated names are ASCII; this is the original Locale.US lower-case result,
        // not default-locale lookup or a newly shared locale authority.
        let names: Vec<String> = tables.iter().map(|name| name.to_ascii_lowercase()).collect();
        Self { _database: database,
            _table_id_lookup: names.iter().cloned().enumerate().map(|(id, name)| (name, id)).collect(),
            _table_names: names, _pending_refresh: AtomicBool::new(false), _initialized: false,
            _observed_table_counts: Mutex::new(vec![0; tables.len()]),
            _trigger_states: Mutex::new(vec![false; tables.len()]), _observer_map: Mutex::new(Vec::new()) }
    }
}

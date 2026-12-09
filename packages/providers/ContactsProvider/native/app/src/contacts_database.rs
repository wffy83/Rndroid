// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The concrete ContactsDatabaseHelper and its Profile subclass projection.
//! Each process singleton captures its own original first Context. OpenHelper,
//! SQLite, locale defaults, DeviceConfig and digest state keep their real owners.
use super::country_monitor::{CountryChanged, CountryMonitor};
use super::phone_account_migration::{Kind, PhoneAccountMigration};
use native_application_abi::{Reference, SourceBinding};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_message_digest_sdk::MessageDigest;
use native_monitor_client::Monitor;
use native_sqlite_runtime_client::{
    Database, DatabaseError, OpenHelper, OpenHelperCallbacks, WalMode,
};
use native_sync_state_helper::SyncStateContentProviderHelper;
use native_thread_pool_executor_client::{
    thread_runnable_body, Completion, FixedThreadPool, Task, Value,
};
use once_cell::sync::{Lazy, OnceCell};
use std::sync::{
    atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering},
    Arc, Mutex, Weak,
};

fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
fn initialize<T>(cell: &OnceCell<T>, value: T) {
    // Each call is a one-shot assignment on the newly allocated concrete helper;
    // no foreign constructor/callback executes under a Rust cell storage loan.
    assert!(
        cell.set(value).is_ok(),
        "Contacts helper field initialized twice"
    );
}

static CONTACTS_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);
static PROFILE_MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);
static CONTACTS: Mutex<Option<Arc<ContactsDatabaseHelper>>> = Mutex::new(None);
static PROFILE: Mutex<Option<Arc<ContactsDatabaseHelper>>> = Mutex::new(None);

struct Callbacks {
    owner: Weak<ContactsDatabaseHelper>,
}
impl Callbacks {
    fn owner(&self) -> Result<Arc<ContactsDatabaseHelper>, DatabaseError> {
        self.owner.upgrade().ok_or_else(|| {
            DatabaseError::from_context(unpaired(
                "Contacts OpenHelper callback lost its enclosing concrete helper",
            ))
        })
    }
}
impl OpenHelperCallbacks for Callbacks {
    fn database_path(&self, name: &[u16]) -> Result<Vec<u16>, DatabaseError> {
        self.owner()?
            .context
            .database_path(name)
            .map(|path| path.as_utf16().to_vec())
            .map_err(|error| DatabaseError::from_context(error.into_callback_failure()))
    }
    fn on_create(&self, _database: &Database) -> Result<(), DatabaseError> {
        // 458's real recovery inputs are already version 1604. The retained
        // current-schema bodies are not falsely called a complete first-create
        // path before its legacy/nickname/statistics/post-create tails are wired.
        Err(DatabaseError::from_context(unpaired(
            "Contacts/Profile first-create schema tail is not paired",
        )))
    }
    fn on_upgrade(&self, _database: &Database, _old: i32, _new: i32) -> Result<(), DatabaseError> {
        Err(DatabaseError::from_context(unpaired(
            "Contacts/Profile historical schema upgrade is not paired",
        )))
    }
    fn on_open(&self, database: &Database) -> Result<(), DatabaseError> {
        let owner = self.owner()?;
        super::database_on_open::on_open(
            database,
            &owner.name,
            &owner.common_mime_types,
            &owner.sync_state,
            &owner.creation_time,
            owner.profile,
        )
        .map_err(DatabaseError::from_context)
    }
    fn on_before_delete(&self, database: &Database) -> Result<(), DatabaseError> {
        super::database_on_open::on_before_delete(database).map_err(DatabaseError::from_context)
    }
}

pub(crate) struct ContactsDatabaseHelper {
    context: Context,
    name: Vec<u16>,
    profile: bool,
    source: SourceBinding,
    helper: OnceCell<OpenHelper>,
    migration: OnceCell<PhoneAccountMigration>,
    country: OnceCell<Arc<CountryMonitor>>,
    digest: OnceCell<MessageDigest>,
    executor: OnceCell<Arc<FixedThreadPool>>,
    name_splitter: Mutex<Option<Arc<super::contacts_initialization::NameSplitter>>>,
    sync_state: SyncStateContentProviderHelper,
    common_mime_types: super::database_ids::CommonMimeTypes,
    creation_time: AtomicI64,
    optimization_enabled: AtomicBool,
    use_strict: AtomicBool,
    use_strict_base: AtomicBool,
    use_strict_russia: AtomicBool,
    use_strict_kazakhstan: AtomicBool,
    min_match: AtomicI32,
}

impl ContactsDatabaseHelper {
    pub(crate) fn instance(
        context: &Context,
        source: &Reference,
        binding: &SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        Self::singleton(context, source, binding, false)
    }
    pub(crate) fn profile_instance(
        context: &Context,
        source: &Reference,
        binding: &SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        Self::singleton(context, source, binding, true)
    }
    fn singleton(
        context: &Context,
        source: &Reference,
        binding: &SourceBinding,
        profile: bool,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let (monitor, slot) = if profile {
            (&*PROFILE_MONITOR, &PROFILE)
        } else {
            (&*CONTACTS_MONITOR, &CONTACTS)
        };
        let _class_monitor = monitor.enter();
        let current = slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(current) = current {
            return Ok(current);
        }
        let current = Self::new(context.clone(), source, binding.clone(), profile)?;
        *slot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(current.clone());
        Ok(current)
    }

    fn new(
        context: Context,
        source: &Reference,
        binding: SourceBinding,
        profile: bool,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self {
            context,
            name: units(if profile {
                "profile.db"
            } else {
                "contacts2.db"
            }),
            profile,
            source: binding,
            helper: OnceCell::new(),
            migration: OnceCell::new(),
            country: OnceCell::new(),
            digest: OnceCell::new(),
            executor: OnceCell::new(),
            name_splitter: Mutex::new(None),
            sync_state: SyncStateContentProviderHelper::new(),
            common_mime_types: Default::default(),
            creation_time: AtomicI64::new(0),
            optimization_enabled: AtomicBool::new(false),
            use_strict: AtomicBool::new(false),
            use_strict_base: AtomicBool::new(false),
            use_strict_russia: AtomicBool::new(false),
            use_strict_kazakhstan: AtomicBool::new(false),
            min_match: AtomicI32::new(0),
        });
        // Original super(...) precedes subclass field initializers and does not
        // resolve/open the file. Its same Context resolves the path on first open.
        let helper = OpenHelper::new_with_minimum_version_and_source(
            &owner.name,
            1604,
            700,
            WalMode::Default,
            i64::MAX,
            Callbacks {
                owner: Arc::downgrade(&owner),
            },
            Some(source),
        )
        .map_err(DatabaseError::into_callback_failure)?;
        initialize(&owner.helper, helper);

        // Original SHA-1 field initializer, before the executor and constructor
        // body. Only its declared NoSuchAlgorithmException receives this wrapper.
        let digest = match MessageDigest::get_instance(Some(&units("SHA-1"))) {
            Ok(digest) => digest,
            Err(error)
                if native_throwable_sdk::has_catch_membership(
                    &error,
                    native_throwable_sdk::CatchMembership::NoSuchAlgorithm,
                ) =>
            {
                let cause = native_throwable_sdk::retained_cause(&error)
                    .expect("NoSuchAlgorithm producer supplies its original Throwable root");
                return Err(native_throwable_sdk::runtime_exception_message_cause(
                    Some(&units("No such algorithm.")),
                    cause,
                ));
            }
            Err(error) => return Err(error),
        };
        initialize(&owner.digest, digest);
        // This constructs the original executor; core size zero means no extra
        // thread starts here. Tasks still use the shared ThreadPoolExecutor owner.
        let executor = unsafe { FixedThreadPool::lbq_with_default_factory(0, 1, 60_000_000_000) }
            .expect("the original constant core=0/max=1/keepAlive=60s pool configuration is valid");
        initialize(&owner.executor, Arc::new(executor));

        initialize(
            &owner.migration,
            PhoneAccountMigration::new(&owner.context, Kind::Contacts)?,
        );
        let resolver = owner
            .context
            .content_resolver()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let mut wal = native_settings_app_sdk::global_int(
            &resolver.resolver_client(),
            "contacts_database_wal_enabled",
            1,
        )? == 1;
        if profile || native_activity_manager_user_sdk::is_low_ram_device_static_original()? {
            wal = false;
        }
        owner
            .helper()
            .set_write_ahead_logging_enabled(wal)
            .map_err(DatabaseError::into_callback_failure)?;
        owner
            .helper()
            .set_idle_connection_timeout(30_000)
            .map_err(DatabaseError::into_callback_failure)?;
        owner.optimization_enabled.store(true, Ordering::SeqCst);
        let callback: Arc<dyn CountryChanged> = owner.clone();
        initialize(
            &owner.country,
            CountryMonitor::new(
                owner.context.clone(),
                owner.source.clone(),
                Some(Arc::downgrade(&callback)),
            ),
        );
        if !profile {
            owner.start_listening_to_device_config_updates()?;
            owner.update_use_strict_phone_number_comparison()?;
        }
        Ok(owner)
    }

    fn helper(&self) -> &OpenHelper {
        self.helper
            .get()
            .expect("the original super constructor completed before this method")
    }
    pub(crate) fn readable(&self) -> Result<Database, DatabaseError> {
        self.helper().readable()
    }
    pub(crate) fn writable(&self) -> Result<Database, DatabaseError> {
        self.helper().writable()
    }
    #[allow(dead_code)] // Retained original helper accessor for later mutation consumers.
    pub(crate) fn in_profile_mode(&self) -> bool {
        self.profile
    }
    pub(crate) fn migration(&self) -> &PhoneAccountMigration {
        self.migration
            .get()
            .expect("the actual constructor assigned migration before consumers")
    }
    pub(crate) fn sync_state(&self) -> &SyncStateContentProviderHelper {
        &self.sync_state
    }
    pub(crate) fn property(
        &self,
        key: Option<&[u16]>,
        default: Option<&[u16]>,
    ) -> Result<Option<Vec<u16>>, CallbackFailure> {
        super::property_utils::get_property(
            &self
                .readable()
                .map_err(DatabaseError::into_callback_failure)?,
            key,
            default,
        )
    }
    pub(crate) fn set_property(
        &self,
        key: Option<&[u16]>,
        value: Option<&[u16]>,
    ) -> Result<(), CallbackFailure> {
        super::property_utils::set_property(
            &self
                .writable()
                .map_err(DatabaseError::into_callback_failure)?,
            key,
            value,
        )
    }
    pub(crate) fn force_directory_rescan(&self) -> Result<(), CallbackFailure> {
        self.set_property(Some(&units("directoryScanComplete")), Some(&units("0")))
    }
    pub(crate) fn mime_type_id(&self, mime: Option<&[u16]>) -> Result<i64, CallbackFailure> {
        self.common_mime_types.get_or_insert(
            &self
                .writable()
                .map_err(DatabaseError::into_callback_failure)?,
            mime,
        )
    }
    pub(crate) fn structured_name_mime_type_id(&self) -> Result<i64, CallbackFailure> {
        let database = self
            .writable()
            .map_err(DatabaseError::into_callback_failure)?;
        self.common_mime_types
            .lookup(&database, Some(&units("vnd.android.cursor.item/name")))
    }
    pub(crate) fn create_name_splitter(
        &self,
        locale: Option<native_locale_client::LocaleValue>,
    ) -> Result<Arc<super::contacts_initialization::NameSplitter>, CallbackFailure> {
        let resources = self
            .context
            .context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Constructor arguments are evaluated left-to-right, before any of the
        // splitter's String-case/default-Locale work executes.
        let prefixes = resources
            .string(super::resource_ids::framework::COMMON_NAME_PREFIXES)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .encode_utf16()
            .collect::<Vec<_>>();
        let last = resources
            .string(super::resource_ids::framework::COMMON_LAST_NAME_PREFIXES)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .encode_utf16()
            .collect::<Vec<_>>();
        let suffixes = resources
            .string(super::resource_ids::framework::COMMON_NAME_SUFFIXES)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .encode_utf16()
            .collect::<Vec<_>>();
        let conjunctions = resources
            .string(super::resource_ids::framework::COMMON_NAME_CONJUNCTIONS)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .encode_utf16()
            .collect::<Vec<_>>();
        let splitter = super::contacts_initialization::NameSplitter::new(
            Some(&prefixes),
            Some(&last),
            Some(&suffixes),
            Some(&conjunctions),
            locale,
        )?;
        let old = self
            .name_splitter
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(splitter.clone());
        drop(old);
        Ok(splitter)
    }
    pub(crate) fn all_accounts(
        &self,
    ) -> Result<Vec<super::account_with_data_set::AccountWithDataSet>, CallbackFailure> {
        super::account_queries::all_accounts(
            &self
                .readable()
                .map_err(DatabaseError::into_callback_failure)?,
        )
    }
    pub(crate) fn all_sim_accounts(
        &self,
    ) -> Result<Vec<super::account_queries::SimAccountFields>, CallbackFailure> {
        super::account_queries::all_sim_accounts(
            &self
                .readable()
                .map_err(DatabaseError::into_callback_failure)?,
        )
    }
    pub(crate) fn update_migration_pending(&self) -> Result<(), CallbackFailure> {
        self.migration().update_pending(
            &self
                .writable()
                .map_err(DatabaseError::into_callback_failure)?,
        )
    }
    pub(crate) fn migrate_icc_to_sub_id(&self) -> Result<(), CallbackFailure> {
        self.migration().migrate_icc_to_sub_id(
            &self
                .writable()
                .map_err(DatabaseError::into_callback_failure)?,
        )
    }

    fn start_listening_to_device_config_updates(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let source = self.source.rooted().ok_or_else(|| {
            unpaired("Contacts DeviceConfig listener lost its original loaded Application")
        })?;
        let owner = self.clone();
        let executor = self
            .executor
            .get()
            .expect("original executor field initializer completed")
            .clone();
        let listener: Arc<native_device_config_read::HandlerListener> = Arc::new(
            move |properties| {
                let same_owner = owner.clone();
                let source = owner.source.rooted().ok_or_else(|| {
                    unpaired(
                        "Contacts DeviceConfig accepted work lost its actual Application source",
                    )
                })?;
                // Original DeviceConfig's Runnable captures these properties even
                // though this concrete listener ignores their individual fields.
                let body = unsafe {
                    thread_runnable_body(Box::new(move |_thread| {
                        let _properties = &properties;
                        match same_owner.update_use_strict_phone_number_comparison() {
                            Ok(()) => Completion::normal(Value::null()),
                            Err(error) => error.into_future_completion(),
                        }
                    }))
                };
                let task = unsafe { Task::new_with_source(body, Some(&source)) };
                executor.execute(&task).map_err(|error| match error.into_uncaught() {
                Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                None => unpaired("Contacts DeviceConfig AbortPolicy rejection lacks its original exception"),
            })
            },
        );
        native_device_config_read::register_current_namespace_listener(
            "contacts_provider",
            listener,
            &source,
        )
        .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(())
    }
    fn config(&self, key: &str, resource: u32) -> Result<bool, CallbackFailure> {
        let resources = self
            .context
            .context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let fallback = resources
            .boolean(resource)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        native_device_config_read::get_boolean("contacts_provider", key, fallback)
            .map_err(native_device_config_read::AppError::into_callback_failure)
    }
    fn update_use_strict_phone_number_comparison(&self) -> Result<(), CallbackFailure> {
        if self.profile {
            return Ok(());
        } // Original Profile virtual override.
        let country = self
            .country
            .get()
            .expect("original CountryMonitor field was assigned")
            .country_iso()?;
        let mut message = units("updateUseStrictPhoneNumberComparison: ");
        message.extend_from_slice(&country);
        native_log_output::info_nullable(
            native_log_output::MAIN,
            Some(&units("ContactsDatabaseHelper")),
            Some(&message),
        )?;
        let base = self.config(
            "use_strict_phone_number_comparison",
            super::resource_ids::framework::CONFIG_USE_STRICT_PHONE_NUMBER_COMPARATION,
        )?;
        self.use_strict_base.store(base, Ordering::SeqCst);
        let russia = self.config(
            "use_strict_phone_number_comparison_for_russia",
            super::resource_ids::framework::CONFIG_USE_STRICT_PHONE_NUMBER_COMPARATION_FOR_RUSSIA,
        )?;
        self.use_strict_russia.store(russia, Ordering::SeqCst);
        let kazakhstan = self.config("use_strict_phone_number_comparison_for_kazakhstan",
            super::resource_ids::framework::CONFIG_USE_STRICT_PHONE_NUMBER_COMPARATION_FOR_KAZAKHSTAN)?;
        self.use_strict_kazakhstan
            .store(kazakhstan, Ordering::SeqCst);
        let enabled = if country == units("RU") {
            self.use_strict_russia.load(Ordering::SeqCst)
        } else if country == units("KZ") {
            self.use_strict_kazakhstan.load(Ordering::SeqCst)
        } else {
            self.use_strict_base.load(Ordering::SeqCst)
        };
        self.use_strict.store(enabled, Ordering::SeqCst);
        let resources = self
            .context
            .context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let min_match = resources
            .integer(super::resource_ids::framework::CONFIG_PHONENUMBER_COMPARE_MIN_MATCH)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        self.min_match.store(min_match, Ordering::SeqCst);
        Ok(())
    }
}

impl CountryChanged for ContactsDatabaseHelper {
    fn update_country(self: Arc<Self>) -> Result<(), CallbackFailure> {
        self.update_use_strict_phone_number_comparison()
    }
}

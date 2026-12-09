// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContactsProvider2 and its internal ProfileProvider startup. Publication is
//! still ActivityThread's original whole selected-provider-batch operation;
//! neither the latches nor completion of worker initialization gates publish.
use super::abstract_provider::{AbstractContactsProvider, ContactsTransaction, ThreadField};
use super::contacts_database::ContactsDatabaseHelper;
use super::fast_scrolling_index_cache::FastScrollingIndexCache;
use super::photo_store::PhotoStore;
use super::task_scheduler::{PerformTask, TaskScheduler};
use native_application_abi::{SharedReference, Reference, SourceBinding};
use native_context_sdk::{Context, NativeBroadcastReceiverObject, SubscriptionManager};
use native_count_down_latch_client::CountDownLatch;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub(crate) const CLASS: &str = "com.android.providers.contacts.ContactsProvider2";
pub(crate) const SIMPLE_NAME: &str = "ContactsProvider2";
const CONTACTS_DB_TAG: &str = "contacts";
fn units(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
pub(crate) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
pub(crate) fn required<T>(value: Option<T>) -> Result<T, CallbackFailure> {
    value.ok_or_else(native_throwable_sdk::null_pointer_failure)
}
fn latch() -> Result<Arc<CountDownLatch>, CallbackFailure> {
    CountDownLatch::new(1)
        .map(Arc::new)
        .map_err(|original| unsafe { CallbackFailure::from_uncaught(original) })
}

/// The two originally allocated transaction contexts. All change collections
/// remain null until an actual transaction uses them; startup only selects the
/// same two enclosing objects in its ThreadLocal field.
pub(crate) struct TransactionContext {
    #[allow(dead_code)] // Original mode tag retained with the same transaction holder.
    pub(crate) for_profile: bool,
    pub(crate) stale_search_contacts: Mutex<Option<Vec<i64>>>,
    pub(crate) stale_search_raw_contacts: Mutex<Option<Vec<i64>>>,
}
impl TransactionContext {
    fn new(for_profile: bool) -> Arc<Self> {
        Arc::new(Self {
            for_profile,
            stale_search_contacts: Mutex::new(None),
            stale_search_raw_contacts: Mutex::new(None),
        })
    }
}

pub(crate) struct ContactDirectoryManager {
    #[allow(dead_code)] // Original outer owner, retained for the positive directory branch.
    pub(crate) provider: Weak<ContactsProvider2>,
    pub(crate) context: Context,
    pub(crate) package_manager: Option<native_context_sdk::PackageManager>,
    pub(crate) force_updated: std::sync::atomic::AtomicBool,
}
impl ContactDirectoryManager {
    fn new(provider: &Arc<ContactsProvider2>) -> Result<Arc<Self>, CallbackFailure> {
        let context = provider.context()?;
        let package_manager = context
            .package_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        Ok(Arc::new(Self {
            provider: Arc::downgrade(provider),
            context,
            package_manager,
            force_updated: std::sync::atomic::AtomicBool::new(false),
        }))
    }
}
#[allow(dead_code)] // Preserve original outer provider capture; global search CRUD is unpaired.
pub(crate) struct GlobalSearchSupport {
    pub(crate) provider: Weak<ContactsProvider2>,
}
impl GlobalSearchSupport {
    fn new(provider: &Arc<ContactsProvider2>) -> Result<Arc<Self>, CallbackFailure> {
        // The original constructor really invokes this Context getter, even
        // though the local variable is unused and the constants assertion folds.
        let _telephony = provider
            .context()?
            .telephony_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        Ok(Arc::new(Self {
            provider: Arc::downgrade(provider),
        }))
    }
}
#[allow(dead_code)] // Real constructor lookups and original captures, not fake policy state.
pub(crate) struct EnterprisePolicyGuard {
    pub(crate) context: Context,
    pub(crate) device_policy: Option<native_context_sdk::DevicePolicyManager>,
    pub(crate) package_manager: Option<native_context_sdk::PackageManager>,
}
impl EnterprisePolicyGuard {
    fn new(context: Context) -> Result<Self, CallbackFailure> {
        let device_policy = context
            .device_policy_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let package_manager = context
            .package_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        Ok(Self {
            context,
            device_policy,
            package_manager,
        })
    }
}

#[derive(Default)]
pub(crate) struct Fields {
    pub(crate) source: Option<SourceBinding>,
    pub(crate) fast_cache: Option<Arc<FastScrollingIndexCache>>,
    pub(crate) subscriptions: Option<SubscriptionManager>,
    pub(crate) cloning: Option<native_app_cloning_sdk::AppCloningDeviceConfigHelper>,
    pub(crate) contacts_helper: Option<Arc<ContactsDatabaseHelper>>,
    pub(crate) directory_manager: Option<Arc<ContactDirectoryManager>>,
    pub(crate) global_search: Option<Arc<GlobalSearchSupport>>,
    pub(crate) read_access: Option<Arc<CountDownLatch>>,
    pub(crate) write_access: Option<Arc<CountDownLatch>>,
    pub(crate) scheduler: Option<Arc<TaskScheduler<SharedReference>>>,
    pub(crate) profile_provider: Option<Arc<ProfileProvider>>,
    pub(crate) profile_helper: Option<Arc<ContactsDatabaseHelper>>,
    pub(crate) enterprise: Option<EnterprisePolicyGuard>,
    pub(crate) preauthorized_uri_duration: i64,
    pub(crate) contacts_aggregator: Option<Arc<super::contacts_initialization::ContactAggregator>>,
    pub(crate) profile_aggregator: Option<Arc<super::contacts_initialization::ContactAggregator>>,
    pub(crate) contacts_photo_store: Option<Arc<PhotoStore>>,
    pub(crate) profile_photo_store: Option<Arc<PhotoStore>>,
    pub(crate) legacy: Option<Arc<super::contacts_initialization::LegacyApiSupport>>,
    pub(crate) locales: Option<super::locale_set::LocaleSet>,
    pub(crate) name_splitter: Option<Arc<super::contacts_initialization::NameSplitter>>,
    pub(crate) name_lookup:
        Option<Arc<super::contacts_initialization::StructuredNameLookupBuilder>>,
    pub(crate) postal_splitter: Option<Arc<super::contacts_initialization::PostalSplitter>>,
    pub(crate) nicknames: Option<Arc<super::contacts_initialization::CommonNicknameCache>>,
    pub(crate) search: Option<Arc<super::contacts_search::SearchIndexManager>>,
    pub(crate) contacts_handlers: Option<super::data_row_handlers::HandlerMap>,
    pub(crate) profile_handlers: Option<super::data_row_handlers::HandlerMap>,
    pub(crate) migrated_handles: Option<Vec<SharedReference>>,
    pub(crate) account_listener: Option<native_account_sdk::AccountsUpdateListener>,
    pub(crate) account_listener_registered: bool,
    pub(crate) ok_to_open_access: bool,
    pub(crate) provider_status: i32,
    pub(crate) contacts_account_count: i32,
    pub(crate) account_writability: Vec<(Vec<u16>, bool)>,
    pub(crate) last_photo_cleanup: i64,
    pub(crate) last_dangling_cleanup: i64,
    pub(crate) last_notify_change: i64,
}
pub(crate) struct ContactsProvider2 {
    pub(crate) base: AbstractContactsProvider,
    pub(crate) transaction_holder: ThreadField<ContactsTransaction>,
    pub(crate) in_profile_mode: ThreadField<bool>,
    pub(crate) db_helper: ThreadField<ContactsDatabaseHelper>,
    pub(crate) aggregator: ThreadField<super::contacts_initialization::ContactAggregator>,
    pub(crate) photo_store: ThreadField<PhotoStore>,
    pub(crate) contacts_transaction_context: Arc<TransactionContext>,
    pub(crate) profile_transaction_context: Arc<TransactionContext>,
    pub(crate) transaction_context: ThreadField<TransactionContext>,
    // This actual field constructor selects the original Security/Conscrypt
    // provider. No bytes are requested by this startup path.
    #[allow(dead_code)] // Original field initializer stays real; no random consumer is added.
    random: native_message_digest_sdk::SecureRandom,
    pub(crate) group_cache: super::data_row_handlers::GroupCache,
    pub(crate) phone_receiver: NativeBroadcastReceiverObject,
    pub(crate) notify_handler: native_handler_runtime::TypedHandler<Arc<ContactsProvider2>>,
    pub(crate) change_notifier: native_handler_runtime::CallbackToken,
    pub(crate) fields: Mutex<Fields>,
}
impl ContactsProvider2 {
    pub(crate) fn new() -> Result<Arc<Self>, CallbackFailure> {
        let base = AbstractContactsProvider::new()?;
        let transaction_holder = ThreadField::new()?;
        let in_profile_mode = ThreadField::new()?;
        let db_helper = ThreadField::new()?;
        let aggregator = ThreadField::new()?;
        let photo_store = ThreadField::new()?;
        let contacts_transaction_context = TransactionContext::new(false);
        let profile_transaction_context = TransactionContext::new(true);
        let transaction_context = ThreadField::new()?;
        let random = native_message_digest_sdk::SecureRandom::new()?;
        let notify_handler = super::contacts_status::new_handler()?;
        Ok(Arc::new_cyclic(|owner| Self {
            base,
            transaction_holder,
            in_profile_mode,
            db_helper,
            aggregator,
            photo_store,
            contacts_transaction_context,
            profile_transaction_context,
            transaction_context,
            random,
            notify_handler,
            change_notifier: native_handler_runtime::CallbackToken::new(),
            group_cache: Arc::new(Mutex::new(Vec::new())),
            phone_receiver: NativeBroadcastReceiverObject::new(
                "com.android.providers.contacts.ContactsProvider2$1",
                Box::new(super::contacts_tasks::PhoneAccountReceiver(owner.clone())),
            ),
            fields: Mutex::new(Fields {
                ok_to_open_access: true,
                ..Fields::default()
            }),
        }))
    }
    pub(crate) fn superclass(&self) -> native_content_provider_abi::Reference {
        self.base.base.as_reference()
    }
    pub(crate) fn context(&self) -> Result<Context, CallbackFailure> {
        Ok(Context::from_borrowed(&required(self.base.base.context())?))
    }
    pub(crate) fn source(&self) -> Result<Reference, CallbackFailure> {
        let binding = lock(&self.fields).source.clone();
        required(binding.and_then(|binding| binding.rooted()))
    }
    pub(crate) fn helper(&self) -> Result<Arc<ContactsDatabaseHelper>, CallbackFailure> {
        required(lock(&self.fields).contacts_helper.clone())
    }
    pub(crate) fn profile_helper(&self) -> Result<Arc<ContactsDatabaseHelper>, CallbackFailure> {
        required(lock(&self.fields).profile_helper.clone())
    }
    pub(crate) fn current_helper(&self) -> Result<Arc<ContactsDatabaseHelper>, CallbackFailure> {
        required(self.db_helper.get()?)
    }
    pub(crate) fn reference(self: &Arc<Self>) -> Reference {
        // API: M:android.content.Context#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter)
        unsafe extern "C" fn retain(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<ContactsProvider2>());
        }
        // API: M:android.content.Context#registerReceiver(android.content.BroadcastReceiver,android.content.IntentFilter)
        unsafe extern "C" fn release(data: *const c_void) {
            drop(Arc::from_raw(data.cast::<ContactsProvider2>()));
        }
        unsafe { Reference::from_raw_parts(
            Arc::into_raw(self.clone()).cast(),
            retain,
            release,
        ) }
    }

    pub(crate) fn on_create(
        self: &Arc<Self>,
        source: SourceBinding,
    ) -> Result<bool, CallbackFailure> {
        self.phone_receiver.bind_source_binding(&source)?;
        lock(&self.fields).source = Some(source.clone());
        if super::task_scheduler::verbose_logging() {
            log(
                2,
                &format!("onCreate user={}", native_process_uid::my_uid() / 100_000),
            )?;
        }
        if native_build_time::is_debuggable().map_err(CallbackFailure::new)? {
            super::provider_policy::install_cursor_leak_vm_policy()?;
        }
        performance("start")?;
        // Abstract.onCreate is OUTSIDE initialize's catch/finally. Its failure
        // must neither become false nor emit the later performance-finish log.
        let helper = ContactsDatabaseHelper::instance(&self.context()?, &self.source()?, &source)?;
        self.base.on_create(helper, self.transaction_holder.clone());
        self.base.base.set_app_ops(4, 5);
        let body = (|| match self.initialize() {
            Err(original)
                if native_throwable_sdk::borrowed_readout(&original)
                    .map_or(false, |readout| readout.operations.runtime_exception) =>
            {
                let readout = native_throwable_sdk::borrowed_readout(&original)
                    .expect("the same retained RuntimeException readout");
                unsafe {
                    native_log_output::write_exception_utf16(
                        native_log_output::MAIN,
                        6,
                        &units("ContactsProvider"),
                        &units("Cannot start provider"),
                        readout,
                    )?;
                }
                // Production override returns false. Do not invent rollback of
                // fields, receivers, or messages already committed by initialize.
                Ok(false)
            }
            other => other,
        })();
        performance("finish")?;
        body
    }

    fn initialize(self: &Arc<Self>) -> Result<bool, CallbackFailure> {
        super::provider_policy::install_detect_all_thread_policy()?;
        let context = self.context()?;
        let cache = FastScrollingIndexCache::instance(&context)?;
        lock(&self.fields).fast_cache = Some(cache);
        let subscriptions = context
            .subscription_manager()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        lock(&self.fields).subscriptions = Some(subscriptions);
        let cloning =
            native_app_cloning_sdk::AppCloningDeviceConfigHelper::get_instance(context.as_abi())?;
        lock(&self.fields).cloning = Some(cloning);
        let helper = self.base.helper()?;
        lock(&self.fields).contacts_helper = Some(helper.clone());
        self.db_helper.set(Some(helper.clone()), &self.source()?)?;
        self.base.serialize_on(
            helper.clone(),
            &units(CONTACTS_DB_TAG),
            Arc::downgrade(self),
        );
        let directory = ContactDirectoryManager::new(self)?;
        lock(&self.fields).directory_manager = Some(directory);
        let global_search = GlobalSearchSupport::new(self)?;
        lock(&self.fields).global_search = Some(global_search);
        if helper.migration().is_pending()? {
            context
                .register_receiver(
                    &self.phone_receiver,
                    native_context_sdk::ReceiverRegistrationSpec {
                        filter: native_context_sdk::IntentFilter {
                            actions: vec!["android.telecom.action.PHONE_ACCOUNT_REGISTERED".into()],
                            ..Default::default()
                        },
                        required_permission: None,
                        flags: 0,
                    },
                    None,
                )
                .map_err(native_context_sdk::Error::into_callback_failure)?;
        }
        lock(&self.fields).read_access = Some(latch()?);
        lock(&self.fields).write_access = Some(latch()?);
        let binding = required(lock(&self.fields).source.clone())?;
        lock(&self.fields).scheduler = Some(TaskScheduler::new(&units(SIMPLE_NAME), &binding));
        let profile = ProfileProvider::new(self)?;
        lock(&self.fields).profile_provider = Some(profile.clone());
        profile
            .base
            .serialize_on(helper, &units(CONTACTS_DB_TAG), Arc::downgrade(self));
        profile.attach(&context, &binding)?;
        lock(&self.fields).profile_helper = Some(profile.base.helper()?);
        let enterprise = EnterprisePolicyGuard::new(context.clone())?;
        lock(&self.fields).enterprise = Some(enterprise);
        // Original HashSet<PhoneAccountHandle> is initialized here, after the
        // Profile/enterprise constructors and before any task is submitted.
        lock(&self.fields).migrated_handles = Some(Vec::new());
        lock(&self.fields).preauthorized_uri_duration = 300_000;
        for task in [0, 3, 14, 4, 5, 6, 7, 1, 10, 11, 13] {
            self.schedule(task, None)?;
        }
        super::package_monitor::ContactsPackageMonitor::start(&context, &binding)?;
        Ok(true)
    }

    pub(crate) fn schedule(
        self: &Arc<Self>,
        task: i32,
        arg: Option<SharedReference>,
    ) -> Result<(), CallbackFailure> {
        let scheduler = required(lock(&self.fields).scheduler.clone())?;
        scheduler.schedule(self.clone(), task, arg)
    }
    pub(crate) fn switch_to_contacts(&self) -> Result<(), CallbackFailure> {
        self.switch_mode(false)
    }
    pub(crate) fn switch_to_profile(&self) -> Result<(), CallbackFailure> {
        self.switch_mode(true)
    }
    fn switch_mode(&self, profile: bool) -> Result<(), CallbackFailure> {
        // Original switch field order, with no Rust loan held across CoreOj.
        let source = self.source()?;
        let helper = if profile {
            self.profile_helper()?
        } else {
            self.helper()?
        };
        self.db_helper.set(Some(helper), &source)?;
        let context = if profile {
            self.profile_transaction_context.clone()
        } else {
            self.contacts_transaction_context.clone()
        };
        self.transaction_context.set(Some(context), &source)?;
        let aggregator = if profile {
            lock(&self.fields).profile_aggregator.clone()
        } else {
            lock(&self.fields).contacts_aggregator.clone()
        };
        self.aggregator.set(aggregator, &source)?;
        let photo = if profile {
            lock(&self.fields).profile_photo_store.clone()
        } else {
            lock(&self.fields).contacts_photo_store.clone()
        };
        self.photo_store.set(photo, &source)?;
        self.in_profile_mode.set(Some(Arc::new(profile)), &source)
    }
}
impl PerformTask<SharedReference> for ContactsProvider2 {
    fn on_perform_task(
        self: Arc<Self>,
        task: i32,
        arg: Option<SharedReference>,
    ) -> Result<(), CallbackFailure> {
        // Every real task starts by selecting the original contacts database,
        // including INITIALIZE before its later locale-dependent fields exist.
        // Its first switch stores true null aggregator/photo fields, not fakes.
        super::contacts_tasks::perform(self, task, arg)
    }
}

pub(crate) struct ProfileProvider {
    pub(crate) base: AbstractContactsProvider,
    delegate: Weak<ContactsProvider2>,
}
impl ProfileProvider {
    fn new(delegate: &Arc<ContactsProvider2>) -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self {
            base: AbstractContactsProvider::new()?,
            delegate: Arc::downgrade(delegate),
        }))
    }
    fn attach(&self, context: &Context, source: &SourceBinding) -> Result<(), CallbackFailure> {
        // Original new ProviderInfo has only authority set, not the selected
        // manifest CP2/foreign package ProviderInfo. The parent remains SAME.
        let info = native_content_provider_client::ProviderInfo {
            authority: Some(units("com.android.contacts")),
            ..Default::default()
        };
        self.base.base.attach_info(
            context.as_abi(),
            Some(&info),
            &units("ProfileProvider"),
            || {
                let context = Context::from_borrowed(&required(self.base.base.context())?);
                let helper = ContactsDatabaseHelper::profile_instance(
                    &context,
                    &required(source.rooted())?,
                    source,
                )?;
                let holder = required(self.delegate.upgrade())?
                    .transaction_holder
                    .clone();
                self.base.on_create(helper, holder);
                Ok(true)
            },
        )
    }
}
fn performance(suffix: &str) -> Result<(), CallbackFailure> {
    if native_log_output::is_loggable("ContactsPerf", 3) {
        native_log_output::debug_nullable(
            native_log_output::MAIN,
            Some(&units("ContactsPerf")),
            Some(&units(&format!("ContactsProvider2.onCreate {suffix}"))),
        )?;
    }
    Ok(())
}
pub(crate) fn log(priority: i32, message: &str) -> Result<(), CallbackFailure> {
    let tag = units("ContactsProvider");
    let message = units(message);
    match priority {
        2 => {
            native_log_output::verbose_nullable(
                native_log_output::MAIN,
                Some(&tag),
                Some(&message),
            )?;
        }
        4 => {
            native_log_output::info_nullable(native_log_output::MAIN, Some(&tag), Some(&message))?;
        }
        _ => {
            native_log_output::warning_nullable(
                native_log_output::MAIN,
                Some(&tag),
                Some(&message),
            )?;
        }
    }
    Ok(())
}

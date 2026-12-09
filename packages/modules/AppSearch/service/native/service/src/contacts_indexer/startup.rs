// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original per-user Contacts constructor, observer and single-thread enqueue.
//! Diagnostic-image prefix ONLY: settings decoding/persistence and CP2 updates
//! have not been paired. Their real asynchronous arrival returns an opaque
//! Native failure, not a substituted IOException or successful empty corpus.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{AppSearchHelper, ContactsIndexerConfig, SingleThreadExecutor};
use crate::environment::operation_error;
use native_core_oj::native_file_path_client::FilePath;
use native_framework::Stage;
use native_framework::{
    native_array_map::ArrayMap,
    native_array_set::Utf16StringSet,
    native_context_content_sdk::{
        self as content, ContentObserverChange, ContentUri, NativeContentObserverTransport,
    },
    native_context_impl::NativeApplicationContext,
    native_monitor_client::Monitor,
    native_persistable_bundle::PersistableBundle,
    native_system_resources_client::Resources,
};
use native_framework::native_app_search_manager::Executor;
use native_handler_runtime::CallbackFailure;
use std::{
    any::Any,
    sync::{Arc, Mutex},
};
type Result<T> = std::result::Result<T, CallbackFailure>;
const TAG: &str = "ContactsIndexerUserInst";
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
/// Class-specific initialization callback root. Only escaping actual Session/
/// Schema callbacks and the constructor hold this allocation. The helper and
/// its resident completion nodes have a weak edge, not User->CF->User cycles.
pub(super) struct InitializationRoot(Mutex<Option<Arc<ContactsIndexerUserInstance>>>);
impl InitializationRoot {
    fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new(None)))
    }
    fn bind(&self, value: Arc<ContactsIndexerUserInstance>) {
        *lock(&self.0) = Some(value);
    }
}
struct SettingsConstructor {
    // Original File and PersistableBundle fields. They are never used as
    // recovered data before the real load operation has been implemented.
    _file: FilePath,
    _bundle: PersistableBundle,
}
impl SettingsConstructor {
    fn new(directory: &FilePath) -> Result<Self> {
        let file = directory
            .child(Some(
                &"contacts_indexer_settings.pb"
                    .to_utf16_vec(),
            ))
            .map_err(|error| operation_error(error.into()))?;
        Ok(Self {
            _file: file,
            _bundle: PersistableBundle::new(),
        })
    }
}
struct DataHandler {
    _resources: Option<Resources>,
    columns: &'static [&'static str],
    // Original OrganizationDataHandler StringBuilder field; no cursor/data
    // conversion or resource-label lookup is evaluated by its constructor.
    _organization_builder: Option<Vec<u16>>,
}
struct ContactDataHandler {
    _handlers: ArrayMap<Vec<u16>, DataHandler>,
    columns: Utf16StringSet,
}
impl ContactDataHandler {
    fn new(resources: Option<Resources>) -> Result<Self> {
        let mut handlers = ArrayMap::new();
        // Same original Email, Nickname, Phone, Postal, Name, Organization,
        // Relation, Note constructor/put order. NN is first checked by Email.
        for (mime, resource, organization, columns) in [
            (
                "vnd.android.cursor.item/email_v2",
                true,
                false,
                &[
                    "_id",
                    "is_primary",
                    "is_super_primary",
                    "data1",
                    "data2",
                    "data3",
                ][..],
            ),
            (
                "vnd.android.cursor.item/nickname",
                false,
                false,
                &["data1"][..],
            ),
            (
                "vnd.android.cursor.item/phone_v2",
                true,
                false,
                &[
                    "_id",
                    "is_primary",
                    "is_super_primary",
                    "data1",
                    "data4",
                    "data2",
                    "data3",
                ][..],
            ),
            (
                "vnd.android.cursor.item/postal-address_v2",
                true,
                false,
                &[
                    "_id",
                    "is_primary",
                    "is_super_primary",
                    "data1",
                    "data2",
                    "data3",
                ][..],
            ),
            (
                "vnd.android.cursor.item/name",
                false,
                false,
                &[
                    "raw_contact_id",
                    "name_raw_contact_id",
                    "data2",
                    "data5",
                    "data3",
                ][..],
            ),
            (
                "vnd.android.cursor.item/organization",
                false,
                true,
                &["data4", "data5", "data1"][..],
            ),
            (
                "vnd.android.cursor.item/relation",
                true,
                false,
                &["data1", "data2", "data3"][..],
            ),
            ("vnd.android.cursor.item/note", false, false, &["data1"][..]),
        ] {
            let retained = if resource {
                Some(
                    resources
                        .clone()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
                )
            } else {
                None
            };
            handlers.insert(
                mime.to_utf16_vec(),
                DataHandler {
                    _resources: retained,
                    columns,
                    _organization_builder: organization.then(Vec::new),
                },
            );
        }
        let mut columns = Utf16StringSet::new();
        columns.add("mimetype".to_utf16_vec());
        for (_, handler) in handlers.iter() {
            for column in handler.columns {
                columns.add(column.to_utf16_vec());
            }
        }
        Ok(Self {
            _handlers: handlers,
            columns,
        })
    }
}
type PendingOriginalObject = Arc<dyn Any + Send + Sync>;
struct ContactsBatcher {
    _helper: Arc<AppSearchHelper>,
    _batch_size: i32,
    // Finite empty constructor collections, not replacement Person/Builder
    // DTOs. No positive operation can insert an object in this prefix.
    _pending_diff: Vec<PendingOriginalObject>,
    _pending_index: Vec<PendingOriginalObject>,
    _composite: Stage<()>,
}
impl ContactsBatcher {
    fn new(helper: Arc<AppSearchHelper>) -> Self {
        // Original instance initializer completedFuture(null) precedes ctor's
        // assignments and two ArrayList(batchSize) allocations. This is not a
        // replacement completion for any unfinished background indexing task.
        let composite = Stage::completed(None);
        Self {
            _helper: helper,
            _batch_size: 50,
            _pending_diff: Vec::with_capacity(50),
            _pending_index: Vec::with_capacity(50),
            _composite: composite,
        }
    }
}
struct IndexerConstructor {
    _context: NativeApplicationContext,
    _helper: Arc<AppSearchHelper>,
    _handler: ContactDataHandler,
    _projection: Vec<Vec<u16>>,
    _batcher: ContactsBatcher,
}
impl IndexerConstructor {
    fn new(context: NativeApplicationContext, helper: Arc<AppSearchHelper>) -> Result<Self> {
        let resources = context
            .context_resources()
            .map_err(|error| error.into_callback_failure())?;
        let handler = ContactDataHandler::new(resources)?;
        let mut columns = Utf16StringSet::new();
        for column in [
            "contact_id",
            "lookup",
            "photo_thumb_uri",
            "display_name",
            "phonetic_name",
            "raw_contact_id",
            "starred",
            "contact_last_updated_timestamp",
        ] {
            columns.add(column.to_utf16_vec());
        }
        for column in handler.columns.iter() {
            columns.add(column.to_vec());
        }
        let projection = columns.iter().map(<[u16]>::to_vec).collect();
        let batcher = ContactsBatcher::new(helper.clone());
        Ok(Self {
            _context: context,
            _helper: helper,
            _handler: handler,
            _projection: projection,
            _batcher: batcher,
        })
    }
}
/// Original user allocation retained by the Manager, its external observer
/// Binder, accepted executor tasks and pending initialization callbacks.
pub(super) struct ContactsIndexerUserInstance {
    context: NativeApplicationContext,
    directory: FilePath,
    _config: ContactsIndexerConfig,
    _settings: SettingsConstructor,
    helper: Arc<AppSearchHelper>,
    executor: Arc<SingleThreadExecutor>,
    observer: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    _indexer: IndexerConstructor,
    _delta_monitor: Monitor,
    _delta_scheduled: Mutex<bool>,
    _cp2_change_pending: Mutex<bool>,
}
impl ContactsIndexerUserInstance {
    /// Original helper-init before User ctor, then loadSettings enqueue.
    pub(super) fn create(
        context: NativeApplicationContext,
        directory: FilePath,
        config: ContactsIndexerConfig,
    ) -> Result<Arc<Self>> {
        let executor = SingleThreadExecutor::new()?;
        let root = InitializationRoot::new();
        let helper = AppSearchHelper::create_for_startup(
            context.clone(),
            executor.clone(),
            config.clone(),
            &root,
        )?;
        let delta_monitor = Monitor::new();
        let settings = SettingsConstructor::new(&directory)?;
        // The logical observer is constructed before ContactsIndexerImpl.
        // Its inward factory does not publish a Binder during construction.
        let slot: Arc<Mutex<std::sync::Weak<Self>>> = Arc::new(Mutex::new(std::sync::Weak::new()));
        let factory_slot = slot.clone();
        let factory = Arc::new(move || {
            let source = lock(&factory_slot)
                .upgrade()
                .ok_or_else(|| crate::module::diagnostic("ContactsObserver source lease"))?;
            let callback: Arc<dyn Fn(ContentObserverChange) -> Result<()> + Send + Sync> =
                Arc::new(move |change| {
                    if change.self_change {
                        Ok(())
                    } else {
                        let source = source.clone();
                        source.clone().execute(Box::new(move || {
                            let _source = source;
                            Err(crate::module::diagnostic("handleDeltaUpdate/CP2"))
                        }))
                    }
                });
            Ok(callback)
        });
        let observer = NativeContentObserverTransport::new_fallible_direct_rooted(
            factory,
            &context.native_reference(),
        )
        .map_err(|error| error.into_callback_failure())?;
        let indexer = IndexerConstructor::new(context.clone(), helper.clone())?;
        let value = Arc::new(Self {
            context,
            directory,
            _config: config,
            _settings: settings,
            helper,
            executor,
            observer: Mutex::new(Some(observer)),
            _indexer: indexer,
            _delta_monitor: delta_monitor,
            _delta_scheduled: Mutex::new(false),
            _cp2_change_pending: Mutex::new(false),
        });
        *lock(&slot) = Arc::downgrade(&value);
        root.bind(value.clone());
        let source = value.clone();
        value.execute(Box::new(move || {
            // mkdirs' boolean is ignored OUTSIDE the original IOException catch.
            let _unused = source.directory.mkdirs().map_err(operation_error)?;
            Err(crate::module::diagnostic(
                "ContactsIndexerSettings.load/AtomicFile/XML",
            ))
        }))?;
        Ok(value)
    }
    fn resolver(&self) -> Result<content::ContentResolver> {
        content::content_resolver(&self.context.for_application_attach())
            .map_err(|error| error.into_callback_failure())
    }
    fn observer(&self) -> Result<Arc<NativeContentObserverTransport>> {
        lock(&self.observer)
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn execute(&self, task: Box<dyn FnOnce() -> Result<()> + Send>) -> Result<()> {
        let _monitor = self.executor.monitor.enter();
        if self.executor.is_shutdown() {
            crate::config::log(5, TAG, "Executor is shutdown, not executing task")?;
            return Ok(());
        }
        self.executor.execute(Box::new(move || match task() {
            Err(error) if crate::module::is_runtime_exception(&error) => {
                let cause =
                    native_throwable_sdk::retained_cause(&error).ok_or_else(|| error.clone())?;
                unsafe {
                    native_framework::native_log_wtf::wtf_exception(
                        3,
                        TAG,
                        "ContactsIndexerUserInstance.executeOnSingleThreadedExecutor() failed ",
                        cause,
                    )
                    .map(|_| ())
                    .map_err(|error| error.into_callback_failure())
                }
            }
            result => result,
        }))?;
        Ok(())
    }
    /// Original observer registration before the actual queued future continuation.
    pub(super) fn start_async(self: &Arc<Self>) -> Result<()> {
        let resolver = self.resolver()?;
        let uri = ContentUri::parse("content://com.android.contacts/contacts")
            .map_err(|error| error.into_callback_failure())?;
        resolver
            .register_content_observer(&uri, true, self.observer()?)
            .map_err(|error| error.into_callback_failure())?;
        let source = self.clone();
        self.execute(Box::new(move || {
            let weak = Arc::downgrade(&source);
            source
                .helper
                .data_likely_wiped()
                .then_compose::<()>(move |wiped| {
                    let _source = weak.upgrade().ok_or_else(|| {
                        stage_failure(crate::module::diagnostic(
                            "startAsync continuation source lease",
                        ))
                    })?;
                    let wiped = wiped.ok_or_else(|| {
                        stage_failure(native_throwable_sdk::null_pointer_failure())
                    })?;
                    Err(stage_failure(crate::module::diagnostic(if *wiped {
                        "ContactsIndexerSettings.reset/persist then doCp2SyncFirstRun"
                    } else {
                        "doCp2SyncFirstRun/CP2"
                    })))
                })
                .exceptionally(move |error| {
                    // Only original retained Completion/Throwable failures belong
                    // to Log.w. A Native diagnostic is not converted to Throwable.
                    let original = exceptional_failure(&error);
                    if crate::module::is_throwable(&original) {
                        crate::module::log_failure(
                            5,
                            TAG,
                            "Got exception in startAsync",
                            &original,
                        )
                        .map_err(stage_failure)?;
                        Ok(None)
                    } else {
                        native_log_output::error_record(
                            0,
                            TAG,
                            &format!("Unfinished Native Contacts background work: {original}"),
                        );
                        Err(stage_failure(original))
                    }
                });
            Ok(())
        }))
    }
    /// Original unregister, pending-job cancellation, synchronized shutdown,
    /// then unlocked thirty-second wait, keeping the same observer/executor.
    pub(super) fn shutdown(&self) -> std::result::Result<(), ShutdownFailure> {
        self.resolver()
            .and_then(|resolver| {
                resolver
                    .unregister_content_observer(&self.observer()?)
                    .map_err(|error| error.into_callback_failure())
            })
            .map_err(ShutdownFailure::Other)?;
        cancel_pending_full_update(&self.context, self.context.user_id() as i32)
            .map_err(ShutdownFailure::Other)?;
        {
            let _monitor = self.executor.monitor.enter();
            self.executor.shutdown().map_err(ShutdownFailure::Other)?;
        }
        self.executor
            .await_termination()
            .map_err(ShutdownFailure::Await)
    }
}
/// Preserve the actual operation which produced the selected shutdown error;
/// only the private TPE await producer is eligible for the inner interruption catch.
pub(super) enum ShutdownFailure {
    /// Original unregister/cancel/shutdown failure, not an awaited interruption.
    Other(CallbackFailure),
    /// Original private TPE/ConditionObject timed-wait failure and its same lease.
    Await(CallbackFailure),
}
impl ShutdownFailure {
    /// Transfer the same allocating producer's original failure without wrapping.
    pub(super) fn into_failure(self) -> CallbackFailure {
        match self {
            Self::Other(error) | Self::Await(error) => error,
        }
    }
}
fn stage_failure(
    error: CallbackFailure,
) -> native_framework::Exceptional {
    native_framework::Exceptional::from_stage_failure(
        error.into_future_completion(),
    )
    .unwrap_or_else(|_| unreachable!("same original stage failure"))
}
fn exceptional_failure(
    error: &native_framework::Exceptional,
) -> CallbackFailure {
    let readout = error.readout();
    let cause = error.retained_cause();
    unsafe {
        CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure {
                payload: cause.context,
                destroy: cause.release,
                describe: cause.describe,
            },
            thread_death: readout.operations.thread_death,
            print_stack: cause.print_stack,
            readout,
        })
    }
}
/// Original pending-job check and cancellation with RuntimeException-only log.
pub(crate) fn cancel_pending_full_update(
    context: &NativeApplicationContext,
    user: i32,
) -> Result<()> {
    let body = (|| {
        let job = 16_942_831i32.wrapping_add(user);
        let scheduler = context
            .job_scheduler()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .client();
        if scheduler
            .get_pending_job(job)
            .map_err(job_failure)?
            .is_some()
        {
            // Original cancel obtains the same Context cache a second time.
            context
                .job_scheduler()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .client()
                .cancel(job)
                .map_err(job_failure)?;
        }
        Ok(())
    })();
    match body {
        Err(error) if crate::module::is_runtime_exception(&error) => crate::module::log_failure(
            6,
            "ContactsIndexerMaintena",
            "Failed to cancel pending full update job ",
            &error,
        ),
        result => result,
    }
}
fn job_failure(error: native_framework::native_job_scheduler_client::Error) -> CallbackFailure {
    match error {
        native_framework::native_job_scheduler_client::Error::Binder(status) => {
            native_binder_failure_sdk::status_to_callback_failure(status)
        }
        native_framework::native_job_scheduler_client::Error::Parcel(status) => {
            native_binder_failure_sdk::status_to_callback_failure(status.into())
        }
        // Legacy JobInfo/ParceledListSlice recovery without an owned Throwable
        // stays a Native diagnostic; do not fabricate catch membership.
        error => CallbackFailure::new(error),
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `CacheQuotaStrategy` at StorageStatsService's MSG_LOAD_CACHED_QUOTAS_FROM_FILE.
//! The original AtomicFile and Xml owners perform I/O; this owner preserves streamed quota
//! application and the original partial-update boundary when a later entry fails.

#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_activity_thread_runtime::{BindServiceRequest, NativeServiceConnection,
    NativeServiceConnectionCallbacks, NativeSystemActivityThread};
use native_framework::native_async_task_executor::AsyncTaskExecutor;
use native_framework::native_bundle_object_client::Bundle;
use native_framework::CacheQuotaHint;
use native_framework::native_cache_quota_service_client::{from_binder, ICacheQuotaService};
use native_framework::native_context_impl::NativeApplicationContext;
use crate::native_installer::NativeInstaller;
use native_framework::native_intent::{ComponentName, Intent};
use native_monitor_client::Monitor;
use native_framework::OnResultListener;
use native_framework::native_handler_runtime::CallbackFailure;
use native_system_time::current_time_millis;
use crate::native_usage_stats_internal_client::UsageStatsInternal;
use native_framework::native_xml::{Event, ResolvedReader};
use native_framework::native_xml::serializer::ResolvedSerializer;
use binder::{SpIBinder, Strong};
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};

/// SparseLongArray by volume UUID, with the original signed UID key and long quota.
pub type QuotaMap = HashMap<Option<String>, HashMap<i32, i64>>;

// Only the new StatFs path contributes original Throwable capabilities here.
// Existing serializer/AtomicFile diagnostics remain explicitly unclassified.
enum WriteXmlFailure {
    Diagnostic(String),
    Original(CallbackFailure),
}
impl From<String> for WriteXmlFailure {
    fn from(value: String) -> Self { Self::Diagnostic(value) }
}

/// One invocation owns a new ServiceConnection, while sharing the service's original quota map.
pub struct CacheQuotaStrategy {
    context: NativeApplicationContext,
    activity_thread: Arc<NativeSystemActivityThread>,
    installer: Arc<NativeInstaller>,
    usage_stats: UsageStatsInternal,
    quotas: Arc<Mutex<QuotaMap>>,
    file: PathBuf,
    // The Java mLock is distinct from the StorageStats quota-map lock. Connection callbacks
    // and the AsyncTask worker retain this same monitor across the original remote call.
    lock: Monitor,
    remote_service: Mutex<Option<Strong<dyn ICacheQuotaService>>>,
    // LoadedApk retains the callback after bindService. A weak field folds Java's collectable
    // outer↔anonymous-ServiceConnection cycle without weakening that registered callback.
    connection: Mutex<Option<Weak<dyn NativeServiceConnectionCallbacks>>>,
}

struct Connection(Arc<CacheQuotaStrategy>);
impl NativeServiceConnectionCallbacks for Connection {
    fn on_service_connected(&self, _component: &ComponentName, endpoint: &SpIBinder)
        -> Result<(), String> {
        let owner = Arc::clone(&self.0);
        let endpoint = endpoint.clone();
        // ServiceConnection runs on ActivityThread's main H. The original schedules this
        // Runnable on the process-shared AsyncTask pool and does no quota work on the main H.
        AsyncTaskExecutor::process_shared().execute(move || {
            let _lock = owner.lock.enter();
            let remote = from_binder(endpoint)
                .unwrap_or_else(|error| panic!("CacheQuotaService asInterface: {error}"));
            *owner.remote_service.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                Some(remote.clone());
            let requests = owner.get_unfulfilled_requests()
                .unwrap_or_else(|error| panic!("CacheQuota getUnfulfilledRequests: {error}"));
            let callback = native_framework::native_remote_callback::new_original(Arc::new(ResultListener(Arc::clone(&owner))))
                .unwrap_or_else(|error| panic!("CacheQuota RemoteCallback: {error}"));
            // The original catches RemoteException only; it leaves the connection retained and
            // does not synthesize a result or disconnect on this failure.
            match remote.compute_cache_quota_hints(Some(callback), Some(requests)) {
                Ok(()) => {}
                Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                    log::warn!("Remote exception occurred while trying to get cache quota: {error}");
                }
                Err(error) => panic!("CacheQuota computeCacheQuotaHints: {error}"),
            }
        }).map_err(|error| format!("CacheQuota AsyncTask.execute: {error}"))
    }

    fn on_service_disconnected(&self, _component: &ComponentName) -> Result<(), String> {
        let _lock = self.0.lock.enter();
        *self.0.remote_service.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        Ok(())
    }

    // API-34 ServiceConnection defaults do nothing here; neither callback represents a quota.
    fn on_binding_died(&self, _component: &ComponentName) -> Result<(), String> { Ok(()) }
    fn on_null_binding(&self, _component: &ComponentName) -> Result<(), String> { Ok(()) }
}

struct ResultListener(Arc<CacheQuotaStrategy>);
impl OnResultListener for ResultListener {
    fn on_result(&self, data: Option<Bundle>) -> Result<(), CallbackFailure> {
        // Java dereferences data and then iterates the nullable typed list. A missing/null
        // result is an uncaught callback failure, never a successful empty quota update.
        let data = data.ok_or_else(null_dereference_failure)?;
        // This original ExtServices reply has just crossed real IPC. Reuse its same lazy
        // owner envelope for the existing CacheQuotaHint CREATOR; never re-parcel locally.
        let data = unsafe { native_framework::native_bundle_object::BundleReference::from_owner_reference(
            data.as_owner_reference()) }.original_callback_payload()?;
        let processed = data.cache_quota_requests("requests", "android.app.usage.CacheQuotaHint",
            CacheQuotaHint::read_from_parcel)
            .map_err(|error| native_framework::native_binder_death::failure::status_to_callback_failure(error.into()))?
            .ok_or_else(null_dereference_failure)?;
        // Java dereferences each request as it iterates. A later null must not undo already
        // inserted quotas, nor prevent the earlier Installer calls by validating the whole list.
        self.0.push_processed_quotas_iter(processed.iter().map(|item|
            item.as_ref().ok_or_else(null_dereference_failure)))?;
        let processed = processed.into_iter().map(|item| item.expect("visited non-null request"))
            .collect::<Vec<_>>();
        self.0.write_xml_to_file(&processed)
    }
}

fn null_dereference_failure() -> CallbackFailure {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print), leaf_view: Some(leaf::native_throwable_leaf_view),
        root_view: None, get_cause: None, unknown_host: false, dead_system: false,
        java_error: false, thread_death: false, runtime_exception: true,
    };
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    // This is the original known dereference failure at onResult/iteration, not a class guessed
    // from a decoder diagnostic. Capture once at that producer before building its fields.
    let trace = unsafe { native_stack_trace_capture() };
    let description = native_throwable_text_abi::Description::utf8("java.lang.NullPointerException", None);
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace),
        (&READOUT as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    native_framework::native_binder_death::failure::status_to_callback_failure(
        binder::Status::new_exception(binder::ExceptionCode::NULL_POINTER, None).with_local_exception(original))
}

#[derive(Debug)]
struct CallbackDiagnostic(String);
impl std::fmt::Display for CallbackDiagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
}
impl std::error::Error for CallbackDiagnostic {}

impl CacheQuotaStrategy {
    /// Constructs the original strategy and AtomicFile path; no file is opened yet.
    pub fn new(
        context: NativeApplicationContext,
        activity_thread: Arc<NativeSystemActivityThread>,
        installer: Arc<NativeInstaller>,
        usage_stats: UsageStatsInternal,
        quotas: Arc<Mutex<QuotaMap>>,
        data_directory: PathBuf,
    ) -> Arc<Self> {
        Arc::new(Self {
            context,
            activity_thread,
            installer,
            usage_stats,
            quotas,
            file: data_directory.join("system/cachequota.xml"),
            lock: Monitor::new(), remote_service: Mutex::new(None),
            connection: Mutex::new(None),
        })
    }

    /// Returns -1 for the original absent-file or parse-null branches. A successfully parsed
    /// prefix is applied through Installer in file order before returning previousBytes.
    pub fn setup_quotas_from_file(&self) -> Result<i64, String> {
        let stream = match native_framework::native_atomic_file::open_atomic_read(&self.file) {
            Ok(stream) => stream,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(-1),
            Err(error) => return Err(format!("cache quota AtomicFile.openRead: {error}")),
        };
        let mut parser = ResolvedReader::from_input_stream(stream)
            .map_err(|error| format!("cache quota Xml.resolvePullParser: {error}"))?;
        let root = loop {
            match parser
                .next_event()
                .map_err(|error| format!("cache quota XML read: {error}"))?
            {
                Event::Start(element) => break element,
                Event::EndDocument => return Ok(-1),
                Event::End { .. } | Event::Text(_) => {}
            }
        };
        if root.name != "cache-info" {
            return Err("Invalid starting tag.".to_owned());
        }
        let previous_bytes = required_i64(&root, "previousBytes")
            .map_err(|_| "Previous bytes formatted incorrectly; aborting quota read.".to_owned())?;
        let mut parsed = Vec::new();
        loop {
            match parser
                .next_event()
                .map_err(|error| format!("cache quota XML read: {error}"))?
            {
                Event::Start(element) if element.name == "quota" => {
                    let uid = required_i32(&element, "uid");
                    let bytes = required_i64(&element, "bytes");
                    if let (Ok(uid), Ok(bytes)) = (uid, bytes) {
                        // The original XML reader invokes CacheQuotaHint.Builder. Its unchecked
                        // negative-UID/quota rejection escapes getRequestFromXml's XML catch.
                        let uuid = element.string("uuid");
                        parsed.push(
                            CacheQuotaHint::new(uuid.as_deref(), uid, None, bytes)
                                .map_err(|error| format!("CacheQuotaHint.Builder: {error:?}"))?,
                        );
                    } else {
                        // getRequestFromXml catches XmlPullParserException and skips this entry.
                        log::error!("Invalid cache quota request, skipping.");
                    }
                }
                Event::EndDocument => break,
                Event::Start(_) | Event::End { .. } | Event::Text(_) => {}
            }
        }
        self.push_processed_quotas(&parsed)?;
        Ok(previous_bytes)
    }

    /// Original `writeXmlToFile`, reached only after the callback has applied its processed
    /// quotas and disconnected the same ServiceConnection. Original caught Exceptions
    /// are logged before failWrite; a StatFs policy Error/ThreadDeath bypasses that
    /// catch with its original payload. No replacement AtomicFile authority is added.
    pub fn write_xml_to_file(&self, processed_requests: &[CacheQuotaHint]) -> Result<(), CallbackFailure> {
        let (mut stream, _) = match native_framework::native_atomic_file::start_atomic_write(&self.file) {
            Ok(opened) => opened,
            Err(error) => {
                log::error!("An error occurred while writing the cache quota file: {error}");
                return Ok(());
            }
        };
        let written = (|| -> Result<(), WriteXmlFailure> {
            // Xml.resolveSerializer precedes the new StatFs in the original try body.
            let mut serializer = ResolvedSerializer::new(&mut stream)
                .map_err(|error| format!("cache quota Xml.resolveSerializer: {error}"))?;
            let path: Vec<u16> = self.file.parent()
                .and_then(std::path::Path::parent)
                .ok_or_else(|| "cache quota AtomicFile has no data directory".to_owned())?
                .to_string_lossy().to_utf16_vec();
            let available = native_framework::native_statfs::StatFs::new(Some(&path))
                .map_err(WriteXmlFailure::Original)?
                .available_bytes();
            Self::save_to_xml(&mut serializer, processed_requests, available)?;
            Ok(())
        })();
        let committed = written.and_then(|()|
            native_framework::native_atomic_file::finish_atomic_write(&self.file, &stream)
                .map_err(|error| WriteXmlFailure::Diagnostic(format!("cache quota AtomicFile.finishWrite: {error}"))));
        if let Err(error) = committed {
            match &error {
                WriteXmlFailure::Original(original) => {
                    // The original catch is Exception, not Throwable. In
                    // particular a policy Error/ThreadDeath bypasses both
                    // Slog.e and failWrite, with its same owned payload.
                    if !native_framework::native_throwable_sdk::is_exception(original) {
                        return Err(original.clone());
                    }
                    let readout = native_framework::native_throwable_sdk::borrowed_readout(&original)
                        .ok_or_else(|| original.clone())?;
                    unsafe { native_framework::native_log_output::write_exception_utf16(
                        native_framework::native_log_output::SYSTEM, 6,
                        &"CacheQuotaStrategy".encode_utf16().collect::<Vec<_>>(),
                        &"An error occurred while writing the cache quota file.".encode_utf16().collect::<Vec<_>>(),
                        readout) }.map_err(native_framework::native_throwable_sdk::callback_failure_from_print_completion)?;
                }
                WriteXmlFailure::Diagnostic(message) =>
                    log::error!("An error occurred while writing the cache quota file: {message}"),
            }
            if let Err(cleanup) = native_framework::native_atomic_file::fail_atomic_write(&self.file, &stream) {
                log::error!("Cache quota AtomicFile.failWrite failed: {cleanup}");
            }
        }
        Ok(())
    }

    fn save_to_xml(serializer: &mut ResolvedSerializer<'_>, requests: &[CacheQuotaHint],
        previous_bytes: i64) -> Result<(), String> {
        serializer.start_document().map_err(|error| error.to_string())?;
        serializer.start_tag("cache-info").map_err(|error| error.to_string())?;
        serializer.attribute_long("previousBytes", previous_bytes)
            .map_err(|error| error.to_string())?;
        for request in requests {
            serializer.start_tag("quota").map_err(|error| error.to_string())?;
            if let Some(uuid) = request.volume_uuid() {
                serializer.attribute("uuid", &uuid).map_err(|error| error.to_string())?;
            }
            serializer.attribute_int("uid", request.uid())
                .map_err(|error| error.to_string())?;
            serializer.attribute_long("bytes", request.quota())
                .map_err(|error| error.to_string())?;
            serializer.end_tag("quota").map_err(|error| error.to_string())?;
        }
        serializer.end_tag("cache-info").map_err(|error| error.to_string())?;
        serializer.end_document().map_err(|error| error.to_string())
    }

    fn connection(self: &Arc<Self>) -> NativeServiceConnection {
        let mut slot = self.connection.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(callbacks) = slot.as_ref().and_then(Weak::upgrade) {
            return NativeServiceConnection::new(callbacks);
        }
        let callbacks: Arc<dyn NativeServiceConnectionCallbacks> =
            Arc::new(Connection(Arc::clone(self)));
        *slot = Some(Arc::downgrade(&callbacks));
        NativeServiceConnection::new(callbacks)
    }

    fn disconnect_service_typed(&self) -> Result<(), CallbackFailure> {
        let callbacks = {
            let slot = self.connection.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            slot.as_ref().map(|connection| connection.upgrade().ok_or_else(||
                "CacheQuota ServiceConnection lost while still registered".to_owned()))
                .transpose().map_err(|message| CallbackFailure::new(CallbackDiagnostic(message)))?
        };
        let Some(callbacks) = callbacks else { return Ok(()); };
        // Java clears mServiceConnection only after Context.unbindService returns. The shared
        // LoadedApk dispatcher is forgotten before AMS Binder, as in ContextImpl.
        self.activity_thread.unbind_service_from_context(&self.context,
            &NativeServiceConnection::new(callbacks))
            .map_err(|error| error.into_callback_failure())?;
        *self.connection.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        Ok(())
    }

    fn push_processed_quotas(&self, processed: &[CacheQuotaHint]) -> Result<(), String> {
        self.push_processed_quotas_iter(processed.iter().map(Ok)).map_err(|error| error.to_string())
    }

    fn push_processed_quotas_iter<'a>(&self,
        processed: impl IntoIterator<Item = Result<&'a CacheQuotaHint, CallbackFailure>>) -> Result<(), CallbackFailure> {
        for request in processed {
            let request = request?;
            let quota = request.quota();
            if quota == -1 { continue; }
            let uid = request.uid();
            let uuid = request.volume_uuid();
            let user_id = uid / 100_000;
            let app_id = uid % 100_000;
            match self.installer.set_app_quota(uuid.as_deref(), user_id, app_id, quota) {
                Ok(()) => {
                    self.quotas.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .entry(uuid).or_default().insert(uid, quota);
                }
                Err(error) => log::warn!("Failed to set cache quota for {uid}: {error}"),
            }
        }
        self.disconnect_service_typed()
    }

    // The query and Builder run in the AsyncTask worker while its original mLock is held.
    // The UsageStats owner still explicitly fails its unfinished unlocked CE branch; an error
    // must never become a present empty list or a fabricated APP request.
    fn get_unfulfilled_requests(&self) -> Result<Vec<Option<CacheQuotaHint>>, String> {
        // DateUtils.YEAR_IN_MILLIS is exactly 52 weeks in this Android 14 tree.
        const YEAR_IN_MILLIS: i64 = 52 * 7 * 24 * 60 * 60 * 1000;
        const INTERVAL_BEST: i32 = 4;
        let time_now = current_time_millis();
        let one_year_ago = time_now.wrapping_sub(YEAR_IN_MILLIS);
        let users = self.context.user_manager()
            .map_err(|error| format!("CacheQuota UserManager: {error}"))?
            .ok_or_else(|| "CacheQuota UserManager is null".to_owned())?
            .users().map_err(|error| format!("CacheQuota getUsers: {error}"))?;
        let package_manager = self.context.package_manager()
            .map_err(|error| format!("CacheQuota PackageManager: {error}"))?
            .ok_or_else(|| "CacheQuota PackageManager is null".to_owned())?;
        let mut requests = Vec::new();
        for user in users {
            let Some(stats) = self.usage_stats.query_usage_stats_for_user(user.id,
                INTERVAL_BEST, one_year_ago, time_now, false)
                .map_err(|error| format!("CacheQuota queryUsageStatsForUser: {error}"))?
            else { continue; };
            for stat in stats {
                let package = stat.package_name().ok_or_else(||
                    "CacheQuota UsageStats.packageName is null".to_owned())?;
                let Some((uid, volume_uuid)) = package_manager
                    .application_info_as_user(&package, 0, user.id)
                    .map_err(|error| format!("CacheQuota getApplicationInfoAsUser: {error}"))?
                else { continue; }; // Original NameNotFoundException catch.
                requests.push(Some(CacheQuotaHint::new(volume_uuid.as_deref(), uid,
                    Some(&stat), -1).map_err(|error|
                        format!("CacheQuotaHint.Builder: {error:?}"))?));
            }
        }
        Ok(requests)
    }

    /// Resolution happens at every recalculation, after ServiceConnection creation. Binding
    /// remains a visible WIP gate while unlocked UsageStats, ApplicationInfo.volumeUuid and the
    /// ExtServices image are not all able to complete the later callback in this same batch.
    pub fn recalculate_quotas(self: &Arc<Self>) -> Result<(), String> {
        let connection = self.connection();
        let package_manager = self
            .context
            .package_manager()
            .map_err(|error| format!("CacheQuota PackageManager: {error}"))?
            .ok_or_else(|| "CacheQuota PackageManager is null".to_owned())?;
        let Some(package) = package_manager.services_system_shared_library_package_name()
            .map_err(|error| format!("CacheQuota getServicesSystemSharedLibraryPackageName: {error}"))?
        else {
            log::warn!("could not access the cache quota service: no package!");
            return Ok(());
        };
        let Some(component) = package_manager.resolve_cache_quota_service(&package)
            .map_err(|error| format!("CacheQuota resolveService: {error}"))?
        else {
            log::warn!("No valid components found.");
            return Ok(());
        };
        drop(connection);
        Err(format!("CacheQuotaService {component} binding and callback are not Native yet"))
    }

    // The exact bind branch is kept with its real Context/LoadedApk callback identity, but is
    // not exposed until the APP request/response and failure paths can run end to end. Otherwise
    // an ignored bind=false would let MSG101 report success against an uninstalled APP image.
    #[allow(dead_code)]
    fn bind_resolved_service(self: &Arc<Self>, component: ComponentName,
        connection: NativeServiceConnection) -> Result<(), String> {
        let request = BindServiceRequest {
            intent: Intent { component: Some(component), ..Intent::default() },
            user_id: -2, // UserHandle.CURRENT, resolved by ActivityManager at bind time.
            flags: 1, // Context.BIND_AUTO_CREATE.
            instance_name: None,
        };
        // The original ignores the boolean bindServiceAsUser result. LoadedApk's dispatcher
        // still keeps the same anonymous ServiceConnection after a false result.
        let _ = self.activity_thread.bind_service_from_context(&self.context,
            &connection, request).map_err(|error| error.to_string())?;
        Ok(())
    }
}

fn required_i64(element: &native_framework::native_xml::Element, name: &str) -> Result<i64, ()> {
    element
        .attributes
        .iter()
        .find(|attribute| attribute.name == name)
        .and_then(|attribute| attribute.value.as_i64())
        .ok_or(())
}
fn required_i32(element: &native_framework::native_xml::Element, name: &str) -> Result<i32, ()> {
    element
        .attributes
        .iter()
        .find(|attribute| attribute.name == name)
        .and_then(|attribute| attribute.value.as_i32())
        .ok_or(())
}

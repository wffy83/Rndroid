// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native API-34 reference-product LocalTransport application and transport service.

mod backup_data;
pub mod production_client;
mod storage;

use binder::{BinderFeatures, DeathRecipient, IBinder, Interface, SpIBinder, Strong, ThreadState};
use native_async_task_executor::Executor;
use native_handler_runtime::CallbackFailure;
use native_activity_thread_runtime::{
    ApplicationCreationData, NativeApplication, NativeBroadcastReceiver, NativeService,
    NativeServiceContext, ReceiverInfo, ServiceInfo, ServiceStartArgs,
};
use native_app_process_runtime::run_native_app_process;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::INativeBackupTransport::{
    BnNativeBackupTransport, INativeBackupTransport,
};
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::INativeBackupTransportCallback::INativeBackupTransportCallback;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::INativeBackupTransportMonitor::{
    BnNativeBackupTransportMonitor, INativeBackupTransportMonitor,
};
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportConnection::NativeBackupTransportConnection;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupRestoreCatalog::NativeBackupRestoreCatalog;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupRestoreDescription::NativeBackupRestoreDescription;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupRestoreSet::NativeBackupRestoreSet;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportMonitorEvent::NativeBackupTransportMonitorEvent;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportPackage::NativeBackupTransportPackage;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportPolicy::NativeBackupTransportPolicy;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportRegistration::NativeBackupTransportRegistration;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeBackupTransportSchedule::NativeBackupTransportSchedule;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeFullBackupRequest::NativeFullBackupRequest;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeKeyValueBackupRequest::NativeKeyValueBackupRequest;
use native_backup_transport_aidl::aidl::com::android::server::backup::nativetransport::NativeRestoreSessionRequest::NativeRestoreSessionRequest;
use native_intent::Intent;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use storage::{
    LocalTransportParameters, LocalTransportStore, RestoreDescription, CURRENT_SET_TOKEN,
    FULL_BACKUP_QUOTA, KEY_VALUE_QUOTA, TRANSPORT_ERROR, TRANSPORT_OK,
};

const API_LEVEL: i32 = 34;
const SYSTEM_UID: u32 = 1_000;
const PER_USER_RANGE: u32 = 100_000;
const PACKAGE_NAME: &str = "com.android.localtransport";
const PROCESS_NAME: &str = "com.android.localtransport";
const SERVICE_CLASS: &str = "com.android.localtransport.LocalTransportService";
const SERVICE_PERMISSION: &str = "android.permission.CONFIRM_FULL_BACKUP";
const TRANSPORT_NAME: &str = "com.android.localtransport/.LocalTransport";
const TRANSPORT_DIRECTORY_NAME: &str = "com.android.localtransport.LocalTransport";
const DESTINATION: &str = "Backing up to debug-only private cache";
const START_STICKY_COMPATIBILITY: i32 = 0;

const FLAG_CLIENT_SIDE_ENCRYPTION: i32 = 1;
const FLAG_DEVICE_TO_DEVICE: i32 = 2;
const FLAG_FAKE_CLIENT_SIDE_ENCRYPTION: i32 = i32::MIN;

const RESTORE_TYPE_NO_MORE: i32 = 0;
const RESTORE_TYPE_KEY_VALUE: i32 = 1;
const RESTORE_TYPE_FULL_STREAM: i32 = 2;
const LOG_EVENT_ID_AGENT_LOGGING_RESULTS: i32 = 52;

pub const LOCAL_TRANSPORT_PARAMETERS_SETTING: &str = "backup_local_transport_parameters";

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Debug)]
struct ContextBoundary(String);
impl std::fmt::Display for ContextBoundary {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "NativeBoundary: {}", self.0)
    }
}
impl std::error::Error for ContextBoundary {}
pub(crate) fn context_boundary(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(ContextBoundary(message.into()))
}

fn normalized_absolute_path(path: &Path) -> bool {
    let mut components = path.components();
    matches!(components.next(), Some(Component::RootDir))
        && components.all(|component| matches!(component, Component::Normal(_)))
}

fn validate_files_directory_facts(
    request: &LocalTransportFilesDirectoryRequest,
    facts: LocalTransportFilesDirectoryFacts,
) -> Result<PathBuf, String> {
    if facts.package_name != request.package_name
        || facts.uid != request.uid
        || facts.user_id != request.user_id
    {
        return Err("Context files-directory identity does not match bound application".to_owned());
    }
    if !facts.credential_protected || !facts.ce_unlocked || !facts.app_data_prepared {
        return Err(
            "LocalTransport credential-protected files directory is not AppData-ready".to_owned(),
        );
    }
    if !normalized_absolute_path(&facts.path)
        || facts.path.file_name().and_then(|name| name.to_str()) != Some("files")
    {
        return Err("Context returned an invalid credential-protected files directory".to_owned());
    }
    Ok(facts.path)
}

fn apply_settings_snapshot(
    state: &mut ObservedParameters,
    expected_user_id: u32,
    snapshot: LocalTransportSettingsSnapshot,
) -> Result<(), String> {
    if snapshot.connection_generation == 0
        || snapshot.user_id != expected_user_id
        || !snapshot.read_access_granted
    {
        return Err("Settings snapshot has invalid connection/user/read access".to_owned());
    }
    if snapshot.connection_generation < state.connection_generation {
        return Ok(());
    }
    if snapshot.connection_generation == state.connection_generation {
        // A provider-death callback makes every same-connection publication stale.  Retain the
        // last successfully parsed value just as KeyValueSettingObserver does, but do not let a
        // delayed callback from the dead provider make that connection live again.
        if !state.connection_live
            || (snapshot.settings_generation <= state.settings_generation && state.ready)
        {
            return Ok(());
        }
    }
    state.value = LocalTransportParameters::parse(snapshot.value.as_deref());
    state.connection_generation = snapshot.connection_generation;
    state.settings_generation = snapshot.settings_generation;
    state.connection_live = true;
    state.ready = true;
    Ok(())
}

fn apply_settings_event(
    state: &mut ObservedParameters,
    expected_user_id: u32,
    event: LocalTransportSettingsEvent,
) -> Result<(), String> {
    match event {
        LocalTransportSettingsEvent::Published(snapshot) => {
            apply_settings_snapshot(state, expected_user_id, snapshot)
        }
        LocalTransportSettingsEvent::ProviderDied {
            connection_generation,
        } => {
            if connection_generation == 0 {
                return Err("Settings death has a zero connection generation".to_owned());
            }
            if connection_generation >= state.connection_generation {
                state.connection_generation = connection_generation;
                state.settings_generation = 0;
                state.connection_live = false;
            }
            Ok(())
        }
    }
}

/// Identity retained across the application-side Settings ContentProvider call.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalTransportSettingsReadRequest {
    pub user_id: u32,
    pub calling_uid: u32,
    pub calling_package: String,
    pub setting_name: String,
}

/// One complete value read from the live SettingsProvider connection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalTransportSettingsSnapshot {
    /// Opaque generation of the provider Binder connection. Reconnect must increase this value.
    pub connection_generation: u64,
    /// SettingsProvider generation returned with the Secure read.
    pub settings_generation: u64,
    pub user_id: u32,
    /// Result of SettingsProvider's API-34 read-access policy for this caller/package/user.
    pub read_access_granted: bool,
    pub value: Option<String>,
}

/// ContentProvider connection changes delivered on LocalTransport's existing main Handler.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LocalTransportSettingsEvent {
    Published(LocalTransportSettingsSnapshot),
    ProviderDied { connection_generation: u64 },
}

/// Application-side client for `Settings.Secure.BACKUP_LOCAL_TRANSPORT_PARAMETERS`.
///
/// D05 owns provider acquisition, the caller-package and API-34 read-access check, ContentObserver
/// registration, Binder death, and reconnection. The implementation must register before reading
/// in the calling main-Handler turn, retain one observer across provider reconnects, deliver only
/// full snapshots, and never create a LocalTransport thread or authority-side cache.
pub trait LocalTransportSettingsSource: Send + Sync + 'static {
    fn register_then_read(
        &self,
        request: &LocalTransportSettingsReadRequest,
        observer: Arc<dyn Fn(LocalTransportSettingsEvent) + Send + Sync>,
    ) -> Result<LocalTransportSettingsObservation, String>;
}

/// Live D05 ContentObserver/provider lease. Unregister must also drop death and reconnect hooks;
/// dropping an unconsumed lease must perform the same best-effort cleanup.
pub trait LocalTransportSettingsRegistration: Send + 'static {
    fn unregister(self: Box<Self>) -> Result<(), String>;
}

pub struct LocalTransportSettingsObservation {
    pub initial_snapshot: LocalTransportSettingsSnapshot,
    pub registration: Box<dyn LocalTransportSettingsRegistration>,
}

/// Exact bound-Context request for API-34 `ContextImpl.getFilesDir()`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalTransportFilesDirectoryRequest {
    pub package_name: String,
    pub uid: u32,
    pub user_id: u32,
}

/// LoadedApk/AppData facts behind one credential-protected `Context.getFilesDir()` result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalTransportFilesDirectoryFacts {
    pub package_name: String,
    pub uid: u32,
    pub user_id: u32,
    pub credential_protected: bool,
    pub ce_unlocked: bool,
    pub app_data_prepared: bool,
    pub path: PathBuf,
}

/// Native ActivityThread/LoadedApk/Context application-side data-directory client.
///
/// The implementation must resolve the currently bound package's credential-protected Context;
/// Package/AppData remains responsible for creating, chmod/chown and labeling the files directory.
pub trait LocalTransportContextSource: Send + Sync + 'static {
    fn credential_protected_files_directory(
        &self,
        request: &LocalTransportFilesDirectoryRequest,
    ) -> Result<LocalTransportFilesDirectoryFacts, CallbackFailure>;
}

/// Complete construction facts for the one LocalTransport system-app process.
pub struct NativeLocalTransportProcessDependencies {
    pub settings: Arc<dyn LocalTransportSettingsSource>,
    pub context: Arc<dyn LocalTransportContextSource>,
    /// The application main-Handler executor.  The process composition must pass the exact same
    /// instance retained by `ProductionLocalTransportSettingsSource`, so provider callbacks and
    /// endpoint capability death both retain the application's one main-Looper ordering.
    pub main_executor: Arc<dyn Executor>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ObservedParameters {
    value: LocalTransportParameters,
    connection_generation: u64,
    settings_generation: u64,
    connection_live: bool,
    ready: bool,
    observation_generation: u64,
    observing: bool,
}

impl Default for ObservedParameters {
    fn default() -> Self {
        Self {
            value: LocalTransportParameters::parse(None),
            connection_generation: 0,
            settings_generation: 0,
            connection_live: false,
            ready: false,
            observation_generation: 0,
            observing: false,
        }
    }
}

fn begin_settings_observation(parameters: &Mutex<ObservedParameters>) -> u64 {
    let mut state = lock_unpoisoned(parameters);
    state.observation_generation = state.observation_generation.wrapping_add(1).max(1);
    state.observing = true;
    state.observation_generation
}

fn end_settings_observation(parameters: &Mutex<ObservedParameters>, generation: u64) {
    let mut state = lock_unpoisoned(parameters);
    if state.observing && state.observation_generation == generation {
        state.observing = false;
        // Advancing the generation makes already-posted main-Looper callbacks inert even if a
        // source cannot synchronously cancel them during unregister.
        state.observation_generation = state.observation_generation.wrapping_add(1).max(1);
    }
}

#[derive(Clone)]
struct BoundApplication {
    uid: u32,
    user_id: u32,
}

/// The one process-static `LocalTransport` equivalent retained by
/// `LocalTransportService.sTransport` in API 34.  It is deliberately owned by this application,
/// not by ActivityThread or any cross-application registry.  Service instances only own a live
/// Settings observer lease around this retained transport.
struct NativeLocalTransportRuntime {
    files_directory: PathBuf,
    uid: u32,
    user_id: u32,
    parameters: Arc<Mutex<ObservedParameters>>,
    endpoint: Strong<dyn INativeBackupTransport>,
}

impl NativeLocalTransportRuntime {
    fn create(
        files_directory: PathBuf,
        uid: u32,
        user_id: u32,
        main_executor: Arc<dyn Executor>,
    ) -> Result<Arc<Self>, String> {
        let parameters = Arc::new(Mutex::new(ObservedParameters::default()));
        let store = Arc::new(Mutex::new(LocalTransportStore::open(
            files_directory.clone(),
        )?));
        let connection = Arc::new(NativeLocalTransportConnection::new(
            Arc::clone(&store),
            main_executor,
        ));
        let monitor = BnNativeBackupTransportMonitor::new_binder(
            NativeLocalTransportMonitor {
                parameters: Arc::clone(&parameters),
            },
            BinderFeatures::default(),
        );
        let endpoint = BnNativeBackupTransport::new_binder(
            NativeLocalTransportBinder {
                store: Arc::clone(&store),
                parameters: Arc::clone(&parameters),
                monitor,
                connection,
            },
            BinderFeatures::default(),
        );
        Ok(Arc::new(Self {
            files_directory,
            uid,
            user_id,
            parameters,
            endpoint,
        }))
    }

    fn matches_service(&self, files_directory: &Path, uid: u32, user_id: u32) -> bool {
        self.files_directory == files_directory && self.uid == uid && self.user_id == user_id
    }
}

#[derive(Default)]
struct ApplicationState {
    bound: Option<BoundApplication>,
    service_active: bool,
    terminated: bool,
    runtime: Option<Arc<NativeLocalTransportRuntime>>,
}

pub struct NativeLocalTransportApplication {
    dependencies: NativeLocalTransportProcessDependencies,
    state: Arc<Mutex<ApplicationState>>,
}

impl NativeLocalTransportApplication {
    pub fn new(dependencies: NativeLocalTransportProcessDependencies) -> Self {
        Self {
            dependencies,
            state: Arc::new(Mutex::new(ApplicationState::default())),
        }
    }
}

impl NativeApplication for NativeLocalTransportApplication {
    fn attach(&self, data: &ApplicationCreationData) -> Result<(), String> {
        if data.package_name != PACKAGE_NAME
            || data.process_name != PROCESS_NAME
            || data.uid % PER_USER_RANGE != SYSTEM_UID
            || data.uid / PER_USER_RANGE != data.user_id
            || data.target_sdk_version != API_LEVEL
            || data.persistent
            || data.isolated
            || data.sdk_sandbox
        {
            return Err(format!("invalid API-34 LocalTransport identity: {data:?}"));
        }
        let mut state = lock_unpoisoned(&self.state);
        if state.bound.is_some() || state.terminated {
            return Err("LocalTransport application bound in an invalid lifecycle".to_owned());
        }
        state.bound = Some(BoundApplication {
            uid: data.uid,
            user_id: data.user_id,
        });
        Ok(())
    }

    fn instantiate_service(
        &self,
        info: &ServiceInfo,
        _context: NativeServiceContext,
    ) -> Result<Box<dyn NativeService>, CallbackFailure> {
        if info.package_name != PACKAGE_NAME
            || info.component.class_name() != SERVICE_CLASS
            || info.process_name != PROCESS_NAME
            || info.target_sdk_version != API_LEVEL
            || info.permission.as_deref() != Some(SERVICE_PERMISSION)
            || info.exported
            || info.instant_app
            || info.persistent
        {
            return Err(context_boundary(format!("invalid LocalTransport service facts: {info:?}")));
        }
        let (bound, retained_files_directory) = {
            let state = lock_unpoisoned(&self.state);
            let bound = state
                .bound
                .as_ref()
                .ok_or_else(|| {
                    context_boundary("LocalTransport service requested before bindApplication")
                })?
                .clone();
            if state.service_active {
                return Err(context_boundary("LocalTransport service instantiated twice"));
            }
            if info.defining_uid != bound.uid {
                return Err(context_boundary("LocalTransport service UID does not match its process"));
            }
            let retained_files_directory = state.runtime.as_ref().map(|runtime| {
                if runtime.uid != bound.uid || runtime.user_id != bound.user_id {
                    return Err(
                        "LocalTransport static transport identity changed in one process"
                            .to_owned(),
                    );
                }
                Ok(runtime.files_directory.clone())
            });
            (bound, retained_files_directory.transpose().map_err(context_boundary)?)
        };
        let files_directory = if let Some(files_directory) = retained_files_directory {
            // API-34 reuses `sTransport`, including the Context/files directory captured by its
            // first LocalTransport constructor; do not manufacture a replacement Context lookup.
            files_directory
        } else {
            let files_request = LocalTransportFilesDirectoryRequest {
                package_name: PACKAGE_NAME.to_owned(),
                uid: bound.uid,
                user_id: bound.user_id,
            };
            let files_facts = self
                .dependencies
                .context
                .credential_protected_files_directory(&files_request)?;
            validate_files_directory_facts(&files_request, files_facts).map_err(context_boundary)?
        };
        {
            let mut state = lock_unpoisoned(&self.state);
            if state.service_active || state.terminated {
                return Err(context_boundary("LocalTransport service instantiated in an invalid lifecycle"));
            }
            state.service_active = true;
        }
        Ok(Box::new(NativeLocalTransportService {
            files_directory,
            settings: Arc::clone(&self.dependencies.settings),
            main_executor: Arc::clone(&self.dependencies.main_executor),
            calling_uid: bound.uid,
            user_id: bound.user_id,
            settings_registration: None,
            settings_observation_generation: None,
            runtime: None,
            state: Arc::clone(&self.state),
            created: false,
            destroyed: false,
        }))
    }

    fn instantiate_receiver(
        &self,
        info: &ReceiverInfo,
    ) -> Result<Box<dyn NativeBroadcastReceiver>, String> {
        Err(format!(
            "LocalTransport declares no Native receiver: {}",
            info.component
        ))
    }

    fn on_terminate(&self) -> Result<(), String> {
        let mut state = lock_unpoisoned(&self.state);
        state.terminated = true;
        state.service_active = false;
        // Process termination is the lifetime boundary for API-34's static `sTransport`.
        state.runtime = None;
        Ok(())
    }
}

struct NativeLocalTransportService {
    files_directory: PathBuf,
    settings: Arc<dyn LocalTransportSettingsSource>,
    main_executor: Arc<dyn Executor>,
    calling_uid: u32,
    user_id: u32,
    settings_registration: Option<Box<dyn LocalTransportSettingsRegistration>>,
    settings_observation_generation: Option<u64>,
    runtime: Option<Arc<NativeLocalTransportRuntime>>,
    state: Arc<Mutex<ApplicationState>>,
    created: bool,
    destroyed: bool,
}

impl NativeLocalTransportService {
    fn require_live(&self, callback: &str) -> Result<(), String> {
        if self.created && !self.destroyed {
            Ok(())
        } else {
            Err(format!(
                "LocalTransportService received {callback} outside its live lifecycle"
            ))
        }
    }

    fn runtime(&self) -> Result<&Arc<NativeLocalTransportRuntime>, String> {
        self.runtime
            .as_ref()
            .ok_or_else(|| "LocalTransport static transport is unavailable".to_owned())
    }

    fn retained_runtime(&self) -> Result<Arc<NativeLocalTransportRuntime>, String> {
        if let Some(runtime) = lock_unpoisoned(&self.state).runtime.clone() {
            if !runtime.matches_service(&self.files_directory, self.calling_uid, self.user_id) {
                return Err(
                    "LocalTransport static transport identity changed in one process".to_owned(),
                );
            }
            return Ok(runtime);
        }
        NativeLocalTransportRuntime::create(
            self.files_directory.clone(),
            self.calling_uid,
            self.user_id,
            Arc::clone(&self.main_executor),
        )
    }

    fn retain_runtime(
        &self,
        candidate: Arc<NativeLocalTransportRuntime>,
    ) -> Result<Arc<NativeLocalTransportRuntime>, String> {
        let mut state = lock_unpoisoned(&self.state);
        if let Some(runtime) = state.runtime.clone() {
            if !runtime.matches_service(&self.files_directory, self.calling_uid, self.user_id) {
                return Err(
                    "LocalTransport static transport identity changed in one process".to_owned(),
                );
            }
            return Ok(runtime);
        }
        if state.terminated || !state.service_active {
            return Err(
                "LocalTransport service stopped while creating its static transport".to_owned(),
            );
        }
        state.runtime = Some(Arc::clone(&candidate));
        Ok(candidate)
    }
}

impl NativeService for NativeLocalTransportService {
    fn abstract_input_method_service(&self)
        -> Option<Arc<native_abstract_input_method_service::AbstractInputMethodService>> { None }
    fn window_configuration_changed(&mut self, configuration: &native_configuration::ConfigurationReference)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        // This original LocalTransportService inherits Service's empty callback.
        let configuration = configuration.sdk_reference();
        native_service_lifecycle::ServiceLifecycle::<Intent>::on_configuration_changed(self, &configuration)
            .map_err(|message| native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, message)))
    }
}

impl native_service_lifecycle::ServiceLifecycle<Intent> for NativeLocalTransportService {
    fn constructor_class_identity(&self) -> native_service_context_client::ServiceClassIdentity {
        native_service_context_client::ServiceClassIdentity {
            name: SERVICE_CLASS.encode_utf16().collect(),
            simple_name: "LocalTransportService".encode_utf16().collect(),
        }
    }
    fn identity_hash_code(&self) -> i32 { self as *const Self as usize as u32 as i32 }
    fn object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(format!("com.android.localtransport.LocalTransportService@{:x}",
            self.identity_hash_code() as u32).encode_utf16().collect())
    }
    fn on_create(&mut self) -> Result<(), String> {
        if self.created || self.destroyed {
            return Err("invalid LocalTransportService onCreate transition".to_owned());
        }
        let runtime = self.retained_runtime()?;
        let parameters = Arc::clone(&runtime.parameters);
        let runtime_parameters = Arc::clone(&runtime.parameters);
        let observation_generation = begin_settings_observation(&parameters);
        let user_id = self.user_id;
        let request = LocalTransportSettingsReadRequest {
            user_id,
            calling_uid: self.calling_uid,
            calling_package: PACKAGE_NAME.to_owned(),
            setting_name: LOCAL_TRANSPORT_PARAMETERS_SETTING.to_owned(),
        };
        let observation = match self.settings.register_then_read(
            &request,
            Arc::new(move |event| {
                let mut state = lock_unpoisoned(&parameters);
                if !state.observing || state.observation_generation != observation_generation {
                    return;
                }
                if let Err(message) = apply_settings_event(&mut state, user_id, event) {
                    state.ready = false;
                    log::error!("rejecting LocalTransport settings event: {message}");
                }
            }),
        ) {
            Ok(observation) => observation,
            Err(error) => {
                end_settings_observation(&runtime_parameters, observation_generation);
                return Err(error);
            }
        };
        if let Err(message) = apply_settings_snapshot(
            &mut lock_unpoisoned(&runtime.parameters),
            self.user_id,
            observation.initial_snapshot,
        ) {
            end_settings_observation(&runtime_parameters, observation_generation);
            let _ = observation.registration.unregister();
            return Err(message);
        }
        let runtime = match self.retain_runtime(runtime) {
            Ok(runtime) => runtime,
            Err(message) => {
                end_settings_observation(&runtime_parameters, observation_generation);
                let _ = observation.registration.unregister();
                return Err(message);
            }
        };
        self.settings_registration = Some(observation.registration);
        self.settings_observation_generation = Some(observation_generation);
        self.runtime = Some(runtime);
        self.created = true;
        Ok(())
    }

    fn on_start_command(&mut self, _args: &ServiceStartArgs) -> Result<i32, String> {
        self.require_live("onStartCommand")?;
        Ok(START_STICKY_COMPATIBILITY)
    }

    fn on_task_removed(&mut self, _args: &ServiceStartArgs) -> Result<(), String> {
        self.require_live("onTaskRemoved")
    }

    fn on_bind(&mut self, _intent: &Intent) -> Result<Option<SpIBinder>, CallbackFailure> {
        self.require_live("onBind").map_err(context_boundary)?;
        Ok(Some(self.runtime().map_err(context_boundary)?.endpoint.as_binder()))
    }

    fn on_rebind(&mut self, _intent: &Intent) -> Result<(), CallbackFailure> {
        self.require_live("onRebind").map_err(context_boundary)
    }

    fn on_unbind(&mut self, _intent: &Intent) -> Result<bool, CallbackFailure> {
        self.require_live("onUnbind").map_err(context_boundary)?;
        // LocalTransportService inherits Service's default false return from onUnbind().
        Ok(false)
    }

    fn on_destroy(&mut self) -> Result<(), CallbackFailure> {
        self.require_live("onDestroy").map_err(context_boundary)?;
        if let (Some(runtime), Some(generation)) = (
            self.runtime.as_ref(),
            self.settings_observation_generation.take(),
        ) {
            // Invalidate callbacks before touching the source lease. A source may already have a
            // main-Looper callback queued when unregister returns.
            end_settings_observation(&runtime.parameters, generation);
        }
        let unregister_result = self
            .settings_registration
            .take()
            .map(|registration| registration.unregister())
            .transpose();
        self.destroyed = true;
        lock_unpoisoned(&self.state).service_active = false;
        unregister_result.map(|_| ()).map_err(context_boundary)
    }
}

/// One non-forgeable D03 connection identity accepted by the process-static transport endpoint.
///
/// The signed generation makes an already-terminal carrier rejectable after its Binder has been
/// released; the remote Binder object is the authority and is compared on every stateful call.
/// Only the one active identity and, while main-Handler cleanup is pending, one terminal identity
/// are retained.  This deliberately is not a second Backup session or connection manager.
#[derive(Clone)]
struct TransportConnectionIdentity {
    generation: i64,
    capability: SpIBinder,
}

impl TransportConnectionIdentity {
    fn from_wire(connection: &NativeBackupTransportConnection) -> Option<Self> {
        if connection.r#generation <= 0 {
            return None;
        }
        let capability = connection.r#capability.as_ref()?.as_binder();
        // The adapter creates the marker in system_server. A local object here cannot be the
        // D03 lease capability and must not establish endpoint state.
        if !capability.is_remote() {
            return None;
        }
        Some(Self {
            generation: connection.r#generation,
            capability,
        })
    }

    fn matches(&self, other: &Self) -> bool {
        self.generation == other.generation && self.capability == other.capability
    }
}

struct ActiveTransportConnection {
    identity: TransportConnectionIdentity,
    // Retaining the recipient keeps the remote marker's death hook registered for this one
    // endpoint generation. It is moved into the main-Handler terminal task before release.
    _death: DeathRecipient,
}

struct TerminalTransportConnection {
    identity: TransportConnectionIdentity,
    // A Binder death while linkToDeath is still being installed has not admitted a transport
    // operation, so it has no owner-local backup/restore state to clean.
    cleanup_required: bool,
}

enum TransportConnectionPhase {
    Unbound,
    Binding(TransportConnectionIdentity),
    Active(ActiveTransportConnection),
    Terminal(TerminalTransportConnection),
}

struct TransportConnectionState {
    // The adapter's D03 lease generation is a positive signed long and never reuses an epoch.
    // Retaining this one high-water mark rejects a replay after terminal cleanup without an
    // unbounded tombstone collection.
    high_water_generation: i64,
    phase: TransportConnectionPhase,
}

impl Default for TransportConnectionState {
    fn default() -> Self {
        Self {
            high_water_generation: 0,
            phase: TransportConnectionPhase::Unbound,
        }
    }
}

/// Holds the endpoint connection lock across one stateful store operation. This keeps Binder
/// arrival order and prevents a capability death from racing an in-progress filesystem mutation.
struct StatefulConnectionPermit<'a> {
    _state: MutexGuard<'a, TransportConnectionState>,
}

/// Endpoint-local lifecycle state for the one current typed transport connection.
///
/// It is deliberately small: it does not allocate connection IDs, bind services, or own a
/// scheduler. The adapter owns those D03 responsibilities; this endpoint only verifies its
/// issued carrier and posts terminal cleanup to the already-existing application main Handler.
struct NativeLocalTransportConnection {
    state: Mutex<TransportConnectionState>,
    store: Arc<Mutex<LocalTransportStore>>,
    main_executor: Arc<dyn Executor>,
}

impl NativeLocalTransportConnection {
    fn new(store: Arc<Mutex<LocalTransportStore>>, main_executor: Arc<dyn Executor>) -> Self {
        Self {
            state: Mutex::new(TransportConnectionState::default()),
            store,
            main_executor,
        }
    }

    /// Verifies or, on the first stateful request, binds exactly one remote D03 carrier.
    ///
    /// The state lock remains held in the returned permit. Consequently a capability death can
    /// mark terminal only between complete LocalTransport store operations, never midway through
    /// a full archive or restore stream mutation.
    fn authorize_stateful(
        self: &Arc<Self>,
        connection: &NativeBackupTransportConnection,
    ) -> Result<StatefulConnectionPermit<'_>, ()> {
        let identity = TransportConnectionIdentity::from_wire(connection).ok_or(())?;
        {
            let mut state = lock_unpoisoned(&self.state);
            match &state.phase {
                TransportConnectionPhase::Active(active) => {
                    return if active.identity.matches(&identity) {
                        Ok(StatefulConnectionPermit { _state: state })
                    } else {
                        Err(())
                    };
                }
                TransportConnectionPhase::Unbound => {
                    if identity.generation <= state.high_water_generation {
                        return Err(());
                    }
                    // Reserve this generation before linking. A duplicate, cross-generation, or
                    // explicit retire arriving during linkToDeath cannot create a second active
                    // state and will instead terminally consume this one reservation.
                    state.high_water_generation = identity.generation;
                    state.phase = TransportConnectionPhase::Binding(identity.clone());
                }
                TransportConnectionPhase::Binding(_) | TransportConnectionPhase::Terminal(_) => {
                    return Err(());
                }
            }
        }

        let weak = Arc::downgrade(self);
        let death_identity = identity.clone();
        let mut death = DeathRecipient::new(move || {
            if let Some(connection) = weak.upgrade() {
                connection.terminalize(&death_identity);
            }
        });
        let mut capability = identity.capability.clone();
        if capability.link_to_death(&mut death).is_err() {
            // A link failure is terminal for the reserved carrier. Do not let its numeric epoch
            // be retried with a replacement marker, and do not run a transport operation.
            self.terminalize(&identity);
            return Err(());
        }

        let mut state = lock_unpoisoned(&self.state);
        let previous = std::mem::replace(&mut state.phase, TransportConnectionPhase::Unbound);
        match previous {
            TransportConnectionPhase::Binding(bound) if bound.matches(&identity) => {
                state.phase = TransportConnectionPhase::Active(ActiveTransportConnection {
                    identity,
                    _death: death,
                });
                Ok(StatefulConnectionPermit { _state: state })
            }
            phase => {
                // The remote marker may have died synchronously while linkToDeath was being
                // established, or an explicit terminal carrier may have won the race. Keep that
                // terminal state intact and never install this stale capability afterward.
                state.phase = phase;
                drop(state);
                let _ = capability.unlink_to_death(&mut death);
                Err(())
            }
        }
    }

    /// Retires an already-active carrier only. An unknown carrier, a replay after terminal
    /// cleanup, or an attempted retire before any stateful request leaves endpoint state absent.
    fn retire_transport_connection(self: &Arc<Self>, connection: &NativeBackupTransportConnection) {
        let Some(identity) = TransportConnectionIdentity::from_wire(connection) else {
            return;
        };
        self.terminalize(&identity);
    }

    /// Atomically changes one matching active/binding carrier to terminal, then schedules its
    /// expensive store teardown on the application main Handler. This function is safe for the
    /// Binder death callback: before `execute()` it only takes the narrow endpoint mutex and
    /// never touches files, pass state, restore state, or another owner.
    fn terminalize(self: &Arc<Self>, identity: &TransportConnectionIdentity) {
        let retired = {
            let mut state = lock_unpoisoned(&self.state);
            let previous = std::mem::replace(&mut state.phase, TransportConnectionPhase::Unbound);
            match previous {
                TransportConnectionPhase::Active(active) if active.identity.matches(identity) => {
                    state.phase = TransportConnectionPhase::Terminal(TerminalTransportConnection {
                        identity: identity.clone(),
                        cleanup_required: true,
                    });
                    Some(Some(active))
                }
                TransportConnectionPhase::Binding(bound) if bound.matches(identity) => {
                    state.phase = TransportConnectionPhase::Terminal(TerminalTransportConnection {
                        identity: identity.clone(),
                        cleanup_required: false,
                    });
                    Some(None)
                }
                phase => {
                    state.phase = phase;
                    None
                }
            }
        };
        let Some(retired) = retired else {
            return;
        };
        self.post_terminal_cleanup(identity.clone(), retired);
    }

    fn post_terminal_cleanup(
        self: &Arc<Self>,
        identity: TransportConnectionIdentity,
        retired: Option<ActiveTransportConnection>,
    ) {
        let weak = Arc::downgrade(self);
        let task_identity = identity.clone();
        let task = Box::new(move || {
            // Keep the death recipient alive until the terminal state has been checked and
            // cleaned. Its drop then unregisters the marker without doing filesystem work on a
            // Binder death thread.
            let retired = retired;
            if let Some(connection) = weak.upgrade() {
                connection.complete_terminal_cleanup(&task_identity);
            }
            drop(retired);
        });
        if let Err(error) = self.main_executor.execute(task) {
            // The terminal marker is intentionally retained. Treating a stopped main Handler as
            // successful cleanup could permit a stale pass to continue under a new connection.
            log::error!(
                "LocalTransport main Handler rejected terminal connection generation {}: {error}",
                identity.generation
            );
        }
    }

    /// Runs only on the injected application main Handler. The identity check is repeated after
    /// queueing so a late task can never clear a subsequently established D03 carrier.
    fn complete_terminal_cleanup(&self, identity: &TransportConnectionIdentity) {
        let mut state = lock_unpoisoned(&self.state);
        let cleanup_required = match &state.phase {
            TransportConnectionPhase::Terminal(terminal) if terminal.identity.matches(identity) => {
                terminal.cleanup_required
            }
            _ => return,
        };
        if cleanup_required
            && lock_unpoisoned(&self.store).retire_transport_connection() != TRANSPORT_OK
        {
            // Keep the one bounded terminal record. A failed temporary-archive cleanup must not
            // be treated as a completed connection teardown or allow the live store to be reused.
            log::error!(
                "LocalTransport could not clean terminal connection generation {}",
                identity.generation
            );
            return;
        }
        state.phase = TransportConnectionPhase::Unbound;
    }
}

struct NativeLocalTransportBinder {
    store: Arc<Mutex<LocalTransportStore>>,
    parameters: Arc<Mutex<ObservedParameters>>,
    monitor: Strong<dyn INativeBackupTransportMonitor>,
    connection: Arc<NativeLocalTransportConnection>,
}

impl Interface for NativeLocalTransportBinder {}

impl NativeLocalTransportBinder {
    fn authorized(operation_id: i64) -> bool {
        operation_id > 0 && ThreadState::get_calling_uid() == SYSTEM_UID
    }

    fn status(
        callback: &Strong<dyn INativeBackupTransportCallback>,
        operation_id: i64,
        status: i32,
    ) {
        let _ = callback.r#onStatus(operation_id, status);
    }

    fn parameters(&self) -> Option<LocalTransportParameters> {
        let state = lock_unpoisoned(&self.parameters);
        state.ready.then_some(state.value)
    }

    fn stateful_connection(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
    ) -> Option<StatefulConnectionPermit<'_>> {
        if !Self::authorized(operation_id) {
            return None;
        }
        self.connection.authorize_stateful(connection).ok()
    }
}

impl INativeBackupTransport for NativeLocalTransportBinder {
    fn r#getRegistration(
        &self,
        operation_id: i64,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        if !Self::authorized(operation_id) {
            Self::status(callback, operation_id, TRANSPORT_ERROR);
            return Ok(());
        }
        let Some(parameters) = self.parameters() else {
            Self::status(callback, operation_id, TRANSPORT_ERROR);
            return Ok(());
        };
        let mut registration = NativeBackupTransportRegistration::default();
        registration.r#transportName = TRANSPORT_NAME.to_owned();
        registration.r#stateDirectoryName = TRANSPORT_DIRECTORY_NAME.to_owned();
        registration.r#currentDestination = DESTINATION.to_owned();
        registration.r#configurationUi = None;
        registration.r#dataManagementUi = None;
        registration.r#dataManagementLabel = Some(String::new());
        registration.r#transportFlags = transport_flags(parameters);
        registration.r#monitor = Some(self.monitor.clone());
        let _ = callback.r#onRegistration(operation_id, &registration);
        Ok(())
    }

    fn r#getSchedule(
        &self,
        operation_id: i64,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        if !Self::authorized(operation_id) {
            Self::status(callback, operation_id, TRANSPORT_ERROR);
            return Ok(());
        }
        let mut schedule = NativeBackupTransportSchedule::default();
        schedule.r#keyValueBackupDelayMillis = 0;
        schedule.r#fullBackupDelayMillis = 0;
        let _ = callback.r#onSchedule(operation_id, &schedule);
        Ok(())
    }

    fn r#getRestoreCatalog(
        &self,
        operation_id: i64,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        if !Self::authorized(operation_id) {
            Self::status(callback, operation_id, TRANSPORT_ERROR);
            return Ok(());
        }
        let Some(parameters) = self.parameters() else {
            Self::status(callback, operation_id, TRANSPORT_ERROR);
            return Ok(());
        };
        let sets = lock_unpoisoned(&self.store).available_restore_sets(parameters);
        let mut catalog = NativeBackupRestoreCatalog::default();
        catalog.r#availableRestoreSets = sets
            .into_iter()
            .map(|facts| {
                let mut set = NativeBackupRestoreSet::default();
                set.r#name = Some("Local disk image".to_owned());
                set.r#device = Some(facts.device);
                set.r#token = facts.token;
                set.r#transportFlags = 0;
                set
            })
            .collect();
        catalog.r#currentRestoreSetToken = CURRENT_SET_TOKEN;
        let _ = callback.r#onRestoreCatalog(operation_id, &catalog);
        Ok(())
    }

    fn r#getBackupPolicy(
        &self,
        operation_id: i64,
        package_info: &NativeBackupTransportPackage,
        full_backup: bool,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        if !Self::authorized(operation_id) || validated_package_name(package_info).is_err() {
            Self::status(callback, operation_id, TRANSPORT_ERROR);
            return Ok(());
        }
        let mut policy = NativeBackupTransportPolicy::default();
        policy.r#eligible = true;
        policy.r#quotaBytes = if full_backup {
            FULL_BACKUP_QUOTA as i64
        } else {
            KEY_VALUE_QUOTA as i64
        };
        let _ = callback.r#onPolicy(operation_id, &policy);
        Ok(())
    }

    fn r#initializeDevice(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
        backup_pass_id: i64,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        let status = if let Some(_connection) = self.stateful_connection(operation_id, connection) {
            lock_unpoisoned(&self.store).initialize_device(backup_pass_id)
        } else {
            TRANSPORT_ERROR
        };
        Self::status(callback, operation_id, status);
        Ok(())
    }

    fn r#startKeyValueBackup(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
        request: &NativeKeyValueBackupRequest,
        data: &binder::ParcelFileDescriptor,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        let status = if let Some(_connection) = self.stateful_connection(operation_id, connection) {
            match (
                validated_package_name(&request.r#packageInfo),
                self.parameters(),
            ) {
                (Ok(package_name), Some(parameters)) if request.r#backupPassId > 0 => {
                    lock_unpoisoned(&self.store).perform_key_value_backup(
                        request.r#backupPassId,
                        package_name,
                        data,
                        request.r#flags,
                        parameters,
                    )
                }
                _ => TRANSPORT_ERROR,
            }
        } else {
            TRANSPORT_ERROR
        };
        Self::status(callback, operation_id, status);
        Ok(())
    }

    fn r#clearBackupPackage(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
        backup_pass_id: i64,
        package_info: &NativeBackupTransportPackage,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        let status = if let Some(_connection) = self.stateful_connection(operation_id, connection) {
            match validated_package_name(package_info) {
                Ok(package_name) => {
                    lock_unpoisoned(&self.store).clear_package(backup_pass_id, package_name)
                }
                Err(_) => TRANSPORT_ERROR,
            }
        } else {
            TRANSPORT_ERROR
        };
        Self::status(callback, operation_id, status);
        Ok(())
    }

    fn r#finishBackupPass(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
        backup_pass_id: i64,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        let status = if let Some(_connection) = self.stateful_connection(operation_id, connection) {
            lock_unpoisoned(&self.store).finish_backup_pass(backup_pass_id)
        } else {
            TRANSPORT_ERROR
        };
        Self::status(callback, operation_id, status);
        Ok(())
    }

    fn r#startFullBackup(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
        request: &NativeFullBackupRequest,
        socket: &binder::ParcelFileDescriptor,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        let status = if let Some(_connection) = self.stateful_connection(operation_id, connection) {
            match validated_package_name(&request.r#packageInfo) {
                Ok(package_name) => lock_unpoisoned(&self.store).start_full_backup(
                    request.r#backupPassId,
                    request.r#fullBackupSessionId,
                    package_name,
                    socket,
                ),
                Err(_) => TRANSPORT_ERROR,
            }
        } else {
            TRANSPORT_ERROR
        };
        Self::status(callback, operation_id, status);
        Ok(())
    }

    fn r#checkFullBackupSize(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
        full_backup_session_id: i64,
        size_bytes: i64,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        let status = if let Some(_connection) = self.stateful_connection(operation_id, connection) {
            lock_unpoisoned(&self.store).check_full_backup_size(full_backup_session_id, size_bytes)
        } else {
            TRANSPORT_ERROR
        };
        Self::status(callback, operation_id, status);
        Ok(())
    }

    fn r#sendFullBackupData(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
        full_backup_session_id: i64,
        byte_count: i32,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        let status = if let Some(_connection) = self.stateful_connection(operation_id, connection) {
            lock_unpoisoned(&self.store).send_full_backup_data(full_backup_session_id, byte_count)
        } else {
            TRANSPORT_ERROR
        };
        Self::status(callback, operation_id, status);
        Ok(())
    }

    fn r#cancelFullBackup(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
        full_backup_session_id: i64,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        let status = if let Some(_connection) = self.stateful_connection(operation_id, connection) {
            lock_unpoisoned(&self.store).cancel_full_backup_session(full_backup_session_id)
        } else {
            TRANSPORT_ERROR
        };
        Self::status(callback, operation_id, status);
        Ok(())
    }

    fn r#startRestoreSession(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
        request: &NativeRestoreSessionRequest,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        let status = if let Some(_connection) = self.stateful_connection(operation_id, connection) {
            let packages = request
                .r#packages
                .iter()
                .map(validated_package_name)
                .map(|result| result.map(str::to_owned))
                .collect::<Result<Vec<_>, _>>();
            match packages {
                Ok(packages) => lock_unpoisoned(&self.store).start_restore(
                    request.r#restoreSessionId,
                    request.r#restoreSetToken,
                    packages,
                ),
                Err(_) => TRANSPORT_ERROR,
            }
        } else {
            TRANSPORT_ERROR
        };
        Self::status(callback, operation_id, status);
        Ok(())
    }

    fn r#nextRestorePackage(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
        restore_session_id: i64,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        let description =
            if let Some(_connection) = self.stateful_connection(operation_id, connection) {
                lock_unpoisoned(&self.store).next_restore_package(restore_session_id)
            } else {
                Err(TRANSPORT_ERROR)
            };
        match description {
            Ok(description) => {
                let description = restore_description_to_wire(description);
                let _ = callback.r#onRestoreDescription(operation_id, &description);
            }
            Err(status) => Self::status(callback, operation_id, status),
        }
        Ok(())
    }

    fn r#writeRestoreData(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
        restore_session_id: i64,
        output: &binder::ParcelFileDescriptor,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        let status = if let Some(_connection) = self.stateful_connection(operation_id, connection) {
            lock_unpoisoned(&self.store).write_restore_data(restore_session_id, output)
        } else {
            TRANSPORT_ERROR
        };
        Self::status(callback, operation_id, status);
        Ok(())
    }

    fn r#writeNextFullRestoreChunk(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
        restore_session_id: i64,
        output: &binder::ParcelFileDescriptor,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        let status = if let Some(_connection) = self.stateful_connection(operation_id, connection) {
            lock_unpoisoned(&self.store).write_next_full_restore_chunk(restore_session_id, output)
        } else {
            TRANSPORT_ERROR
        };
        Self::status(callback, operation_id, status);
        Ok(())
    }

    fn r#abortFullRestore(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
        restore_session_id: i64,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        let status = if let Some(_connection) = self.stateful_connection(operation_id, connection) {
            lock_unpoisoned(&self.store).abort_full_restore(restore_session_id)
        } else {
            TRANSPORT_ERROR
        };
        Self::status(callback, operation_id, status);
        Ok(())
    }

    fn r#finishRestoreSession(
        &self,
        operation_id: i64,
        connection: &NativeBackupTransportConnection,
        restore_session_id: i64,
        callback: &Strong<dyn INativeBackupTransportCallback>,
    ) -> binder::Result<()> {
        let status = if let Some(_connection) = self.stateful_connection(operation_id, connection) {
            lock_unpoisoned(&self.store).finish_restore_session(restore_session_id)
        } else {
            TRANSPORT_ERROR
        };
        Self::status(callback, operation_id, status);
        Ok(())
    }

    fn r#retireTransportConnection(
        &self,
        connection: &NativeBackupTransportConnection,
    ) -> binder::Result<()> {
        // This oneway transaction carries no operation callback. It can only terminate an
        // already-bound system_server carrier and must never manufacture endpoint state.
        if ThreadState::get_calling_uid() == SYSTEM_UID {
            self.connection.retire_transport_connection(connection);
        }
        Ok(())
    }
}

struct NativeLocalTransportMonitor {
    parameters: Arc<Mutex<ObservedParameters>>,
}

impl Interface for NativeLocalTransportMonitor {}

impl INativeBackupTransportMonitor for NativeLocalTransportMonitor {
    fn r#onEvent(&self, event: &NativeBackupTransportMonitorEvent) -> binder::Result<()> {
        let log_agent_results = {
            let parameters = lock_unpoisoned(&self.parameters);
            parameters.ready && parameters.value.log_agent_results
        };
        if ThreadState::get_calling_uid() != SYSTEM_UID
            || !log_agent_results
            || event.r#eventId != LOG_EVENT_ID_AGENT_LOGGING_RESULTS
        {
            return Ok(());
        }
        log::info!(
            "LocalTransport monitor event={} category={} operation={} package={:?} results={}",
            event.r#eventId,
            event.r#category,
            event.r#operationType,
            event.r#packageName,
            event.r#dataTypeResults.len()
        );
        for result in &event.r#dataTypeResults {
            log::info!(
                "LocalTransport agent result type={} success={} fail={} size={} errors={:?}",
                result.r#dataType,
                result.r#successCount,
                result.r#failCount,
                result.r#totalSizeBytes,
                result.r#errors
            );
        }
        Ok(())
    }
}

fn validated_package_name(package: &NativeBackupTransportPackage) -> Result<&str, String> {
    if package.r#packageName.is_empty()
        || package.r#packageName.contains('\0')
        || package.r#packageName.contains('/')
        || package.r#packageName.contains('\\')
        || package.r#versionCode < 0
        || package.r#uid < 0
        || (package.r#packageName != "@pm@"
            && package
                .r#signerCertificates
                .iter()
                .any(|certificate| certificate.r#encodedCertificate.is_empty()))
    {
        Err("invalid Native LocalTransport package facts".to_owned())
    } else {
        Ok(&package.r#packageName)
    }
}

fn transport_flags(parameters: LocalTransportParameters) -> i32 {
    let mut flags = 0;
    if parameters.fake_encryption {
        flags |= FLAG_FAKE_CLIENT_SIDE_ENCRYPTION;
    }
    if parameters.device_transfer {
        flags |= FLAG_DEVICE_TO_DEVICE;
    }
    if parameters.encrypted {
        flags |= FLAG_CLIENT_SIDE_ENCRYPTION;
    }
    flags
}

fn restore_description_to_wire(description: RestoreDescription) -> NativeBackupRestoreDescription {
    let mut wire = NativeBackupRestoreDescription::default();
    match description {
        RestoreDescription::NoMorePackages => {
            wire.r#dataType = RESTORE_TYPE_NO_MORE;
            wire.r#packageName = None;
        }
        RestoreDescription::KeyValue(package_name) => {
            wire.r#dataType = RESTORE_TYPE_KEY_VALUE;
            wire.r#packageName = Some(package_name);
        }
        RestoreDescription::FullStream(package_name) => {
            wire.r#dataType = RESTORE_TYPE_FULL_STREAM;
            wire.r#packageName = Some(package_name);
        }
    }
    wire
}

pub fn run_local_transport_process(dependencies: NativeLocalTransportProcessDependencies) -> ! {
    run_native_app_process(
        PACKAGE_NAME,
        Arc::new(NativeLocalTransportApplication::new(dependencies)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api34_registration_constants_are_exact() {
        assert_eq!(TRANSPORT_NAME, "com.android.localtransport/.LocalTransport");
        assert_eq!(
            TRANSPORT_DIRECTORY_NAME,
            "com.android.localtransport.LocalTransport"
        );
        assert_eq!(CURRENT_SET_TOKEN, 1);
    }

    #[test]
    fn transport_flags_follow_live_local_parameters() {
        assert_eq!(
            transport_flags(LocalTransportParameters {
                fake_encryption: true,
                non_incremental_only: false,
                device_transfer: true,
                encrypted: true,
                log_agent_results: false,
            }),
            i32::MIN | 3
        );
    }

    #[test]
    fn settings_connection_death_retains_last_value_and_reconnect_republishes() {
        let mut state = ObservedParameters::default();
        assert!(apply_settings_snapshot(
            &mut state,
            10,
            LocalTransportSettingsSnapshot {
                connection_generation: 1,
                settings_generation: 1,
                user_id: 10,
                read_access_granted: false,
                value: Some("is_encrypted=true".to_owned()),
            },
        )
        .is_err());
        assert!(!state.ready);
        apply_settings_snapshot(
            &mut state,
            10,
            LocalTransportSettingsSnapshot {
                connection_generation: 3,
                settings_generation: 7,
                user_id: 10,
                read_access_granted: true,
                value: Some("is_encrypted=true".to_owned()),
            },
        )
        .unwrap();
        assert!(state.ready && state.value.encrypted);

        apply_settings_event(
            &mut state,
            10,
            LocalTransportSettingsEvent::ProviderDied {
                connection_generation: 3,
            },
        )
        .unwrap();
        assert!(state.ready);
        assert!(state.value.encrypted);
        assert!(!state.connection_live);

        // A queued callback from the dead provider cannot overwrite the retained value.
        apply_settings_snapshot(
            &mut state,
            10,
            LocalTransportSettingsSnapshot {
                connection_generation: 3,
                settings_generation: 8,
                user_id: 10,
                read_access_granted: true,
                value: Some("is_encrypted=false".to_owned()),
            },
        )
        .unwrap();
        assert!(state.value.encrypted);

        apply_settings_snapshot(
            &mut state,
            10,
            LocalTransportSettingsSnapshot {
                connection_generation: 4,
                settings_generation: 1,
                user_id: 10,
                read_access_granted: true,
                value: Some("is_device_transfer=true".to_owned()),
            },
        )
        .unwrap();
        assert!(state.ready && state.value.device_transfer);
        assert!(!state.value.encrypted);
    }

    #[test]
    fn stopped_settings_observation_rejects_late_callbacks() {
        let parameters = Mutex::new(ObservedParameters::default());
        let generation = begin_settings_observation(&parameters);
        end_settings_observation(&parameters, generation);
        let state = lock_unpoisoned(&parameters);
        assert!(!state.observing);
        assert_ne!(state.observation_generation, generation);
    }

    #[test]
    fn context_files_directory_requires_bound_ce_app_data_facts() {
        let request = LocalTransportFilesDirectoryRequest {
            package_name: PACKAGE_NAME.to_owned(),
            uid: 1_001_000,
            user_id: 10,
        };
        let facts = LocalTransportFilesDirectoryFacts {
            package_name: PACKAGE_NAME.to_owned(),
            uid: 1_001_000,
            user_id: 10,
            credential_protected: true,
            ce_unlocked: true,
            app_data_prepared: true,
            path: PathBuf::from("/owner/resolved/ce/files"),
        };
        assert_eq!(
            validate_files_directory_facts(&request, facts.clone()).unwrap(),
            PathBuf::from("/owner/resolved/ce/files")
        );
        assert!(validate_files_directory_facts(
            &request,
            LocalTransportFilesDirectoryFacts {
                ce_unlocked: false,
                ..facts
            }
        )
        .is_err());
    }
}

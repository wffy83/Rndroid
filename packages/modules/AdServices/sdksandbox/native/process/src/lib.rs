// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native provider runtime hosted by each SDK sandbox process.
//!
//! Provider construction remains on the incoming Binder thread. `on_load_sdk` and
//! `before_unload_sdk` are always enqueued on the process main Looper supplied by the Native
//! application host. This library never creates a thread or Looper.

#![allow(missing_docs)]
#![allow(non_snake_case)]

use binder::{BinderFeatures, ExceptionCode, Interface, SpIBinder, Status, Strong};
use native_binder_process::BinderTransactionContext;
use native_handler_runtime::{Handler, HandlerExecutor};
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeLoadSdkInSandboxCallback::INativeLoadSdkInSandboxCallback;
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeSdkSandboxProcess::{
    BnNativeSdkSandboxProcess, INativeSdkSandboxProcess,
};
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeSdkSandboxProcessInitializationCallback::INativeSdkSandboxProcessInitializationCallback;
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeSdkToServiceCallback::INativeSdkToServiceCallback;
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeUnloadSdkCallback::INativeUnloadSdkCallback;
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::NativeLoadSdkError::NativeLoadSdkError;
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::NativeSandboxedSdk::NativeSandboxedSdk;
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::NativeSdkLoadRequest::NativeSdkLoadRequest;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, MutexGuard};

pub const SYSTEM_UID: u32 = 1000;
/// Android `Service.START_NOT_STICKY`; the host must return this from `onStartCommand`.
pub const SDK_SANDBOX_START_MODE: i32 = 2;

pub const LOAD_SDK_ALREADY_LOADED: i32 = 1;
pub const LOAD_SDK_PROVIDER_INIT_ERROR: i32 = 2;
pub const LOAD_SDK_NOT_FOUND: i32 = 3;
pub const LOAD_SDK_INSTANTIATION_ERROR: i32 = 4;
pub const LOAD_SDK_SDK_DEFINED_ERROR: i32 = 5;
pub const LOAD_SDK_INTERNAL_ERROR: i32 = 6;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderLoadRequest {
    pub client_package_name: String,
    pub sdk_name: String,
    pub provider_package_name: String,
    pub provider_entrypoint: String,
    pub native_library_path: String,
    pub version_code: i64,
    pub ce_data_dir: Option<String>,
    pub de_data_dir: Option<String>,
    pub parameters: Vec<u8>,
}

impl From<&NativeSdkLoadRequest> for ProviderLoadRequest {
    fn from(request: &NativeSdkLoadRequest) -> Self {
        Self {
            client_package_name: request.clientPackageName.clone(),
            sdk_name: request.sdkName.clone(),
            provider_package_name: request.providerPackageName.clone(),
            provider_entrypoint: request.providerEntrypoint.clone(),
            native_library_path: request.nativeLibraryPath.clone(),
            version_code: request.versionCode,
            ce_data_dir: request.ceDataDir.clone(),
            de_data_dir: request.deDataDir.clone(),
            parameters: request.parameters.clone(),
        }
    }
}

#[derive(Clone)]
pub struct ProviderSandboxedSdk {
    pub sdk_interface: SpIBinder,
    pub sdk_name: String,
    pub provider_package_name: String,
    pub version_code: i64,
}

impl ProviderSandboxedSdk {
    fn from_wire(wire: NativeSandboxedSdk) -> Result<Self, ProviderControllerError> {
        let sdk_interface = wire.sdkInterface.ok_or_else(|| {
            ProviderControllerError::InvalidResponse("loaded SDK has a null Binder".to_owned())
        })?;
        Ok(Self {
            sdk_interface,
            sdk_name: wire.sdkName,
            provider_package_name: wire.providerPackageName,
            version_code: wire.versionCode,
        })
    }
}

#[derive(Clone)]
pub struct SdkSandboxController {
    client_package_name: String,
    service: Strong<dyn INativeSdkToServiceCallback>,
}

impl SdkSandboxController {
    fn new(client_package_name: String, service: Strong<dyn INativeSdkToServiceCallback>) -> Self {
        Self {
            client_package_name,
            service,
        }
    }

    pub fn sandboxed_sdks(&self) -> Result<Vec<ProviderSandboxedSdk>, ProviderControllerError> {
        self.service
            .r#getSandboxedSdks(&self.client_package_name)
            .map_err(|status| ProviderControllerError::Binder(format!("{status:?}")))?
            .into_iter()
            .map(ProviderSandboxedSdk::from_wire)
            .collect()
    }

    pub fn log_latency(
        &self,
        system_server_to_sandbox_millis: i32,
        sandbox_millis: i32,
        method: i32,
        success: bool,
    ) {
        let _ = self.service.r#logLatenciesFromSandbox(
            system_server_to_sandbox_millis,
            sandbox_millis,
            method,
            success,
        );
    }
}

#[derive(Clone)]
pub struct NativeSdkContext {
    pub client_package_name: String,
    pub sdk_name: String,
    pub provider_package_name: String,
    pub ce_data_dir: Option<String>,
    pub de_data_dir: Option<String>,
    pub customized_sdk_context_enabled: bool,
    pub controller: SdkSandboxController,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProviderControllerError {
    Binder(String),
    InvalidResponse(String),
}

impl fmt::Display for ProviderControllerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Binder(message) => write!(formatter, "SDK controller Binder failure: {message}"),
            Self::InvalidResponse(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ProviderControllerError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderLoadError {
    pub error_code: i32,
    pub message: String,
    pub extra_information: Vec<u8>,
}

impl ProviderLoadError {
    pub fn provider_init(message: impl Into<String>) -> Self {
        Self::new(LOAD_SDK_PROVIDER_INIT_ERROR, message, Vec::new())
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(LOAD_SDK_NOT_FOUND, message, Vec::new())
    }

    pub fn instantiation(message: impl Into<String>) -> Self {
        Self::new(LOAD_SDK_INSTANTIATION_ERROR, message, Vec::new())
    }

    pub fn sdk_defined(message: impl Into<String>, extra_information: Vec<u8>) -> Self {
        Self::new(LOAD_SDK_SDK_DEFINED_ERROR, message, extra_information)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(LOAD_SDK_INTERNAL_ERROR, message, Vec::new())
    }

    pub fn new(error_code: i32, message: impl Into<String>, extra_information: Vec<u8>) -> Self {
        Self {
            error_code,
            message: message.into(),
            extra_information,
        }
    }

    fn to_wire(&self) -> NativeLoadSdkError {
        NativeLoadSdkError {
            errorCode: self.error_code,
            message: self.message.clone(),
            extraInformation: self.extra_information.clone(),
        }
    }
}

impl fmt::Display for ProviderLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "provider load error {}: {}",
            self.error_code, self.message
        )
    }
}

impl std::error::Error for ProviderLoadError {}

/// Native form of one `SandboxedSdkProvider` instance.
pub trait NativeSdkProvider: Send + 'static {
    /// Runs only on the sandbox process main Looper.
    fn on_load_sdk(&mut self, parameters: &[u8]) -> Result<SpIBinder, ProviderLoadError>;
    /// Runs only on the sandbox process main Looper. A panic terminates the process as an uncaught
    /// provider exception does in AOSP.
    fn before_unload_sdk(&mut self);
}

/// Native SDK code loader/constructor. The runtime invokes it on the incoming Binder thread.
pub trait NativeSdkProviderLoader: Send + Sync + 'static {
    fn instantiate(
        &self,
        request: &ProviderLoadRequest,
        context: &NativeSdkContext,
    ) -> Result<Box<dyn NativeSdkProvider>, ProviderLoadError>;
}

/// Mandatory D05 initialization hook. Shared-preferences implementation remains at D05.
pub trait SdkSandboxSharedPreferencesOwner: Send + Sync + 'static {
    /// Runs on the incoming sandbox Binder thread. It must not wait for the sandbox main Looper or
    /// call back into this process owner; initialization readiness is withheld until it returns.
    fn clean_up_synced_shared_preferences_data(&self) -> Result<(), String>;
}

/// D04 process-side registration for SDK Activity and Surface dispatch.
///
/// D04 retains the runtime only after successful registration. This D03 owner records the
/// attachment once without retaining D04, avoiding a cross-owner reference cycle.
pub trait SdkSandboxProcessActivitySurfaceOwner: Send + Sync + 'static {
    fn register_sdk_sandbox_process(&self, process: SdkSandboxProcessRuntime)
        -> Result<(), String>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ActivitySurfaceAttachment {
    Empty,
    Attaching,
    Attached,
}

struct HeldSdk {
    provider: Box<dyn NativeSdkProvider>,
    _context: NativeSdkContext,
    _sdk_interface: SpIBinder,
}

#[derive(Default)]
struct ProcessState {
    initialized: bool,
    initializing: bool,
    initialization_callbacks: Vec<Strong<dyn INativeSdkSandboxProcessInitializationCallback>>,
    customized_sdk_context_enabled: bool,
    sdk_to_service: Option<Strong<dyn INativeSdkToServiceCallback>>,
    pending: BTreeSet<String>,
    held: BTreeMap<String, HeldSdk>,
}

struct ProcessInner {
    loader: Arc<dyn NativeSdkProviderLoader>,
    shared_preferences_owner: Mutex<Option<Arc<dyn SdkSandboxSharedPreferencesOwner>>>,
    activity_surface_attachment: Mutex<ActivitySurfaceAttachment>,
    main_executor: HandlerExecutor,
    state: Mutex<ProcessState>,
}

/// Real per-client process runtime; the supplied Handler must target the process main Looper.
#[derive(Clone)]
pub struct SdkSandboxProcessRuntime {
    inner: Arc<ProcessInner>,
}

/// Production composition retained by the real per-client SDK sandbox Service host.
///
/// The host supplies its application main Looper Handler; this owner creates no thread or pool.
/// D05 attaches the process-private shared-preferences owner exactly once before the endpoint is
/// handed to system_server. Calls received earlier fail closed during initialization/load.
pub struct NativeSdkSandboxProcessOwner {
    runtime: SdkSandboxProcessRuntime,
    binder: Strong<dyn INativeSdkSandboxProcess>,
}

impl NativeSdkSandboxProcessOwner {
    pub fn compose_for_sandbox_process(
        loader: Arc<dyn NativeSdkProviderLoader>,
        application_main_handler: Handler,
    ) -> Self {
        let runtime = SdkSandboxProcessRuntime::new(loader, application_main_handler);
        let binder = runtime.clone().into_binder();
        Self { runtime, binder }
    }

    pub fn attach_shared_preferences_owner(
        &self,
        owner: Arc<dyn SdkSandboxSharedPreferencesOwner>,
    ) -> Result<(), String> {
        self.runtime.attach_shared_preferences_owner(owner)
    }

    pub fn attach_activity_surface_owner(
        &self,
        owner: Arc<dyn SdkSandboxProcessActivitySurfaceOwner>,
    ) -> Result<(), String> {
        self.runtime.attach_activity_surface_owner(owner)
    }

    pub fn unpublished_binder(&self) -> Strong<dyn INativeSdkSandboxProcess> {
        self.binder.clone()
    }

    /// Native Service.onStartCommand contract. API 34 starts before binding and relies on
    /// START_NOT_STICKY so a crashed sandbox is never restarted with lost provider state.
    pub const fn on_start_command(&self) -> i32 {
        SDK_SANDBOX_START_MODE
    }

    /// Native Service.onBind contract. The ActivityThread/ActiveServices host must return this
    /// exact per-process endpoint; it must not publish a readiness proxy or a second authority.
    pub fn on_bind(&self) -> Strong<dyn INativeSdkSandboxProcess> {
        self.binder.clone()
    }

    pub fn runtime(&self) -> SdkSandboxProcessRuntime {
        self.runtime.clone()
    }
}

impl SdkSandboxProcessRuntime {
    fn new(loader: Arc<dyn NativeSdkProviderLoader>, application_main_handler: Handler) -> Self {
        Self {
            inner: Arc::new(ProcessInner {
                loader,
                shared_preferences_owner: Mutex::new(None),
                activity_surface_attachment: Mutex::new(ActivitySurfaceAttachment::Empty),
                main_executor: HandlerExecutor::new(&application_main_handler),
                state: Mutex::new(ProcessState::default()),
            }),
        }
    }

    pub fn into_binder(self) -> Strong<dyn INativeSdkSandboxProcess> {
        BnNativeSdkSandboxProcess::new_binder(
            NativeSdkSandboxProcessService { runtime: self },
            BinderFeatures::default(),
        )
    }

    pub fn is_initialized(&self) -> bool {
        lock_unpoisoned(&self.inner.state).initialized
    }

    pub fn loaded_sdk_names(&self) -> Vec<String> {
        lock_unpoisoned(&self.inner.state)
            .held
            .keys()
            .cloned()
            .collect()
    }

    pub fn attach_shared_preferences_owner(
        &self,
        owner: Arc<dyn SdkSandboxSharedPreferencesOwner>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.shared_preferences_owner);
        if slot.is_some() {
            return Err(
                "SDK Sandbox process D05 shared-preferences owner is already attached".to_owned(),
            );
        }
        *slot = Some(owner);
        Ok(())
    }

    pub fn attach_activity_surface_owner(
        &self,
        owner: Arc<dyn SdkSandboxProcessActivitySurfaceOwner>,
    ) -> Result<(), String> {
        {
            let mut slot = lock_unpoisoned(&self.inner.activity_surface_attachment);
            match *slot {
                ActivitySurfaceAttachment::Empty => {
                    *slot = ActivitySurfaceAttachment::Attaching;
                }
                ActivitySurfaceAttachment::Attaching | ActivitySurfaceAttachment::Attached => {
                    return Err(
                        "SDK Sandbox process D04 Activity/Surface owner is already attaching or attached"
                            .to_owned(),
                    );
                }
            }
        }
        if let Err(error) = owner.register_sdk_sandbox_process(self.clone()) {
            *lock_unpoisoned(&self.inner.activity_surface_attachment) =
                ActivitySurfaceAttachment::Empty;
            return Err(format!(
                "D04 SDK Sandbox process registration failed: {error}"
            ));
        }
        *lock_unpoisoned(&self.inner.activity_surface_attachment) =
            ActivitySurfaceAttachment::Attached;
        Ok(())
    }

    fn initialize(
        &self,
        sdk_to_service: Strong<dyn INativeSdkToServiceCallback>,
        customized_sdk_context_enabled: bool,
        callback: Strong<dyn INativeSdkSandboxProcessInitializationCallback>,
    ) {
        let shared_preferences = {
            let slot = lock_unpoisoned(&self.inner.shared_preferences_owner);
            let Some(owner) = slot.clone() else {
                send_initialization_failure(
                    &callback,
                    "SDK Sandbox process D05 shared-preferences owner is not attached",
                );
                return;
            };
            owner
        };
        {
            let mut state = lock_unpoisoned(&self.inner.state);
            if state.initialized {
                drop(state);
                let _ = callback.r#onInitializationComplete();
                return;
            }
            if state.initializing {
                state.initialization_callbacks.push(callback);
                return;
            }
            state.initializing = true;
            state.customized_sdk_context_enabled = customized_sdk_context_enabled;
            state.sdk_to_service = Some(sdk_to_service);
            state.initialization_callbacks.push(callback);
        }

        // AOSP clears this process-private D05 data before publishing initialized=true. A missing
        // or failed real D05 owner must not produce fake initialization readiness.
        let cleanup = catch_unwind(AssertUnwindSafe(|| {
            shared_preferences.clean_up_synced_shared_preferences_data()
        }))
        .unwrap_or_else(|_| Err("D05 shared-preferences cleanup panicked".to_owned()));
        let callbacks = {
            let mut state = lock_unpoisoned(&self.inner.state);
            state.initializing = false;
            if cleanup.is_ok() {
                state.initialized = true;
            } else {
                state.sdk_to_service = None;
            }
            std::mem::take(&mut state.initialization_callbacks)
        };
        match cleanup {
            Ok(()) => {
                for callback in callbacks {
                    let _ = callback.r#onInitializationComplete();
                }
            }
            Err(error) => {
                log::error!("SDK Sandbox shared-preferences cleanup failed: {error}");
                for callback in callbacks {
                    send_initialization_failure(&callback, &error);
                }
            }
        }
    }

    fn load_sdk(
        &self,
        wire_request: &NativeSdkLoadRequest,
        callback: Strong<dyn INativeLoadSdkInSandboxCallback>,
    ) {
        let request = ProviderLoadRequest::from(wire_request);
        if request.client_package_name.is_empty()
            || request.sdk_name.is_empty()
            || request.provider_package_name.is_empty()
            || request.provider_entrypoint.is_empty()
            || request.native_library_path.is_empty()
        {
            send_load_error(
                &callback,
                ProviderLoadError::internal("invalid SDK provider request"),
            );
            return;
        }

        let (sdk_to_service, customized) = {
            let mut state = lock_unpoisoned(&self.inner.state);
            if !state.initialized {
                drop(state);
                send_load_error(
                    &callback,
                    ProviderLoadError::instantiation("sandbox was not properly initialized"),
                );
                return;
            }
            if state.held.contains_key(&request.sdk_name)
                || state.pending.contains(&request.sdk_name)
            {
                drop(state);
                send_load_error(
                    &callback,
                    ProviderLoadError::new(
                        LOAD_SDK_ALREADY_LOADED,
                        format!("already loaded SDK {}", request.sdk_name),
                        Vec::new(),
                    ),
                );
                return;
            }
            let Some(sdk_to_service) = state.sdk_to_service.clone() else {
                drop(state);
                send_load_error(
                    &callback,
                    ProviderLoadError::instantiation("SDK controller is not initialized"),
                );
                return;
            };
            state.pending.insert(request.sdk_name.clone());
            (sdk_to_service, state.customized_sdk_context_enabled)
        };

        let context = NativeSdkContext {
            client_package_name: request.client_package_name.clone(),
            sdk_name: request.sdk_name.clone(),
            provider_package_name: request.provider_package_name.clone(),
            ce_data_dir: request.ce_data_dir.clone(),
            de_data_dir: request.de_data_dir.clone(),
            customized_sdk_context_enabled: customized,
            controller: SdkSandboxController::new(
                request.client_package_name.clone(),
                sdk_to_service,
            ),
        };

        // This is intentionally before the Handler post: class/native-library load, constructor
        // and context attachment belong to the sandbox Binder thread in AOSP.
        let provider = match catch_unwind(AssertUnwindSafe(|| {
            self.inner.loader.instantiate(&request, &context)
        })) {
            Ok(Ok(provider)) => provider,
            Ok(Err(error)) => {
                lock_unpoisoned(&self.inner.state)
                    .pending
                    .remove(&request.sdk_name);
                send_load_error(&callback, error);
                return;
            }
            Err(_) => {
                lock_unpoisoned(&self.inner.state)
                    .pending
                    .remove(&request.sdk_name);
                // SandboxedSdkHolder catches constructor/linker failures as sandbox failures;
                // do not let an SDK's construction panic take down an otherwise usable sandbox.
                send_load_error(
                    &callback,
                    ProviderLoadError::internal("SDK provider construction panicked"),
                );
                return;
            }
        };

        let inner = Arc::clone(&self.inner);
        let sdk_name = request.sdk_name.clone();
        let provider_package_name = request.provider_package_name.clone();
        let version_code = request.version_code;
        let parameters = request.parameters;
        let callback_for_task = callback.clone();
        let post_result = self.inner.main_executor.execute(move || {
            let mut provider = provider;
            match catch_unwind(AssertUnwindSafe(|| provider.on_load_sdk(&parameters))) {
                Ok(Ok(sdk_interface)) => {
                    let wire_sdk = NativeSandboxedSdk {
                        sdkInterface: Some(sdk_interface.clone()),
                        sdkName: sdk_name.clone(),
                        providerPackageName: provider_package_name,
                        versionCode: version_code,
                    };
                    {
                        let mut state = lock_unpoisoned(&inner.state);
                        state.pending.remove(&sdk_name);
                        // Publish before the callback exactly as SandboxedSdkHolder.onSuccess.
                        state.held.insert(
                            sdk_name,
                            HeldSdk {
                                provider,
                                _context: context,
                                _sdk_interface: sdk_interface,
                            },
                        );
                    }
                    let _ = callback_for_task.r#onLoadSdkSuccess(&wire_sdk);
                }
                Ok(Err(error)) => {
                    lock_unpoisoned(&inner.state).pending.remove(&sdk_name);
                    send_load_error(&callback_for_task, error);
                }
                Err(_) => {
                    lock_unpoisoned(&inner.state).pending.remove(&sdk_name);
                    // Java treats RuntimeException from SandboxedSdkProvider.onLoadSdk as a
                    // LoadSdkException constructed from the SDK error, i.e. code 102.
                    send_load_error(
                        &callback_for_task,
                        ProviderLoadError::sdk_defined(
                            "SDK provider panicked during onLoadSdk",
                            Vec::new(),
                        ),
                    );
                }
            }
        });
        if let Err(error) = post_result {
            lock_unpoisoned(&self.inner.state)
                .pending
                .remove(&request.sdk_name);
            send_load_error(
                &callback,
                ProviderLoadError::internal(format!(
                    "could not post provider load to main Looper: {error}"
                )),
            );
        }
    }

    fn unload_sdk(&self, sdk_name: &str, callback: Strong<dyn INativeUnloadSdkCallback>) {
        let held = lock_unpoisoned(&self.inner.state).held.remove(sdk_name);
        if let Some(mut held) = held {
            // Removal is visible immediately; beforeUnloadSdk itself runs later on main.
            let _ = self
                .inner
                .main_executor
                .execute(move || held.provider.before_unload_sdk());
        }
        // AOSP acknowledges after posting and does not wait for beforeUnloadSdk completion.
        let _ = callback.r#onUnloadSdk();
    }
}

struct NativeSdkSandboxProcessService {
    runtime: SdkSandboxProcessRuntime,
}

impl NativeSdkSandboxProcessService {
    fn enforce_system_server(&self) -> binder::Result<BinderTransactionContext> {
        let transaction = BinderTransactionContext::capture();
        if transaction.calling_uid() == SYSTEM_UID {
            Ok(transaction)
        } else {
            Err(Status::new_exception_str(
                ExceptionCode::SECURITY,
                Some(format!(
                    "only system_server may call SDK sandbox process; uid={} ",
                    transaction.calling_uid()
                )),
            ))
        }
    }
}

impl Interface for NativeSdkSandboxProcessService {}

impl INativeSdkSandboxProcess for NativeSdkSandboxProcessService {
    fn r#initialize(
        &self,
        sdk_to_service: &Strong<dyn INativeSdkToServiceCallback>,
        customized_sdk_context_enabled: bool,
        callback: &Strong<dyn INativeSdkSandboxProcessInitializationCallback>,
    ) -> binder::Result<()> {
        let _transaction = self.enforce_system_server()?;
        self.runtime.initialize(
            sdk_to_service.clone(),
            customized_sdk_context_enabled,
            callback.clone(),
        );
        Ok(())
    }

    fn r#loadSdk(
        &self,
        request: &NativeSdkLoadRequest,
        callback: &Strong<dyn INativeLoadSdkInSandboxCallback>,
    ) -> binder::Result<()> {
        let _transaction = self.enforce_system_server()?;
        self.runtime.load_sdk(request, callback.clone());
        Ok(())
    }

    fn r#unloadSdk(
        &self,
        sdk_name: &str,
        callback: &Strong<dyn INativeUnloadSdkCallback>,
    ) -> binder::Result<()> {
        let _transaction = self.enforce_system_server()?;
        self.runtime.unload_sdk(sdk_name, callback.clone());
        Ok(())
    }
}

fn send_load_error(
    callback: &Strong<dyn INativeLoadSdkInSandboxCallback>,
    error: ProviderLoadError,
) {
    let _ = callback.r#onLoadSdkError(&error.to_wire());
}

fn send_initialization_failure(
    callback: &Strong<dyn INativeSdkSandboxProcessInitializationCallback>,
    message: &str,
) {
    let _ = callback.r#onInitializationFailure(message);
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

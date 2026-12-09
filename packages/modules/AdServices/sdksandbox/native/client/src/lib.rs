// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Framework client for Android's SDK Sandbox owner.
//!
//! Java overloads, `Bundle` and `OutcomeReceiver` shapes are folded, while Binder object identity,
//! caller process token, Executor placement and persistent lifecycle callback behavior remain the
//! Android 14 contract.

#![allow(missing_docs)]
#![allow(non_snake_case)]

use binder::{BinderFeatures, ExceptionCode, Interface, SpIBinder, Status, StatusCode, Strong};
use native_async_task_executor::Executor;
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeLoadSdkCallback::{
    BnNativeLoadSdkCallback, INativeLoadSdkCallback,
};
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeSdkSandboxManager::INativeSdkSandboxManager;
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::INativeSdkSandboxProcessDeathCallback::{
    BnNativeSdkSandboxProcessDeathCallback, INativeSdkSandboxProcessDeathCallback,
};
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::NativeLoadSdkError::NativeLoadSdkError;
use native_sdk_sandbox_aidl::aidl::android::app::sdksandbox::nativeservice::NativeSandboxedSdk::NativeSandboxedSdk;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SDK_SANDBOX_SERVICE: &str = "sdk_sandbox";
pub const SDK_SANDBOX_STATE_ENABLED_PROCESS_ISOLATION: i32 = 2;
pub const LOAD_SDK_METHOD: &str = "LOAD_SDK";
pub const LOAD_SDK_INTERNAL_ERROR: i32 = 500;

#[derive(Clone)]
pub struct SdkSandboxClientContext {
    pub package_name: String,
    /// Exact U `Context.getProcessToken()` value used by AMS to kill only the loading process.
    pub application_process_token: SpIBinder,
}

#[derive(Clone)]
pub struct SandboxedSdk {
    pub sdk_interface: SpIBinder,
    pub sdk_name: String,
    pub provider_package_name: String,
    pub version_code: i64,
}

impl SandboxedSdk {
    fn from_wire(wire: &NativeSandboxedSdk) -> binder::Result<Self> {
        let sdk_interface = wire
            .sdkInterface
            .clone()
            .ok_or_else(|| illegal_state("SDK Sandbox returned a null SDK Binder"))?;
        Ok(Self {
            sdk_interface,
            sdk_name: wire.sdkName.clone(),
            provider_package_name: wire.providerPackageName.clone(),
            version_code: wire.versionCode,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoadSdkError {
    pub error_code: i32,
    pub message: String,
    pub extra_information: Vec<u8>,
}

impl From<&NativeLoadSdkError> for LoadSdkError {
    fn from(error: &NativeLoadSdkError) -> Self {
        Self {
            error_code: error.errorCode,
            message: error.message.clone(),
            extra_information: error.extraInformation.clone(),
        }
    }
}

pub trait LoadSdkOutcomeReceiver: Send + Sync + 'static {
    fn on_result(&self, sdk: SandboxedSdk);
    fn on_error(&self, error: LoadSdkError);
}

pub trait SdkSandboxProcessDeathCallback: Send + Sync + 'static {
    fn on_sdk_sandbox_died(&self);
}

impl<F> SdkSandboxProcessDeathCallback for F
where
    F: Fn() + Send + Sync + 'static,
{
    fn on_sdk_sandbox_died(&self) {
        self()
    }
}

struct LoadSdkCallbackDelegate {
    service: Strong<dyn INativeSdkSandboxManager>,
    executor: Arc<dyn Executor>,
    receiver: Arc<dyn LoadSdkOutcomeReceiver>,
}

impl LoadSdkCallbackDelegate {
    fn log_latency(&self, time_system_server_called_app: i64) {
        let latency = wall_time_millis().saturating_sub(time_system_server_called_app) as i32;
        let _ = self
            .service
            .r#logLatencyFromSystemServerToApp(LOAD_SDK_METHOD, latency);
    }
}

impl Interface for LoadSdkCallbackDelegate {}

impl INativeLoadSdkCallback for LoadSdkCallbackDelegate {
    fn r#onLoadSdkSuccess(
        &self,
        sdk: &NativeSandboxedSdk,
        time_system_server_called_app: i64,
    ) -> binder::Result<()> {
        self.log_latency(time_system_server_called_app);
        let sdk = match SandboxedSdk::from_wire(sdk) {
            Ok(sdk) => sdk,
            Err(status) => {
                let receiver = Arc::clone(&self.receiver);
                self.executor
                    .execute(Box::new(move || {
                        receiver.on_error(LoadSdkError {
                            error_code: LOAD_SDK_INTERNAL_ERROR,
                            message: format!("invalid SDK Sandbox response: {status:?}"),
                            extra_information: Vec::new(),
                        });
                    }))
                    .map_err(executor_status)?;
                return Ok(());
            }
        };
        let receiver = Arc::clone(&self.receiver);
        self.executor
            .execute(Box::new(move || receiver.on_result(sdk)))
            .map_err(executor_status)
    }

    fn r#onLoadSdkFailure(
        &self,
        error: &NativeLoadSdkError,
        time_system_server_called_app: i64,
    ) -> binder::Result<()> {
        self.log_latency(time_system_server_called_app);
        let error = LoadSdkError::from(error);
        let receiver = Arc::clone(&self.receiver);
        self.executor
            .execute(Box::new(move || receiver.on_error(error)))
            .map_err(executor_status)
    }
}

struct ProcessDeathCallbackDelegate {
    executor: Arc<dyn Executor>,
    callback: Arc<dyn SdkSandboxProcessDeathCallback>,
}

impl Interface for ProcessDeathCallbackDelegate {}

impl INativeSdkSandboxProcessDeathCallback for ProcessDeathCallbackDelegate {
    fn r#onSdkSandboxDied(&self) -> binder::Result<()> {
        let callback = Arc::clone(&self.callback);
        self.executor
            .execute(Box::new(move || callback.on_sdk_sandbox_died()))
            .map_err(executor_status)
    }
}

struct LifecycleRegistration {
    callback: Arc<dyn SdkSandboxProcessDeathCallback>,
    delegate: Strong<dyn INativeSdkSandboxProcessDeathCallback>,
}

struct ClientInner {
    service: Strong<dyn INativeSdkSandboxManager>,
    context: SdkSandboxClientContext,
    lifecycle_callbacks: Mutex<Vec<LifecycleRegistration>>,
}

/// Cloneable Native facade corresponding to one Context/process instance.
#[derive(Clone)]
pub struct NativeSdkSandboxClient {
    inner: Arc<ClientInner>,
}

impl NativeSdkSandboxClient {
    pub fn get_sdk_sandbox_state() -> i32 {
        SDK_SANDBOX_STATE_ENABLED_PROCESS_ISOLATION
    }

    pub fn connect(context: SdkSandboxClientContext) -> Result<Self, StatusCode> {
        let service = binder::get_interface(SDK_SANDBOX_SERVICE)?;
        Ok(Self::from_service(service, context))
    }

    pub fn from_service(
        service: Strong<dyn INativeSdkSandboxManager>,
        context: SdkSandboxClientContext,
    ) -> Self {
        Self {
            inner: Arc::new(ClientInner {
                service,
                context,
                lifecycle_callbacks: Mutex::new(Vec::new()),
            }),
        }
    }

    pub fn load_sdk(
        &self,
        sdk_name: &str,
        parameters: &[u8],
        executor: Arc<dyn Executor>,
        receiver: Arc<dyn LoadSdkOutcomeReceiver>,
    ) -> binder::Result<()> {
        let callback = BnNativeLoadSdkCallback::new_binder(
            LoadSdkCallbackDelegate {
                service: self.inner.service.clone(),
                executor,
                receiver,
            },
            BinderFeatures::default(),
        );
        self.inner.service.r#loadSdk(
            &self.inner.context.package_name,
            &self.inner.context.application_process_token,
            sdk_name,
            wall_time_millis(),
            parameters,
            &callback,
        )
    }

    pub fn unload_sdk(&self, sdk_name: &str) -> binder::Result<()> {
        self.inner.service.r#unloadSdk(
            &self.inner.context.package_name,
            sdk_name,
            wall_time_millis(),
        )
    }

    pub fn sandboxed_sdks(&self) -> binder::Result<Vec<SandboxedSdk>> {
        self.inner
            .service
            .r#getSandboxedSdks(&self.inner.context.package_name, wall_time_millis())?
            .iter()
            .map(SandboxedSdk::from_wire)
            .collect()
    }

    pub fn stop_sdk_sandbox(&self) -> binder::Result<()> {
        self.inner
            .service
            .r#stopSdkSandbox(&self.inner.context.package_name)
    }

    /// Adds a persistent registration. Multiple registrations of the same callback are retained.
    pub fn add_process_death_callback(
        &self,
        executor: Arc<dyn Executor>,
        callback: Arc<dyn SdkSandboxProcessDeathCallback>,
    ) -> binder::Result<()> {
        let delegate = BnNativeSdkSandboxProcessDeathCallback::new_binder(
            ProcessDeathCallbackDelegate {
                executor,
                callback: Arc::clone(&callback),
            },
            BinderFeatures::default(),
        );
        // AOSP holds mLifecycleCallbacks across both the service registration and publication of
        // the local proxy. Besides protecting the Vec, this gives concurrent add/remove calls on
        // one manager instance the same ordering as their Binder calls.
        let mut callbacks = lock_unpoisoned(&self.inner.lifecycle_callbacks);
        self.inner.service.r#addSdkSandboxProcessDeathCallback(
            &self.inner.context.package_name,
            wall_time_millis(),
            &delegate,
        )?;
        callbacks.push(LifecycleRegistration { callback, delegate });
        Ok(())
    }

    /// Removes every registration whose callback has the same object identity, matching AOSP.
    pub fn remove_process_death_callback(
        &self,
        callback: &Arc<dyn SdkSandboxProcessDeathCallback>,
    ) -> binder::Result<()> {
        // Keep the client list locked across each synchronous unregister, matching the Java
        // facade. On Binder failure the current proxy remains locally registered; proxies already
        // removed earlier in the reverse walk stay removed, also matching AOSP.
        let mut callbacks = lock_unpoisoned(&self.inner.lifecycle_callbacks);
        let mut index = callbacks.len();
        while index > 0 {
            index -= 1;
            if !same_callback(&callbacks[index].callback, callback) {
                continue;
            }
            self.inner.service.r#removeSdkSandboxProcessDeathCallback(
                &self.inner.context.package_name,
                wall_time_millis(),
                &callbacks[index].delegate,
            )?;
            callbacks.remove(index);
        }
        Ok(())
    }
}

fn same_callback(
    first: &Arc<dyn SdkSandboxProcessDeathCallback>,
    second: &Arc<dyn SdkSandboxProcessDeathCallback>,
) -> bool {
    let first_data = Arc::as_ptr(first) as *const ();
    let second_data = Arc::as_ptr(second) as *const ();
    std::ptr::eq(first_data, second_data)
}

fn wall_time_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn executor_status(error: native_async_task_executor::ExecutorError) -> Status {
    illegal_state(&error.to_string())
}

fn illegal_state(message: &str) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.to_owned()))
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

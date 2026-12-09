// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ExplicitHealthCheckServiceImpl and its reached NetworkChecker construction/state.
use native_application_client::Application;
use native_explicit_health_check_client::{abi::*, ExplicitHealthCheckService as FrameworkService};
use native_handler_runtime::CallbackFailure;
use native_service_context_client::ServiceContext;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, Weak},
};

pub(crate) struct ExplicitHealthCheckService {
    core: Arc<Core>,
    framework: FrameworkService,
}
struct Core {
    application: Application,
    user_id: i32,
    base_context: Mutex<Option<ServiceContext>>,
    // initHealthCheckers can construct at most the unique NetworkStack checker. The original
    // ConcurrentHashMap's multi-checker traversal is therefore not introduced on this path.
    checkers: Mutex<Vec<NetworkChecker>>,
}
struct NetworkChecker {
    _service: Weak<Core>,
    package_name: String,
    pending: Mutex<bool>,
}
fn gap(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        message,
    ))
}
fn null_dereference_failure() -> CallbackFailure {
    native_throwable_sdk::null_pointer_failure()
}
fn framework_failure(status: binder::Status) -> CallbackFailure {
    match native_binder_failure_sdk::into_uncaught_exception(status) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(status) => CallbackFailure::new(status),
    }
}
impl ExplicitHealthCheckService {
    pub(crate) fn new(application: Application, user_id: i32) -> Result<Self, CallbackFailure> {
        let core = Arc::new(Core {
            application,
            user_id,
            base_context: Mutex::new(None),
            checkers: Mutex::new(Vec::new()),
        });
        let callbacks = callbacks(Arc::as_ptr(&core).cast());
        let framework = unsafe { FrameworkService::new(&callbacks) }?;
        Ok(Self { core, framework })
    }
    pub(crate) fn on_create(&mut self, context: ServiceContext) -> Result<(), CallbackFailure> {
        // Service's inherited super.onCreate is empty. Query follows that hook, not construction.
        *self
            .core
            .base_context
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(context.clone());
        let manager = context
            .package_manager()
            .map_err(framework_failure)?
            .ok_or_else(null_dereference_failure)?;
        let candidates = manager
            .network_stack_services()
            .map_err(framework_failure)?;
        let mut selected: Option<(String, String)> = None;
        for candidate in candidates {
            if !candidate.system {
                continue;
            }
            if selected.is_some() {
                // Preserve this throwing boundary, not a not-found or first-match fallback.
                return Err(gap("ExplicitHealthCheckServiceImpl multiple system NetworkStack services: original IllegalStateException producer unfinished"));
            }
            selected = Some((candidate.package_name, candidate.class_name));
        }
        if let Some((package_name, _)) = selected {
            let mut checkers = self.core.checkers.lock().unwrap_or_else(|e| e.into_inner());
            let checker = NetworkChecker {
                _service: Arc::downgrade(&self.core),
                package_name: package_name.clone(),
                pending: Mutex::new(false),
            };
            if let Some(existing) = checkers
                .iter_mut()
                .find(|entry| entry.package_name == package_name)
            {
                *existing = checker;
            } else {
                checkers.push(checker);
            }
        } else {
            native_log_output::info(
                native_log_output::MAIN,
                "ExplicitHealthCheckServiceImpl",
                "Network stack module not found",
            );
        }
        Ok(())
    }
    pub(crate) fn on_bind(&self, source: &native_application_abi::SourceBinding)
        -> Result<binder::SpIBinder, CallbackFailure> {
        self.framework.on_bind(source)
    }
    pub(crate) fn on_destroy(&mut self) {}
}
impl Core {
    fn act(&self, package: Option<&str>, request: bool) -> Result<(), CallbackFailure> {
        let package = package.ok_or_else(null_dereference_failure)?;
        let checkers = self.checkers.lock().unwrap_or_else(|e| e.into_inner());
        let Some(checker) = checkers.iter().find(|checker| checker.package_name == package) else {
            native_log_output::warning(native_log_output::MAIN, "ExplicitHealthCheckServiceImpl",
                &format!("Ignoring {} for explicit health check for unsupported package {package}", if request { "request" } else { "request to cancel" }));
            return Ok(());
        };
        let pending = *checker.pending.lock().unwrap_or_else(|e| e.into_inner());
        if request && pending || !request && !pending {
            return Ok(());
        }
        // Current empty restored policy only reads supported/requested then unbinds. A real
        // NetworkChecker request must join the ConnectivityManager owner before mutating state.
        Err(gap(if request {
            "NetworkChecker.request: original ConnectivityManager registerNetworkCallback path unfinished"
        } else {
            "NetworkChecker.cancel: original ConnectivityManager unregisterNetworkCallback path unfinished"
        }))
    }
}
fn callbacks(data: *const c_void) -> ServiceCallbacks {
    unsafe extern "C" fn retain(data: *const c_void) {
        Arc::increment_strong_count(data.cast::<Core>());
    }
    unsafe extern "C" fn release(data: *const c_void) {
        drop(Arc::from_raw(data.cast::<Core>()));
    }
    unsafe fn name<'a>(view: StringView) -> Option<&'a str> {
        if view.data.is_null() {
            None
        } else {
            Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(
                view.data,
                view.length,
            )))
        }
    }
    unsafe extern "C" fn request(data: *const c_void, package: StringView) -> *mut c_void {
        (*data.cast::<Core>())
            .act(name(package), true)
            .err()
            .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
    }
    unsafe extern "C" fn cancel(data: *const c_void, package: StringView) -> *mut c_void {
        (*data.cast::<Core>())
            .act(name(package), false)
            .err()
            .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
    }
    unsafe extern "C" fn supported(
        data: *const c_void,
        receive: SupportedResult,
        output: *mut c_void,
    ) -> *mut c_void {
        let core = &*data.cast::<Core>();
        let config = native_device_config_read::ApplicationDeviceConfig::new(
            core.application.clone(),
            core.user_id,
        );
        let timeout =
            match config.get_long("rollback", "watchdog_request_timeout_millis", 86_400_000) {
                Ok(timeout) => {
                    if timeout <= 0 {
                        86_400_000
                    } else {
                        timeout
                    }
                }
                Err(error) => return error.into_callback_failure().into_owned_handle(),
            };
        let checkers = core.checkers.lock().unwrap_or_else(|e| e.into_inner());
        let values: Vec<_> = checkers
            .iter()
            .map(|checker| PackageConfigView {
                package_name: StringView {
                    data: checker.package_name.as_ptr(),
                    length: checker.package_name.len(),
                },
                timeout_millis: timeout,
            })
            .collect();
        receive(output, values.as_ptr(), values.len());
        std::ptr::null_mut()
    }
    unsafe extern "C" fn requested(
        data: *const c_void,
        receive: RequestedResult,
        output: *mut c_void,
    ) -> *mut c_void {
        let core = &*data.cast::<Core>();
        let checkers = core.checkers.lock().unwrap_or_else(|e| e.into_inner());
        let values: Vec<_> = checkers
            .iter()
            .filter(|checker| *checker.pending.lock().unwrap_or_else(|e| e.into_inner()))
            .map(|checker| StringView {
                data: checker.package_name.as_ptr(),
                length: checker.package_name.len(),
            })
            .collect();
        receive(output, values.as_ptr(), values.len());
        std::ptr::null_mut()
    }
    ServiceCallbacks {
        data,
        retain,
        release,
        request,
        cancel,
        supported,
        requested,
    }
}

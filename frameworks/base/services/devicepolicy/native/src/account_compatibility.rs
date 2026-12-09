// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DevicePolicyManagerService's cached incompatible-account scan.
//!
//! API 34 owns one `ThreadPoolExecutor(1, 1, 0, LinkedBlockingQueue)` for this scan. Account and
//! User provide live facts, but neither owns the queue, the sampled result, or the provisioning
//! decision. Results return through AsyncTask's process-main Handler before replacing DPMS's
//! volatile immutable map.

#[cfg(native_services_image)]
use native_framework::native_async_task_executor;
use native_async_task_executor::{BackgroundWork, BackgroundCompletion, BackgroundValue,
    BackgroundException, BackgroundFailure, ExceptionPrintResult, ExceptionPrintTarget, ExceptionFormatCode};
#[cfg(native_services_image)]
use native_framework::native_thread_pool_executor::{ExecuteError, RustThreadPool as FixedThreadPool};
#[cfg(not(native_services_image))]
use native_thread_pool_executor_client::{ExecuteError, FixedThreadPool, Task};
use crate::native_device_policy_state::DevicePolicyError;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::ffi::c_void;

const FEATURE_ALLOW: &str = "android.account.DEVICE_OR_PROFILE_OWNER_ALLOWED";
const FEATURE_DISALLOW: &str = "android.account.DEVICE_OR_PROFILE_OWNER_DISALLOWED";

/// Account identity passed across the process-local Account-to-DevicePolicy owner boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyAccount {
    pub name: String,
    pub account_type: String,
}

/// Live owner facts consumed by DPMS's scan. Implementations must not cache or copy authority.
pub trait DevicePolicyAccountCompatibilitySource: Send + Sync {
    /// Mirrors `UserManagerInternal.getUsers(excludeDying=true)` in owner order.
    fn user_ids_excluding_dying(&self) -> Vec<i32>;
    /// Mirrors the system AccountManager query in the named user.
    fn accounts(&self, user_id: i32) -> binder::Result<Vec<DevicePolicyAccount>>;
    /// Mirrors one blocking `AccountManager.hasFeatures(...).getResult()` call.
    fn has_features(
        &self,
        user_id: i32,
        account: &DevicePolicyAccount,
        features: &[&str],
    ) -> Result<bool, DevicePolicyError>;
}

/// Narrow runtime endpoint used by DPMS's registered Account receiver.
pub trait DevicePolicyAccountCompatibilityAdapter: Send + Sync {
    fn calculate_has_incompatible_accounts(&self) -> Result<(), AccountScanSubmissionError>;
}

/// Retain the original executor error until the receiver's exception boundary. Do not turn
/// Thread construction/start errors into a new DevicePolicy exception or drop their payloads.
#[derive(Debug)]
pub enum AccountScanSubmissionError {
    Environment(DevicePolicyError),
    Executor(ExecuteError),
}
impl std::fmt::Display for AccountScanSubmissionError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Environment(error) => std::fmt::Display::fmt(error, formatter),
            Self::Executor(error) => std::fmt::Display::fmt(error, formatter),
        }
    }
}
impl AccountScanSubmissionError {
    /// Keep actual Thread construction/start errors across the receiver boundary.
    /// The unbounded fixed pool's still-unpaired AbortPolicy remains a native error,
    /// never a fabricated RejectedExecutionException or a formatted original Throwable.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::Executor(error) if !error.is_rejected() => {
                // FixedThreadPool.execute returns Err only for Rejected or Thrown;
                // Accepted is returned as Ok and can never construct this value.
                let original = error.into_uncaught().expect("original thrown executor outcome");
                unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) }
            }
            Self::Environment(error) => native_handler_runtime::CallbackFailure::new(error),
            Self::Executor(error) => {
                // This remaining outcome is Rejected, which owns no Throwable/payload.
                // Its original AbortPolicy exception text is still explicitly unpaired.
                drop(error);
                native_handler_runtime::CallbackFailure::new(AccountScanRejected)
            }
        }
    }
}

#[derive(Debug)]
struct AccountScanRejected;
impl std::fmt::Display for AccountScanRejected {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("ThreadPoolExecutor rejected task; original AbortPolicy exception is not paired")
    }
}
impl std::error::Error for AccountScanRejected {}

/// Typed availability of the DPMS-owned scan runtime.
#[derive(Clone)]
pub enum DevicePolicyAccountCompatibilityBinding {
    Available(Arc<dyn DevicePolicyAccountCompatibilityAdapter>),
    UnavailableUntilAccountCompatibilityRuntime,
}

impl DevicePolicyAccountCompatibilityAdapter for DevicePolicyAccountCompatibilityBinding {
    fn calculate_has_incompatible_accounts(&self) -> Result<(), AccountScanSubmissionError> {
        match self {
            Self::Available(runtime) => runtime.calculate_has_incompatible_accounts(),
            Self::UnavailableUntilAccountCompatibilityRuntime => {
                Err(AccountScanSubmissionError::Environment(DevicePolicyError::Environment(
                    "DevicePolicy incompatible-account scan requires its owner-local executor"
                        .to_owned(),
                )))
            }
        }
    }
}

type Results = Arc<Mutex<Option<Arc<BTreeMap<i32, bool>>>>>;
struct RuntimeInner {
    source: Arc<dyn DevicePolicyAccountCompatibilitySource>,
    results: Results,
    executor: FixedThreadPool,
}

impl RuntimeInner {
    fn enqueue(&self) -> Result<(), AccountScanSubmissionError> {
        // The source guard is a separate observation, not an atomic admission limit.
        // The original firstTask is not an element of ThreadPoolExecutor's shared LBQ.
        if self.executor.queue_size() > 1 {
            return Ok(());
        }
        let body = Box::new(ScanBody {
            source: Arc::clone(&self.source), results: Arc::clone(&self.results),
        });
        // Framework owns construction, priority/finally, FutureTask and main Handler dispatch.
        // DPMS supplies only its actual subclass body and onPostExecute callback.
        let work = BackgroundWork {
            context: Box::into_raw(body).cast(), background: scan, post: completed, release: release_scan,
            source: std::ptr::null(), // Resident SS subclass; no APP image reference.
        };
        #[cfg(native_services_image)]
        let task = unsafe { native_async_task_executor::prepare_runnable(work) };
        #[cfg(not(native_services_image))]
        let task = unsafe { native_async_task_executor::task_for_executor(work).map(|run| Task::new(run)) };
        let task = task.ok_or_else(|| {
            AccountScanSubmissionError::Environment(DevicePolicyError::Environment(
                "AsyncTask construction requires the original process main Looper".to_owned()))
        })?;
        #[cfg(native_services_image)]
        let result = self.executor.execute_runnable(&task);
        #[cfg(not(native_services_image))]
        let result = self.executor.execute(&task);
        result.map_err(AccountScanSubmissionError::Executor)
    }
}

/// The single DPMS-owned executor and sampled result map.
pub struct NativeDevicePolicyAccountCompatibilityRuntime {
    inner: Arc<RuntimeInner>,
}

impl NativeDevicePolicyAccountCompatibilityRuntime {
    /// # Safety
    /// Called at DPMS construction on the attached system-server Thread after original
    /// current Thread/group initialization. The factory captures that construction context.
    pub unsafe fn new(
        source: Arc<dyn DevicePolicyAccountCompatibilitySource>,
    ) -> Self {
        let results = Arc::new(Mutex::new(None));
        // The factory is captured now; the worker starts on first admission.
        #[cfg(native_services_image)]
        let executor = FixedThreadPool::lbq_with_default_factory(1, 1, 0)
            .expect("DPMS fixed core size is positive");
        #[cfg(not(native_services_image))]
        let executor = FixedThreadPool::new(1).expect("DPMS fixed core size is positive");
        Self {
            inner: Arc::new(RuntimeInner {
                source,
                results,
                executor,
            }),
        }
    }

    /// Before the first main-thread completion, API 34 assumes the worst.
    pub fn has_incompatible_accounts_on_any_user(&self) -> bool {
        lock(&self.inner.results)
            .as_ref()
            .map(|results| results.values().any(|incompatible| *incompatible))
            .unwrap_or(true)
    }

    /// A completed map defaults a subsequently absent user to compatible; pre-completion fails
    /// closed, matching `mHasIncompatibleAccounts == null ? true : getOrDefault(..., false)`.
    pub fn has_incompatible_accounts(&self, user_id: i32) -> bool {
        lock(&self.inner.results)
            .as_ref()
            .map(|results| results.get(&user_id).copied().unwrap_or(false))
            .unwrap_or(true)
    }

}

impl DevicePolicyAccountCompatibilityAdapter for NativeDevicePolicyAccountCompatibilityRuntime {
    fn calculate_has_incompatible_accounts(&self) -> Result<(), AccountScanSubmissionError> {
        self.inner.enqueue()
    }
}

struct ScanBody {
    source: Arc<dyn DevicePolicyAccountCompatibilitySource>,
    results: Results,
}

unsafe extern "C" fn release_scan(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<ScanBody>()));
}

unsafe extern "C" fn retain_map(context: *mut c_void) {
    Arc::increment_strong_count(context.cast::<BTreeMap<i32, bool>>());
}
unsafe extern "C" fn release_map(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<BTreeMap<i32, bool>>()));
}
unsafe extern "C" fn completed(context: *mut c_void, result: *const BackgroundValue) -> BackgroundException {
    let body = &*context.cast::<ScanBody>();
    let map = (*result).as_ptr().cast::<BTreeMap<i32, bool>>();
    Arc::increment_strong_count(map);
    // Collections.unmodifiableMap retains this same result, not a second copied map.
    *lock(&body.results) = Some(Arc::from_raw(map));
    log::info!("Finished calculating hasIncompatibleAccountsTask");
    BackgroundException::success()
}
unsafe extern "C" fn retain_error(context: *mut c_void) {
    Arc::increment_strong_count(context.cast::<binder::Status>());
}
unsafe extern "C" fn release_error(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<binder::Status>()));
}
unsafe extern "C" fn describe_error(context: *const c_void, sink: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let message = (*context.cast::<binder::Status>()).exception_message();
    emit(sink, message.as_ptr(), message.len());
}
unsafe extern "C" fn print_error(_: *const c_void, _: *const ExceptionPrintTarget) -> ExceptionPrintResult {
    // The existing Binder return carrier has no original Throwable backtrace capability.
    // Preserve that typed object; do not invent a class or capture later on this worker.
    ExceptionPrintResult::FormatCode(ExceptionFormatCode::UnsupportedReadout)
}
unsafe extern "C" fn scan(context: *mut c_void) -> BackgroundCompletion {
    let body = &*context.cast::<ScanBody>();
    match scan_accounts(body.source.as_ref()) {
        Ok(map) => BackgroundCompletion::normal(BackgroundValue::from_owned(
            Arc::into_raw(Arc::new(map)).cast_mut().cast(), retain_map, release_map)),
        Err(error) => {
            if let Some(thrown) = error.local_exception().filter(|value| !value.readout().is_null()) {
                // The paired Framework producers supply this original Throwable C ABI.
                // Transfer a retained local reference, never reconstruct from a Status code.
                let (payload, readout, retain, release) = thrown.clone().into_raw_parts();
                let readout = &*readout.cast::<native_throwable_print_abi::LocalExceptionReadout>();
                return BackgroundCompletion::exceptional(BackgroundException {
                    error: BackgroundFailure { payload, destroy: Some(release),
                        describe: readout.describe },
                    thread_death: readout.thread_death,
                    print_stack: readout.print_stack,
                    readout: native_throwable_print_abi::BorrowedException {
                        context: payload, operations: *readout },
                }, retain);
            }
            BackgroundCompletion::exceptional(BackgroundException {
            error: BackgroundFailure { payload: Arc::into_raw(Arc::new(error)).cast_mut().cast(),
                destroy: Some(release_error), describe: Some(describe_error) },
            thread_death: false, print_stack: Some(print_error),
            readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
            }, retain_error)
        },
    }
}
fn scan_accounts(
    source: &dyn DevicePolicyAccountCompatibilitySource,
) -> binder::Result<BTreeMap<i32, bool>> {
    let mut results = BTreeMap::new();
    for user_id in source.user_ids_excluding_dying() {
        let mut incompatible = false;
        for account in source.accounts(user_id)? {
            let explicitly_disallowed = source
                .has_features(user_id, &account, &[FEATURE_DISALLOW])
                .unwrap_or(false);
            if explicitly_disallowed {
                incompatible = true;
                break;
            }
            let explicitly_allowed = source
                .has_features(user_id, &account, &[FEATURE_ALLOW])
                .unwrap_or(false);
            if !explicitly_allowed {
                incompatible = true;
                break;
            }
        }
        results.insert(user_id, incompatible);
    }
    Ok(results)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

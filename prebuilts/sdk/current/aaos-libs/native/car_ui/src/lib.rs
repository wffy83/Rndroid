// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Bind-time Car UI owners from the API-34 `car-ui-lib.aar` merged into an APP.
//! `CarUiInstaller` constructs an original Thread before registering on Application; plugin
//! discovery remains in that thread and reads the Context's live PackageManager. Its activity UI
//! callback is not part of the startup path and fails explicitly if invoked before its UI closure.

use native_application_client::{ActivityEvent, ActivityLifecycleCallbacks, ActivityLifecycleObserver, Application, Reference};
use native_thread_client::{Failure, Run, Thread, UncaughtFailure};
use native_throwable_print_abi::{BorrowedException, CallResult, FormatCode, PrintStreamOrWriter};
use once_cell::sync::Lazy;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

const PLUGIN_TAG: &str = "carui";
const MATCH_ALL_AND_DISABLED_COMPONENTS: i64 = 0x0002_0200;

static REGISTERED: Lazy<Mutex<Vec<Application>>> = Lazy::new(|| Mutex::new(Vec::new()));
static PLUGIN: Lazy<Mutex<Option<PluginFactory>>> = Lazy::new(|| Mutex::new(None));

enum PluginFactory { Stub }
struct PluginRun { application: Application, authority_resource: u32 }

/// ContentProvider.onCreate: context has already been attached and its Application exists.
/// The original null/non-Application branch returns false and logs; this typed entry is only
/// called after the APP image has proved its actual Application reference.
pub fn installer_on_create(application: &Application, authority_resource: u32) -> Result<bool, String> {
    let run = Box::into_raw(Box::new(PluginRun {
        application: application.clone(), authority_resource,
    }));
    let thread = match unsafe { Thread::create_unnamed(Some(Run {
        context: run.cast(), invoke: plugin_run, release: release_plugin_run,
    })) } {
        Ok(thread) => thread,
        Err(error) => {
            unsafe { drop(Box::from_raw(run)); }
            return Err(format!("CarUiInstaller Thread construction failed: {error:?}"));
        }
    };
    let started = unsafe { thread.start() };
    if started.code != 0 {
        return Err(format!("CarUiInstaller Thread.start failed: code={} errno={}",
            started.code, started.native_error));
    }
    register(application);
    Ok(true)
}

fn register(application: &Application) {
    // HashSet<Application>.add is synchronized and keeps a strong Application reference.
    // Application.registerActivityLifecycleCallbacks is outside that monitor.
    {
        let mut registered = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
        if registered.iter().any(|app| app.is_same_instance(application)) { return; }
        registered.push(application.clone());
    }
    application.register_activity_lifecycle_callbacks(ActivityLifecycleCallbacks::new(Arc::new(CarUiLifecycle)));
}

struct CarUiLifecycle;
impl ActivityLifecycleObserver for CarUiLifecycle {
    fn on_activity_event(&self, event: ActivityEvent, _: &Reference, _: Option<&mut Reference>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        Err(native_handler_runtime::CallbackFailure::new(std::io::Error::other(format!(
            "CarUiInstaller activity {:?} requires unmigrated Car UI activity/insets owner", event))))
    }
}

unsafe extern "C" fn release_plugin_run(data: *mut c_void) {
    drop(Box::from_raw(data.cast::<PluginRun>()));
}
unsafe extern "C" fn plugin_run(data: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let run = &*data.cast::<PluginRun>();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        load_plugin(&run.application, run.authority_resource)
    }));
    match result {
        Ok(Ok(())) => UncaughtFailure::success(),
        Ok(Err(error)) => uncaught(error),
        Err(_) => uncaught("Car UI plugin discovery panicked".to_owned()),
    }
}

fn load_plugin(application: &Application, authority_resource: u32) -> Result<(), String> {
    let mut instance = PLUGIN.lock().unwrap_or_else(|e| e.into_inner());
    if instance.is_some() { return Ok(()); }
    let authority = application.string(authority_resource).map_err(|error| error.message)?;
    let provider = application.resolve_content_provider(&authority,
        MATCH_ALL_AND_DISABLED_COMPONENTS)?;
    let Some(provider) = provider else {
        native_log_output::info(native_log_output::MAIN, PLUGIN_TAG, "CarUi plugin is disabled");
        *instance = Some(PluginFactory::Stub);
        return Ok(());
    };
    let state = application.component_enabled_setting(&provider.package, &provider.class)?;
    let enabled = if state == 0 { provider.enabled } else { state == 1 };
    if !enabled {
        native_log_output::info(native_log_output::MAIN, PLUGIN_TAG, "CarUi plugin is disabled");
        *instance = Some(PluginFactory::Stub);
        return Ok(());
    }
    Err(format!("Car UI plugin {:?} is enabled but its PackageInfo/context loading path is not migrated",
        provider.package))
}

fn uncaught(error: String) -> UncaughtFailure {
    UncaughtFailure {
        error: Failure { payload: Box::into_raw(Box::new(error)).cast(),
            destroy: Some(destroy_error), describe: Some(describe_error) },
        thread_death: false, print_stack: Some(incomplete_print),
        readout: BorrowedException::UNAVAILABLE,
    }
}
unsafe extern "C" fn destroy_error(data: *mut c_void) { drop(Box::from_raw(data.cast::<String>())); }
unsafe extern "C" fn describe_error(data: *const c_void, output: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let error = &*data.cast::<String>();
    emit(output, error.as_ptr(), error.len());
}
unsafe extern "C" fn incomplete_print(_: *const c_void, _: *const PrintStreamOrWriter) -> CallResult {
    CallResult::FormatCode(FormatCode::UnsupportedReadout)
}

/// SearchResultsProvider's constructor/onCreate do not read the APP or perform IPC.
/// Its ContentValues/MatrixCursor/notifyChange request path is a separate reached-consumer gate.
pub fn search_results_on_create() -> bool { true }

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared Framework application-process construction boundary.
//!
//! Native Zygote specializes Linux UID/GID, mount, scheduler, capability and SELinux state before
//! entering this host in-place through its internal C entry. This runtime validates the launch
//! identity, exposes one explicit process-composition boundary before starting the existing
//! platform Binder pool, attaches ActivityThread with the exact start sequence, and enters the
//! process' one unquittable main Looper. ActivityThread retains component-image loading authority.
//! Bind-time and violation-time dependencies are checked by their actual consumers, not an
//! unconditional pre-Binder diagnostic gate. This construction path still needs device validation.

#![allow(missing_docs)]

use native_framework::native_activity_thread_runtime::{
    ExpectedProcessIdentity, NativeActivityThread, NativeActivityThreadRuntimeInitializer,
    NativeAppProcessContentProviderRuntimeDependencies, NativeApplicationContext,
    NativeBackupAgentRuntimeDependencies, NativeContentProviderStartupPolicy,
    LocalContextAppDataEffects,
};
use native_framework::native_binder_process::BinderProcess;
use native_framework::native_strictmode_activitythread_adapter::{
    NativeStrictModeActivityThreadInitializer, NativeStrictModeContentProviderStartupPolicy,
    NativeStrictModeSystemBuildPropertySource,
};
use native_framework::native_strictmode_runtime::{
    NativeStrictMode,
    NativeStrictModeActivityManagerPenaltySink,
};
use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;

const AID_SYSTEM: u32 = 1_000;
const AID_USER_OFFSET: u32 = 100_000;
const PROCESS_FLAG_PERSISTENT: u32 = 1 << 0;
const PROCESS_FLAG_ISOLATED: u32 = 1 << 1;
const PROCESS_FLAG_SDK_SANDBOX: u32 = 1 << 2;
const KNOWN_PROCESS_FLAGS: u32 =
    PROCESS_FLAG_PERSISTENT | PROCESS_FLAG_ISOLATED | PROCESS_FLAG_SDK_SANDBOX;
const SIGKILL: i32 = 9;

extern "C" {
    fn getresuid(real: *mut u32, effective: *mut u32, saved: *mut u32) -> i32;
    fn getresgid(real: *mut u32, effective: *mut u32, saved: *mut u32) -> i32;
    fn getpid() -> i32;
    fn kill(pid: i32, signal: i32) -> i32;
    fn _exit(status: i32) -> !;
}

#[derive(Clone, Copy)]
struct ProcessIds {
    real_uid: u32,
    effective_uid: u32,
    saved_uid: u32,
    real_gid: u32,
    effective_gid: u32,
    saved_gid: u32,
}

fn process_ids() -> Result<ProcessIds, NativeAppProcessError> {
    let mut real_uid = 0;
    let mut effective_uid = 0;
    let mut saved_uid = 0;
    let mut real_gid = 0;
    let mut effective_gid = 0;
    let mut saved_gid = 0;
    if unsafe { getresuid(&mut real_uid, &mut effective_uid, &mut saved_uid) } != 0
        || unsafe { getresgid(&mut real_gid, &mut effective_gid, &mut saved_gid) } != 0
    {
        return Err(NativeAppProcessError(
            "reading specialized Native app-process IDs failed".to_owned(),
        ));
    }
    Ok(ProcessIds {
        real_uid,
        effective_uid,
        saved_uid,
        real_gid,
        effective_gid,
        saved_gid,
    })
}

fn validate_process_ids(expected_uid: u32, stage: &str) -> Result<(), NativeAppProcessError> {
    let ids = process_ids()?;
    if ids.real_uid != expected_uid
        || ids.effective_uid != expected_uid
        || ids.saved_uid != expected_uid
        || ids.real_gid != expected_uid
        || ids.effective_gid != expected_uid
        || ids.saved_gid != expected_uid
    {
        return Err(NativeAppProcessError(format!(
            "Native app-process identity changed {stage}: uid/euid/suid/gid/egid/sgid={}/{}/{}/{}/{}/{}, expected {expected_uid}",
            ids.real_uid,
            ids.effective_uid,
            ids.saved_uid,
            ids.real_gid,
            ids.effective_gid,
            ids.saved_gid,
        )));
    }
    Ok(())
}

#[derive(Debug)]
struct NativeAppProcessError(String);

impl fmt::Display for NativeAppProcessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for NativeAppProcessError {}

/// Mandatory product-owned inputs for Native application-process construction.
///
/// ActivityThread supplies the real LoadedApk/AppData at bindApplication. This factory uses
/// ContextImpl's existing local effects, never package-supplied mkdir or cached Storage facts.
/// app_process owns construction of the concrete D01 ActivityThread initializer and
/// provider-startup policy. ActivityThread derives ContentProvider client/publication endpoints
/// from its accepted ActivityManager Binder even when no package provider is installed; Backup
/// dependencies remain conditional on a real scheduled BackupAgent.
pub struct NativeAppProcessRuntimeDependencies {
    application_context: NativeApplicationContext,
    runtime_initializer: Arc<dyn NativeActivityThreadRuntimeInitializer>,
    startup_policy: Arc<dyn NativeContentProviderStartupPolicy>,
    content_provider_dependencies: Option<NativeAppProcessContentProviderRuntimeDependencies>,
    backup_agent_dependencies: Option<NativeBackupAgentRuntimeDependencies>,
}

impl NativeAppProcessRuntimeDependencies {
    /// Composes existing Framework owners without querying bind-time or violation-time facts.
    pub fn from_framework_owners() -> Self {
        // No filesystem access or package identity is invented here. ActivityThread.bind binds
        // accepted storage metadata later, while holding its bind-time disk-write lease.
        let application_context = NativeApplicationContext::new_with_strict_mode(
            Arc::new(LocalContextAppDataEffects),
            NativeStrictMode::implicit_direct_boot_operations(),
        );
        let ams_penalty_sink = Arc::new(NativeStrictModeActivityManagerPenaltySink);
        let runtime_initializer: Arc<dyn NativeActivityThreadRuntimeInitializer> =
            Arc::new(NativeStrictModeActivityThreadInitializer::new(
                Arc::new(NativeStrictModeSystemBuildPropertySource::new()),
                ams_penalty_sink.clone(),
                ams_penalty_sink,
            ));
        let startup_policy: Arc<dyn NativeContentProviderStartupPolicy> =
            Arc::new(NativeStrictModeContentProviderStartupPolicy::new());
        Self {
            application_context,
            runtime_initializer,
            startup_policy,
            content_provider_dependencies: None,
            backup_agent_dependencies: None,
        }
    }

    /// Supplies D05 only when this process can actually host or acquire a ContentProvider.
    pub fn with_content_provider_runtime(
        mut self,
        dependencies: NativeAppProcessContentProviderRuntimeDependencies,
    ) -> Self {
        self.content_provider_dependencies = Some(dependencies);
        self
    }

    /// Supplies Backup only when AMS can schedule a BackupAgent in this process.
    pub fn with_backup_agent_runtime(
        mut self,
        dependencies: NativeBackupAgentRuntimeDependencies,
    ) -> Self {
        self.backup_agent_dependencies = Some(dependencies);
        self
    }
}

#[derive(Debug)]
struct LaunchArguments {
    process_name: String,
    package_name: String,
    uid: u32,
    user_id: u32,
    target_sdk_version: i32,
    start_seq: u64,
    process_flags: u32,
}

#[derive(Default)]
struct PartialLaunchArguments {
    process_name: Option<String>,
    package_name: Option<String>,
    uid: Option<u32>,
    user_id: Option<u32>,
    target_sdk_version: Option<i32>,
    start_seq: Option<u64>,
    process_flags: Option<u32>,
}

/// One process-local proof that launcher specialization and immutable argv validation completed.
///
/// Consuming this value installs Binder transaction callbacks and starts the unique pool.
/// The private fields, lack of `Clone`, and
/// main-thread marker prevent construction, replay, or moving this launch phase onto a newly
/// created thread.
#[must_use = "the prepared launch must install process callbacks and start its Binder pool"]
pub struct PreparedNativeAppProcessLaunch {
    prepared_pid: i32,
    start_seq: u64,
    identity: ExpectedProcessIdentity,
    _main_thread: PhantomData<Rc<()>>,
}

/// One process-local proof that the prepared launch consumed its unique Binder-pool start.
///
/// Only app_process constructs this value. ActivityThread construction requires it so callers
/// cannot attach before the identity-bound pool-start phase has completed.
#[must_use = "the started launch must be consumed by ActivityThread construction"]
struct StartedNativeAppProcessLaunch {
    start_seq: u64,
    identity: ExpectedProcessIdentity,
    _main_thread: PhantomData<Rc<()>>,
}

impl PreparedNativeAppProcessLaunch {
    /// Revalidates the process, installs Binder transaction callbacks, and starts libbinder once.
    fn start_binder_pool(self) -> Result<StartedNativeAppProcessLaunch, NativeAppProcessError> {
        let current_pid = unsafe { getpid() };
        if current_pid != self.prepared_pid {
            return Err(NativeAppProcessError(format!(
                "prepared Native app-process PID changed before Binder start: pid={current_pid}, expected {}",
                self.prepared_pid,
            )));
        }
        validate_process_ids(self.identity.uid, "before Binder start")?;
        BinderProcess::configure_application().map_err(|error| {
            NativeAppProcessError(format!(
                "Native app-process Binder profile configuration failed: {error}"
            ))
        })?;
        let callback_registration = BinderProcess::begin_transaction_callback_registration()
            .map_err(|error| {
                NativeAppProcessError(format!(
                    "Native app-process Binder callback registration could not begin: {error}"
                ))
            })?;
        NativeStrictMode::register_process_binder_callbacks().map_err(|error| {
            NativeAppProcessError(format!(
                "Native app-process StrictMode Binder callback registration failed: {error}"
            ))
        })?;
        callback_registration.complete().map_err(|error| {
            NativeAppProcessError(format!(
                "Native app-process Binder callback registration did not commit: {error}"
            ))
        })?;
        BinderProcess::start_for_app_process().map_err(|error| {
            NativeAppProcessError(format!(
                "Native app-process Binder pool start failed: {error}"
            ))
        })?;
        BinderProcess::ensure_application_ready().map_err(|error| {
            NativeAppProcessError(format!(
                "Native app-process Binder topology is not ready after start: {error}"
            ))
        })?;
        // ZygoteInit.nativeZygoteInit precedes RuntimeInit.applicationInit. Keep the
        // original metadata write before ActivityThread/main, not at bindApplication.
        // This does not close applicationInit's remaining exit/compat/trace obligations.
        native_framework::native_runtimeinit_application_state::set_target_sdk_version(
            self.identity.target_sdk_version,
        );
        Ok(StartedNativeAppProcessLaunch {
            start_seq: self.start_seq,
            identity: self.identity,
            _main_thread: PhantomData,
        })
    }
}

fn set_once<T>(slot: &mut Option<T>, value: T, name: &str) -> Result<(), NativeAppProcessError> {
    if slot.replace(value).is_some() {
        Err(NativeAppProcessError(format!(
            "duplicate Native app-process argument --{name}"
        )))
    } else {
        Ok(())
    }
}

fn parse_unsigned<T>(value: &str, name: &str) -> Result<T, NativeAppProcessError>
where
    T: std::str::FromStr,
{
    value.parse().map_err(|_| {
        NativeAppProcessError(format!(
            "invalid unsigned Native app-process argument --{name}={value}"
        ))
    })
}

fn required<T>(value: Option<T>, name: &str) -> Result<T, NativeAppProcessError> {
    value.ok_or_else(|| {
        NativeAppProcessError(format!("missing Native app-process argument --{name}"))
    })
}

fn parse_arguments<'a>(
    arguments: impl IntoIterator<Item = &'a str>,
) -> Result<LaunchArguments, NativeAppProcessError> {
    let mut parsed = PartialLaunchArguments::default();
    for argument in arguments {
        let (name, value) = argument
            .strip_prefix("--")
            .and_then(|argument| argument.split_once('='))
            .ok_or_else(|| {
                NativeAppProcessError(format!("invalid Native app-process argument {argument}"))
            })?;
        match name {
            "nice-name" => set_once(&mut parsed.process_name, value.to_owned(), name)?,
            "package" => set_once(&mut parsed.package_name, value.to_owned(), name)?,
            "uid" => set_once(&mut parsed.uid, parse_unsigned(value, name)?, name)?,
            "user" => set_once(&mut parsed.user_id, parse_unsigned(value, name)?, name)?,
            "target-sdk" => set_once(
                &mut parsed.target_sdk_version,
                parse_unsigned(value, name)?,
                name,
            )?,
            "start-seq" => set_once(&mut parsed.start_seq, parse_unsigned(value, name)?, name)?,
            "process-flags" => set_once(
                &mut parsed.process_flags,
                parse_unsigned(value, name)?,
                name,
            )?,
            _ => {
                return Err(NativeAppProcessError(format!(
                    "unknown Native app-process argument --{name}"
                )))
            }
        }
    }
    Ok(LaunchArguments {
        process_name: required(parsed.process_name, "nice-name")?,
        package_name: required(parsed.package_name, "package")?,
        uid: required(parsed.uid, "uid")?,
        user_id: required(parsed.user_id, "user")?,
        target_sdk_version: required(parsed.target_sdk_version, "target-sdk")?,
        start_seq: required(parsed.start_seq, "start-seq")?,
        process_flags: required(parsed.process_flags, "process-flags")?,
    })
}

fn validate_arguments(
    arguments: &LaunchArguments,
    expected_package: &str,
) -> Result<(), NativeAppProcessError> {
    if expected_package.is_empty()
        || expected_package.contains('/')
        || expected_package.contains("..")
        || arguments.package_name != expected_package
    {
        return Err(NativeAppProcessError(format!(
            "Native launch package identity mismatch: package={}, expected={expected_package}",
            arguments.package_name,
        )));
    }
    if arguments.process_name.is_empty()
        || !arguments.process_name.is_ascii()
        || arguments.process_name.contains('/')
        || !arguments.package_name.is_ascii()
        || arguments.uid < AID_SYSTEM
        || arguments.target_sdk_version < 0
        || arguments.start_seq == 0
        || arguments.process_flags & !KNOWN_PROCESS_FLAGS != 0
    {
        return Err(NativeAppProcessError(
            "invalid Native app-process launch identity".to_owned(),
        ));
    }
    let derived_user_id = arguments.uid / AID_USER_OFFSET;
    if arguments.user_id != derived_user_id {
        return Err(NativeAppProcessError(format!(
            "launcher user {} does not match UID {} user {derived_user_id}",
            arguments.user_id, arguments.uid
        )));
    }
    validate_process_ids(arguments.uid, "at launcher validation")
}

fn prepared_launch(arguments: LaunchArguments) -> PreparedNativeAppProcessLaunch {
    let identity = ExpectedProcessIdentity {
        process_name: arguments.process_name,
        package_name: arguments.package_name,
        uid: arguments.uid,
        user_id: arguments.user_id,
        target_sdk_version: arguments.target_sdk_version,
        persistent: arguments.process_flags & PROCESS_FLAG_PERSISTENT != 0,
        isolated: arguments.process_flags & PROCESS_FLAG_ISOLATED != 0,
        sdk_sandbox: arguments.process_flags & PROCESS_FLAG_SDK_SANDBOX != 0,
    };
    PreparedNativeAppProcessLaunch {
        prepared_pid: unsafe { getpid() },
        start_seq: arguments.start_seq,
        identity,
        _main_thread: PhantomData,
    }
}

/// Prepares ActivityThread for one independently loaded Native package image with all live inputs.
///
/// This is the sole usable app-process construction entry. Provider and Backup dependencies are
/// installed only when supplied by their real owners; the Package-validated V2 image remains
/// ActivityThread's sole launched-Application factory.
fn prepare_native_app_process_with_runtime_dependencies(
    launch: StartedNativeAppProcessLaunch,
    dependencies: NativeAppProcessRuntimeDependencies,
) -> Result<NativeActivityThread, NativeAppProcessError> {
    let StartedNativeAppProcessLaunch {
        start_seq,
        identity,
        _main_thread: _,
    } = launch;
    let NativeAppProcessRuntimeDependencies {
        application_context,
        runtime_initializer,
        startup_policy,
        content_provider_dependencies,
        backup_agent_dependencies,
    } = dependencies;
    NativeActivityThread::prepare_main_and_attach_with_identity(
        start_seq,
        identity,
        application_context,
        runtime_initializer,
        startup_policy,
        content_provider_dependencies,
        backup_agent_dependencies,
    )
    .map_err(|error| NativeAppProcessError(error.to_string()))
}

fn abort_native_app_process(error: NativeAppProcessError) -> ! {
    // This boundary has only an app_process construction error. It may occur before
    // ApplicationThread exists, or after ActivityThread failed while attaching it, but app_process
    // has neither the real Binder installation point nor that owner's captured
    // ParcelableCrashInfo. Do not synthesize a RuntimeInit report here: ActivityThread's direct
    // fatal consumer owns any exact crash report before its own kill/exit finally path.
    // RuntimeInit.LoggingHandler writes uncaught app failures to LOG_ID_CRASH before the
    // KillApplicationHandler terminates the child. `log::error!` has no installed logger
    // in this pre-ActivityThread process, so it silently dropped the original failure.
    native_framework::native_log_output::error(4 /* LOG_ID_CRASH */, "AndroidRuntime",
        &format!("FATAL EXCEPTION: main\nPID: {}\nNative app_process: {error}", unsafe { getpid() }));
    unsafe {
        let _ = kill(getpid(), SIGKILL);
        _exit(10)
    }
}

/// Internal Zygote-child entry. Android launch arguments are supplied explicitly, never read from
/// the inherited Zygote kernel argv. Package component loading remains ActivityThread authority.
///
/// # Safety
/// The caller must be the specialized child's main thread before Binder/Looper initialization,
/// with process naming completed. `expected_package` and each of the `argc` pointers in `argv`
/// must designate readable NUL-terminated strings for this call; argv contains launch options
/// only, not argv[0]. The parent must have validated the Package-selected launch request.
#[no_mangle]
pub unsafe extern "C" fn native_app_process_main(
    expected_package: *const std::ffi::c_char,
    argc: u32,
    argv: *const *const std::ffi::c_char,
) {
    // A pre-Binder startup failure remains on the original peer for launcher detach.
    if !native_framework::initialize_runtime_prefix() { return; }
    let prepare = || -> Result<PreparedNativeAppProcessLaunch, NativeAppProcessError> {
        if expected_package.is_null() || argv.is_null() || argc != 7 {
            return Err(NativeAppProcessError(
                "invalid Zygote child argument vector".to_owned(),
            ));
        }
        let read_argument = |value: *const std::ffi::c_char| {
            if value.is_null() {
                return Err(NativeAppProcessError(
                    "null Zygote child argument".to_owned(),
                ));
            }
            std::ffi::CStr::from_ptr(value)
                .to_str()
                .map_err(|_| NativeAppProcessError("Zygote child argument is not UTF-8".to_owned()))
        };
        let package = read_argument(expected_package)?;
        let arguments = std::slice::from_raw_parts(argv, argc as usize)
            .iter()
            .map(|argument| read_argument(*argument))
            .collect::<Result<Vec<_>, _>>()?;
        let arguments = parse_arguments(arguments)?;
        validate_arguments(&arguments, package)?;
        Ok(prepared_launch(arguments))
    };
    match prepare() {
        Ok(launch) => run_prepared_app_process(launch),
        Err(error) => abort_native_app_process(error),
    }
}

fn run_prepared_app_process(launch: PreparedNativeAppProcessLaunch) -> ! {
    // ActivityThread.main/attach do not require a ValueAnimator diagnostic provider. That
    // fact is only consumed if StrictMode constructs a violation; its missing implementation
    // remains explicit there, not an unconditional pre-Binder process exit here.
    let dependencies = NativeAppProcessRuntimeDependencies::from_framework_owners();
    run_native_app_process_with_runtime_dependencies(launch, dependencies)
}

/// Production `main` tail for a fully composed Native application process.
///
/// ActivityThread creates its ApplicationThread Binder and performs `attachApplication` only
/// after launcher identity, callback registration, pool startup, and main-Looper preparation;
/// `bindApplication` then validates the live Package generation before any component callback.
pub fn run_native_app_process_with_runtime_dependencies(
    launch: PreparedNativeAppProcessLaunch,
    dependencies: NativeAppProcessRuntimeDependencies,
) -> ! {
    let activity_thread = launch
        .start_binder_pool()
        .and_then(|launch| {
            prepare_native_app_process_with_runtime_dependencies(launch, dependencies)
        });
    match activity_thread {
        Ok(activity_thread) => activity_thread.run(),
        Err(error) => abort_native_app_process(error),
    }
}

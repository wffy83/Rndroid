// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 AMS handling for `RuntimeInit.wtf(..., system=true)`.
//!
//! `Log` performs the immediate ERROR write before this route is entered. RuntimeInit then
//! snapshots the Binder caller and the failure stack and calls AMS. A system-server report is
//! never fatal: AMS posts it to its existing MainHandler, where EventLog/stats attribution is
//! emitted before the one AMS-owned DropBox rate limiter and synchronous DropBox insertion.

#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(target_os = "android")]
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_handler_runtime::{
    uptime_millis, CallbackFailure, Handler, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use std::collections::HashMap;
use std::fmt::Write as FmtWrite;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

#[cfg(target_os = "android")]
const PER_USER_RANGE: u32 = 100_000;
const SYSTEM_SERVER_PROCESS: &str = "system_server";
const DROPBOX_EVENT_TYPE: &str = "wtf";
const DROPBOX_TAG: &str = "system_server_wtf";
const RATE_LIMIT_BUFFER_DURATION_MILLIS: u64 = 10 * 60 * 1_000;
const RATE_LIMIT_BUFFER_EXPIRY_FACTOR: u64 = 3;
const RATE_LIMIT_ALLOWED_ENTRIES: u32 = 6;
const STRICT_RATE_LIMIT_ALLOWED_ENTRIES: u32 = 1;
const STRICT_RATE_LIMIT_BUFFER_DURATION_MILLIS: u64 = 20 * 60 * 1_000;

/// Live local edge to the sole DropBoxManagerService authority.
///
/// The DropBox owner contains its own storage/I/O errors exactly as its API-34 local service does.
/// A missing service is represented by absence of this dependency, never by a no-op instance.
pub trait SystemServerWtfDropBox: Send + Sync + 'static {
    /// Original local operation retaining the actual provider/DropBox exception through RETURN.
    fn is_tag_enabled_original(&self, tag: &str) -> Result<bool, CallbackFailure>;
    /// addEntry's IOException catch is in DropBox; all other original failures remain owned.
    fn add_text_original(self: Arc<Self>, tag: &str, text: &[u16]) -> Result<(), CallbackFailure>;
    /// Returns the current DropBox tag-enabled decision before AMS performs expensive work.
    fn is_tag_enabled(&self, tag: &str) -> Result<bool, String>;

    /// Synchronously submits one text entry to the existing DropBox authority.
    fn add_text(self: Arc<Self>, tag: &str, text: &str) -> Result<(), String>;
}

/// Live counterpart of API-34's process-wide `Build.FINGERPRINT` fact.
pub trait SystemServerWtfBuildFacts: Send + Sync + 'static {
    /// Returns the immutable fingerprint captured by this process's Build initialization.
    fn build_fingerprint(&self) -> String;
    /// Original immutable Build.IS_USER, read before logcat-line selection.
    fn is_user(&self) -> Result<bool, String>;
}

/// Live Settings.Global reads over AMS's original system Context/ContentResolver.
pub trait SystemServerWtfSettings: Send + Sync + 'static {
    /// Same original Settings.Global.getInt with its actual provider failure.
    fn logcat_lines_original(&self, tag: &str) -> Result<i32, CallbackFailure>;
    /// Missing/malformed numeric values follow Settings' original default, not arbitrary CF.
    fn max_error_bytes_original(&self, tag: &str) -> Result<i32, CallbackFailure>;
    /// Per-tag `logcat_for_` setting; even synchronous reports reserve its bytes.
    fn logcat_lines(&self, tag: &str) -> Result<i32, String>;
    /// Per-tag `max_error_bytes_for_` setting, defaulting to 192 KiB.
    fn max_error_bytes(&self, tag: &str) -> Result<i32, String>;
}

/// Holding table:
/// - tag / owned nullable original String / subject, EventLog and stats / selected message retirement.
/// - message / owned nullable CrashInfo String / EventLog / selected message retirement.
/// - stack_trace / owned original String / DropBox body / selected message retirement.
#[derive(Clone, Debug)]
struct SystemServerWtf {
    #[cfg(target_os = "android")]
    calling_uid: u32,
    #[cfg(target_os = "android")]
    calling_pid: i32,
    // tag / owned nullable original String / subject, EventLog and stats / selected message retirement.
    tag: Option<Vec<u16>>,
    // message / owned nullable CrashInfo String / EventLog / selected message retirement.
    #[cfg(target_os = "android")]
    message: Option<Vec<u16>>,
    // stack_trace / owned original String / DropBox body / selected message retirement.
    stack_trace: Vec<u16>,
}

#[derive(Clone, Copy, Debug)]
struct RateLimitResult {
    should_rate_limit: bool,
    dropped_count: u32,
}

#[derive(Debug)]
struct ErrorRecord {
    start_uptime_millis: u64,
    count: u32,
    successive_rate_limit_cycles: u32,
}

impl ErrorRecord {
    fn repeated(&self) -> bool {
        self.successive_rate_limit_cycles >= 2
    }

    fn allowed_entries(&self) -> u32 {
        if self.repeated() {
            STRICT_RATE_LIMIT_ALLOWED_ENTRIES
        } else {
            RATE_LIMIT_ALLOWED_ENTRIES
        }
    }

    fn buffer_duration_millis(&self) -> u64 {
        if self.repeated() {
            STRICT_RATE_LIMIT_BUFFER_DURATION_MILLIS
        } else {
            RATE_LIMIT_BUFFER_DURATION_MILLIS
        }
    }

    fn recently_dropped_count(&self) -> u32 {
        self.count.saturating_sub(self.allowed_entries())
    }

    fn expired(&self, now: u64) -> bool {
        now.saturating_sub(self.start_uptime_millis)
            > RATE_LIMIT_BUFFER_EXPIRY_FACTOR * self.buffer_duration_millis()
    }
}

#[derive(Default)]
struct DropboxRateLimiter {
    records: HashMap<String, ErrorRecord>,
    last_cleanup_uptime_millis: u64,
}

impl DropboxRateLimiter {
    fn should_rate_limit(
        &mut self,
        event_type: &str,
        process_name: &str,
        now: u64,
    ) -> RateLimitResult {
        if now.saturating_sub(self.last_cleanup_uptime_millis)
            > RATE_LIMIT_BUFFER_EXPIRY_FACTOR * RATE_LIMIT_BUFFER_DURATION_MILLIS
        {
            self.records.retain(|_, record| !record.expired(now));
            self.last_cleanup_uptime_millis = now;
        }

        // API-34 concatenates these fields without a separator.
        let key = format!("{event_type}{process_name}");
        let Some(record) = self.records.get_mut(&key) else {
            self.records.insert(
                key,
                ErrorRecord {
                    start_uptime_millis: now,
                    count: 1,
                    successive_rate_limit_cycles: 0,
                },
            );
            return RateLimitResult {
                should_rate_limit: false,
                dropped_count: 0,
            };
        };

        let previous_duration = record.buffer_duration_millis();
        let since_first = now.saturating_sub(record.start_uptime_millis);
        if since_first > previous_duration {
            let dropped_count = record.recently_dropped_count();
            record.start_uptime_millis = now;
            record.count = 1;
            if dropped_count > 0 && since_first < 2 * previous_duration {
                record.successive_rate_limit_cycles =
                    record.successive_rate_limit_cycles.saturating_add(1);
            } else {
                record.successive_rate_limit_cycles = 0;
            }
            return RateLimitResult {
                should_rate_limit: false,
                dropped_count,
            };
        }

        record.count = record.count.saturating_add(1);
        let should_rate_limit = record.count > record.allowed_entries();
        RateLimitResult {
            should_rate_limit,
            dropped_count: if should_rate_limit {
                record.recently_dropped_count()
            } else {
                0
            },
        }
    }
}

struct SystemServerWtfCore {
    dropbox: Mutex<Option<Arc<dyn SystemServerWtfDropBox>>>,
    build: Arc<dyn SystemServerWtfBuildFacts>,
    settings: Arc<dyn SystemServerWtfSettings>,
    rate_limiter: Mutex<DropboxRateLimiter>,
}

impl SystemServerWtfCore {
    fn add_watchdog_error(&self, event_type: &str, report: &str,
        trace_file: Option<&Path>, error_id: &str) -> Result<(), CallbackFailure> {
        // Watchdog's null ProcessRecord route must never acquire AMS's service lock. A null
        // DropBox lookup before publication exits before tag/limiter/settings work.
        let Some(dropbox) = lock_unpoisoned(&self.dropbox).clone() else { return Ok(()); };
        let tag = format!("system_server_{event_type}");
        if !dropbox.is_tag_enabled_original(&tag)? { return Ok(()); }
        let limited = lock_unpoisoned(&self.rate_limiter).should_rate_limit(
            event_type, SYSTEM_SERVER_PROCESS, uptime_millis());
        if limited.should_rate_limit { return Ok(()); }

        let mut text = String::with_capacity(1024 + report.len());
        text.push_str("Process: system_server\nErrorId: ");
        text.push_str(error_id);
        text.push_str("\nBuild: ");
        text.push_str(&self.build.build_fingerprint());
        text.push_str("\nDropped-Count: ");
        text.push_str(&limited.dropped_count.to_string());
        text.push_str("\n\n");
        // Original worker.run is synchronous on watchdogWriteToDropbox for a null process.
        #[cfg(target_os = "android")]
        let _disk_access = native_framework::native_strictmode_runtime::NativeStrictMode::allow_thread_disk_writes()
            .map_err(|error| {
                log::error!("AMS Watchdog DropBox could not relax StrictMode: {error}")
            }).ok();
        text.push_str(report);
        let lines = if self.build.is_user().map_err(reporting_diagnostic)? { 0 } else { self.settings.logcat_lines_original(&tag)? };
        let max_size = self.settings.max_error_bytes_original(&tag)?;
        let reserved = lines.wrapping_mul(100);
        let limit = max_size.wrapping_sub(text.encode_utf16().count() as i32)
            .wrapping_sub(reserved);
        #[cfg(target_os = "android")]
        if let Some(path) = trace_file.filter(|_| limit > 0) {
            let file = native_file_path_client::FilePath::new(Some(&path.to_str()
                .ok_or_else(|| reporting_diagnostic("Native trace path is not UTF-8".to_owned()))?
                .to_utf16_vec())).map_err(|error| file_report_failure(error.into()))?;
            match native_framework::native_file_utils::read_text_file_head(&file, limit,
                Some(&"\n\n[[TRUNCATED]]".to_utf16_vec())) {
                Ok(units) => text.push_str(&String::from_utf16(&units)
                    .expect("UTF-8 StringFactory returns well-formed UTF-16")),
                Err(error) if native_framework::native_throwable_sdk::has_catch_membership(&error,
                    native_framework::native_throwable_sdk::CatchMembership::IOException) => {
                    log_report_exception(6, &format!("Error reading {}", path.display()), &error)?;
                },
                Err(error) => return Err(error),
            }
        }
        #[cfg(not(target_os = "android"))]
        if let Some(trace_file) = trace_file.filter(|_| limit > 0) {
            match File::open(trace_file) {
                Ok(file) => {
                    let mut bytes = Vec::new();
                    match file.take(limit as u64 + 1).read_to_end(&mut bytes) {
                        Ok(_) => {
                            let truncated = bytes.len() > limit as usize;
                            bytes.truncate(limit as usize);
                            text.push_str(&String::from_utf8_lossy(&bytes));
                            if truncated { text.push_str("\n\n[[TRUNCATED]]"); }
                        }
                        Err(error) => log::error!("Error reading {}: {error}", trace_file.display()),
                    }
                }
                Err(error) => log::error!("Error reading {}: {error}", trace_file.display()),
            }
        }
        // `lines > 0 && !runSynchronously` is false here, so no logcat child is started.
        dropbox.add_text_original(&tag, &text.to_utf16_vec())
    }

    fn handle(&self, report: SystemServerWtf) -> Result<(), CallbackFailure> {
        write_diagnostics(&report);

        // SystemServiceRegistry returns null before DropBox publication. This must not gate
        // the AMS endpoint or the EventLog/stats writes above. Never retain this lock across
        // a Settings/DropBox call, which can reenter other system services.
        let Some(dropbox) = lock_unpoisoned(&self.dropbox).clone() else {
            return Ok(());
        };
        if !dropbox.is_tag_enabled_original(DROPBOX_TAG)? {
            return Ok(());
        }
        let rate_limit = lock_unpoisoned(&self.rate_limiter).should_rate_limit(
            DROPBOX_EVENT_TYPE,
            SYSTEM_SERVER_PROCESS,
            uptime_millis(),
        );
        if rate_limit.should_rate_limit {
            return Ok(());
        }

        let mut text = "Process: system_server\n".to_utf16_vec();
        // addErrorToDropBox only emits Subject when the original nullable tag is present.
        if let Some(tag) = report.tag.as_deref() {
            text.extend("Subject: ".encode_utf16()); text.extend_from_slice(tag); text.push(10);
        }
        text.extend("Build: ".encode_utf16());
        text.extend(self.build.build_fingerprint().encode_utf16()); text.push(10);
        text.extend("Dropped-Count: ".encode_utf16());
        text.extend(rate_limit.dropped_count.to_string().encode_utf16());
        text.extend("\n\n".encode_utf16()); text.extend_from_slice(&report.stack_trace);

        // API-34 creates a Thread object but invokes run() directly for a null ProcessRecord.
        // DropBox insertion therefore remains synchronous on AMS MainHandler and starts no thread.
        #[cfg(target_os = "android")]
        let _disk_access = native_framework::native_strictmode_runtime::NativeStrictMode::allow_thread_disk_writes()
            .map_err(|error| {
                log::error!("AMS system-server WTF could not relax StrictMode: {error}")
            })
            .ok();
        dropbox.add_text_original(DROPBOX_TAG, &text)
    }
}

fn file_report_failure(error: native_file_path_client::OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn log_report_exception(priority: i32, message: &str, error: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = native_framework::native_throwable_sdk::borrowed_readout(error).ok_or_else(|| error.clone())?;
    unsafe { native_framework::native_log_output::write_exception_utf16(
        native_framework::native_log_output::SYSTEM, priority, &"ActivityManager".to_utf16_vec(),
        &message.to_utf16_vec(), readout) }.map(|_| ()).map_err(|failure| native_framework::native_log_output::LogPrintFailure::into_callback_failure(failure))
}

struct AnrDropBoxCall {
    owner: Arc<SystemServerWtfCore>,
    dropbox: Arc<dyn SystemServerWtfDropBox>,
    tag: String,
    header: Vec<u16>,
    report: String,
    trace: Option<native_file_path_client::FilePath>,
}

// API: M:java.lang.Runnable#run()
unsafe extern "C" fn run_anr_dropbox(context: *mut std::ffi::c_void, _: *const std::ffi::c_void)
    -> native_thread_client::UncaughtFailure {
    let call = &*context.cast::<Arc<AnrDropBoxCall>>();
    match call.owner.finish_anr_dropbox(call) {
        Ok(()) => native_thread_client::UncaughtFailure::success(),
        Err(error) => super::app_errors::anr_uncaught_failure(error),
    }
}
// API: M:java.lang.Runnable#run()
unsafe extern "C" fn release_anr_dropbox(context: *mut std::ffi::c_void) {
    drop(Box::from_raw(context.cast::<Arc<AnrDropBoxCall>>()));
}

impl SystemServerWtfCore {
    fn finish_anr_dropbox(&self, call: &AnrDropBoxCall) -> Result<(), CallbackFailure> {
        let mut text = call.header.clone();
        text.extend(call.report.encode_utf16());
        let lines = if self.build.is_user().map_err(reporting_diagnostic)? { 0 }
            else { self.settings.logcat_lines_original(&call.tag)? };
        let maximum = self.settings.max_error_bytes_original(&call.tag)?;
        let limit = maximum.wrapping_sub(text.len() as i32)
            .wrapping_sub(lines.wrapping_mul(100));
        if let Some(file) = call.trace.as_ref().filter(|_| limit > 0) {
            #[cfg(not(target_os = "android"))]
            return Err(reporting_diagnostic("AMS ANR FileUtils positive-head host caller is not paired".to_owned()));
            #[cfg(target_os = "android")]
            match native_framework::native_file_utils::read_text_file_head(file, limit,
                Some(&"\n\n[[TRUNCATED]]".to_utf16_vec())) {
                Ok(units) => text.extend_from_slice(&units),
                Err(error) if native_framework::native_throwable_sdk::has_catch_membership(&error,
                    native_framework::native_throwable_sdk::CatchMembership::IOException) => {
                    let path = String::from_utf16_lossy(file.as_utf16());
                    log_report_exception(6, &format!("Error reading {path}"), &error)?;
                },
                Err(error) => return Err(error),
            }
        }
        if lines > 0 {
            return Err(reporting_diagnostic(
                "AMS addErrorToDropBox positive logcat ProcessBuilder reader is not paired".to_owned()));
        }
        call.dropbox.clone().add_text_original(&call.tag, &text)
    }
}

struct SystemServerWtfDispatcher {
    core: Arc<SystemServerWtfCore>,
    uncaught_failure: fn(&str) -> !,
}

impl TypedEventDispatcher<SystemServerWtf> for SystemServerWtfDispatcher {
    fn dispatch(&self, report: SystemServerWtf) {
        if let Err(error) = self.core.handle(report) {
            // The original Handler callback does not catch exceptions from isTagEnabled or
            // addText. Do not merely unwind this native thread and strand a live AMS queue.
            (self.uncaught_failure)(&error.to_string());
        }
    }
}

/// AMS's one `system=true` RuntimeInit endpoint.
pub struct ActivityManagerSystemServerWtfAuthority {
    events: TypedHandler<SystemServerWtf>,
    core: Arc<SystemServerWtfCore>,
}

impl ActivityManagerSystemServerWtfAuthority {
    /// Connects the actual process-local AMS endpoint after `activity` Binder publication.
    #[cfg(target_os = "android")]
    pub fn install_runtimeinit_route(self: &Arc<Self>) -> Result<(), String> {
        struct LocalActivityManager(Arc<ActivityManagerSystemServerWtfAuthority>);
        impl native_framework::native_runtimeinit_wtf_client::SystemServerWtf for LocalActivityManager {
            fn handle(
                &self,
                tag: Option<&[u16]>,
                message: Option<&[u16]>,
                stack: &[u16],
                _system: bool,
                immediate_pid: i32,
            ) -> i32 {
                // This local edge is installed only in system_server, where mApplicationObject
                // is null. Do not use callingPid: a local call can retain remote Binder identity.
                if immediate_pid != std::process::id() as i32 {
                    return -22;
                }
                self.0.report_system_server_wtf_units(tag, message, stack);
                0
            }
        }
        native_framework::native_runtimeinit_wtf_client::install_system_server(Box::new(LocalActivityManager(
            Arc::clone(self),
        )))
        .map_err(|error| format!("RuntimeInit AMS WTF attachment failed: {error}"))
    }

    pub(crate) fn new(
        main_handler: &Handler,
        build: Arc<dyn SystemServerWtfBuildFacts>,
        settings: Arc<dyn SystemServerWtfSettings>,
        uncaught_failure: fn(&str) -> !,
    ) -> Arc<Self> {
        let core = Arc::new(SystemServerWtfCore {
            dropbox: Mutex::new(None),
            build,
            settings,
            rate_limiter: Mutex::new(DropboxRateLimiter::default()),
        });
        Arc::new(Self {
            events: main_handler.typed(Arc::new(SystemServerWtfDispatcher {
                core: Arc::clone(&core),
                uncaught_failure,
            })),
            core,
        })
    }

    /// Publishes the original local DropBox edge only after the real service's onStart.
    pub fn attach_published_dropbox(
        &self,
        dropbox: Arc<dyn SystemServerWtfDropBox>,
    ) -> Result<(), String> {
        let mut attached = lock_unpoisoned(&self.core.dropbox);
        if attached.is_some() {
            return Err("AMS DropBox edge is already attached".to_owned());
        }
        *attached = Some(dropbox);
        Ok(())
    }

    /// AMS.addErrorToDropBox for Watchdog's null ProcessRecord; caller owns the original
    /// watchdogWriteToDropbox Thread and bounded join, AMS owns its one limiter and DropBox edge.
    pub fn add_watchdog_error_to_dropbox(&self, event_type: &str, report: &str,
        trace_file: Option<&Path>, error_id: &str) -> Result<(), CallbackFailure> {
        self.core.add_watchdog_error(event_type, report, trace_file, error_id)
    }

    /// AMS.addErrorToDropBox's real ProcessRecord path. Synchronous headers use
    /// mProcLock, the shared limiter is the one also used by Watchdog/WTF, and
    /// only the original Error-dump Thread reads the file or inserts the entry.
    pub fn add_anr_error_to_dropbox(&self, _processes: &super::process::ProcessListAuthority,
        report: &super::app_errors::AnrReport, body: &str, loading_progress: f32) -> Result<(), CallbackFailure> {
        let Some(dropbox) = lock_unpoisoned(&self.core.dropbox).clone() else { return Ok(()); };
        let flags = report.process.application_info_flags;
        let class = if report.process.pid == std::process::id() as i32 { "system_server" }
            else if flags.map_or(false, |flags| flags.public & 1 != 0 || flags.private & (1 << 21) != 0) {
                "system_app"
            } else { "data_app" };
        let tag = format!("{class}_anr");
        if !dropbox.is_tag_enabled_original(&tag)? { return Ok(()); }
        let limited = lock_unpoisoned(&self.core.rate_limiter).should_rate_limit(
            "anr", &report.process.key.process_name, uptime_millis());
        if limited.should_rate_limit { return Ok(()); }
        let mut header = String::with_capacity(1024);
        report.process_root.with_report_fields(|fields| -> Result<(), CallbackFailure> {
            writeln!(header, "Process: {}\nPID: {}\nUID: {}\nFrozen: {}\nFlags: 0x{:x}",
                fields.key.process_name, fields.pid, fields.key.uid, fields.frozen,
                fields.application_info_flags.public).unwrap();
            let pm = native_framework::native_package_client::NativePackageClient::connect()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            let user = native_framework::native_binder_process::BinderTransactionContext::capture()
                .calling_uid() / 100_000;
            for package in &fields.package_names {
                write!(header, "Package: {package}").unwrap();
                match pm.package_version_info(package, user as i32) {
                    Ok(Some(info)) => {
                        write!(header, " v{}", info.versionCode).unwrap();
                        if let Some(name) = info.versionName { write!(header, " ({name})").unwrap(); }
                    }
                    Ok(None) => (),
                    Err(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) => {
                        let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
                        let readout = native_framework::native_throwable_sdk::borrowed_readout(&failure)
                            .ok_or_else(|| failure.clone())?;
                        unsafe { native_framework::native_log_output::write_exception_utf16(
                            native_framework::native_log_output::SYSTEM, 6,
                            &"ActivityManager".to_utf16_vec(),
                            &format!("Error getting package info: {package}").to_utf16_vec(),
                            readout) }.map_err(|error| native_framework::native_log_output::LogPrintFailure::into_callback_failure(error))?;
                    }
                    Err(status) => return Err(native_framework::native_binder_death::failure::status_to_callback_failure(status)),
                }
                header.push('\n');
            }
            if fields.application_info_flags.private & (1 << 7) != 0 { header.push_str("Instant-App: true\n"); }
            if report.process.sdk_sandbox { return Err(reporting_diagnostic(
                "AMS ANR SDK sandbox package headers are not paired".to_owned())); }
            Ok(())
        })?;
        writeln!(header, "Foreground: {}", if report.process_root.is_interesting_to_user()? { "Yes" } else { "No" }).unwrap();
        report.process_root.with_report_fields(|fields| {
            if fields.start_uptime_millis > 0 {
                writeln!(header, "Process-Runtime: {}", uptime_millis().wrapping_sub(fields.start_uptime_millis)).unwrap();
            }
        });
        if let Some(context)=report.input_context(){
            if let Some(activity)=context.activity.as_ref(){writeln!(header,"Activity: {activity}").unwrap();}
            if let Some(parent)=context.parent_activity.as_ref(){
                if let Some(parent_process)=context.parent_process.as_ref(){
                    if parent_process.pid()!=report.process_root.pid(){
                        writeln!(header,"Parent-Process: {}",parent_process.process_name()).unwrap();
                    }
                }
                if Some(parent)!=context.activity.as_ref(){writeln!(header,"Parent-Activity: {parent}").unwrap();}
            }
        }
        let mut header=header.to_utf16_vec();
        header.extend("Subject: ".encode_utf16());header.extend_from_slice(&report.reason);header.push(10);
        if let Some(id) = &report.error_id { header.extend(format!("ErrorId: {id}\n").encode_utf16()); }
        header.extend(format!("Build: {}\n", self.core.build.build_fingerprint()).encode_utf16());
        header.extend(format!("Loading-Progress: {}\n", native_float_client::to_string(loading_progress)).encode_utf16());
        header.extend(format!("Dropped-Count: {}\n\n", limited.dropped_count).encode_utf16());
        let call = Arc::new(AnrDropBoxCall { owner: self.core.clone(), dropbox, tag: tag.clone(), header,
            report: body.to_owned(), trace: report.collection.trace.clone() });
        let run = native_thread_client::Run { context: Box::into_raw(Box::new(call)).cast(),
            invoke: run_anr_dropbox, release: release_anr_dropbox };
        let thread = match unsafe { native_thread_client::Thread::create_named(
            &format!("Error dump: {tag}").to_utf16_vec(), 0, Some(run)) } {
            Ok(thread) => thread,
            Err(error) => { unsafe { release_anr_dropbox(run.context); }
                return Err(unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) }); }
        };
        let started = unsafe { thread.start() };
        if started.code == 0 { Ok(()) } else {
            Err(match native_thread_client::start_failure_uncaught(&started) {
                Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                None => reporting_diagnostic("ANR Error-dump Thread.start original failure unavailable".to_owned()),
            })
        }
    }

    /// Receives the Log/RuntimeInit capture, retaining Binder attribution before asynchronous
    /// dispatch. AMS does not recapture the stack at this later reporting site.
    pub fn report_system_server_wtf(&self, tag: &str, message: &str, stack_trace: &str) {
        self.report_system_server_wtf_units(Some(&tag.to_utf16_vec()), Some(&message.to_utf16_vec()),
            &stack_trace.to_utf16_vec());
    }
    /// Original nullable UTF-16 fields; the queued report owns each original String snapshot.
    pub fn report_system_server_wtf_units(&self, tag: Option<&[u16]>, _message: Option<&[u16]>, stack_trace: &[u16]) {
        #[cfg(target_os = "android")]
        let caller = BinderTransactionContext::capture();
        #[cfg(target_os = "android")]
        let calling_uid = caller.calling_uid();
        #[cfg(target_os = "android")]
        let calling_pid = caller.calling_pid();
        // API-34 ignores mHandler.post's boolean result and returns false (not fatal), even
        // when the queue rejects work. The queue still owns normal payload release semantics.
        let _ = self.events.send(
            SystemServerWtf {
                #[cfg(target_os = "android")]
                calling_uid,
                #[cfg(target_os = "android")]
                calling_pid,
                tag: tag.map(<[u16]>::to_vec),
                #[cfg(target_os = "android")]
                message: _message.map(<[u16]>::to_vec),
                stack_trace: stack_trace.to_vec(),
            },
            MessageOptions::default(),
        );
    }
}

fn reporting_diagnostic(message: String) -> CallbackFailure {
    // Existing Native-only Build/Settings diagnostics have no producer class/readout.
    // Do not classify them from text or replace an original DropBox CallbackFailure.
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(target_os = "android")]
#[repr(C)]
struct NativeStringSlice {
    data: *const u8,
    len: usize,
}

#[cfg(target_os = "android")]
impl NativeStringSlice {
    fn from_bytes(value: Option<&[u8]>) -> Self {
        Self { data: value.map_or(std::ptr::null(), <[u8]>::as_ptr),
            len: value.map_or(0, <[u8]>::len) }
    }
}

#[cfg(target_os = "android")]
extern "C" {
    fn native_activity_manager_write_system_server_wtf(
        user_id: i32,
        calling_pid: i32,
        tag: NativeStringSlice,
        message: NativeStringSlice,
        calling_uid: i32,
    );
}

fn write_diagnostics(report: &SystemServerWtf) {
    #[cfg(target_os = "android")]
    unsafe {
        extern "C" { fn native_platform_string_encode(input: *const u16, length: usize, output: *mut std::ffi::c_char) -> usize; }
        let encode = |units: &[u16]| {
            let mut bytes = vec![0u8; units.len() * 3 + 1];
            let length = native_platform_string_encode(units.as_ptr(), units.len(), bytes.as_mut_ptr().cast());
            bytes.truncate(length); bytes
        };
        let tag = report.tag.as_deref().map(encode);
        let message = report.message.as_deref().map(encode);
        native_activity_manager_write_system_server_wtf(
            (report.calling_uid / PER_USER_RANGE) as i32, report.calling_pid,
            NativeStringSlice::from_bytes(tag.as_deref()), NativeStringSlice::from_bytes(message.as_deref()),
            report.calling_uid as i32);
        // StatsEvent uses CharsetUtils/getBytes(UTF_8), distinct from EventLog's JNI bytes.
        extern "C" {
            fn native_charset_utils_utf8_length(input: *const u16, length: usize) -> usize;
            fn native_charset_utils_utf8_encode(input: *const u16, length: usize, output: *mut u8, capacity: usize) -> usize;
        }
        let units = report.tag.as_deref().unwrap_or(&[]);
        let length = native_charset_utils_utf8_length(units.as_ptr(), units.len());
        let mut bytes = vec![0; length];
        native_charset_utils_utf8_encode(units.as_ptr(), units.len(), bytes.as_mut_ptr(), bytes.len());
        let stats_tag = std::str::from_utf8(&bytes).expect("original CharsetUtils UTF-8 encoding");
        native_framework::native_framework_stats_log_job_client::system_server_wtf_occurred(
            report.calling_uid as i32, stats_tag, SYSTEM_SERVER_PROCESS, report.calling_pid);
    }
    #[cfg(not(target_os = "android"))]
    let _ = report;
}

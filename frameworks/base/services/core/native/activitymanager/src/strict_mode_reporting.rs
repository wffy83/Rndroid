// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AMS.handleApplicationStrictModeViolation / logStrictModeViolationToDropBox (API 34).
//! No AMS lock or calling-identity clear on the report path; retained ProcessRecord headers use
//! the original mProcLock. DropBox and Build are the same live edges used by AMS's WTF reports.

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use binder::SpIBinder;
use crate::native_activity_manager_runtime::{SystemServerWtfBuildFacts, SystemServerWtfDropBox};
use crate::native_activity_manager_runtime::process::ProcessListAuthority;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use native_framework::native_package_client::NativePackageClient;
use native_strictmode_callback_aidl::aidl::android::app::nativestrictmode::NativeViolationReport::NativeViolationReport;
use std::collections::HashSet;
use std::fmt::Write;
use std::sync::{Arc, Mutex};
use super::{illegal_state, lock_unpoisoned};

const PENALTY_DROPBOX: i32 = 1 << 26;
const PENALTY_DIALOG: i32 = 1 << 29;
const MAX_DUP_SUPPRESSED_STACKS: usize = 5000;

struct Configuration {
    io: Handler,
    build: Arc<dyn SystemServerWtfBuildFacts>,
    uncaught: fn(&str) -> !,
}

pub(super) struct StrictModeReporting {
    processes: ProcessListAuthority,
    already_logged: Mutex<HashSet<i32>>,
    configuration: Mutex<Option<Arc<Configuration>>>,
    dropbox: Mutex<Option<Arc<dyn SystemServerWtfDropBox>>>,
}

impl StrictModeReporting {
    pub fn new(processes: ProcessListAuthority) -> Self {
        Self { processes, already_logged: Mutex::new(HashSet::new()),
            configuration: Mutex::new(None), dropbox: Mutex::new(None) }
    }

    pub fn configure(&self, io: Handler, build: Arc<dyn SystemServerWtfBuildFacts>,
        uncaught: fn(&str) -> !) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.configuration);
        if slot.is_some() { return Err("AMS StrictMode reporting already configured".into()); }
        *slot = Some(Arc::new(Configuration { io, build, uncaught }));
        Ok(())
    }

    pub fn attach_dropbox(&self, owner: Arc<dyn SystemServerWtfDropBox>) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.dropbox);
        if slot.is_some() { return Err("AMS StrictMode DropBox already attached".into()); }
        *slot = Some(owner);
        Ok(())
    }

    pub fn report(&self, app: Option<&SpIBinder>, penalties: i32,
        info: &NativeViolationReport, calling_user: i32) -> binder::Result<()> {
        let process = self.processes.find_application_thread_process_for_report(app);
        if penalties & PENALTY_DROPBOX != 0 {
            let log_it = {
                let mut stacks = lock_unpoisoned(&self.already_logged);
                if stacks.contains(&info.stackFingerprint) { false } else {
                    if stacks.len() >= MAX_DUP_SUPPRESSED_STACKS { stacks.clear(); }
                    stacks.insert(info.stackFingerprint);
                    true
                }
            };
            if log_it {
                let dropbox = lock_unpoisoned(&self.dropbox).clone();
                if let Some(dropbox) = dropbox {
                    let (class, system_app, name) = process.as_ref().map_or_else(
                        || ("system_server", true, "unknown".to_owned()),
                        |process| process.with_fields(|fields| {
                            let flags = fields.application_info_flags;
                            let class = if fields.pid == std::process::id() as i32 { "system_server" }
                                else if flags.public & 1 != 0 || flags.private & (1 << 21) != 0 { "system_app" }
                                else { "data_app" };
                            (class, flags.public & (1 | (1 << 7)) != 0, fields.key.process_name.clone())
                        }));
                    let tag = format!("{class}_strictmode");
                    if dropbox.is_tag_enabled(&tag).map_err(illegal_state)? {
                        let config = lock_unpoisoned(&self.configuration).clone()
                            .ok_or_else(|| illegal_state("AMS StrictMode reporting not configured"))?;
                        let mut text = format!("Process: {name}\n");
                        if let Some(process) = process {
                            process.with_fields(|fields| -> binder::Result<()> {
                                // SDK sandbox headers require their original Package projection, not
                                // guessed metadata. This branch remains outside the closed APP path.
                                if (20000..=29999).contains(&(fields.key.uid % 100000)) {
                                    return Err(illegal_state("StrictMode SDK sandbox headers not implemented"));
                                }
                                writeln!(text, "PID: {}\nUID: {}\nFrozen: {}", fields.pid,
                                    fields.key.uid, fields.frozen).unwrap();
                                let pm = NativePackageClient::connect()?.ok_or_else(||
                                    illegal_state("AppGlobals PackageManager is null"))?;
                                writeln!(text, "Flags: 0x{:x}", fields.application_info_flags.public).unwrap();
                                for package in &fields.package_names {
                                    write!(text, "Package: {package}").unwrap();
                                    match pm.package_version_info(package, calling_user) {
                                        Ok(Some(version)) => {
                                            write!(text, " v{}", version.versionCode).unwrap();
                                            if let Some(name) = version.versionName {
                                                write!(text, " ({name})").unwrap();
                                            }
                                        }
                                        Ok(None) => (),
                                        Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                                            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "ActivityManager",
                                                &format!("Error getting package info: {package}: {error}"));
                                        }
                                        Err(error) => return Err(error),
                                    }
                                    text.push('\n');
                                }
                                if fields.application_info_flags.private & (1 << 7) != 0 {
                                    text.push_str("Instant-App: true\n");
                                }
                                Ok(())
                            })?;
                        }
                        writeln!(text, "Build: {}\nSystem-App: {system_app}\nUptime-Millis: {}",
                            config.build.build_fingerprint(), info.uptimeMillis).unwrap();
                        if info.loopViolationNumber != 0 { writeln!(text, "Loop-Violation-Number: {}", info.loopViolationNumber).unwrap(); }
                        if info.animationsRunning != 0 { writeln!(text, "Animations-Running: {}", info.animationsRunning).unwrap(); }
                        if let Some(action) = &info.broadcastAction { writeln!(text, "Broadcast-Intent-Action: {action}").unwrap(); }
                        if info.durationMillis != -1 { writeln!(text, "Duration-Millis: {}", info.durationMillis).unwrap(); }
                        if info.instanceCount != -1 { writeln!(text, "Instance-Count: {}", info.instanceCount).unwrap(); }
                        for tag in &info.tags { writeln!(text, "Span-Tag: {tag}").unwrap(); }
                        // Resolve only after the original duplicate/tag gates and
                        // header prefix. Unconsumed reports release their FDs untouched.
                        let stack = native_framework::native_strictmode_runtime::render_activity_manager_report(info)
                            .map_err(|error| native_framework::native_binder_death::failure::callback_failure_to_status(
                                error.into_callback_failure()))?;
                        let mut exact_text: Vec<u16> = text.encode_utf16().collect();
                        exact_text.push(10);
                        exact_text.extend(stack);
                        exact_text.push(10);
                        if let Some(details) = &info.details {
                            exact_text.extend_from_slice(details);
                            exact_text.push(10);
                        }
                        let uncaught = config.uncaught;
                        // AOSP ignores Handler.post's boolean; failures while running remain fatal.
                        let _ = HandlerExecutor::new(&config.io).execute(move || {
                            // Original DropBoxManager.addText uses String.getBytes(UTF_8).
                            // Keep raw UTF-16 through Binder/header/queue ownership and apply
                            // its exact isolated-surrogate replacement only at this sink.
                            let bytes = match native_core_libart::native_charset_utils::to_utf8_bytes(&exact_text) {
                                Ok(bytes) => bytes,
                                Err(error) => uncaught(&error.to_string()),
                            };
                            let text = String::from_utf8(bytes).expect("shared Core UTF-8 codec");
                            if let Err(error) = dropbox.add_text(&tag, &text) { uncaught(&error); }
                        });
                    }
                }
            }
        }
        if penalties & PENALTY_DIALOG != 0 {
            return Err(illegal_state("StrictMode dialog UI owner path not implemented"));
        }
        Ok(())
    }
}

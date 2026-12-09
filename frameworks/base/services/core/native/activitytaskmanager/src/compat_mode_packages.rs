// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/CompatModePackages.java
// Copyright (C) 2014 The Android Open Source Project

//! `CompatModePackages`' synchronous `packages-compat.xml` constructor recovery.
//! Package compatibility decisions and delayed writes remain on their original later callers.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager::ActivityTaskManagerAuthority;
use native_framework::native_atomic_file::open_atomic_read;
use native_framework::native_handler_runtime::Handler;
use native_framework::SystemConfigFileCommitEventLogger;
use native_framework::native_xml::{Event, ResolvedReader};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

const CONFIG_FILE: &str = "packages-compat.xml";
const TAG: &str = "ActivityTaskManager";

/// ATMS's package compatibility flags, retaining its distinct async Handler and AtomicFile.
#[allow(dead_code)] // ATMS.initialize still needs its adjacent constructor owners.
pub(in crate::native_activity_task_manager) struct CompatModePackages {
    atm: Mutex<Weak<ActivityTaskManagerAuthority>>,
    file: PathBuf,
    handler: Handler,
    commit_logger: SystemConfigFileCommitEventLogger,
    packages: HashMap<String, i32>,
    // Original mGameManager nullable LocalServices lookup/cache; absence is queried again.
    game_manager: Mutex<Option<Arc<crate::native_game_manager_internal::GameManagerInternal>>>,
}

impl CompatModePackages {
    /// Original constructor order: AtomicFile, Handler on the supplied Looper, then read.
    pub(in crate::native_activity_task_manager) fn construct(
        system_dir: &Path, task_handler: &Handler) -> io::Result<Self> {
        let file = system_dir.join(CONFIG_FILE);
        let commit_logger = SystemConfigFileCommitEventLogger::new("compat-mode".to_owned());
        let handler = task_handler.queue().create_handler(true, false);
        let packages = read_packages(&file)?;
        Ok(Self { atm: Mutex::new(Weak::new()), file, handler, commit_logger, packages,
            game_manager: Mutex::new(None) })
    }

    pub(in crate::native_activity_task_manager) fn bind_atm(&self, atm: Weak<ActivityTaskManagerAuthority>) {
        *self.atm.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = atm;
    }

    pub(in crate::native_activity_task_manager) fn compatibility_info_for_package_locked<F>(&self,
        package: &str, uid: i32,
        info: native_framework::native_default_compatibility_info_client::ApplicationScreenInfo,
        configuration: F, leanback: bool,
    ) -> Result<native_framework::native_default_compatibility_info_client::CompatibilityInfo,
        native_framework::native_handler_runtime::CallbackFailure>
    where F: Fn() -> Result<native_framework::native_configuration::Configuration,
        native_framework::native_handler_runtime::CallbackFailure> {
        // Preserve original evaluation order: mode read, scale queries, then constructor.
        let force = self.packages.get(package).copied().unwrap_or(0) & 2 != 0;
        let package_units: Vec<_> = package.to_utf16_vec();
        let scale = self.compat_scale(Some(&package_units), uid, &configuration, leanback)?;
        let config = configuration()?;
        Ok(native_framework::native_default_compatibility_info_client::CompatibilityInfo::for_application(
            info, config.screen_layout, config.smallest_screen_width_dp, force, scale))
    }

    pub(in crate::native_activity_task_manager) fn compat_scale<F>(&self, package: Option<&[u16]>, uid: i32,
        configuration: &F, leanback: bool,
    ) -> Result<f32, native_framework::native_handler_runtime::CallbackFailure>
    where F: Fn() -> Result<native_framework::native_configuration::Configuration,
        native_framework::native_handler_runtime::CallbackFailure> {
        let user = uid / 100_000;
        let game = {
            let mut game = self.game_manager.lock().unwrap_or_else(|error| error.into_inner());
            if game.is_none() {
                *game = crate::native_game_manager_internal::GameManagerInternal::get().map(Arc::new);
            }
            game.clone()
        };
        if let Some(game) = game {
            let scaling = game.resolution_scaling_factor(package, user)?;
            if scaling > 0.0 {
                return Ok(1.0 / scaling);
            }
        }
        let downscaled = compat_enabled(168_419_799, package, user)?;
        let inverse = compat_enabled(273_564_678, package, user)?;
        if downscaled || inverse {
            // Highest enabled scale wins, in the original independent query order.
            for (id, factor) in [(182_811_243, 0.9_f32), (189_969_734, 0.85),
                (176_926_753, 0.8), (189_969_779, 0.75), (176_926_829, 0.7),
                (189_969_744, 0.65), (176_926_771, 0.6), (189_970_036, 0.55),
                (176_926_741, 0.5), (189_969_782, 0.45), (189_970_038, 0.4),
                (189_969_749, 0.35), (189_970_040, 0.3)] {
                if compat_enabled(id, package, user)? {
                    return Ok(if inverse { factor } else { 1.0 / factor });
                }
            }
        }
        if leanback {
            let config = configuration()?;
            let density = config.density_dpi as f32 / 160.0;
            let pixels = (config.smallest_screen_width_dp as f32 * density + 0.5) as i32;
            if pixels > 1080 && !compat_enabled(157_629_738, package, user)? {
                return Ok(pixels as f32 / 1080.0);
            }
        }
        Ok(1.0)
    }
}

pub(in crate::native_activity_task_manager) fn compat_enabled(id: i64, package: Option<&[u16]>, user: i32)
    -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
    native_framework::native_compat_changes_client::is_change_enabled_by_package_utf16(id, package, user)
        .map_err(|status| {
            let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
            let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
            if remote {
                native_framework::native_binder_death::failure::rethrow_callback_failure_from_system_server(failure)
            } else { failure }
        })
}

fn read_packages(path: &Path) -> io::Result<HashMap<String, i32>> {
    let stream = match open_atomic_read(path) {
        Ok(stream) => stream,
        // The original fis is null for a failed openRead and does not log that IOException.
        Err(error) if native_framework::native_atomic_file::is_io_error(&error) => return Ok(HashMap::new()),
        Err(error) => return Err(error),
    };
    let mut packages = HashMap::new();
    let parsed = ResolvedReader::from_input_stream(stream)
        .and_then(|mut reader| parse_packages(&mut reader, &mut packages));
    if let Err(error) = parsed {
        let caught = match native_framework::native_xml::is_sniff_io_error(&error) {
            Some(is_io) => is_io,
            None => error.kind() != io::ErrorKind::OutOfMemory
                && native_framework::native_atomic_file::is_io_error(&error),
        };
        if !caught { return Err(error); }
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, TAG,
            &format!("Error reading compat-packages: {error}"));
        // Previously parsed package modes survive the original catch.
    }
    Ok(packages)
}

fn parse_packages(reader: &mut ResolvedReader,
    packages: &mut HashMap<String, i32>) -> io::Result<()> {
    let root = loop {
        match reader.next_event()? {
            Event::Start(element) => break element.name == "compat-packages",
            Event::EndDocument => return Ok(()),
            Event::End { .. } | Event::Text(_) => {},
        }
    };
    if !root { return Ok(()); }
    loop {
        match reader.next_event()? {
            Event::Start(element) if element.depth == 2 && element.name == "pkg" => {
                if let Some(name) = element.string("name") {
                    packages.insert(name, element.integer("mode", 0));
                }
            }
            Event::EndDocument => return Ok(()),
            Event::Start(_) | Event::End { .. } | Event::Text(_) => {},
        }
    }
}

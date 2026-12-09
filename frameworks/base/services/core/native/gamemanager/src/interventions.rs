// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original GameManagerService activity and Power/SurfaceFlinger intervention effects.

use super::{configuration::{CUSTOM, GamePackageConfiguration, STANDARD, UNSUPPORTED},
    settings::{atomic_failure, path_units, permissions_failure}};
use native_framework::{
    native_atomic_file::AtomicFile, native_file_utils, native_floating_decimal as native_float_sdk,
    native_handler_runtime::CallbackFailure, native_log_output::SYSTEM, native_log_wtf,
    native_throwable_sdk,
};
use std::{ffi::{c_char, CString}, fmt::Write as _, io::Write as _, path::Path,
    sync::{Mutex, PoisonError}};

extern "C" {
    fn native_game_manager_override_fps(uid: i32, fps: f32);
    fn native_game_manager_mode_changed(uid: i32, caller: i32, previous: i32, mode: i32);
    fn native_game_manager_configuration_changed(uid: i32, caller: i32, mode: i32,
        previous_scale: f32, scale: f32, previous_fps: i32, fps: i32);
    fn native_game_manager_state_changed(package: *const c_char, uid: i32, boost: bool,
        mode: i32, loading: bool, label: i32, quality: i32);
}

pub(super) const MODE_GAME: i32 = 15;
pub(super) const MODE_GAME_LOADING: i32 = 16;

pub(super) fn apply_frame_rate(uid: i32, mode: i32, config: Option<&GamePackageConfiguration>) {
    let fps = match config {
        Some(config) if !matches!(mode, STANDARD | UNSUPPORTED) && !config.will_optimize(mode) =>
            config.mode_configuration(mode).map_or(0, |mode| mode.fps_value()),
        _ => 0,
    };
    // The original updateUseAngle is empty; GraphicsEnvironment queries isAngleEnabled.
    unsafe { native_game_manager_override_fps(uid, fps as f32) };
}

pub(super) fn report_mode_changed(uid: i32, caller: i32, previous: i32, mode: i32) {
    unsafe { native_game_manager_mode_changed(uid, caller, stats_mode(previous), stats_mode(mode)) };
}

pub(super) fn stats_mode(mode: i32) -> i32 {
    if (UNSUPPORTED..=CUSTOM).contains(&mode) { mode + 1 } else { 0 }
}

pub(super) fn report_configuration_changed(uid: i32, caller: i32, mode: i32,
    previous: (f32, i32), configuration: (f32, i32)) {
    unsafe { native_game_manager_configuration_changed(uid, caller, stats_mode(mode),
        previous.0, configuration.0, previous.1, configuration.1) };
}

pub(super) fn report_state_changed(package: &str, uid: i32, boost: bool, mode: i32,
    loading: bool, label: i32, quality: i32) -> Result<(), CallbackFailure> {
    let package = CString::new(package).map_err(CallbackFailure::new)?;
    let mode = if (1..=4).contains(&mode) { mode } else { 0 };
    unsafe { native_game_manager_state_changed(package.as_ptr(), uid, boost, mode, loading, label, quality) };
    Ok(())
}

/// The one mGameModeInterventionListFile. Only the service's SettingsHandler writes it.
pub(super) struct InterventionFile(Mutex<AtomicFile>);

impl InterventionFile {
    pub(super) fn new(data: &Path) -> Result<Self, CallbackFailure> {
        let system = data.join("system");
        let _ = std::fs::create_dir_all(&system);
        let _ = native_file_utils::set_permissions(&path_units(&system)?, 0o775, -1, -1)
            .map_err(permissions_failure)?;
        let path = system.join("game_mode_intervention.list");
        let file = AtomicFile::from_native_path(&path).map_err(atomic_failure)?;
        let _ = native_file_utils::set_permissions(&path_units(&path)?, 0o660, -1, -1)
            .map_err(permissions_failure)?;
        Ok(Self(Mutex::new(file)))
    }

    pub(super) fn write(&self, contents: impl FnOnce() -> Result<String, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let mut file = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut output = None;
        let result = (|| {
            let opened = file.start_write(0).map_err(atomic_failure)?;
            let stream = output.insert(opened);
            stream.write_all(contents()?.as_bytes()).map_err(atomic_failure)?;
            stream.flush().map_err(atomic_failure)?;
            let _ = stream.sync();
            file.finish_write(output.as_ref()).map_err(atomic_failure)
        })();
        match result {
            Err(error) if native_throwable_sdk::is_exception(&error) => {
                file.fail_write(output.as_ref()).map_err(atomic_failure)?;
                native_log_wtf::wtf_message(SYSTEM, "GameManagerService",
                    &format!("Failed to write game_mode_intervention.list, exception {error}"))
                    .map(|_| ()).map_err(native_log_wtf::LogPrintFailure::into_callback_failure)
            }
            result => result,
        }
    }
}

pub(super) fn append_interventions(output: &mut String, package: &str, uid: i32,
    selected_mode: i32, config: &GamePackageConfiguration) {
    write!(output, "{package}\t{uid}\t{selected_mode}\t").expect("String formatting");
    for mode in config.available_modes() {
        let Some(configuration) = config.mode_configuration(mode) else { continue; };
        let angle = i32::from(configuration.use_angle);
        let scaling = native_float_sdk::to_string(configuration.scaling);
        let fps = configuration.fps_value();
        write!(output, "{mode}\tangle={angle},scaling={scaling},fps={fps}\t").expect("String formatting");
    }
    output.push('\n');
}

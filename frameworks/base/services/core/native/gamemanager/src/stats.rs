// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! GameManagerService's original three StatsManager pull callbacks.

use super::{interventions::stats_mode, runtime::{GameManagerRuntime, GameWork}};
use native_framework::{native_activity_manager_framework_client as am,
    native_binder_failure_sdk::{callback_failure_to_status, status_to_callback_failure},
    native_handler_runtime::{CallbackFailure, HandlerExecutor}, native_intent::java_string_hash_code,
    native_log_output::{self as log, SYSTEM}};
use native_framework::native_stats_event_types::{Builder, StatsEvent};
use native_framework::native_stats_manager::StatsPullAtomCallback;
use std::sync::{Arc, PoisonError};

const GAME_MODE_INFO: i32 = 10165;
const GAME_MODE_CONFIGURATION: i32 = 10166;
const GAME_MODE_LISTENER: i32 = 10167;
const ANNOTATION_ID_IS_UID: u8 = 1;

impl GameManagerRuntime {
    /// Registers the original pullers on BackgroundThread's existing executor.
    pub fn register_stats_callbacks(&self, executor: HandlerExecutor) -> Result<(), CallbackFailure> {
        let stats = self.work.context().stats_manager().map_err(status_to_callback_failure)?;
        let callback = Arc::new(PullCallback(self.work.clone()));
        let executor = Arc::new(executor);
        for atom in [GAME_MODE_INFO, GAME_MODE_CONFIGURATION, GAME_MODE_LISTENER] {
            stats.set_pull_atom_callback_queued(atom, None, executor.clone(), callback.clone())
                .map_err(native_framework::native_stats_manager::Error::into_callback_failure)?;
        }
        Ok(())
    }
}

struct PullCallback(Arc<GameWork>);

impl StatsPullAtomCallback for PullCallback {
    fn on_pull_atom(&self, atom: i32, events: &mut Vec<StatsEvent>) -> binder::Result<i32> {
        self.pull(atom, events).map_err(callback_failure_to_status)?;
        Ok(0)
    }
}

impl PullCallback {
    fn pull(&self, atom: i32, events: &mut Vec<StatsEvent>) -> Result<(), CallbackFailure> {
        if atom == GAME_MODE_LISTENER {
            let mut builder = Builder::new_builder();
            builder.set_atom_id(atom).write_int(self.0.listeners.count());
            events.push(builder.build());
            return Ok(());
        }
        if !matches!(atom, GAME_MODE_INFO | GAME_MODE_CONFIGURATION) { return Ok(()); }
        let user = am::current_user_id().map_err(status_to_callback_failure)?;
        let mut packages: Vec<_> = {
            let _monitor = self.0.service.config_monitor.enter();
            self.0.service.configs.lock().unwrap_or_else(PoisonError::into_inner).keys().cloned().collect()
        };
        packages.sort_by_key(|package| java_string_hash_code(package));
        for package in packages {
            let Some(config) = self.0.service.config_for_user(&package, user) else { continue; };
            let uid = self.0.packages.uid(&package, user)?.unwrap_or_else(|| {
                log::debug(SYSTEM, "GameManagerService", &format!("Cannot find UID for package {package} under user handle id {user}"));
                -1
            });
            if atom == GAME_MODE_INFO {
                let overridden: Vec<_> = config.overridden_modes().into_iter().map(stats_mode).collect();
                let available: Vec<_> = config.available_modes().map(stats_mode).collect();
                let mut builder = start_event(atom, uid);
                builder.write_int_array(&overridden).write_int_array(&available);
                events.push(builder.build());
            } else {
                for mode in config.available_modes() {
                    let Some(value) = config.mode_configuration(mode) else { continue; };
                    let mut builder = start_event(atom, uid);
                    builder.write_int(stats_mode(mode)).write_int(value.fps_value()).write_float(value.scaling);
                    events.push(builder.build());
                }
            }
        }
        Ok(())
    }
}

fn start_event(atom: i32, uid: i32) -> Builder {
    let mut builder = Builder::new_builder();
    builder.set_atom_id(atom).write_int(uid).add_bool_annotation(ANNOTATION_ID_IS_UID, true);
    builder
}

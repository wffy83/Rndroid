// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageWatchdog-facing state owned by Android's rollback observer.

use crate::state::{RollbackRecord, RollbackState, VersionedPackage};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

pub const FAILURE_REASON_NATIVE_CRASH: i32 = 1;
pub const USER_IMPACT_LEVEL_0: i32 = 0;
pub const USER_IMPACT_LEVEL_30: i32 = 30;
pub const USER_IMPACT_LEVEL_60: i32 = 60;
pub const USER_IMPACT_LEVEL_70: i32 = 70;

#[derive(Default)]
struct HealthState {
    pending_staged: BTreeSet<i32>,
    two_phase_enabled: bool,
}

pub struct RollbackHealthObserver {
    directory: PathBuf,
    state: Mutex<HealthState>,
}

impl RollbackHealthObserver {
    pub fn new(data_root: impl AsRef<Path>, system_server_restart: bool) -> Result<Self, String> {
        let directory = data_root.as_ref().join("rollback-observer");
        // API 34 treats observer bookkeeping as best effort. Losing this diagnostic/mitigation
        // hint must not take down the Rollback authority; later writes remain observable through
        // the injected diagnostics path.
        let _ = fs::create_dir_all(&directory);
        let two_phase_path = directory.join("two-phase-rollback-enabled");
        let two_phase_enabled = if system_server_restart {
            read_boolean(&two_phase_path)
        } else {
            // The flag is only a crash-observer hint. API 34 deliberately treats failure to read
            // or write it as `false`; it must never prevent the Rollback authority from starting.
            let _ = write_boolean(&two_phase_path, false);
            false
        };
        Ok(Self {
            directory,
            state: Mutex::new(HealthState {
                two_phase_enabled,
                ..Default::default()
            }),
        })
    }

    fn state(&self) -> MutexGuard<'_, HealthState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn notify_available(&self, rollback: &RollbackRecord) -> Result<(), String> {
        let rebootless_apex = !rollback.staged && rollback.packages.iter().any(|item| item.is_apex);
        if rebootless_apex {
            self.state().two_phase_enabled = true;
            write_boolean(&self.directory.join("two-phase-rollback-enabled"), true)?;
        }
        Ok(())
    }

    pub fn impact(
        &self,
        rollbacks: &[RollbackRecord],
        failed: Option<&VersionedPackage>,
        reason: i32,
    ) -> i32 {
        let available: Vec<_> = rollbacks
            .iter()
            .filter(|rollback| rollback.state == RollbackState::Available)
            .collect();
        if available.is_empty() {
            return USER_IMPACT_LEVEL_0;
        }
        if reason == FAILURE_REASON_NATIVE_CRASH {
            return USER_IMPACT_LEVEL_30;
        }
        if failed
            .and_then(|failed| find_available(&available, failed))
            .is_some()
        {
            USER_IMPACT_LEVEL_60
        } else {
            USER_IMPACT_LEVEL_70
        }
    }

    pub fn select(
        &self,
        rollbacks: &[RollbackRecord],
        failed: Option<&VersionedPackage>,
        reason: i32,
    ) -> Vec<(i32, VersionedPackage)> {
        let available: Vec<_> = rollbacks
            .iter()
            .filter(|rollback| rollback.state == RollbackState::Available)
            .collect();
        if reason != FAILURE_REASON_NATIVE_CRASH {
            if let Some(failed) = failed {
                if let Some(rollback) = find_available(&available, failed) {
                    return vec![(rollback.rollback_id, failed.clone())];
                }
            }
        }
        if reason == FAILURE_REASON_NATIVE_CRASH && self.state().two_phase_enabled {
            let rebootless: Vec<_> = available
                .iter()
                .filter(|rollback| {
                    !rollback.staged && rollback.packages.iter().any(|package| package.is_apex)
                })
                .filter_map(|rollback| {
                    rollback.packages.first().map(|package| {
                        (
                            rollback.rollback_id,
                            package.version_rolled_back_from.clone(),
                        )
                    })
                })
                .collect();
            if !rebootless.is_empty() {
                return rebootless;
            }
        }
        available
            .iter()
            .filter_map(|rollback| {
                rollback.packages.first().map(|package| {
                    (
                        rollback.rollback_id,
                        package.version_rolled_back_from.clone(),
                    )
                })
            })
            .collect()
    }

    pub fn mark_pending(&self, rollbacks: &[RollbackRecord], ids: &[i32]) {
        let staged: BTreeSet<_> = rollbacks
            .iter()
            .filter(|rollback| rollback.staged && ids.contains(&rollback.rollback_id))
            .map(|rollback| rollback.rollback_id)
            .collect();
        self.state().pending_staged.extend(staged);
    }

    pub fn record_staged_success(
        &self,
        rollback_id: i32,
        logging_package: Option<&str>,
    ) -> Result<(), String> {
        let path = self.directory.join("last-staged-rollback-ids");
        let result = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut file| {
                writeln!(file, "{},{}", rollback_id, logging_package.unwrap_or(""))?;
                file.flush()?;
                file.sync_all()
            });
        if let Err(error) = result {
            let _ = fs::remove_file(path);
            return Err(format!("persist staged rollback health result: {error}"));
        }
        Ok(())
    }

    pub fn mark_staged_handled(&self, rollback_id: i32) -> bool {
        let mut state = self.state();
        state.pending_staged.remove(&rollback_id);
        state.pending_staged.is_empty()
    }

    pub fn pop_last_staged_rollbacks(&self) -> BTreeMap<i32, String> {
        let path = self.directory.join("last-staged-rollback-ids");
        let result = read_staged_ids(&path).unwrap_or_default();
        let _ = fs::remove_file(path);
        result
    }
}

fn find_available<'a>(
    rollbacks: &[&'a RollbackRecord],
    failed: &VersionedPackage,
) -> Option<&'a RollbackRecord> {
    rollbacks.iter().copied().find(|rollback| {
        rollback.packages.iter().any(|package| {
            package.version_rolled_back_from == *failed
                || (package.is_apk_in_apex && package.package_name() == failed.package_name)
        })
    })
}

fn read_boolean(path: &Path) -> bool {
    let mut byte = [0_u8; 1];
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(_) => return false,
    };
    file.read_exact(&mut byte).is_ok() && byte[0] == 1
}

fn write_boolean(path: &Path, value: bool) -> Result<(), String> {
    let mut file =
        fs::File::create(path).map_err(|error| format!("create {}: {error}", path.display()))?;
    file.write_all(&[u8::from(value)])
        .and_then(|()| file.flush())
        .and_then(|()| file.sync_all())
        .map_err(|error| format!("write {}: {error}", path.display()))
}

fn read_staged_ids(path: &Path) -> Result<BTreeMap<i32, String>, String> {
    let mut text = String::new();
    fs::File::open(path)
        .and_then(|mut file| file.read_to_string(&mut text))
        .map_err(|error| error.to_string())?;
    text.lines()
        .map(|line| {
            let (id, package) = line.trim().split_once(',').unwrap_or((line.trim(), ""));
            let id = id.parse::<i32>().map_err(|error| error.to_string())?;
            Ok((id, package.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{rngs::OsRng, Rng};

    fn test_root(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "native-rollback-health-{name}-{}-{}",
            std::process::id(),
            OsRng.gen::<u64>()
        ))
    }

    #[test]
    fn corrupt_two_phase_flag_does_not_block_restart() {
        let root = test_root("corrupt-two-phase");
        let observer_dir = root.join("rollback-observer");
        fs::create_dir_all(&observer_dir).unwrap();
        fs::write(observer_dir.join("two-phase-rollback-enabled"), b"").unwrap();

        let observer = RollbackHealthObserver::new(&root, true).unwrap();
        assert!(!observer.state().two_phase_enabled);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unavailable_observer_directory_does_not_block_authority() {
        let root = test_root("unavailable-directory");
        fs::write(&root, b"not-a-directory").unwrap();

        let observer = RollbackHealthObserver::new(&root, true).unwrap();
        assert!(!observer.state().two_phase_enabled);

        fs::remove_file(root).unwrap();
    }

    #[test]
    fn staged_results_are_consumed_once() {
        let root = test_root("staged-results");
        let observer = RollbackHealthObserver::new(&root, false).unwrap();
        observer
            .record_staged_success(41, Some("com.test.module"))
            .unwrap();
        observer.record_staged_success(73, None).unwrap();

        let results = observer.pop_last_staged_rollbacks();
        assert_eq!(
            results.get(&41).map(String::as_str),
            Some("com.test.module")
        );
        assert_eq!(results.get(&73).map(String::as_str), Some(""));
        assert!(observer.pop_last_staged_rollbacks().is_empty());

        fs::remove_dir_all(root).unwrap();
    }
}

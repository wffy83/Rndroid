// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The two AppHibernationService restore merges, called under its one mLock after disk read.
//! Package supplies an ordered single-Computer PackageInfo list at the original call point;
//! this owner keeps the separate live ArrayMap values and never caches Package's Computer.

use crate::native_app_hibernation_service::state::{GlobalLevelState, UserLevelState};
use crate::native_package_service::app_hibernation_consumer::AppHibernationPackageInfo;
use crate::native_package_state::android_collections::insert_array_order;

const FLAG_STOPPED: u32 = 1 << 21;

pub(in crate::native_app_hibernation_service) fn put<T>(values: &mut Vec<(String, T)>, name: String, value: T) {
    if let Some((_, current)) = values.iter_mut().find(|(key, _)| *key == name) {
        *current = value;
        return;
    }
    // Reuse the shared ArrayMap hash/collision implementation. Values follow the same index
    // as the transient key projection; a duplicate put never moves its existing slot.
    let mut keys = values.iter().map(|(key, _)| key.clone()).collect::<Vec<_>>();
    assert!(insert_array_order(&mut keys, name.clone()));
    let index = keys.iter().position(|key| *key == name).expect("inserted ArrayMap key");
    values.insert(index, (name, value));
}

/// `initializeUserHibernationStates`: seed all installed rows, then replay disk rows in file
/// order. A stale hibernated row is cleared only when its nullable ApplicationInfo exists and
/// the original `flags &= FLAG_STOPPED` evaluates to zero.
pub(in crate::native_app_hibernation_service) fn user_states(packages: &[AppHibernationPackageInfo],
    disk: Option<Vec<UserLevelState>>, now: impl Fn() -> i64,
    user_id: i32) -> Vec<(String, UserLevelState)> {
    let mut values = Vec::new();
    for package in packages {
        put(&mut values, package.package_name.clone(), UserLevelState {
            package_name: Some(package.package_name.clone()), ..UserLevelState::default()
        });
    }
    if let Some(disk) = disk {
        for mut state in disk {
            let Some(name) = &state.package_name else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "AppHibernationService",
                    &format!("No hibernation state associated with package null user {user_id}"));
                continue;
            };
            // installedPackages is a second ArrayMap put loop: duplicate external names retain
            // the last PackageInfo value even though its key keeps the first insertion slot.
            let Some(package) = packages.iter().rev().find(|package| package.package_name == *name) else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "AppHibernationService",
                    &format!("No hibernation state associated with package {name} user {user_id}"));
                continue;
            };
            if package.application_info_flags.map_or(false, |flags| flags & FLAG_STOPPED == 0)
                && state.hibernated {
                state.hibernated = false;
                state.last_unhibernated_ms = now();
            }
            put(&mut values, name.clone(), state);
        }
    }
    values
}

/// `initializeGlobalHibernationStates`: seed Package's current query, then overwrite only
/// still-installed disk rows. Existing ArrayMap key positions survive the replay.
pub(in crate::native_app_hibernation_service) fn global_states(mut values: Vec<(String, GlobalLevelState)>,
    packages: &[AppHibernationPackageInfo], disk: Option<Vec<GlobalLevelState>>)
    -> Vec<(String, GlobalLevelState)> {
    for package in packages {
        put(&mut values, package.package_name.clone(), GlobalLevelState {
            package_name: Some(package.package_name.clone()), ..GlobalLevelState::default()
        });
    }
    if let Some(disk) = disk {
        for state in disk {
            let Some(name) = &state.package_name else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "AppHibernationService",
                    "No hibernation state associated with package null");
                continue;
            };
            if packages.iter().any(|package| package.package_name == *name) {
                put(&mut values, name.clone(), state);
            } else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "AppHibernationService",
                    &format!("No hibernation state associated with package {name}"));
            }
        }
    }
    values
}

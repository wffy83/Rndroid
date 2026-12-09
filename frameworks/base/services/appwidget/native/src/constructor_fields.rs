// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Constructor-only original BackupRestoreController/SecurityPolicy fields.
//! Future backup operations operate on this service's same graph, never the old
//! backup-only AppWidgetBackupRestoreAuthority. Registration has no replay.
use crate::appwidget_service::{service_impl::AppWidgetServiceImpl, service_state::{Provider, Host}};
use std::{collections::{BTreeMap, HashSet}, sync::{Arc, Weak}};
// Original restore record declaration. The selected component's registration
// has no replay and does not execute the future backup/restore operations.
#[allow(dead_code)]
pub(in crate::appwidget_service) struct RestoreUpdateRecord { pub old_id: i32, pub new_id: i32, pub notified: bool }
// onStart must construct these original maps/flag even though this selected
// startup/query/recovery/unlock path does not consume a BackupRestoreController.
#[allow(dead_code)]
#[derive(Default)]
pub(in crate::appwidget_service) struct BackupRestoreController {
    pub pruned_apps_per_user: BTreeMap<i32, HashSet<Vec<u16>>>,
    pub updates_by_provider: Vec<(Arc<Provider>, Vec<RestoreUpdateRecord>)>,
    pub updates_by_host: Vec<(Arc<Host>, Vec<RestoreUpdateRecord>)>,
    pub has_system_restore_finished: bool,
}
// Retain the same service's inward reference allocated at the original onStart
// position. Unreached policy methods are not admitted by constructing the field.
#[allow(dead_code)]
pub(in crate::appwidget_service) struct SecurityPolicy { pub service: Weak<AppWidgetServiceImpl> }

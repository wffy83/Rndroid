// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original BubbleVolatileRepository empty state and synchronized startup sanitize.
use crate::bubble_entity::BubbleEntity;
use native_monitor_client::Monitor;
use std::{collections::BTreeMap, sync::{Arc, Mutex, MutexGuard}};

/// Original mutable per-user entity list; aliases keep this same allocation.
pub type EntityList = Arc<Mutex<Vec<Arc<BubbleEntity>>>>;
struct Fields {
    entities_by_user: BTreeMap<i32, Option<EntityList>>,
    _capacity: i32,
}
/// Same original repository object, original sparse user map and monitor.
pub struct BubbleVolatileRepository {
    _launcher_apps: native_context_sdk::LauncherApps,
    monitor: Monitor,
    fields: Mutex<Fields>,
}
impl BubbleVolatileRepository {
    /// Original ctor retains the supplied LauncherApps, creates its empty
    /// SparseArray and sets capacity=16. No cache, disk or coroutine operation runs.
    pub fn new(launcher_apps: native_context_sdk::LauncherApps) -> Arc<Self> {
        Arc::new(Self { _launcher_apps: launcher_apps, monitor: Monitor::new(),
            fields: Mutex::new(Fields { entities_by_user: BTreeMap::new(), _capacity: 16 }) })
    }
    /// Original synchronized sanitize does NOT remove all users in one pass:
    /// it returns after removing the first absent parent, or after removeIf on
    /// the first present parent's list (including an unchanged empty list).
    pub fn sanitize_bubbles(&self, active_users: &[i32]) -> bool {
        let _monitor = self.monitor.enter();
        let mut index = 0;
        loop {
            let entry = {
                let fields = lock(&self.fields);
                fields.entities_by_user.iter().nth(index)
                    .map(|(user, entities)| (*user, entities.clone()))
            };
            let Some((parent, entities)) = entry else { return false; };
            if !active_users.contains(&parent) {
                let retired = lock(&self.fields).entities_by_user.remove(&parent);
                drop(retired);
                return true;
            }
            if let Some(entities) = entities {
                // The pure BubbleEntity predicate invokes no IPC or foreign callback.
                let mut entities = lock(&entities);
                let before = entities.len();
                entities.retain(|bubble| active_users.contains(&bubble.user_id));
                let changed = before != entities.len();
                drop(entities);
                return changed;
            }
            index += 1;
        }
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

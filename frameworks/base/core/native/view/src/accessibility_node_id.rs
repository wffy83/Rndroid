// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Original AccessibilityNodeIdManager singleton and WeakSparseArray. This
//! class has its own table, distinct from View's class-wide ID counter. Native
//! weak-reference retirement replaces only the VM reference-queue mechanism.
use super::ViewObject;
use std::collections::{btree_map::Entry, BTreeMap};
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, Weak};

struct AccessibilityNodeIdManager {
    ids_to_views: Mutex<BTreeMap<i32, Weak<dyn ViewObject>>>,
}
static INSTANCE: OnceCell<AccessibilityNodeIdManager> = OnceCell::new();
fn instance() -> &'static AccessibilityNodeIdManager {
    INSTANCE.get_or_init(|| AccessibilityNodeIdManager {
        ids_to_views: Mutex::new(BTreeMap::new()),
    })
}
pub(super) fn initialize() { let _ = instance(); }
pub(super) fn register(view: &Arc<dyn ViewObject>, id: i32) {
    let mut entries = instance().ids_to_views.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    entries.insert(id, Arc::downgrade(view));
}
pub(super) fn unregister(id: i32) {
    let mut entries = instance().ids_to_views.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    entries.remove(&id);
}

/// Retire an expired weak entry when the registered View is destroyed without
/// reaching its ordinary detach callback. DecorViews can share ROOT_ITEM_ID.
pub(super) fn retire(id: i32, allocation: &Weak<dyn ViewObject>) {
    let Some(manager) = INSTANCE.get() else { return; };
    let mut entries = manager.ids_to_views.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Entry::Occupied(entry) = entries.entry(id) {
        if entry.get().ptr_eq(allocation) {
            entry.remove();
        }
    }
}
pub(super) fn find(id: i32) -> Option<Arc<dyn ViewObject>> {
    let mut entries = instance().ids_to_views.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Entry::Occupied(entry) = entries.entry(id) else { return None; };
    let view = entry.get().upgrade();
    if view.is_none() { entry.remove(); }
    view
}

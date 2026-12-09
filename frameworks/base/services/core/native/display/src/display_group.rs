// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/DisplayGroup.java
// Copyright (C) 2020 The Android Open Source Project

//! Original DisplayGroup membership/counting under the same DMS SyncRoot.
#![allow(missing_docs)]
use crate::display_service::{logical_display::LogicalDisplay, SyncRoot};
use std::sync::{Arc, Mutex};
struct State { displays: Vec<Arc<LogicalDisplay>>, change_count: i32 }
pub struct DisplayGroup { id: i32, sync_root: Arc<SyncRoot>, state: Mutex<State> }
impl DisplayGroup {
    pub fn new(sync_root: Arc<SyncRoot>, id: i32) -> Self {
        Self { id, sync_root, state: Mutex::new(State { displays: Vec::new(), change_count: 0 }) }
    }
    pub fn id(&self) -> i32 { self.id }
    pub fn add(&self, display: Arc<LogicalDisplay>) {
        let _root = self.sync_root.enter(); let mut state = self.state.lock().unwrap();
        if !state.displays.iter().any(|value| Arc::ptr_eq(value, &display)) {
            state.change_count = state.change_count.wrapping_add(1);
            state.displays.push(display);
        }
    }
    pub fn contains(&self, display: &Arc<LogicalDisplay>) -> bool {
        let _root = self.sync_root.enter(); self.state.lock().unwrap().displays.iter()
            .any(|value| Arc::ptr_eq(value, display))
    }
    pub fn remove(&self, display: &Arc<LogicalDisplay>) -> bool {
        let _root = self.sync_root.enter();
        let removed = {
            let mut state = self.state.lock().unwrap();
            // AOSP counts a remove attempt even if this exact object was not a member.
            state.change_count = state.change_count.wrapping_add(1);
            state.displays.iter().position(|value| Arc::ptr_eq(value, display))
                .map(|index| state.displays.remove(index))
        };
        removed.is_some() // Any final object/resource release occurs without a storage guard.
    }
    pub fn change_count(&self) -> i32 {
        let _root = self.sync_root.enter(); self.state.lock().unwrap().change_count
    }
    pub fn size(&self) -> usize {
        let _root = self.sync_root.enter(); self.state.lock().unwrap().displays.len()
    }
    pub fn is_empty(&self) -> bool { self.size() == 0 }
    pub fn display_id(&self, index: usize) -> i32 {
        let _root = self.sync_root.enter(); self.state.lock().unwrap().displays[index].id()
    }
}

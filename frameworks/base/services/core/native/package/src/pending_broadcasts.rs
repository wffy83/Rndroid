// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PendingPackageBroadcasts state for PMS's enabled-setting coalescing.
//! This object is not a queue or a broadcast authority; the original PackageHandler consumes it.
use crate::native_package_state::android_collections::insert_array_order;
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Clone, Default)]
pub(super) struct PackageComponents {
    // Parallel ArrayMap entries; hashes/collision insertion order come from the existing
    // Package Android collection primitive, not lexical Rust-map ordering.
    names: Vec<String>,
    components: Vec<Vec<String>>,
}
impl PackageComponents {
    fn get_or_allocate(&mut self, package: &str) -> &mut Vec<String> {
        if let Some(index) = self.names.iter().position(|name| name == package) {
            return &mut self.components[index];
        }
        insert_array_order(&mut self.names, package.to_owned());
        let index = self.names.iter().position(|name| name == package)
            .expect("the original ArrayMap insertion retained its key");
        self.components.insert(index, Vec::new());
        &mut self.components[index]
    }

    fn remove(&mut self, package: &str) {
        if let Some(index) = self.names.iter().position(|name| name == package) {
            self.names.remove(index);
            self.components.remove(index);
        }
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.names.iter().zip(&self.components).map(|(name, components)|
            (name.as_str(), components.as_slice()))
    }
}

#[derive(Default)]
pub(super) struct PendingPackageBroadcasts {
    // Original SparseArray ascending user order, with its own original logical monitor.
    users: Mutex<BTreeMap<i32, PackageComponents>>,
}
impl PendingPackageBroadcasts {
    pub(super) fn add_component(&self, user: i32, package: &str, component: &str) {
        let mut users = self.users.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let components = users.entry(user).or_default().get_or_allocate(package);
        if !components.iter().any(|entry| entry == component) {
            components.push(component.to_owned());
        }
    }

    pub(super) fn remove_package(&self, user: i32, package: &str) {
        let mut users = self.users.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(packages) = users.get_mut(&user) { packages.remove(package); }
        // SparseArray keeps the now-empty user's map until its original user removal.
    }

    pub(super) fn copied_map(&self) -> BTreeMap<i32, PackageComponents> {
        self.users.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(super) fn clear(&self) {
        self.users.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    }
}

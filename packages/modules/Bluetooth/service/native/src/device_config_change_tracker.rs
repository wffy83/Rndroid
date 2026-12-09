// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

//! BluetoothDeviceConfigChangeTracker.java

use std::collections::{BTreeMap, HashMap};

pub(crate) const NAMESPACE: &str = "bluetooth";
const TAG: &str = "BluetoothDeviceConfigChangeTracker";

/// Tracks only the Bluetooth stack's INIT_ values for this listener.
pub(crate) struct ChangeTracker {
    flags: HashMap<String, String>,
}

impl ChangeTracker {
    pub(crate) fn new(properties: &BTreeMap<String, Option<String>>) -> Self {
        let flags = properties
            .iter()
            .filter(|(name, _)| name.starts_with("INIT_"))
            .map(|(name, value)| (name.clone(), value.clone().unwrap_or_default()))
            .collect();
        Self { flags }
    }

    pub(crate) fn should_restart_when_properties_updated(
        &mut self,
        namespace: &str,
        properties: &BTreeMap<String, Option<String>>,
    ) -> bool {
        if namespace != NAMESPACE {
            return false;
        }
        if log::log_enabled!(target: TAG, log::Level::Debug) {
            let entries = properties
                .iter()
                .map(|(name, value)| format!("{name}='{}'", value.as_deref().unwrap_or_default()))
                .collect::<Vec<_>>();
            log::debug!(target: TAG, "shouldRestartWhenPropertiesUpdated: {}", entries.join(","));
        }
        let mut restart = false;
        for (name, value) in properties.iter().filter(|(name, _)| name.starts_with("INIT_")) {
            let new_value = value.as_deref().unwrap_or_default();
            let old_value = self.flags.get(name).map(String::as_str);
            if old_value == Some(new_value) {
                continue;
            }
            log::debug!(target: TAG, "Property {name} changed from {} -> {new_value}",
                old_value.unwrap_or("null"));
            self.flags.insert(name.clone(), new_value.to_owned());
            restart = true;
        }
        restart
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn properties(entries: &[(&str, &str)]) -> BTreeMap<String, Option<String>> {
        entries.iter().map(|&(key, value)| (key.to_owned(), Some(value.to_owned()))).collect()
    }

    // Mirrors BluetoothDeviceConfigChangeTrackerTest.java.
    #[test]
    fn no_properties() {
        let mut tracker = ChangeTracker::new(&properties(&[]));
        assert!(!tracker.should_restart_when_properties_updated(NAMESPACE, &properties(&[])));
    }

    #[test]
    fn new_flag() {
        let mut tracker = ChangeTracker::new(&properties(&[("INIT_a", "true")]));
        let updated = properties(&[("INIT_a", "true"), ("INIT_b", "true")]);
        assert!(tracker.should_restart_when_properties_updated(NAMESPACE, &updated));
    }

    #[test]
    fn changed_flag() {
        let mut tracker = ChangeTracker::new(&properties(&[("INIT_a", "true")]));
        assert!(tracker.should_restart_when_properties_updated(
            NAMESPACE,
            &properties(&[("INIT_a", "false")])
        ));
    }

    #[test]
    fn unchanged_init_flag() {
        let original = properties(&[("INIT_a", "true")]);
        let mut tracker = ChangeTracker::new(&original);
        assert!(!tracker.should_restart_when_properties_updated(NAMESPACE, &original));
    }

    #[test]
    fn repeated_change_init_flag() {
        let mut tracker = ChangeTracker::new(&properties(&[]));
        let changed = properties(&[("INIT_a", "true")]);
        assert!(tracker.should_restart_when_properties_updated(NAMESPACE, &changed));
        assert!(!tracker.should_restart_when_properties_updated(NAMESPACE, &changed));
    }

    #[test]
    fn wrong_namespace() {
        let mut tracker = ChangeTracker::new(&properties(&[]));
        assert!(!tracker.should_restart_when_properties_updated(
            "another_namespace",
            &properties(&[("INIT_a", "true")])
        ));
    }

    #[test]
    fn skip_property() {
        let mut tracker =
            ChangeTracker::new(&properties(&[("INIT_a", "true"), ("INIT_b", "false")]));
        assert!(!tracker.should_restart_when_properties_updated(
            NAMESPACE,
            &properties(&[("INIT_b", "false")])
        ));
    }

    #[test]
    fn non_init_flag() {
        let mut tracker = ChangeTracker::new(&properties(&[("a", "true")]));
        assert!(!tracker
            .should_restart_when_properties_updated(NAMESPACE, &properties(&[("a", "false")])));
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageList and PackageObserverHelper: one copy-on-write observer snapshot in PMS.
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex};

/// Original PackageManagerInternal.PackageListObserver; unused callbacks are no-ops.
pub trait PackageListObserver: Send + Sync + 'static {
    /// Package added notification.
    fn on_package_added(&self, _package: &str, _uid: i32) -> Result<(), String> {
        Ok(())
    }
    /// Package changed notification.
    fn on_package_changed(&self, _package: &str, _uid: i32) -> Result<(), String> {
        Ok(())
    }
    /// Package removed notification.
    fn on_package_removed(&self, _package: &str, _uid: i32) -> Result<(), String> {
        Ok(())
    }
}

/// Original PackageList wrapper. Dropping a reference does not call AutoCloseable.close.
pub struct PackageList {
    names: Vec<String>,
    observer: Option<Arc<dyn PackageListObserver>>,
}
impl PackageList {
    pub(crate) fn new(names: Vec<String>, observer: Option<Arc<dyn PackageListObserver>>) -> Self {
        Self { names, observer }
    }
    /// The copy-in-time names, not a live or listener-maintained list.
    pub fn package_names(&self) -> &[String] {
        &self.names
    }
}

impl super::PackageSnapshotAuthority {
    /// PMS.getPackageList's name read, independent of observer registration and later metadata.
    pub(crate) fn package_list_names(&self) -> Result<Vec<String>, String> {
        let computer = self.computer_snapshots.unfiltered(self)?;
        let manifests =
            computer.state.manifests.as_ref().ok_or_else(|| {
                "Package manifest authority unavailable for PackageList".to_owned()
            })?;
        Ok(computer
            .state
            .settings
            .packages_in_array_map_order()
            .filter_map(|(name, _)| manifests.package(name).map(|pkg| pkg.package_name.clone()))
            .collect())
    }
}
impl PackageListObserver for PackageList {
    fn on_package_added(&self, package: &str, uid: i32) -> Result<(), String> {
        self.observer
            .as_ref()
            .map_or(Ok(()), |o| o.on_package_added(package, uid))
    }
    fn on_package_changed(&self, package: &str, uid: i32) -> Result<(), String> {
        self.observer
            .as_ref()
            .map_or(Ok(()), |o| o.on_package_changed(package, uid))
    }
    fn on_package_removed(&self, package: &str, uid: i32) -> Result<(), String> {
        self.observer
            .as_ref()
            .map_or(Ok(()), |o| o.on_package_removed(package, uid))
    }
}

#[derive(Default)]
pub(crate) struct PackageObserverHelper {
    monitor: Monitor,
    active: Mutex<Arc<Vec<Arc<PackageList>>>>,
}
// PackageList inherits Object identity equality/hash, not the wrapped listener's equality.
// Native allocations do not move. Hash values are implementation-specific (the ART object
// header mechanism is not retained); keep identity stable and ArraySet's hash/collision order.
fn identity_hash(value: &Arc<PackageList>) -> usize {
    ((Arc::as_ptr(value) as usize >> 3) & 0x7fff_ffff).max(1)
}
impl PackageObserverHelper {
    pub(crate) fn add(&self, observer: Arc<PackageList>) {
        let _monitor = self.monitor.enter();
        let previous = {
            let mut active = self.active.lock().expect("PackageObserverHelper field");
            let mut next = (**active).clone();
            if !next.iter().any(|item| Arc::ptr_eq(item, &observer)) {
                let hash = identity_hash(&observer);
                let index = next.partition_point(|item| identity_hash(item) <= hash);
                next.insert(index, observer);
            }
            std::mem::replace(&mut *active, Arc::new(next))
        };
        drop(previous);
    }
    pub(crate) fn remove(&self, observer: &Arc<PackageList>) {
        let _monitor = self.monitor.enter();
        let previous = {
            let mut active = self.active.lock().expect("PackageObserverHelper field");
            let mut next = (**active).clone();
            next.retain(|item| !Arc::ptr_eq(item, observer));
            std::mem::replace(&mut *active, Arc::new(next))
        };
        // Destruction may reenter; only the original monitor may span the final release.
        drop(previous);
    }
    pub(crate) fn snapshot(&self) -> Arc<Vec<Arc<PackageList>>> {
        let _monitor = self.monitor.enter();
        self.active
            .lock()
            .expect("PackageObserverHelper field")
            .clone()
    }
}

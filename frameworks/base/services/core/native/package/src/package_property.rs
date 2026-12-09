// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/PackageProperty.java
// Copyright (C) 2020 The Android Open Source Project

//! PackageProperty's application collection. Other property locations are not admitted here.
use native_framework::{native_handler_runtime::CallbackFailure,
    native_package_manager_property::Property, native_throwable_sdk};
use std::sync::{Arc, Mutex};

type PackageEntries = Vec<(Vec<u16>, Vec<Arc<Property>>)>;
type ApplicationEntries = Vec<(Vec<u16>, Arc<PackageProperties>)>;

struct PackageProperties { entries: Mutex<PackageEntries> }

/// Same PMS mPackageProperty object. Queries retain its original live inner ArrayMap;
/// they do not replace it with a query cache or a snapped collection.
#[derive(Default)]
pub(crate) struct PackageProperty {
    application: Mutex<Option<ApplicationEntries>>,
}

fn hash(name: &[u16]) -> i32 {
    name.iter().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))
}
fn slot<T>(entries: &[(Vec<u16>, T)], name: &[u16]) -> Option<usize> {
    entries.iter().position(|(key, _)| key == name)
}
fn insertion<T>(entries: &[(Vec<u16>, T)], name: &[u16]) -> usize {
    let wanted = hash(name);
    entries.partition_point(|(key, _)| hash(key) <= wanted)
}

impl PackageProperty {
    /// Original getApplicationProperty: first Property in this live declaration
    /// list, retaining its identity rather than reconstructing manifest data.
    pub(crate) fn get_application_property(&self, name: &[u16], package: &[u16])
        -> Result<Option<Arc<Property>>, CallbackFailure> {
        let inner = {
            let outer = self.application.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(entries) = outer.as_ref() else { return Ok(None); };
            let Some(index) = slot(entries, name) else { return Ok(None); };
            entries[index].1.clone()
        };
        let entries = inner.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(index) = slot(&entries, package) else { return Ok(None); };
        entries[index].1.first().cloned().map(Some)
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
    }
    /// Boot addAllProperties in the final accepted scan encounter order. No query
    /// reconstructs declarations; these are the same parsed immutable objects.
    pub(crate) fn register_boot_packages(&self, snapshot: &super::PackageSnapshot)
        -> Result<(), String> {
        let manifests = snapshot.manifests.as_ref()
            .ok_or_else(|| "Package property registration requires parsed packages".to_owned())?;
        let order = snapshot.permission_boot_scan_order.as_ref()
            .ok_or_else(|| "Package property registration requires original scan encounter order".to_owned())?;
        for name in order {
            let package = manifests.package(name)
                .ok_or_else(|| format!("Package property registration lost parsed package {name:?}"))?;
            let properties = package.application_properties.values()
                .map(|property| property.0.clone()).collect::<Vec<_>>();
            self.add_application_properties(&properties);
        }
        Ok(())
    }
    /// Original addProperties: an empty parsed map leaves the nullable outer map alone.
    /// The caller supplies the original parsed Property objects in values() order.
    pub(crate) fn add_application_properties(&self, properties: &[Arc<Property>]) {
        if properties.is_empty() { return; }
        for property in properties {
            let inner = {
                let mut outer = self.application.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let entries = outer.get_or_insert_with(|| Vec::with_capacity(10));
                if let Some(index) = slot(entries, property.name()) { entries[index].1.clone() }
                else {
                    let inner = Arc::new(PackageProperties { entries: Mutex::new(Vec::new()) });
                    let index = insertion(entries, property.name());
                    entries.insert(index, (property.name().to_vec(), inner.clone()));
                    inner
                }
            };
            let mut entries = inner.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(index) = slot(&entries, property.package_name()) {
                entries[index].1.push(property.clone());
            } else {
                let index = insertion(&entries, property.package_name());
                let mut values = Vec::with_capacity(properties.len());
                values.push(property.clone());
                entries.insert(index, (property.package_name().to_vec(), values));
            }
        }
    }

    /// Original removeProperties removes the same Property object, not an equal value.
    /// Removing the last name restores the original nullable outer collection.
    pub(crate) fn remove_application_properties(&self, properties: &[Arc<Property>]) {
        for property in properties {
            let inner = {
                let outer = self.application.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(entries) = outer.as_ref() else { return; };
                let Some(index) = slot(entries, property.name()) else { continue; };
                entries[index].1.clone()
            };
            let empty = {
                let mut entries = inner.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(index) = slot(&entries, property.package_name()) else { continue; };
                if let Some(property_index) = entries[index].1.iter().position(|value| Arc::ptr_eq(value, property)) {
                    entries[index].1.remove(property_index);
                }
                if entries[index].1.is_empty() { entries.remove(index); }
                entries.is_empty()
            };
            if empty {
                let retired = {
                    let mut outer = self.application.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let Some(entries) = outer.as_mut() else { continue; };
                    let Some(index) = slot(entries, property.name()) else { continue; };
                    let retired = entries.remove(index);
                    if entries.is_empty() { *outer = None; }
                    retired
                };
                drop(retired);
            }
        }
    }

    /// Original queryProperty(TYPE_APPLICATION): snapshot only mapSize, then read keyAt and
    /// valueAt at their original separate positions. No owner guard spans the filter callback.
    pub(crate) fn query_application_property(&self, property_name: &[u16],
        mut filter: impl FnMut(&[u16]) -> Result<bool, CallbackFailure>)
        -> Result<Option<Vec<Arc<Property>>>, CallbackFailure> {
        let inner = {
            let outer = self.application.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(entries) = outer.as_ref() else { return Ok(None); };
            let Some(index) = slot(entries, property_name) else { return Ok(None); };
            entries[index].1.clone()
        };
        // The two original unused Binder/UserHandle reads still precede size().
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let _calling_uid = caller.calling_uid();
        let _calling_user_id = caller.calling_uid() / super::PER_USER_RANGE;
        let size = inner.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        let mut result = Vec::with_capacity(size);
        for index in 0..size {
            let package = {
                let entries = inner.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                entries.get(index).map(|(name, _)| name.clone())
            }.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            if filter(&package)? { continue; }
            let values = {
                let entries = inner.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                entries.get(index).map(|(_, values)| values.clone())
            }.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            result.extend(values);
        }
        Ok(Some(result))
    }
}

impl super::PackageSnapshotAuthority {
    /// PMS.queryProperty(TYPE_APPLICATION): nonnull check, Binder caller/user, one
    /// snapshotComputer, then the live collection filtered against that same Computer.
    pub(crate) fn query_application_property(&self, name: Option<&[u16]>)
        -> Result<Vec<Arc<Property>>, CallbackFailure> {
        let name = name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
        let uid = caller.calling_uid() as i32;
        let user = (caller.calling_uid() / super::PER_USER_RANGE) as i32;
        let computer = self.computer_snapshots.unfiltered(self)
            .map_err(|error| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, error)))?;
        self.package_property.query_application_property(name, |package|
            computer.property_package_is_filtered(package, uid, user))
            .map(|value| value.unwrap_or_default())
    }
}

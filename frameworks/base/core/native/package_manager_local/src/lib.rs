// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageManagerLocal's reached unfiltered snapshot boundary.
use native_local_manager_registry::{LocalManager, DuplicateManager};
pub use native_context_abi::StatusRef;
use std::{ffi::c_void, sync::Arc};
const NAME: &str = "com.android.server.pm.PackageManagerLocal";
/// Borrowed UTF-8 package name and appId, delivered synchronously in original map order.
pub type PackageEntry = unsafe extern "C" fn(*mut c_void, *const u8, usize, u32);
/// Owned snapshot reference transferred on successful acquisition.
#[repr(C)]
pub struct SnapshotView {
    /// Opaque provider-owned snapshot.
    pub context: *mut c_void,
    /// Provider operations valid through release.
    pub table: *const SnapshotTable,
}
/// Original snapshot operations used by the reached AppOps initialization path.
#[repr(C)]
pub struct SnapshotTable {
    /// Visits the immutable package map; callback arguments are borrowed for each call.
    pub packages: unsafe extern "C" fn(*mut c_void, PackageEntry, *mut c_void),
    /// Consumes the snapshot reference in its allocating image.
    pub release: unsafe extern "C" fn(*mut c_void),
}
/// Synchronous result transferring a view only on success, otherwise borrowing original status.
pub type SnapshotResult = unsafe extern "C" fn(*mut c_void, SnapshotView, StatusRef);
/// PackageManagerLocal's original owner interface, limited to reached consumers.
#[repr(C)]
pub struct PackageManagerLocalTable {
    /// Acquires snapshotComputer(false), without substituting a live view.
    pub unfiltered: unsafe extern "C" fn(*mut c_void, SnapshotResult, *mut c_void),
}
/// Publishes the original PackageManagerLocalImpl reference, consuming it also on rejection.
/// # Safety
/// Context/table refer to the same thread-safe original PMS owner. The provider image must
/// remain loaded through all registry and snapshot leases; release consumes context once.
pub unsafe fn publish(context: *mut c_void, table: &'static PackageManagerLocalTable,
    release: unsafe extern "C" fn(*mut c_void)) -> Result<(), DuplicateManager> {
    native_local_manager_registry::add_manager(NAME, context,
        (table as *const PackageManagerLocalTable).cast(), release)
}
#[derive(Clone)]
/// Retained local-manager reference; contains no Package state or private registry.
pub struct PackageManagerLocal(Arc<LocalManager>);
impl PackageManagerLocal {
    /// Original nullable lookup, without a readiness gate or Binder round trip.
    pub fn get() -> Option<Self> { LocalManager::get(NAME).map(|value| Self(Arc::new(value))) }
    /// Obtains the original immutable unfiltered snapshot.
    pub fn unfiltered_snapshot(&self) -> binder::Result<UnfilteredSnapshot> {
        unsafe extern "C" fn receive(output: *mut c_void, view: SnapshotView, status: StatusRef) {
            *output.cast::<Option<binder::Result<UnfilteredSnapshot>>>() =
                Some(status.copy_result().map(|()| UnfilteredSnapshot(view)));
        }
        let mut result = None;
        unsafe { (self.0.table::<PackageManagerLocalTable>().unfiltered)(self.0.context(),
            receive, (&mut result as *mut Option<binder::Result<UnfilteredSnapshot>>).cast()); }
        result.expect("paired PackageManagerLocal snapshot callback")
    }
}
/// Scoped original unfiltered view. Drop implements the reached try-with-resources close;
/// Rust ownership prevents use after close, without a second live Package state.
pub struct UnfilteredSnapshot(SnapshotView);
impl UnfilteredSnapshot {
    /// Iterates the same immutable package map on each call without extending borrowed lifetimes.
    pub fn for_each_package(&self, visitor: &mut dyn FnMut(u32, &str)) {
        unsafe extern "C" fn entry(output: *mut c_void, name: *const u8, len: usize, app_id: u32) {
            let visitor = &mut *output.cast::<&mut dyn FnMut(u32, &str)>();
            let name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, len));
            visitor(app_id, name);
        }
        let mut visitor = visitor;
        unsafe { ((*self.0.table).packages)(self.0.context, entry,
            (&mut visitor as *mut &mut dyn FnMut(u32, &str)).cast()); }
    }
}
impl Drop for UnfilteredSnapshot {
    fn drop(&mut self) { unsafe { ((*self.0.table).release)(self.0.context); } }
}

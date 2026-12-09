// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! SurfaceControl.Transaction's original mReparentedSurfaces container.
//! Both local and original process-global Transactions use this value; no registry/state here.

#[cfg(not(native_framework_libcore))]
extern crate self as native_surface_control_reparent_state;

use native_monitor_client::Monitor;
use std::sync::Arc;

/// Same original SurfaceControl wrapper and its mLock, not another native strong object.
pub trait ReparentedSurfaceReference: Send + Sync {
    /// Original object identity, translated from a pure VM identity to this Native object.
    fn object_identity(&self) -> usize;
    /// Original per-SurfaceControl mLock.
    fn reparent_monitor(&self) -> &Monitor;
}
/// Original map item retains both wrapper references through apply/merge/close.
pub struct ReparentedSurface {
    /// Same original child.
    pub child: Arc<dyn ReparentedSurfaceReference>,
    /// Same nullable original parent.
    pub parent: Option<Arc<dyn ReparentedSurfaceReference>>,
}
/// Original per-Transaction map. No static state; global instance remains in its original owner.
pub struct ReparentedSurfaces(Vec<ReparentedSurface>);
impl ReparentedSurfaces {
    /// Empty constructor state.
    pub const fn new() -> Self { Self(Vec::new()) }
    /// Original put: repeated child replaces its parent and retains the same wrappers.
    /// Return a retired parent to release after the original global's storage borrow ends.
    pub fn put(&mut self, child: Arc<dyn ReparentedSurfaceReference>,
        parent: Option<Arc<dyn ReparentedSurfaceReference>>)
        -> Option<Arc<dyn ReparentedSurfaceReference>> {
        let key = child.object_identity();
        match self.0.binary_search_by_key(&key, |entry| entry.child.object_identity()) {
            Ok(index) => std::mem::replace(&mut self.0[index].parent, parent),
            Err(index) => { self.0.insert(index, ReparentedSurface { child, parent }); None },
        }
    }
    /// Original putAll, then clear the other transaction before nativeMerge.
    pub fn merge(&mut self, other: &mut Self) -> Vec<Arc<dyn ReparentedSurfaceReference>> {
        let mut retired = Vec::new();
        for entry in std::mem::take(&mut other.0) {
            if let Some(parent) = self.put(entry.child, entry.parent) { retired.push(parent); }
        }
        retired
    }
    /// Last map entry, in the original reverse traversal. Callers release storage guards
    /// before taking this child's monitor or dropping any original wrapper references.
    pub fn take_last(&mut self) -> Option<ReparentedSurface> { self.0.pop() }
    /// Original clear/close discards wrapper references without notification.
    pub fn clear(&mut self) { self.0.clear(); }
}
impl Default for ReparentedSurfaces { fn default() -> Self { Self::new() } }

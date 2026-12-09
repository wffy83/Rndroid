// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque access to the same Context-cached NetworkStatsManager instance across images.
use native_application_abi::Reference;
use std::ffi::c_void;
use std::ptr::NonNull;

#[path = "usage_abi.rs"]
pub mod usage_abi;
#[path = "usage_client.rs"]
mod usage_client;
pub use usage_client::{UsageCallback, UsageExecutor, UsageRequest, UsageTask};

extern "C" {
    fn native_network_stats_manager_retain(manager: *const c_void);
    fn native_network_stats_manager_release(manager: *const c_void);
    fn native_network_stats_manager_set_poll_on_open(manager: *const c_void, enabled: bool);
}

/// The original manager; clones retain its Context, service and flags, not copies of the flags.
pub struct NetworkStatsManager(NonNull<c_void>);
unsafe impl Send for NetworkStatsManager {}
unsafe impl Sync for NetworkStatsManager {}
impl NetworkStatsManager {
    /// Borrows this original API object as an opaque retained reference, not its service field.
    pub fn reference(&self) -> Reference {
        unsafe { native_network_stats_manager_retain(self.0.as_ptr()); }
        unsafe { Reference::from_raw_parts( self.0.as_ptr(), native_network_stats_manager_retain,
            native_network_stats_manager_release ) }
    }
    /// Retains the actual Context factory result; it never constructs another manager.
    pub fn from_reference(reference: &Reference) -> Self {
        let owned = reference.clone();
        let manager = Self(NonNull::new(owned.as_ptr().cast_mut()).expect("NetworkStatsManager reference"));
        std::mem::forget(owned);
        manager
    }
    /// Original setPollOnOpen affects later statistics sessions on this same manager.
    pub fn set_poll_on_open(&self, enabled: bool) {
        unsafe { native_network_stats_manager_set_poll_on_open(self.0.as_ptr(), enabled) };
    }
}
impl Clone for NetworkStatsManager {
    fn clone(&self) -> Self {
        unsafe { native_network_stats_manager_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for NetworkStatsManager {
    fn drop(&mut self) { unsafe { native_network_stats_manager_release(self.0.as_ptr()) }; }
}

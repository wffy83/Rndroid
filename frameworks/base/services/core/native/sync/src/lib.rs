// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SyncStorageEngine's state and streaming restoration, owned by the original SyncManager.
//!
//! The owner publishes the original partial singleton before resource/disk restoration,
//! and reads accounts, legacy status/proto, then legacy statistics/proto. Context source
//! pairing and RegisteredServicesCache remain necessary before SyncManager can be ready.

pub mod accounts;
mod status;
mod legacy;
mod persistence;
pub mod owner;
pub mod manager;
pub mod execution;
pub mod job_service;
mod operation;
pub mod restore_sources;
pub mod logger;
pub use persistence::StorageError;
pub use operation::PersistedSyncOperation;

use crate::native_account_state::Account;
use native_framework::native_bundle::Bundle;
use std::collections::BTreeMap;

#[derive(Clone, Eq, PartialEq)]
/// Concrete account/provider/user identity restored by SyncStorageEngine.
pub struct EndPoint {
    /// Account identity; access ID is not part of equality.
    pub account: Account,
    /// Provider authority name, including the original restored null value.
    pub provider: Option<String>,
    /// Android user identifier.
    pub user_id: i32,
}
impl std::fmt::Debug for EndPoint {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut fields = out.debug_struct("EndPoint");
        fields.field("account", &self.account);
        match &self.provider {
            Some(provider) => { fields.field("provider", provider); },
            None => { fields.field("provider", &Option::<String>::None); },
        }
        fields.field("user_id", &self.user_id).finish()
    }
}

// Only at a still non-nullable Native consumer boundary, never at restoration.
// This reports its explicit P1; it is NOT the original API's null rejection.
pub(in crate::sync_storage) fn paired_string_argument<'a>(value: Option<&'a str>, consumer: &str)
    -> Result<&'a str, native_framework::native_handler_runtime::CallbackFailure> {
    value.ok_or_else(|| native_framework::native_handler_runtime::CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Unsupported,
            format!("NOT_IMPLEMENTED: {consumer} nullable String input"))))
}

#[derive(Clone)]
pub(in crate::sync_storage) struct PeriodicSync {
    pub extras: Bundle,
    #[allow(dead_code)] // Restored OS-upgrade periodic state; SyncManager's job consumer is not paired yet.
    pub period: i64,
    #[allow(dead_code)] // Must survive restore until the same periodic listener consumes it.
    pub flex: i64,
}

#[derive(Clone)]
pub(in crate::sync_storage) struct AuthorityInfo {
    pub target: EndPoint,
    pub ident: i32,
    pub enabled: bool,
    pub syncable: i32,
    #[allow(dead_code)] // Original authority state; reconnect/scheduling consumers remain unpaired.
    pub backoff_time: i64,
    #[allow(dead_code)] // Retained alongside backoff_time; not reconstructed from job state.
    pub backoff_delay: i64,
    #[allow(dead_code)] // Original delayUntil value, consumed by later SyncManager scheduling.
    pub delay_until: i64,
    pub periodic_syncs: Vec<PeriodicSync>,
}

impl AuthorityInfo {
    fn new(target: EndPoint, ident: i32) -> Self {
        // No listener is installed during initial accounts.xml restoration. The AOSP
        // defaultInitialisation no longer inserts a daily PeriodicSync into this list.
        Self { target, ident, enabled: false, syncable: -1, backoff_time: -1,
            backoff_delay: -1, delay_until: 0, periodic_syncs: Vec::new() }
    }
}

/// The original mAuthorities lock covers every field below. The containing SyncManager
/// must retain this state even when an XML parse catches a failure after a valid prefix.
pub(in crate::sync_storage) struct SyncStorageEngine {
    files: Option<std::sync::Arc<persistence::StorageFiles>>,
    handler: Option<native_framework::native_handler_runtime::Handler>,
    pub authorities: BTreeMap<i32, AuthorityInfo>,
    // Original mAccounts/AccountInfo.authorities: an index into the same mAuthorities,
    // not copied AuthorityInfo state. Its removal precedes the removal listener.
    pub account_authorities: BTreeMap<(String, String, i32), BTreeMap<Option<String>, i32>>,
    pub next_authority_id: i32,
    pub sync_random_offset: i32,
    pub master_sync_automatically: BTreeMap<i32, bool>,
    pub default_master_sync_automatically: bool,
    pub grant_sync_adapters_account_access: bool,
    pub sync_status: BTreeMap<i32, status::SyncStatusInfo>,
    pub day_stats: [Option<status::DayStats>; 28],
    pub is_job_namespace_migrated: bool,
    pub is_job_attribution_fixed: bool,
    pub is_clock_valid: bool,
    pub current_syncs: BTreeMap<i32, Vec<std::sync::Arc<owner::SyncInfo>>>,
    pub history: Vec<owner::SyncHistoryItem>,
    pub next_history_id: i32,
    pub year: i32,
    pub year_in_days: i32,
}

impl SyncStorageEngine {
    /// Fields only, before constructor I/O. This is deliberately not a readiness/restore API.
    pub fn new_unrestored(default_master_sync_automatically: bool) -> Self {
        Self { files: None, handler: None, authorities: BTreeMap::new(), account_authorities: BTreeMap::new(), next_authority_id: 0, sync_random_offset: 0,
            master_sync_automatically: BTreeMap::new(), default_master_sync_automatically,
            grant_sync_adapters_account_access: false, sync_status: BTreeMap::new(),
            day_stats: std::array::from_fn(|_| None), is_job_namespace_migrated: false,
            is_job_attribution_fixed: false, is_clock_valid: false,
            current_syncs: BTreeMap::new(), history: Vec::new(), next_history_id: 0,
            year: 0, year_in_days: 0 }
    }

    pub fn should_grant_sync_adapters_account_access(&self) -> bool {
        self.grant_sync_adapters_account_access
    }

    pub(in crate::sync_storage) fn authority_for_target(&self, target: &EndPoint) -> Option<i32> {
        self.account_authorities.get(&Self::account_key(target))?.get(&target.provider).copied()
    }

    pub(in crate::sync_storage) fn account_key(target: &EndPoint) -> (String, String, i32) {
        (target.account.name.clone(), target.account.account_type.clone(), target.user_id)
    }
    pub(in crate::sync_storage) fn prepare_account(&mut self, target: &EndPoint) {
        self.account_authorities.entry(Self::account_key(target)).or_default();
    }
    pub(in crate::sync_storage) fn index_authority(&mut self, target: &EndPoint, id: i32) {
        self.account_authorities.entry(Self::account_key(target)).or_default()
            .insert(target.provider.clone(), id);
    }
    pub(in crate::sync_storage) fn unindex_authority(&mut self, target: &EndPoint) -> Option<i32> {
        self.account_authorities.get_mut(&Self::account_key(target))?.remove(&target.provider)
    }

    pub(in crate::sync_storage) fn get_or_create_authority(&mut self, target: EndPoint, mut ident: i32) -> i32 {
        if let Some(id) = self.authority_for_target(&target) { return id; }
        self.prepare_account(&target);
        if ident < 0 {
            ident = self.next_authority_id;
            self.next_authority_id = self.next_authority_id.wrapping_add(1);
        }
        self.authorities.insert(ident, AuthorityInfo::new(target.clone(), ident));
        self.index_authority(&target, ident);
        ident
    }
}

pub(in crate::sync_storage) fn calculate_default_flex_time(period: i64) -> i64 {
    if period < 5 { 0 } else { ((period.min(86_400) as f64) * 0.04) as i64 }
}

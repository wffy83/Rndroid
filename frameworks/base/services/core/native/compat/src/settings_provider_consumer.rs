// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PlatformCompat-owned raw change gate consumed by the SettingsProvider V2 image.
//!
//! The source preserves `PlatformCompat.isChangeEnabledByUid`: Package supplies the UID's
//! applications, CompatConfig evaluates target-SDK defaults and overrides, and ChangeReporter
//! records each result. SettingsProvider retains the policy that decides when to ask.

use super::{CompatAuthority, CompatError};
use std::fmt;
use std::sync::{Arc, Weak};

#[derive(Clone)]
struct SettingsProviderCompatAuthorityIdentity(Weak<CompatAuthority>);

impl fmt::Debug for SettingsProviderCompatAuthorityIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SettingsProviderCompatAuthorityIdentity")
    }
}

impl PartialEq for SettingsProviderCompatAuthorityIdentity {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SettingsProviderCompatAuthorityIdentity {}

/// One immutable result of API-34 `PlatformCompat.isChangeEnabledByUid`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettingsProviderCompatChangeProjection {
    authority_identity: SettingsProviderCompatAuthorityIdentity,
    compat_generation: u64,
    change_id: u64,
    uid: u32,
    enabled: bool,
}

impl SettingsProviderCompatChangeProjection {
    /// Nonzero CompatConfig generation under which the result was evaluated and reported.
    pub fn compat_generation(&self) -> u64 {
        self.compat_generation
    }

    /// Exact unsigned V2 callback input, validated to fit Android's signed `long`.
    pub fn change_id(&self) -> u64 {
        self.change_id
    }

    /// Exact full Android UID whose installed package set was evaluated.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// Combined API-34 result; every package sharing the UID must have the change enabled.
    pub fn enabled(&self) -> bool {
        self.enabled
    }
}

/// Cloneable in-process source over the one published PlatformCompat authority.
///
/// It creates no Binder proxy, thread, cache, registry, or secondary compatibility state.
#[derive(Clone)]
pub struct SettingsProviderCompatFactsSource {
    authority: Arc<CompatAuthority>,
}

impl SettingsProviderCompatFactsSource {
    pub(crate) fn new(authority: Arc<CompatAuthority>) -> Self {
        Self { authority }
    }

    /// Evaluates SettingsProvider's raw V2 callback using an explicit affected UID.
    ///
    /// Missing Package readiness and every owner error are propagated. An unknown UID retains
    /// PlatformCompat's configured default change value; it is not an error or a host fallback.
    pub fn is_compat_change_enabled(
        &self,
        change_id: u64,
        uid: u32,
    ) -> Result<SettingsProviderCompatChangeProjection, String> {
        let signed_change_id = i64::try_from(change_id)
            .map_err(|_| format!("compat change ID {change_id} exceeds Android long"))?;
        let signed_uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed range"))?;
        let (compat_generation, enabled) = self
            .authority
            .settings_provider_change_enabled(signed_change_id, signed_uid)
            .map_err(|error| error.to_string())?;
        Ok(SettingsProviderCompatChangeProjection {
            authority_identity: SettingsProviderCompatAuthorityIdentity(Arc::downgrade(
                &self.authority,
            )),
            compat_generation,
            change_id,
            uid,
            enabled,
        })
    }

    /// Revalidates the same boot instance and CompatConfig generation immediately before use.
    pub fn projection_is_current(
        &self,
        projection: &SettingsProviderCompatChangeProjection,
    ) -> Result<bool, String> {
        if projection.compat_generation == 0
            || !Weak::ptr_eq(
                &projection.authority_identity.0,
                &Arc::downgrade(&self.authority),
            )
        {
            return Ok(false);
        }
        self.authority
            .settings_provider_generation_is_current(projection.compat_generation)
            .map_err(|error| error.to_string())
    }
}

impl CompatAuthority {
    fn settings_provider_change_enabled(
        &self,
        change_id: i64,
        uid: i32,
    ) -> Result<(u64, bool), CompatError> {
        let _mutation = self.mutation_lock.lock();
        if !self
            .package_state_reconciled
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err(CompatError::NotReady(
                "Package state and persisted overrides have not been reconciled".to_owned(),
            ));
        }
        let generation = self.generation();
        if generation == 0 {
            return Err(CompatError::Failed(
                "PlatformCompat generation is zero".to_owned(),
            ));
        }
        let enabled = self.is_change_enabled_by_uid(change_id, uid)?;
        if self.generation() != generation {
            return Err(CompatError::Failed(
                "PlatformCompat generation changed during SettingsProvider query".to_owned(),
            ));
        }
        Ok((generation, enabled))
    }

    fn settings_provider_generation_is_current(
        &self,
        generation: u64,
    ) -> Result<bool, CompatError> {
        let _mutation = self.mutation_lock.lock();
        if generation == 0
            || !self
                .package_state_reconciled
                .load(std::sync::atomic::Ordering::Acquire)
        {
            return Ok(false);
        }
        Ok(self.generation() == generation)
    }
}

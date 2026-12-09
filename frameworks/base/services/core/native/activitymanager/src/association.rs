// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ActivityManager-owned package association restrictions.
//!
//! Android 14 seeds this mutable AMS state from the process-shared SystemConfig snapshot and
//! refreshes the debuggable bit on package replacement. Package remains the authority for package
//! facts; AMS owns the restriction and the `BIND_RESTRICT_ASSOCIATIONS` mutation.

use super::services::ServiceAssociationSource;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::{ComponentName, Intent};
use crate::native_system_config::SystemConfig;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

const SYSTEM_APP_ID: u32 = 1_000;
const PER_USER_RANGE: u32 = 100_000;

/// Package-owned fact used when AMS constructs or refreshes an association restriction.
pub trait ActivityManagerAssociationPackageSource: Send + Sync + 'static {
    /// Current manifest debuggable bit, or `false` when the package is absent.
    fn is_package_debuggable(&self, package_name: &str) -> Result<bool, String>;
}

/// IntentFirewall service decision. The implementation remains a separate AMS sub-owner.
pub trait ActivityManagerIntentFirewallSource: Send + Sync + 'static {
    /// Applies Android 14 service rules against the resolved component and receiving UID.
    #[allow(clippy::too_many_arguments)]
    fn check_service(
        &self,
        component: &ComponentName,
        intent: &Intent,
        calling_pid: i32,
        calling_uid: u32,
        receiving_uid: u32,
    ) -> Result<bool, CallbackFailure>;
}

#[derive(Clone)]
struct PackageAssociationInfo {
    allowed_packages: BTreeSet<String>,
    debuggable: bool,
}

/// The mutable association map guarded by the AMS global-policy boundary.
#[derive(Clone)]
pub struct ActivityManagerAssociationAuthority {
    inner: Arc<ActivityManagerAssociationInner>,
}

struct ActivityManagerAssociationInner {
    associations: Mutex<BTreeMap<String, PackageAssociationInfo>>,
    packages: Arc<dyn ActivityManagerAssociationPackageSource>,
}

impl ActivityManagerAssociationAuthority {
    /// Reconstructs `ensureAllowedAssociations()` from the one shared SystemConfig snapshot.
    pub fn from_system_config(
        config: &SystemConfig,
        packages: Arc<dyn ActivityManagerAssociationPackageSource>,
    ) -> Result<Self, String> {
        let mut associations = BTreeMap::new();
        for (package_name, allowed_packages) in config.allowed_associations() {
            associations.insert(
                package_name.clone(),
                PackageAssociationInfo {
                    allowed_packages: allowed_packages.clone(),
                    debuggable: packages.is_package_debuggable(package_name)?,
                },
            );
        }
        Ok(Self {
            inner: Arc::new(ActivityManagerAssociationInner {
                associations: Mutex::new(associations),
                packages,
            }),
        })
    }

    /// Applies `validateAssociationAllowedLocked` while the caller owns its AMS transaction.
    pub fn is_allowed(
        &self,
        first_package: &str,
        first_uid: u32,
        second_package: &str,
        second_uid: u32,
    ) -> bool {
        let Ok(first_uid) = i32::try_from(first_uid) else {
            return false;
        };
        self.is_allowed_signed(Some(first_package), first_uid, second_package, second_uid)
    }

    /// Signed/null variant consumed by `BroadcastRecord` policy.
    ///
    /// Android's synthetic initial-sticky record uses UID -1 and a null package. ArrayMap accepts
    /// that null key: an unrestricted side remains allowed, while a restricted target does not
    /// find null in its allowlist.
    pub fn is_allowed_signed(
        &self,
        first_package: Option<&str>,
        first_uid: i32,
        second_package: &str,
        second_uid: u32,
    ) -> bool {
        let Ok(second_uid) = i32::try_from(second_uid) else {
            return false;
        };
        if first_uid == second_uid
            || first_uid % PER_USER_RANGE as i32 == SYSTEM_APP_ID as i32
            || second_uid % PER_USER_RANGE as i32 == SYSTEM_APP_ID as i32
        {
            return true;
        }
        let associations = lock_unpoisoned(&self.inner.associations);
        association_allows(&associations, first_package, Some(second_package))
            && association_allows(&associations, Some(second_package), first_package)
    }

    /// Mirrors `requireAllowedAssociationsLocked`: a newly restricted package is non-debuggable.
    pub fn require(&self, package_name: &str) {
        lock_unpoisoned(&self.inner.associations)
            .entry(package_name.to_owned())
            .or_insert_with(|| PackageAssociationInfo {
                allowed_packages: BTreeSet::new(),
                debuggable: false,
            });
    }

    /// Refreshes the sole mutable package fact after `ACTION_PACKAGE_REPLACED`.
    pub fn package_replaced(&self, package_name: &str) -> Result<(), String> {
        let debuggable = self.inner.packages.is_package_debuggable(package_name)?;
        if let Some(info) = lock_unpoisoned(&self.inner.associations).get_mut(package_name) {
            info.debuggable = debuggable;
        }
        Ok(())
    }
}

/// Exact composition of AMS association state and its separate IntentFirewall owner.
pub struct ActivityManagerServiceSecurityPolicy {
    associations: ActivityManagerAssociationAuthority,
    firewall: Arc<dyn ActivityManagerIntentFirewallSource>,
}

impl ActivityManagerServiceSecurityPolicy {
    /// Connects the two existing AMS policy owners without copying either authority.
    pub fn new(
        associations: ActivityManagerAssociationAuthority,
        firewall: Arc<dyn ActivityManagerIntentFirewallSource>,
    ) -> Self {
        Self {
            associations,
            firewall,
        }
    }
}

impl ServiceAssociationSource for ActivityManagerServiceSecurityPolicy {
    fn is_association_allowed(
        &self,
        calling_package: &str,
        calling_uid: u32,
        target_package: &str,
        target_uid: u32,
    ) -> Result<bool, String> {
        Ok(self
            .associations
            .is_allowed(calling_package, calling_uid, target_package, target_uid))
    }

    fn require_allowed_associations(&self, package_name: &str) -> Result<(), String> {
        self.associations.require(package_name);
        Ok(())
    }

    fn firewall_allows(
        &self,
        component: &ComponentName,
        intent: &Intent,
        calling_pid: i32,
        calling_uid: u32,
        receiving_uid: u32,
    ) -> Result<bool, CallbackFailure> {
        self.firewall
            .check_service(component, intent, calling_pid, calling_uid, receiving_uid)
    }
}

fn association_allows(
    associations: &BTreeMap<String, PackageAssociationInfo>,
    restricted_package: Option<&str>,
    other_package: Option<&str>,
) -> bool {
    let Some(restricted_package) = restricted_package else {
        return true;
    };
    associations.get(restricted_package).map_or(true, |info| {
        info.debuggable
            || other_package.map_or(false, |other| info.allowed_packages.contains(other))
    })
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

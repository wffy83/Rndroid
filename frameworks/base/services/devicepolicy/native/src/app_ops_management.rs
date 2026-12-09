// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DevicePolicy's narrow API-34 reset-op local-service projection.
//!
//! This module deliberately contains no AppOps dependency.  It owns the
//! `DevicePolicyManagerInternal.supportsResetOp/resetOp` side of the boundary; Integration may
//! adapt this endpoint to AppOps' management contract without making DevicePolicy import that
//! contract or retain an AppOps mode.

use super::{require_recovered_local_service, ProductionState};
use std::sync::{Arc, Mutex, MutexGuard};

// `AppOpsManager.OP_INTERACT_ACROSS_PROFILES`.  This is the sole operation recognized by
// `DevicePolicyManagerInternal.supportsResetOp` in Android 14.
const OP_INTERACT_ACROSS_PROFILES: u32 = 93;

/// The two semantic reset outcomes chosen by DPMS before handing work to CrossProfileApps.
///
/// DevicePolicy never holds an AppOps numeric mode. CrossProfileApps maps `Default` through its
/// own current AppOps catalog and applies the mode under the original Binder identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DevicePolicyInteractAcrossProfilesResetMode {
    /// The package is a DPMS resource-default cross-profile package.
    Allowed,
    /// The package must receive CrossProfileApps' current AppOps default mode.
    Default,
}

/// DPMS's live resource/configuration fact for `getDefaultCrossProfilePackages()`.
///
/// It must consult both API-34 `R.array.cross_profile_apps` and
/// `R.array.vendor_cross_profile_apps` for every query. The adapter retains no package list or
/// owner/profile snapshot.
pub trait DevicePolicyAppOpsResetDefaultsSource: Send + Sync {
    /// Fails unless the current RRO-resolved generation can supply both API-34 arrays.
    ///
    /// AppOps calls `supportsResetOp` before it starts publishing reset mutations, so this check
    /// prevents a known missing/stale Resources edge from becoming a partial reset later.
    fn ensure_default_cross_profile_packages_ready(&self) -> Result<(), String>;

    /// Whether `package_name` is in the current DPMS default cross-profile package set.
    fn is_default_cross_profile_package(&self, package_name: &str) -> Result<bool, String>;

    /// Current union of the two arrays, matching DPMS's `HashSet` duplicate removal.
    fn default_cross_profile_packages(&self) -> Result<Vec<String>, String>;
}

/// Construction-time binding for DPMS's framework-resource default package facts.
///
/// API 34 obtains both arrays from its real `Context` resources. D04 does not yet expose those
/// two RRO-resolved arrays to the current D01-D03 host, so that host must select the typed
/// unavailable gate rather than inject an empty list or a local resource substitute. Once D04
/// owns the live projection, `Available` retains that source and still performs every membership
/// query against it instead of copying the package set into DevicePolicy.
#[derive(Clone)]
pub enum DevicePolicyAppOpsResetDefaultsBinding {
    Available(Arc<dyn DevicePolicyAppOpsResetDefaultsSource>),
    UnavailableUntilFrameworkResources,
}

impl DevicePolicyAppOpsResetDefaultsBinding {
    pub(in crate::native_device_policy_service) fn require_available(&self) -> Result<(), String> {
        match self {
            Self::Available(source) => source.ensure_default_cross_profile_packages_ready(),
            Self::UnavailableUntilFrameworkResources => Err(
                "DevicePolicy default cross-profile packages require the live Framework Resources \
                 projection"
                    .to_owned(),
            ),
        }
    }

    pub(in crate::native_device_policy_service) fn is_default_cross_profile_package(
        &self,
        package_name: &str,
    ) -> Result<bool, String> {
        match self {
            Self::Available(source) => source.is_default_cross_profile_package(package_name),
            Self::UnavailableUntilFrameworkResources => {
                self.require_available()?;
                unreachable!("unavailable Framework Resources binding returned success")
            }
        }
    }

    pub(in crate::native_device_policy_service) fn default_cross_profile_packages(&self) -> Result<Vec<String>, String> {
        match self {
            Self::Available(source) => source.default_cross_profile_packages(),
            Self::UnavailableUntilFrameworkResources => {
                self.require_available()?;
                unreachable!("unavailable Framework Resources binding returned success")
            }
        }
    }
}

/// CrossProfileApps' one local `setInteractAcrossProfilesAppOp` effect.
///
/// This source is attached only after its existing `CrossProfileAppsInternal` local service is
/// published. Implementations must preserve the Binder identity active at this call; DevicePolicy
/// deliberately neither clears nor substitutes it.
pub trait DevicePolicyAppOpsResetCrossProfileSource: Send + Sync {
    /// Applies the selected reset outcome for the requested package and user.
    fn set_interact_across_profiles_app_op(
        &self,
        package_name: &str,
        mode: DevicePolicyInteractAcrossProfilesResetMode,
        user_id: i32,
    ) -> Result<(), String>;
}

/// Process-local DPMS endpoint which Integration adapts to its AppOps management boundary.
///
/// The adapter belongs to the same recovered DevicePolicy composition and holds only a live DPMS
/// resource source plus the one published CrossProfileApps endpoint. It owns no AppOps state,
/// worker, cache, or Binder identity scope.
#[derive(Clone)]
pub struct NativeDevicePolicyAppOpsManagementAdapter {
    defaults: DevicePolicyAppOpsResetDefaultsBinding,
    cross_profile: Arc<Mutex<Option<Arc<dyn DevicePolicyAppOpsResetCrossProfileSource>>>>,
    publication: Arc<Mutex<ProductionState>>,
}

impl NativeDevicePolicyAppOpsManagementAdapter {
    pub(in crate::native_device_policy_service) fn new(
        defaults: DevicePolicyAppOpsResetDefaultsBinding,
        publication: Arc<Mutex<ProductionState>>,
    ) -> Self {
        Self {
            defaults,
            cross_profile: Arc::new(Mutex::new(None)),
            publication,
        }
    }

    /// Attaches the one published `CrossProfileAppsInternal` endpoint exactly once.
    ///
    /// Before this attachment, `supports_reset_op` returns `false` for the managed operation,
    /// exactly like API 34's null `LocalServices.getService(CrossProfileAppsInternal.class)`.
    pub fn attach_cross_profile_apps(
        &self,
        cross_profile: Arc<dyn DevicePolicyAppOpsResetCrossProfileSource>,
    ) -> Result<(), String> {
        // DevicePolicyManagerInternal is installed during the DPMS constructor after owner
        // recovery, independently of Lifecycle.onStart's public Binder registration. The real
        // SystemServer starts CrossProfileApps later, but keeping this as a recovered-local gate
        // preserves that authority boundary even during a Binder publication retry.
        require_recovered_local_service(&self.publication)?;
        let mut current = lock_cross_profile(&self.cross_profile)?;
        if current.is_some() {
            return Err(
                "DevicePolicy CrossProfileApps reset endpoint was attached more than once"
                    .to_owned(),
            );
        }
        *current = Some(cross_profile);
        Ok(())
    }

    /// API-34 `DevicePolicyManagerInternal.supportsResetOp`.
    pub fn supports_reset_op(&self, code: u32) -> Result<bool, String> {
        if code != OP_INTERACT_ACROSS_PROFILES {
            return Ok(false);
        }
        // The local service exists after recovery and before the public DevicePolicy Binder. A
        // later fatal phase failure is still rejected so a retained Arc cannot advertise a dead
        // composition. CrossProfileApps remains the nullable LocalServices lookup from API 34.
        require_recovered_local_service(&self.publication)?;
        if lock_cross_profile(&self.cross_profile)?.is_none() {
            return Ok(false);
        }
        // Returning false here would let AppOps reset this DPM-owned operation itself. Missing
        // Resources is not the API-34 nullable CrossProfileApps case, so preserve it as an
        // explicit fail-closed external gate.
        self.defaults.require_available()?;
        Ok(true)
    }

    /// API-34 `DevicePolicyManagerInternal.resetOp`.
    ///
    /// The API has no DevicePolicy owner/profile lookup: it selects `MODE_ALLOWED` only for the
    /// current resource-default package set, otherwise CrossProfileApps' own default mode. A
    /// non-null requested package and its user are forwarded unchanged, and the current Binder
    /// identity stays in force for CrossProfileApps to capture.
    pub fn reset_op(
        &self,
        code: u32,
        requested_package_name: Option<&str>,
        requested_user_id: i32,
    ) -> Result<(), String> {
        if code != OP_INTERACT_ACROSS_PROFILES {
            return Err(format!("Unsupported op for DPM reset: {code}"));
        }
        require_recovered_local_service(&self.publication)?;
        let cross_profile = lock_cross_profile(&self.cross_profile)?
            .clone()
            .ok_or_else(|| {
                "DevicePolicy reset requires published CrossProfileAppsInternal".to_owned()
            })?;

        // AppOps' API-34 all-package reset forwards its nullable request package, rather than the
        // package currently being traversed. The resource-derived default package list does not
        // match null and CrossProfileApps then finds no installed null-named package in any
        // profile, making the call an observable no-op. Preserve that result without inventing a
        // non-null package or forcing the host bridge to manufacture one.
        let Some(package_name) = requested_package_name else {
            return Ok(());
        };
        let mode = if self
            .defaults
            .is_default_cross_profile_package(package_name)?
        {
            DevicePolicyInteractAcrossProfilesResetMode::Allowed
        } else {
            DevicePolicyInteractAcrossProfilesResetMode::Default
        };
        cross_profile.set_interact_across_profiles_app_op(package_name, mode, requested_user_id)
    }
}

fn lock_cross_profile(
    cross_profile: &Arc<Mutex<Option<Arc<dyn DevicePolicyAppOpsResetCrossProfileSource>>>>,
) -> Result<MutexGuard<'_, Option<Arc<dyn DevicePolicyAppOpsResetCrossProfileSource>>>, String> {
    cross_profile
        .lock()
        .map_err(|_| "DevicePolicy CrossProfileApps reset attachment lock is poisoned".to_owned())
}

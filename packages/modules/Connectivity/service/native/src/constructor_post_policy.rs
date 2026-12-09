// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ConnectivityService constructor from the NetworkPolicy listener through both ALL-user
//! receiver registrations. Earlier accepted listeners survive any later constructor failure.

use crate::connectivity_resources::{ConnectivityResourceValues, ConnectivityResourcesError};
use crate::constructor_policy::ConstructorPolicyStage;
use crate::constructor_receivers::ConstructorReceivers;
use crate::legacy_type_tracker::{LegacyFeatureError, LegacyTypeTracker};
use crate::request_authority::LiveNetworkAgentInfo;
use native_context_sdk::Error as Status;
use native_context_sdk::Error as ContextReceiverError;
use native_context_sdk::{UserManager as NativeContextUserManager};
use native_context_sdk::PowerWakeLock;
use std::error::Error;
use std::fmt;

const TAG: &str = "ConnectivityService";
const PARTIAL_WAKE_LOCK: i32 = 1;

/// Original operation that failed after the NPMS listener was registered.
#[derive(Debug)]
pub enum ConstructorPostPolicyError {
    /// Context PowerManager lookup failed.
    Power(Status),
    /// The nullable PowerManager was dereferenced for its first WakeLock.
    NullPowerManager,
    /// A PowerManager WakeLock validation or construction failed.
    WakeLock(Status),
    /// Legacy type features or Telephony data-capability query failed.
    LegacyType(LegacyFeatureError),
    /// The selected ConnectivityResources could not be read.
    Resources(ConnectivityResourcesError),
    /// Context PackageManager lookup failed.
    PackageManager(Status),
    /// A nullable PackageManager was dereferenced by loadSupportedTypes.
    NullPackageManager,
    /// Context UserManager lookup failed.
    UserManager(Status),
    /// The first or second User.ALL receiver registration failed.
    Receivers(ContextReceiverError),
}

impl fmt::Display for ConstructorPostPolicyError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Power(error)
            | Self::WakeLock(error)
            | Self::PackageManager(error)
            | Self::UserManager(error) => fmt::Display::fmt(error, output),
            Self::LegacyType(error) => fmt::Display::fmt(error, output),
            Self::Resources(error) => fmt::Display::fmt(error, output),
            Self::Receivers(error) => fmt::Display::fmt(error, output),
            Self::NullPowerManager => output.write_str("PowerManager was null"),
            Self::NullPackageManager => output.write_str("PackageManager was null"),
        }
    }
}

impl Error for ConstructorPostPolicyError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Power(error)
            | Self::WakeLock(error)
            | Self::PackageManager(error)
            | Self::UserManager(error) => Some(error),
            Self::LegacyType(error) => Some(error),
            Self::Resources(error) => Some(error),
            Self::Receivers(error) => Some(error),
            Self::NullPowerManager | Self::NullPackageManager => None,
        }
    }
}

impl ConstructorPostPolicyError {
    /// Preserves the original Throwable after any earlier accepted constructor registration.
    pub(crate) fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::Power(error) | Self::WakeLock(error) | Self::PackageManager(error)
                | Self::UserManager(error) | Self::Receivers(error) => error.into_callback_failure(),
            Self::Resources(error) => error.into_callback_failure(),
            Self::LegacyType(LegacyFeatureError::PackageManager(error)
                | LegacyFeatureError::Telephony(error)) => error.into_callback_failure(),
            other => native_handler_runtime::CallbackFailure::new(other),
        }
    }
}

/// Retains all original objects as later constructor slots continue; none are published here.
#[allow(dead_code)]
pub struct ConstructorPostPolicyStage {
    pub(crate) previous: ConstructorPolicyStage,
    pub(crate) transition_wake_lock: PowerWakeLock,
    pub(crate) pending_intent_wake_lock: PowerWakeLock,
    pub(crate) legacy_types: LegacyTypeTracker<LiveNetworkAgentInfo>,
    pub(crate) protected_networks: Vec<i32>,
    pub(crate) user_manager: Option<NativeContextUserManager>,
    pub(crate) receivers: ConstructorReceivers,
}

impl ConstructorPostPolicyStage {
    /// Original order: two distinct WakeLocks, supported legacy types, selected-resource
    /// protected list, UserManager, then User.ALL user and package receiver registrations.
    pub fn continue_from(
        previous: ConstructorPolicyStage,
    ) -> Result<Self, ConstructorPostPolicyError> {
        let context = &previous.prefix.context;
        let power_manager = context
            .power_manager()
            .map_err(ConstructorPostPolicyError::Power)?
            .ok_or(ConstructorPostPolicyError::NullPowerManager)?;
        let transition_wake_lock = power_manager
            .new_wake_lock(PARTIAL_WAKE_LOCK, TAG)
            .map_err(ConstructorPostPolicyError::WakeLock)?;
        let pending_intent_wake_lock = power_manager
            .new_wake_lock(PARTIAL_WAKE_LOCK, TAG)
            .map_err(ConstructorPostPolicyError::WakeLock)?;

        let mut legacy_types = LegacyTypeTracker::new();
        let package_manager = context
            .package_manager()
            .map_err(ConstructorPostPolicyError::PackageManager)?
            .ok_or(ConstructorPostPolicyError::NullPackageManager)?;
        legacy_types
            .load_supported_types(&package_manager, &previous.telephony)
            .map_err(ConstructorPostPolicyError::LegacyType)?;
        let mut protected_networks = Vec::new();
        let resources = previous
            .prefix
            .resources
            .get()
            .map_err(ConstructorPostPolicyError::Resources)?;
        let configured = ConnectivityResourceValues::new(&resources)
            .int_array(crate::resource_ids::CONFIG_PROTECTEDNETWORKS)
            .map_err(ConstructorPostPolicyError::Resources)?;
        for network_type in configured {
            if legacy_types.is_type_supported(network_type)
                && !protected_networks.contains(&network_type)
            {
                protected_networks.push(network_type);
            } else {
                native_log_output::error(
                    native_log_output::MAIN,
                    TAG,
                    &format!("Ignoring protectedNetwork {network_type}"),
                );
            }
        }

        let user_manager = context
            .user_manager()
            .map_err(ConstructorPostPolicyError::UserManager)?;
        let receivers =
            ConstructorReceivers::register(context, &previous.prefix.handler)
                .map_err(ConstructorPostPolicyError::Receivers)?;
        Ok(Self {
            previous,
            transition_wake_lock,
            pending_intent_wake_lock,
            legacy_types,
            protected_networks,
            user_manager,
            receivers,
        })
    }
}

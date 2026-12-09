// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NetworkAgentInfo constructor branch reached by CS's no-service sentinel. This
//! instance is never inserted into the live NetworkAgentInfo collection or visible to apps.

use crate::clat_coordinator::ClatCoordinator;
use crate::qos_callback_tracker::QosCallbackTracker;
use native_connectivity_manager_client::NetworkInfo;
use native_connectivity_network_values_client::{LinkProperties, NetworkAgentConfig, NetworkScore};
use native_context_sdk::{Context as NativeApplicationContext};
use native_network_client::Network;
use native_network_request_client::NetworkCapabilities;
use std::fmt;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const NET_CAPABILITY_NOT_METERED: i32 = 11;
const NET_CAPABILITY_VALIDATED: i32 = 16;
const TRANSPORT_CELLULAR: u64 = 1;
const TRANSPORT_VPN: u64 = 1 << 4;
const EXTERNAL_POLICIES_MASK: i64 = 0x0000_0000_ffff_fffd;

/// The original per-instance, service-computed score, separate from NetworkScore.
pub struct FullScore {
    policies: i64,
    keep_connected_reason: i32,
}

impl FullScore {
    fn initial(
        score: &NetworkScore,
        caps: &NetworkCapabilities,
        config: &NetworkAgentConfig,
    ) -> Result<Self, NoServiceAgentError> {
        let (_, external, keep_connected_reason) = score.fields();
        let (explicitly_selected, accept_unvalidated, _) = config.initial_fields();
        // NAI.setScore queries yieldToBadWiFi only if cellular. The constructor's default
        // NetworkCapabilities has no transport; a real cellular agent uses the separate live
        // constructor and must consult CS's actual MPT avoidBadWifi state.
        if caps.transport_bits() & TRANSPORT_CELLULAR != 0 {
            return Err(NoServiceAgentError::UnexpectedCellularSentinel);
        }
        let mut policies = external & EXTERNAL_POLICIES_MASK;
        if caps.has_capability(NET_CAPABILITY_VALIDATED) {
            policies |= 1_i64 << 63;
        }
        if caps.transport_bits() & TRANSPORT_VPN != 0 {
            policies |= 1_i64 << 61;
        }
        if explicitly_selected {
            policies |= 1_i64 << 60;
        }
        if accept_unvalidated {
            policies |= 1_i64 << 59;
        }
        if caps.has_capability(NET_CAPABILITY_NOT_METERED) {
            policies |= 1_i64 << 57;
        }
        Ok(Self {
            policies,
            keep_connected_reason,
        })
    }

    /// FullScore.getPolicies, including CS-managed constructor bits.
    pub fn policies(&self) -> i64 {
        self.policies
    }

    /// FullScore.getKeepConnectedReason.
    pub fn keep_connected_reason(&self) -> i32 {
        self.keep_connected_reason
    }
}

/// Original side effects that can fail while constructing the no-service NAI.
#[derive(Debug)]
pub enum NoServiceAgentError {
    /// The no-service value unexpectedly had a cellular transport and needs live MPT state.
    UnexpectedCellularSentinel,
    /// NetworkProperties.isCellular464XlatEnabled read failed.
    CellularClatProperty(native_system_properties::Error),
    /// ClatCoordinator holder allocation or its original WTF reporting failed.
    ClatMaps(native_handler_runtime::CallbackFailure),
    /// Original LinkProperties collection-initializer failure, before later arguments.
    LinkProperties(native_handler_runtime::CallbackFailure),
    /// Context.getPackageManager or its FEATURE_AUTOMOTIVE query failed.
    PackageManager(native_context_sdk::Error),
    /// Original Context.getPackageManager unexpectedly returned null.
    NullPackageManager,
}
impl fmt::Display for NoServiceAgentError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedCellularSentinel => {
                output.write_str("no-service NAI acquired cellular transport")
            }
            Self::CellularClatProperty(error) => {
                write!(output, "cellular 464xlat sysprop: {error}")
            }
            Self::ClatMaps(error) => write!(output, "ClatCoordinator BPF maps: {error}"),
            Self::LinkProperties(error) => write!(output, "NAI LinkProperties constructor: {error}"),
            Self::PackageManager(error) => write!(output, "NAI PackageManager: {error}"),
            Self::NullPackageManager => {
                output.write_str("NAI Context.getPackageManager returned null")
            }
        }
    }
}
impl std::error::Error for NoServiceAgentError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::CellularClatProperty(error) => Some(error),
            Self::ClatMaps(error) => Some(error),
            Self::LinkProperties(error) => Some(error),
            Self::PackageManager(error) => Some(error),
            Self::UnexpectedCellularSentinel | Self::NullPackageManager => None,
        }
    }
}

impl NoServiceAgentError {
    /// Transfers an original Clat reporting failure; other existing diagnostics stay typed.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::ClatMaps(error) | Self::LinkProperties(error) => error,
            other => native_handler_runtime::CallbackFailure::new(other),
        }
    }
}

/// Original no-service NAI object; not a replacement for the live-agent map or callbacks.
#[allow(dead_code)] // Retained by the complete CS constructor once its earlier owners are paired.
pub struct NoServiceNetworkAgentInfo {
    network: Network,
    network_info: NetworkInfo,
    link_properties: LinkProperties,
    capabilities: NetworkCapabilities,
    score: FullScore,
    config: NetworkAgentConfig,
    context: NativeApplicationContext,
    qos_callback_tracker: Arc<QosCallbackTracker>,
    clat: ClatCoordinator,
    factory_serial_number: i32,
    creator_uid: i32,
    linger_duration_ms: i32,
    creation_time_millis: i64,
    has_automotive_feature: bool,
}

impl NoServiceNetworkAgentInfo {
    /// Creates constructor arguments in ConnectivityService's original left-to-right order,
    /// then applies NAI's requireNonNull/score/Clat/clock/PackageManager sequence. Netd and
    /// DnsResolver are null for this sentinel by original design; the Clat map opens still run.
    pub fn new(
        context: NativeApplicationContext,
        linger_duration_ms: i32,
        qos_callback_tracker: Arc<QosCallbackTracker>,
    ) -> Result<Self, NoServiceAgentError> {
        let network = Network::new(52, false); // INetd.UNREACHABLE_NET_ID
        let network_info = NetworkInfo::no_service_sentinel();
        let link_properties = LinkProperties::new().map_err(NoServiceAgentError::LinkProperties)?;
        let capabilities = NetworkCapabilities::new();
        let network_score = NetworkScore::new();
        let config = NetworkAgentConfig::new();

        let score = FullScore::initial(&network_score, &capabilities, &config)?;
        // Nat464Xlat reads the original optional sysprop before creating ClatCoordinator.
        let _cellular_clat_enabled =
            native_system_properties::get_boolean("net.464xlat.cellular.enabled", true)
                .map_err(NoServiceAgentError::CellularClatProperty)?;
        let clat = ClatCoordinator::new(None).map_err(NoServiceAgentError::ClatMaps)?;
        let creation_time_millis = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(duration) => duration.as_millis() as i64,
            Err(error) => -(error.duration().as_millis() as i64),
        };
        let package_manager = context
            .package_manager()
            .map_err(NoServiceAgentError::PackageManager)?
            .ok_or(NoServiceAgentError::NullPackageManager)?;
        let has_automotive_feature = package_manager
            .has_system_feature(Some("android.hardware.type.automotive"), 0)
            .map_err(NoServiceAgentError::PackageManager)?;

        Ok(Self {
            network,
            network_info,
            link_properties,
            capabilities,
            score,
            config,
            context,
            qos_callback_tracker,
            clat,
            factory_serial_number: 0,
            creator_uid: -1,
            linger_duration_ms,
            creation_time_millis,
            has_automotive_feature,
        })
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original ConnectivityService constructor continuation from NetworkStats through its
//! NetworkPolicy callback registration. The callback is registered before NPMS reads policy.

use crate::constructor_prefix::ConstructorPrefix;
use crate::policy_callback::PolicyCallback;
use crate::proxy_tracker::ProxyTracker;
use crate::request_dispatch::LiveNetworkCollections;
use native_context_sdk::Error as Status;
use native_context_sdk::{Error as NativeAppOpsConstructionError, AppOpsManager as NativeContextAppOpsManager, NetworkPolicyManager as NativeContextNetworkPolicyManager, NetworkStatsManager as NativeContextNetworkStatsManager, TelephonyManager as NativeContextTelephonyManager};
use native_handler_runtime::CallbackFailure;
use std::error::Error;
use std::fmt;
use std::sync::Arc;

/// Original constructor failure at its corresponding Context/owner operation.
#[derive(Debug)]
pub enum ConstructorPolicyError {
    /// The same Context failed to fetch its cached NetworkStatsManager.
    Stats(CallbackFailure),
    /// The same Context failed to fetch its cached NetworkPolicyManager.
    Policy(CallbackFailure),
    /// PacProxyManager lookup or its synchronous listener registration failed.
    Pac(CallbackFailure),
    /// A nullable PacProxyManager was dereferenced in ProxyTracker's constructor.
    NullPacManager,
    /// The Context TelephonyManager lookup failed.
    Telephony(Status),
    /// The Context AppOpsManager lookup failed.
    AppOps(NativeAppOpsConstructionError),
    /// LocationPermissionChecker re-read the same Context AppOpsManager and failed.
    Location(NativeAppOpsConstructionError),
    /// A null TelephonyManager was passed to CarrierPrivilegeAuthenticator.
    NullTelephonyManager,
    /// Carrier privilege thread, receiver, callback, or UID lookup failed.
    Carrier(Box<dyn Error + Send + Sync>),
    /// NetworkPolicyManager was null at its original registration operation.
    NullPolicyManager,
    /// NPMS synchronous listener registration rejected this callback.
    Register(Status),
}

impl fmt::Display for ConstructorPolicyError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stats(error) | Self::Policy(error) | Self::Pac(error) => {
                fmt::Display::fmt(error, output)
            }
            Self::Telephony(error) | Self::Register(error) => fmt::Display::fmt(error, output),
            Self::AppOps(error) | Self::Location(error) => fmt::Display::fmt(error, output),
            Self::Carrier(error) => fmt::Display::fmt(error, output),
            Self::NullPacManager => output.write_str("PacProxyManager was null"),
            Self::NullTelephonyManager => output.write_str("TelephonyManager was null"),
            Self::NullPolicyManager => output.write_str("NetworkPolicyManager was null"),
        }
    }
}

impl Error for ConstructorPolicyError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Stats(error) | Self::Policy(error) | Self::Pac(error) => Some(error),
            Self::Telephony(error) | Self::Register(error) => Some(error),
            Self::AppOps(error) | Self::Location(error) => Some(error),
            Self::Carrier(error) => Some(error.as_ref()),
            Self::NullPacManager | Self::NullTelephonyManager | Self::NullPolicyManager => None,
        }
    }
}

impl ConstructorPolicyError {
    /// Transfers the original Context/callback/carrier failure at the constructor boundary.
    pub(crate) fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Stats(error) | Self::Policy(error) | Self::Pac(error) => error,
            Self::Telephony(error) | Self::AppOps(error) | Self::Location(error)
                | Self::Register(error) => error.into_callback_failure(),
            Self::Carrier(error) => crate::constructor_tail::constructor_tail_failure(error),
            other => CallbackFailure::new(other),
        }
    }
}

/// One partially constructed CS object; the following wake-lock, receiver, Netd, Settings and
/// multipath slots still execute before the enclosing service can publish its Binder.
#[allow(dead_code)] // Retained by the enclosing constructor after its later original slots.
pub struct ConstructorPolicyStage {
    pub(crate) prefix: ConstructorPrefix,
    pub(crate) stats: Option<NativeContextNetworkStatsManager>,
    pub(crate) policy: NativeContextNetworkPolicyManager,
    pub(crate) proxy: ProxyTracker,
    pub(crate) telephony: NativeContextTelephonyManager,
    pub(crate) app_ops: Option<Arc<NativeContextAppOpsManager>>,
    pub(crate) location: native_framework::LocationPermissionChecker,
    pub(crate) carrier: crate::carrier_privilege_authenticator::CarrierPrivilegeAuthenticator,
    pub(crate) policy_callback: PolicyCallback,
    pub(crate) networks: Arc<LiveNetworkCollections>,
}

impl ConstructorPolicyStage {
    /// Preserves the exact Java field-initialization order, including nullable intermediate
    /// manager results and the late NetworkPolicyManager null dereference at registration.
    pub fn continue_from(
        prefix: ConstructorPrefix,
    ) -> Result<Self, ConstructorPolicyError> {
        let context = &prefix.context;
        let stats = context
            .network_stats_manager()
            .map_err(|error| ConstructorPolicyError::Stats(error.into_callback_failure()))?;
        let policy = context
            .network_policy_manager()
            .map_err(|error| ConstructorPolicyError::Policy(error.into_callback_failure()))?;
        // begin() obtained a non-null IDnsResolver Binder from the public constructor's
        // DnsResolverServiceManager. Its requireNonNull check occurs here in the Java body.
        let _dns_resolver = &prefix.dns_resolver;
        let pac_manager = context
            .pac_proxy_manager()
            .map_err(|error| ConstructorPolicyError::Pac(error.into_callback_failure()))?
            .ok_or(ConstructorPolicyError::NullPacManager)?;
        let proxy = ProxyTracker::new(context.clone(), prefix.handler.clone(), pac_manager, 16)
            .map_err(ConstructorPolicyError::Pac)?;

        let telephony = context
            .telephony_manager()
            .map_err(ConstructorPolicyError::Telephony)?;
        let app_ops = context
            .appops_manager()
            .map_err(ConstructorPolicyError::AppOps)?
            .map(Arc::new);
        let location =
            native_framework::LocationPermissionChecker::new(context.clone())
                .map_err(ConstructorPolicyError::Location)?;
        let telephony = telephony.ok_or(ConstructorPolicyError::NullTelephonyManager)?;
        let carrier = crate::carrier_privilege_authenticator::CarrierPrivilegeAuthenticator::new(
            context.clone(),
            telephony.clone(),
        )
        .map_err(ConstructorPolicyError::Carrier)?;

        let policy = policy.ok_or(ConstructorPolicyError::NullPolicyManager)?;
        let networks = Arc::new(LiveNetworkCollections::new());
        let policy_callback = PolicyCallback::new(&prefix.handler, networks.clone());
        policy
            .register_network_policy_callback(policy_callback.callback())
            .map_err(ConstructorPolicyError::Register)?;
        Ok(Self {
            prefix,
            stats,
            policy,
            proxy,
            telephony,
            app_ops,
            location,
            carrier,
            policy_callback,
            networks,
        })
    }
}

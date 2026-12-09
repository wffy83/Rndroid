// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The one ConnectivityService request sequence, counters and request table. Constructor
//! default registration and later app LISTEN use these same objects, never a Job-local copy.

use crate::default_requests::{DefaultRequestError, RequestSequence};
use crate::listen_request::{prepare_listen_request, ListenRequestError};
use crate::network_request_info::{
    NetworkRequestInfo, NetworkRequestInfoError, NetworkRequestRelease,
};
use crate::permission_monitor::PermissionMonitor;
use crate::request_counter::RequestCounterPair;
use crate::request_map::{RequestMap, RequestMapError};
use binder::SpIBinder;
use native_context_sdk::{Context as NativeApplicationContext, AppOpsManager as NativeContextAppOpsManager};
use native_handler_runtime::Handler;
use native_network_request_client::{NetworkCapabilities, NetworkRequest};
use std::error::Error;
use std::fmt;
use std::sync::Arc;

extern "C" {
    fn getuid() -> u32;
}

/// A live NetworkAgentInfo is populated only by the original registerNetworkAgent edge.
/// The no-service sentinel is a different object and is never put in this collection.
pub struct LiveNetworkAgentInfo {
    net_id: i32,
}
impl LiveNetworkAgentInfo {
    /// The original Network.netId supplied by registerNetworkAgent's real producer.
    pub fn new(net_id: i32) -> Self { Self { net_id } }
    /// Returns the registered agent's original Network.netId for same-service lookup.
    pub fn net_id(&self) -> i32 { self.net_id }
}

/// Constructor failure preserves the first original operation that failed.
#[derive(Debug)]
pub enum RequestAuthorityError {
    /// One of the original four NetworkRequest factories failed.
    Request(DefaultRequestError),
    /// The first default NRI permission/count construction failed.
    DefaultNri(NetworkRequestInfoError),
    /// The default REGISTER LocalLog failed after insertion.
    Register(RequestMapError),
}
impl fmt::Display for RequestAuthorityError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Request(error) => write!(out, "default NetworkRequest: {error}"),
            Self::DefaultNri(error) => write!(out, "default NetworkRequestInfo: {error}"),
            Self::Register(error) => write!(out, "default request registration: {error}"),
        }
    }
}
impl Error for RequestAuthorityError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Request(error) => Some(error),
            Self::DefaultNri(error) => Some(error),
            Self::Register(error) => Some(error),
        }
    }
}

/// The original synchronous LISTEN segment before posting `EVENT_REGISTER_NETWORK_LISTENER`.
#[derive(Debug)]
pub enum ListenConstructionError {
    /// Caller permission, AppOps, or capability mutation rejected the input.
    Prepare(ListenRequestError),
    /// The framework value owner rejected LISTEN's fixed type ordinal.
    RequestType,
    /// Counter or Binder death-link construction failed after allocating the request ID.
    Info(NetworkRequestInfoError),
}
impl fmt::Display for ListenConstructionError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Prepare(error) => write!(out, "listenForNetwork: {error}"),
            Self::RequestType => out.write_str("listenForNetwork rejected LISTEN request type"),
            Self::Info(error) => write!(out, "listenForNetwork NRI: {error}"),
        }
    }
}
impl Error for ListenConstructionError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Prepare(error) => Some(error),
            Self::RequestType => None,
            Self::Info(error) => Some(error),
        }
    }
}

/// The original four constructor request slots plus their mutable registration state.
pub struct RequestAuthority {
    sequence: RequestSequence,
    counters: RequestCounterPair,
    map: RequestMap<LiveNetworkAgentInfo>,
    default_nri: Arc<NetworkRequestInfo<LiveNetworkAgentInfo>>,
    default_mobile: NetworkRequest,
    default_wifi: NetworkRequest,
    default_vehicle: NetworkRequest,
}

impl RequestAuthority {
    /// requestNetwork(TRACK_DEFAULT): callback request first, copied real default layers next,
    /// then the original NRI counter/death constructor. No synthetic default or network fact.
    pub fn build_default_nri(&self, context: &NativeApplicationContext,
        app_ops: Option<&NativeContextAppOpsManager>,
        args: native_connectivity_manager_client::RequestNetwork, handler: &Handler,
        release: Arc<NetworkRequestRelease>)
        -> Result<(NetworkRequest, Arc<NetworkRequestInfo<LiveNetworkAgentInfo>>),
            ListenConstructionError> {
        use crate::listen_request::{copy_default_capabilities, ensure_sufficient_permissions,
            sanitize_requestor};
        let caller_uid = binder::ThreadState::get_calling_uid() as i32;
        let caller_pid = binder::ThreadState::get_calling_pid();
        let as_uid = if args.as_uid == -1 { caller_uid } else { args.as_uid };
        let original = &self.default_nri.requests()[0];
        let mut capabilities = copy_default_capabilities(context,
            &original.copy_capabilities(), as_uid, caller_pid, caller_uid, &args.package)
            .map_err(ListenConstructionError::Prepare)?;
        context.enforce_calling_or_self_permission(
            "android.permission.ACCESS_NETWORK_STATE", Some("ConnectivityService"))
            .map_err(ListenRequestError::Permission).map_err(ListenConstructionError::Prepare)?;
        // The only issued source is CS's constructor default request: no specifier, SSID,
        // signal threshold, mutable capability, broken private DNS or access-UID set.
        // ensureRequestableCapabilities therefore has no rejecting condition on this value.
        ensure_sufficient_permissions(context, app_ops, &capabilities,
            caller_pid, caller_uid, &args.package).map_err(ListenConstructionError::Prepare)?;
        sanitize_requestor(context, &mut capabilities, caller_pid, caller_uid, &args.package)
            .map_err(ListenConstructionError::Prepare)?;
        if args.timeout_ms < 0 {
            return Err(ListenConstructionError::Prepare(ListenRequestError::Rejected(
                binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                    Some("Bad timeout specified")))));
        }
        let request = NetworkRequest::with_capabilities(&capabilities, args.legacy_type,
            self.sequence.next_network_request_id(), 2).ok_or(ListenConstructionError::RequestType)?;
        // Current per-app-default producers are not issued. The real default NRI, rather than
        // the returned callback key, supplies the copied underlying requests and their types.
        let mut layers = Vec::new();
        for original in self.default_nri.requests() {
            let capabilities = copy_default_capabilities(context,
                &original.copy_capabilities(), as_uid, caller_pid, caller_uid, &args.package)
                .map_err(ListenConstructionError::Prepare)?;
            layers.push(NetworkRequest::with_capabilities(&capabilities, original.legacy_type(),
                self.sequence.next_network_request_id(), original.type_ordinal())
                .ok_or(ListenConstructionError::RequestType)?);
        }
        let nri = NetworkRequestInfo::new(context, &self.counters,
            crate::network_request_info::NriRequests::Default { layers, callback: request.clone() },
            as_uid, Some(args.messenger), Some(args.token), args.callback_flags,
            args.attribution, i32::MAX, Some(handler), Some(release))
            .map_err(ListenConstructionError::Info)?;
        Ok((request, nri))
    }

    /// `mDefaultRequest` is registered and logged before the remaining three request factories.
    /// This runs before CS creates its HandlerThread; the default NRI has no Binder death link.
    pub fn new(context: &NativeApplicationContext) -> Result<Self, RequestAuthorityError> {
        let sequence = RequestSequence::new();
        let counters = RequestCounterPair::new();
        let map = RequestMap::new();
        let uid = unsafe { getuid() as i32 }; // Process.myUid, not Binder calling UID.
        let package = context.package_name();
        let default = sequence
            .default_internet(uid, &package)
            .map_err(RequestAuthorityError::Request)?;
        let default_nri = NetworkRequestInfo::new(
            context,
            &counters,
            default,
            uid,
            None,
            None,
            1, // NetworkCallback.FLAG_INCLUDE_LOCATION_INFO.
            None,
            i32::MAX, // PREFERENCE_ORDER_INVALID (ConnectivityService.java:517).
            None,
            None, // Default NRI has no Binder and never installs a death recipient.
        )
        .map_err(RequestAuthorityError::DefaultNri)?;
        map.insert_default(default_nri.clone())
            .map_err(RequestAuthorityError::Register)?;
        let default_mobile = sequence
            .mobile_data(uid, &package)
            .map_err(RequestAuthorityError::Request)?;
        let default_wifi = sequence
            .wifi(uid, &package)
            .map_err(RequestAuthorityError::Request)?;
        let default_vehicle = sequence
            .vehicle(uid, &package)
            .map_err(RequestAuthorityError::Request)?;
        Ok(Self {
            sequence,
            counters,
            map,
            default_nri,
            default_mobile,
            default_wifi,
            default_vehicle,
        })
    }

    /// Same synchronized request ID sequence subsequently used by LISTEN.
    pub fn next_network_request_id(&self) -> i32 {
        self.sequence.next_network_request_id()
    }

    /// Same normal/system per-UID counters subsequently used by LISTEN and QoS.
    pub fn counters(&self) -> &RequestCounterPair {
        &self.counters
    }

    /// Same request table used by Handler registration, callback lookup and release.
    pub fn map(&self) -> &RequestMap<LiveNetworkAgentInfo> {
        &self.map
    }

    /// Original always-on default NRI identity retained across request matching.
    pub fn default_nri(&self) -> &Arc<NetworkRequestInfo<LiveNetworkAgentInfo>> {
        &self.default_nri
    }

    /// The three unregistered constructor request values in original evaluation order.
    pub fn transport_defaults(&self) -> (&NetworkRequest, &NetworkRequest, &NetworkRequest) {
        (
            &self.default_mobile,
            &self.default_wifi,
            &self.default_vehicle,
        )
    }

    /// Service Binder-thread permission/copy → ID → NRI counter/death-link. The enclosing CS
    /// then sends event 21 on its real Handler; failed send returns false and is ignored.
    #[allow(clippy::too_many_arguments)]
    pub fn build_listen_nri(
        &self,
        context: &NativeApplicationContext,
        app_ops: Option<&NativeContextAppOpsManager>,
        permission_monitor: &PermissionMonitor,
        incoming: &NetworkCapabilities,
        messenger: SpIBinder,
        binder: SpIBinder,
        callback_flags: i32,
        package_name: &str,
        attribution_tag: Option<String>,
        handler: &Handler,
        release: Arc<NetworkRequestRelease>,
    ) -> Result<
        (
            NetworkRequest,
            Arc<NetworkRequestInfo<LiveNetworkAgentInfo>>,
        ),
        ListenConstructionError,
    > {
        let caller_uid = binder::ThreadState::get_calling_uid() as i32;
        let caller_pid = binder::ThreadState::get_calling_pid();
        let capabilities = prepare_listen_request(
            context,
            app_ops,
            permission_monitor,
            incoming,
            caller_pid,
            caller_uid,
            package_name,
        )
        .map_err(ListenConstructionError::Prepare)?;
        let request = NetworkRequest::with_capabilities(
            &capabilities,
            -1, // ConnectivityManager.TYPE_NONE (legacyType).
            self.sequence.next_network_request_id(),
            1, // NetworkRequest.Type.LISTEN.
        )
        .ok_or(ListenConstructionError::RequestType)?;
        let nri = NetworkRequestInfo::new(
            context,
            &self.counters,
            request.clone(),
            caller_uid,
            Some(messenger),
            Some(binder),
            callback_flags,
            attribution_tag,
            i32::MAX, // PREFERENCE_ORDER_INVALID.
            Some(handler),
            Some(release),
        )
        .map_err(ListenConstructionError::Info)?;
        Ok((request, nri))
    }
}

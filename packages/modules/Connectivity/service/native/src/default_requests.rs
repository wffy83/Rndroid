// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ConnectivityService's four constructor-time request factories and synchronized ID source.
//! The first request's NetworkRequestInfo permission/count effect occurs *between* its creation
//! and the remaining three factory calls; this owner never batches those four effects together.

use native_network_request_client::{
    Error as NetworkRequestError, NetworkCapabilities, NetworkRequest, NET_CAPABILITY_INTERNET,
    NET_CAPABILITY_NOT_VCN_MANAGED, TRANSPORT_CELLULAR,
};
use std::fmt;
use std::sync::Mutex;

const TYPE_NONE: i32 = -1;
const TRANSPORT_WIFI: i32 = 1;
const NET_CAPABILITY_VEHICLE_INTERNAL: i32 = 27;
const REQUEST: i32 = 3;
const BACKGROUND_REQUEST: i32 = 4;

/// Keeps the original NetworkCapabilities failure distinct from a bad Request.Type.
#[derive(Debug)]
pub enum DefaultRequestError {
    /// NetworkCapabilities rejected an original capability or transport operation.
    Capabilities(NetworkRequestError),
    /// NetworkRequest rejected the supplied type ordinal.
    RequestType(i32),
}
impl fmt::Display for DefaultRequestError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Capabilities(error) => write!(output, "NetworkCapabilities: {error}"),
            Self::RequestType(kind) => write!(output, "NetworkRequest rejected type {kind}"),
        }
    }
}
impl std::error::Error for DefaultRequestError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Capabilities(error) => Some(error),
            Self::RequestType(_) => None,
        }
    }
}

/// The same service's request ID source, first ID 1. It is retained after construction for
/// listener registration and later system requests.
pub struct RequestSequence {
    next_id: Mutex<i32>,
}

impl Default for RequestSequence {
    fn default() -> Self {
        Self::new()
    }
}

impl RequestSequence {
    /// Initializes `mNextNetworkRequestId` to NetworkRequest.FIRST_REQUEST_ID.
    pub fn new() -> Self {
        Self {
            next_id: Mutex::new(1),
        }
    }

    /// First constructor request, immediately followed by the default NRI constructor.
    pub fn default_internet(
        &self,
        uid: i32,
        package_name: &str,
    ) -> Result<NetworkRequest, DefaultRequestError> {
        self.internet(uid, package_name, None, REQUEST)
    }

    /// Second constructor request, retained but not yet registered.
    pub fn mobile_data(
        &self,
        uid: i32,
        package_name: &str,
    ) -> Result<NetworkRequest, DefaultRequestError> {
        self.internet(
            uid,
            package_name,
            Some(TRANSPORT_CELLULAR),
            BACKGROUND_REQUEST,
        )
    }

    /// Third constructor request, retained but not yet registered.
    pub fn wifi(
        &self,
        uid: i32,
        package_name: &str,
    ) -> Result<NetworkRequest, DefaultRequestError> {
        self.internet(uid, package_name, Some(TRANSPORT_WIFI), BACKGROUND_REQUEST)
    }

    /// Fourth constructor request, retained but not yet registered.
    pub fn vehicle(
        &self,
        uid: i32,
        package_name: &str,
    ) -> Result<NetworkRequest, DefaultRequestError> {
        let mut vehicle_caps = NetworkCapabilities::new();
        vehicle_caps.clear_all();
        vehicle_caps
            .add_capability(NET_CAPABILITY_VEHICLE_INTERNAL)
            .map_err(DefaultRequestError::Capabilities)?;
        vehicle_caps.set_requestor_uid_and_package_name(uid, Some(package_name));
        self.request(&vehicle_caps, BACKGROUND_REQUEST)
    }

    fn internet(
        &self,
        uid: i32,
        package_name: &str,
        transport: Option<i32>,
        kind: i32,
    ) -> Result<NetworkRequest, DefaultRequestError> {
        let mut caps = NetworkCapabilities::new();
        caps.add_capability(NET_CAPABILITY_INTERNET)
            .map_err(DefaultRequestError::Capabilities)?;
        caps.add_capability(NET_CAPABILITY_NOT_VCN_MANAGED)
            .map_err(DefaultRequestError::Capabilities)?;
        caps.set_requestor_uid_and_package_name(uid, Some(package_name));
        if let Some(transport) = transport {
            caps.add_transport(transport)
                .map_err(DefaultRequestError::Capabilities)?;
        }
        self.request(&caps, kind)
    }

    fn request(
        &self,
        caps: &NetworkCapabilities,
        kind: i32,
    ) -> Result<NetworkRequest, DefaultRequestError> {
        let id = self.next_network_request_id();
        NetworkRequest::with_capabilities(caps, TYPE_NONE, id, kind)
            .ok_or(DefaultRequestError::RequestType(kind))
    }

    /// Original synchronized nextNetworkRequestId, shared by all subsequent service requests.
    pub fn next_network_request_id(&self) -> i32 {
        let mut id = self
            .next_id
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let current = *id;
        *id = id.wrapping_add(1);
        current
    }
}

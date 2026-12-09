// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ConnectivityService's one mNetworkRequests/mDefaultNetworkRequests authority. Only the
//! request maps and their LocalLog live here; caller-side permissions, Binder unlink, NAI
//! matching and counter effects stay at their original surrounding call sites.

use crate::network_request_info::NetworkRequestInfo;
use native_network_request_client::NetworkRequest;
use native_util_local_log::LocalLog;
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

const SYSTEM_UID: i32 = 1000;

// A request ID is part of NetworkRequest.equals and is allocated uniquely by this service.
// Hashing that part alone is sufficient for the HashMap equality contract; a caller-supplied
// request with the same ID but different capabilities still fails the full owner equality test.
struct RequestKey(NetworkRequest);
impl PartialEq for RequestKey {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl Eq for RequestKey {}
impl Hash for RequestKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.request_id().hash(state);
    }
}

struct State<Agent> {
    requests: HashMap<RequestKey, Arc<NetworkRequestInfo<Agent>>>,
    defaults: Vec<Arc<NetworkRequestInfo<Agent>>>,
}

/// Outcome of the original getNriForAppRequest permission/lookup step. The caller retains the
/// unowned-request log side effect; both absent and unowned requests must not be released.
pub enum AppRequestLookup<Agent> {
    /// No request by full NetworkRequest equality (including network capabilities).
    Missing,
    /// A non-system caller tried to release an NRI owned by another UID.
    Unowned(Arc<NetworkRequestInfo<Agent>>),
    /// This exact NRI is currently mapped and may be removed on the service Handler.
    Owned(Arc<NetworkRequestInfo<Agent>>),
}

/// Original request-string and local-time failures remain typed error sources; duplicate
/// registration is the original IllegalState branch after dumping the already-appended log.
#[derive(Debug)]
pub enum RequestMapError {
    /// NetworkRequest.toString reached an as-yet unpaired Parcelable field.
    Request(Box<dyn Error + Send + Sync>),
    /// The existing android.util.LocalLog failed to obtain its local timestamp.
    Timestamp(Box<dyn Error + Send + Sync>),
    /// API-34 checkNrisConsistency found the same live Binder on another NRI.
    DuplicateBinder(String),
}
impl fmt::Display for RequestMapError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Request(error) | Self::Timestamp(error) => fmt::Display::fmt(error, output),
            Self::DuplicateBinder(message) => output.write_str(message),
        }
    }
}
impl Error for RequestMapError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Request(error) | Self::Timestamp(error) => Some(error.as_ref()),
            Self::DuplicateBinder(_) => None,
        }
    }
}

/// The actual ConnectivityService request maps, not a second process-wide cache. Only the
/// enclosing service owns one instance and uses it on its Handler after construction.
pub struct RequestMap<Agent> {
    state: Mutex<State<Agent>>,
    logs: LocalLog,
}

impl<Agent: Send + Sync + 'static> Default for RequestMap<Agent> {
    fn default() -> Self {
        Self::new()
    }
}

impl<Agent: Send + Sync + 'static> RequestMap<Agent> {
    /// Constructor initializes both maps before the default NRI is created.
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                requests: HashMap::new(),
                defaults: Vec::new(),
            }),
            logs: LocalLog::new(20),
        }
    }

    /// Constructor inserts the same NRI into both original collections before appending
    /// REGISTER to its LocalLog; neither value is reconstructed.
    pub fn insert_default(
        &self,
        nri: Arc<NetworkRequestInfo<Agent>>,
    ) -> Result<(), RequestMapError> {
        let displaced = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let displaced = state
                .requests
                .insert(RequestKey(nri.requests()[0].clone()), nri.clone());
            state.defaults.push(nri.clone());
            displaced
        };
        drop(displaced);
        self.log("REGISTER", &nri)
    }

    /// API-34 checkNrisConsistency's reference-equality condition. The caller dumps the real
    /// LocalLog and throws IllegalStateException before attempting insertion when this is true.
    /// A null Binder never collides, even when two default/system NRIs coexist.
    pub fn duplicate_binder_nri(
        &self,
        nri: &NetworkRequestInfo<Agent>,
    ) -> Option<Arc<NetworkRequestInfo<Agent>>> {
        let Some(identity) = nri.binder_identity() else {
            return None;
        };
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .requests
            .values()
            .find(|existing| existing.binder_identity() == Some(identity))
            .cloned()
    }

    /// Handler's REGISTER LocalLog → checkNrisConsistency → map mutation. NetworkAgent matching
    /// and offer notification follow this return in the enclosing ConnectivityService.
    pub fn register_listener(
        &self,
        nri: Arc<NetworkRequestInfo<Agent>>,
    ) -> Result<(), RequestMapError> {
        self.log("REGISTER", &nri)?;
        if let Some(existing) = self.duplicate_binder_nri(&nri) {
            self.dump_logs_to_logcat();
            let new_display = nri
                .original_string()
                .map_err(|error| RequestMapError::Request(Box::new(error)))?;
            let existing_display = existing
                .original_string()
                .map_err(|error| RequestMapError::Request(Box::new(error)))?;
            return Err(RequestMapError::DuplicateBinder(format!(
                "This NRI is already registered. New : {new_display}, existing : {existing_display}"
            )));
        }
        let displaced = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            nri.requests()
                .iter()
                .filter_map(|request| {
                    state
                        .requests
                        .insert(RequestKey(request.clone()), nri.clone())
                })
                .collect::<Vec<_>>()
        };
        drop(displaced);
        Ok(())
    }

    /// Original direct map lookup and SYSTEM_UID/creator-UID release rule. The per-app default
    /// fallback has no producer on the current Job LISTEN path and remains a separate edge.
    pub fn get_for_app(
        &self,
        request: &NetworkRequest,
        caller_uid: i32,
    ) -> AppRequestLookup<Agent> {
        let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let nri = state.requests.get(&RequestKey(request.clone())).cloned()
            .or_else(|| state.requests.values().find(|nri|
                nri.callback_request() == request).cloned());
        let Some(nri) = nri else {
            return AppRequestLookup::Missing;
        };
        if caller_uid != SYSTEM_UID && nri.uid() != caller_uid {
            AppRequestLookup::Unowned(nri)
        } else {
            AppRequestLookup::Owned(nri)
        }
    }

    /// The first mutation in handleRemoveNetworkRequest, before unlink/counter/log/offer effects.
    /// Each result records whether the original HashMap.remove found that request; absent keys
    /// require the original warning but do not abort removal of the remaining layers.
    pub fn remove_request_keys(&self, nri: &NetworkRequestInfo<Agent>) -> Vec<bool> {
        let removed = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            nri.requests()
                .iter()
                .map(|request| state.requests.remove(&RequestKey(request.clone())))
                .collect::<Vec<_>>()
        };
        let present = removed.iter().map(Option::is_some).collect();
        drop(removed);
        present
    }

    /// ArraySet.remove uses the same NRI identity, not equal request values. This is called
    /// after unlink and before the optional netd UID-range removal for a default request.
    pub fn remove_default(&self, nri: &Arc<NetworkRequestInfo<Agent>>) -> bool {
        let removed = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            let position = state
                .defaults
                .iter()
                .position(|existing| Arc::ptr_eq(existing, nri));
            position.map(|position| state.defaults.remove(position))
        };
        let present = removed.is_some();
        drop(removed);
        present
    }

    /// Handler's RELEASE LocalLog append occurs after unlink/default removal and counter
    /// decrement, before the original NRI consistency/satisfier/offer effects.
    pub fn log_release(&self, nri: &NetworkRequestInfo<Agent>) -> Result<(), RequestMapError> {
        self.log("RELEASE", nri)
    }

    /// Original normal LocalLog.dump order used by the duplicate-Binder diagnostic.
    pub fn dump_logs(&self, writer: &mut dyn Write) -> io::Result<()> {
        self.logs.dump("", writer)
    }

    /// Original most-recent-first dumpsys presentation of mNetworkRequestInfoLogs.
    pub fn reverse_dump_logs(&self, writer: &mut dyn Write) -> io::Result<()> {
        self.logs.reverse_dump(writer)
    }

    fn log(&self, action: &str, nri: &NetworkRequestInfo<Agent>) -> Result<(), RequestMapError> {
        let message = nri
            .original_string()
            .map_err(|error| RequestMapError::Request(Box::new(error)))?;
        self.logs
            .log(&format!("{action} {message}"))
            .map_err(|error| RequestMapError::Timestamp(Box::new(error)))
    }

    fn dump_logs_to_logcat(&self) {
        let mut lines = Vec::new();
        if self.logs.dump("", &mut lines).is_ok() {
            for line in String::from_utf8_lossy(&lines).lines() {
                if line.len() > 1 {
                    native_log_output::error(native_log_output::MAIN, "ConnectivityService", line);
                }
            }
        }
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ConnectivityService.NetworkRequestInfo for its original default and LISTEN requests.
//! Counter selection/increment and Binder death happen in the constructor, before the service
//! posts EVENT_REGISTER_NETWORK_LISTENER. Death posts release back to the same CS Handler and
//! re-queries the live request map there; it never removes a request on the Binder thread.

use crate::request_counter::{RequestCounterPair, RequestInfoPerUidCounter};
use binder::SpIBinder;
use native_binder_death::BinderDeathRecipient;
use native_context_sdk::{Context as NativeApplicationContext};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError};
use native_network_request_client::{Error as NetworkRequestError, NetworkRequest};
use std::fmt;
use std::sync::{Arc, Mutex, Weak};

const TYPE_NONE: i32 = 0;

/// A later network producer may assign a satisfier and active request together, but a LISTEN
/// NRI begins with neither. They must not be inferred from the presence of mRequests.
#[allow(dead_code)] // Updated with the original NetworkAgentInfo producer before live matching.
struct SatisfierState<Agent> {
    satisfier: Option<Arc<Agent>>,
    active_request: Option<NetworkRequest>,
}
impl<Agent> Default for SatisfierState<Agent> {
    fn default() -> Self {
        Self {
            satisfier: None,
            active_request: None,
        }
    }
}

/// Original constructor errors before the registration Message is enqueued.
#[derive(Debug)]
pub enum NetworkRequestInfoError {
    /// An incoming NetworkRequest had Type.NONE.
    MissingType,
    /// The original getRequestCounter permission or count increment failed.
    Counter(binder::Status),
    /// A non-RemoteException from Binder.linkToDeath escaped the constructor.
    DeathLink(binder::Status),
    /// Posting Binder-death release on the original CS Handler failed.
    DeathPost(HandlerError),
    /// A live Binder registration was attempted before the service Handler existed.
    MissingHandler,
    /// A live Binder registration has no service release operation.
    MissingRelease,
}
impl fmt::Display for NetworkRequestInfoError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingType => {
                output.write_str("All NetworkRequests in ConnectivityService must have a type")
            }
            Self::Counter(error) => write!(output, "NetworkRequestInfo counter: {error}"),
            Self::DeathLink(error) => write!(output, "NetworkRequestInfo linkToDeath: {error}"),
            Self::DeathPost(error) => write!(output, "NetworkRequestInfo binderDied post: {error}"),
            Self::MissingHandler => output.write_str("NetworkRequestInfo Binder has no CS Handler"),
            Self::MissingRelease => output.write_str("NetworkRequestInfo Binder has no CS release"),
        }
    }
}
impl std::error::Error for NetworkRequestInfoError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Counter(error) | Self::DeathLink(error) => Some(error),
            Self::DeathPost(error) => Some(error),
            Self::MissingType | Self::MissingHandler | Self::MissingRelease => None,
        }
    }
}

/// CS Handler-side release operation; the owning request table supplies this exact callback.
pub type NetworkRequestRelease =
    dyn Fn(NetworkRequest, i32, bool) -> Result<(), CallbackFailure> + Send + Sync;

/// Original constructor overload: default tracking has a callback key distinct from its
/// copied underlying default requests. LISTEN and constructor defaults use the one request.
pub enum NriRequests {
    /// One constructor-default or LISTEN request, also used as its callback key.
    Single(NetworkRequest),
    /// Default tracking with underlying request layers distinct from its callback key.
    Default {
        /// Copied original default requests, preserving their order and request types.
        layers: Vec<NetworkRequest>,
        /// Same TRACK_DEFAULT request returned to CM and used for callback/release lookup.
        callback: NetworkRequest,
    },
}
impl From<NetworkRequest> for NriRequests {
    fn from(request: NetworkRequest) -> Self { Self::Single(request) }
}

/// The one original NRI object. Multiple request keys may later point to this same Arc.
#[allow(dead_code)] // Later CS registration/removal reads these immutable fields.
pub struct NetworkRequestInfo<Agent> {
    requests: Vec<NetworkRequest>,
    callback_request: NetworkRequest,
    messenger: Option<SpIBinder>,
    binder: Option<SpIBinder>,
    binder_identity: Option<u64>,
    pid: i32,
    uid: i32,
    as_uid: i32,
    callback_flags: i32,
    attribution_tag: Option<String>,
    preference_order: i32,
    per_uid_counter: Arc<RequestInfoPerUidCounter>,
    _satisfier: Mutex<SatisfierState<Agent>>,
    death_recipient: Option<BinderDeathRecipient>,
}

impl<Agent: Send + Sync + 'static> NetworkRequestInfo<Agent> {
    /// Original default-request NRI (no callback Messenger/Binder) or one app LISTEN NRI. The
    /// supplied release callback is the enclosing ConnectivityService's real Handler-thread
    /// `handleReleaseNetworkRequest`, not a shadow request table.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        context: &NativeApplicationContext,
        counters: &RequestCounterPair,
        request: impl Into<NriRequests>,
        as_uid: i32,
        messenger: Option<SpIBinder>,
        binder: Option<SpIBinder>,
        callback_flags: i32,
        attribution_tag: Option<String>,
        preference_order: i32,
        handler: Option<&Handler>,
        release: Option<Arc<NetworkRequestRelease>>,
    ) -> Result<Arc<Self>, NetworkRequestInfoError> {
        let (requests, callback_request) = match request.into() {
            NriRequests::Single(request) => (vec![request.clone()], request),
            NriRequests::Default { layers, callback } => (layers, callback),
        };
        if callback_request.type_ordinal() == TYPE_NONE
            || requests.iter().any(|request| request.type_ordinal() == TYPE_NONE) {
            return Err(NetworkRequestInfoError::MissingType);
        }
        // initializeRequests copies the list but not its NetworkRequest elements. The
        // callback key is the very same object, even if later multilayer requests replace it.
        let pid = binder::ThreadState::get_calling_pid();
        let uid = binder::ThreadState::get_calling_uid() as i32;
        let binder_identity = binder.as_ref().map(native_binder_death::object_identity);
        let per_uid_counter = counters
            .for_caller(context, pid, uid)
            .map_err(NetworkRequestInfoError::Counter)?;
        per_uid_counter
            .increment_count_or_throw(uid)
            .map_err(NetworkRequestInfoError::Counter)?;

        let death_handler = if binder.is_some() {
            Some(
                handler
                    .cloned()
                    .ok_or(NetworkRequestInfoError::MissingHandler)?,
            )
        } else {
            None
        };
        let death_release = if binder.is_some() {
            Some(release.ok_or(NetworkRequestInfoError::MissingRelease)?)
        } else {
            None
        };

        let owner = Arc::new_cyclic(|weak: &Weak<Self>| {
            let weak = weak.clone();
            let release = death_release.clone();
            let death_recipient = death_handler.clone().map(|handler| {
                let release = release.expect("Binder NRI checked release callback");
                BinderDeathRecipient::new_fallible(move |_who| {
                    if let Some(owner) = weak.upgrade() {
                        let request = owner.requests[0].clone();
                        let uid = owner.uid;
                        let release = release.clone();
                        // Handler.post(false) is ignored. The Runnable performs the live-map
                        // lookup after racing registration/unregistration, as in AOSP.
                        crate::handler_messages::post(&handler, move || {
                            release(request, uid, false)
                        })
                        .map_err(CallbackFailure::new)?;
                    }
                    Ok(())
                })
            });
            Self {
                requests,
                callback_request,
                messenger,
                binder,
                binder_identity,
                pid,
                uid,
                as_uid,
                callback_flags,
                attribution_tag,
                preference_order,
                per_uid_counter,
                _satisfier: Mutex::new(SatisfierState::default()),
                death_recipient,
            }
        });
        if let (Some(token), Some(recipient)) = (&owner.binder, &owner.death_recipient) {
            if let Err(error) = recipient.link(token) {
                if error.is_remote_failure() {
                    // Original catch(RemoteException) invokes binderDied synchronously, which
                    // only queues its release Runnable and does not abort NRI construction.
                    let request = owner.requests[0].clone();
                    let uid = owner.uid;
                    let release = death_release
                        .as_ref()
                        .expect("Binder NRI checked release callback")
                        .clone();
                    crate::handler_messages::post(
                        handler.expect("Binder NRI checked Handler"),
                        move || release(request, uid, false),
                    )
                    .map_err(NetworkRequestInfoError::DeathPost)?;
                } else {
                    return Err(NetworkRequestInfoError::DeathLink(
                        error.original_link_exception_status(),
                    ));
                }
            }
        }
        Ok(owner)
    }

    /// Original request object used as the framework callback-map key.
    pub fn callback_request(&self) -> &NetworkRequest {
        &self.callback_request
    }

    /// Original immutable request list; LISTEN currently contains one request.
    pub fn requests(&self) -> &[NetworkRequest] {
        &self.requests
    }

    /// NRI creator UID used by permission checks and original release filtering.
    pub fn uid(&self) -> i32 {
        self.uid
    }

    /// The exact Binder object retained for Java `n.mBinder == nri.mBinder` consistency checks.
    /// A null value represents the default or PendingIntent request.
    pub fn binder_identity(&self) -> Option<u64> {
        self.binder_identity
    }

    /// The original active request is initially null for a LISTEN NRI and changes only with
    /// the NetworkAgent matching producer; registration/removal must query this real field.
    pub fn has_active_request(&self) -> bool {
        self._satisfier
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .active_request
            .is_some()
    }

    /// The original LISTEN test is on each contained NetworkRequest, not on the NRI's
    /// Messenger presence (default requests also have no Messenger).
    pub fn is_listen_request(&self) -> bool {
        self.requests
            .iter()
            .all(|request| request.type_ordinal() == 1)
    }

    /// Original NRI.toString, evaluated before the LocalLog append. The current constructor and
    /// Job LISTEN have no PendingIntent; that separate request variant is not represented here.
    pub fn original_string(&self) -> Result<String, NetworkRequestError> {
        let active_request = self
            ._satisfier
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .active_request
            .as_ref()
            .map(NetworkRequest::request_id);
        let requests = self
            .requests
            .iter()
            .map(NetworkRequest::original_string)
            .collect::<Result<Vec<_>, _>>()?;
        let as_uid = if self.as_uid == self.uid {
            String::new()
        } else {
            format!(" asUid: {}", self.as_uid)
        };
        let active = active_request.map_or_else(|| "null".to_owned(), |id| id.to_string());
        Ok(format!(
            "uid/pid:{}/{}{} activeRequest: {} callbackRequest: {} [{}] callback flags: {} order: {}",
            self.uid,
            self.pid,
            as_uid,
            active,
            self.callback_request.request_id(),
            requests.join(", "),
            self.callback_flags,
            self.preference_order,
        ))
    }

    /// Decrements the originally selected counter after the real map removal.
    pub fn decrement_count(&self) -> Result<(), native_log_wtf::LogPrintFailure> {
        self.per_uid_counter.decrement_count(self.uid)
    }

    /// Returns the original NoSuchElementException to the enclosing CS removal branch, which
    /// must perform its typed WTF report and continue. It is not silently converted to success.
    pub fn unlink_death_recipient(&self) -> Result<(), binder::Status> {
        if let (Some(token), Some(recipient)) = (&self.binder, &self.death_recipient) {
            if let Err(error) = recipient.unlink(token) {
                return Err(error.unlink_exception_status());
            }
        }
        Ok(())
    }
}

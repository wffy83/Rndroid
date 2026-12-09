// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ConnectivityService's own Handler events 21/22, on its constructor-created Looper.
//! RequestAuthority remains the one mNetworkRequests/mDefaultNetworkRequests state; neither
//! Binder callers nor Job keep a second registration table.

use crate::connectivity_flags::ConnectivityFlags;
use crate::network_request_info::{NetworkRequestInfo, NetworkRequestRelease};
use crate::request_authority::{LiveNetworkAgentInfo, RequestAuthority};
use crate::request_map::{AppRequestLookup, RequestMapError};
use native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use native_network_request_client::{Error as NetworkRequestError, NetworkRequest};
use std::error::Error;
use std::fmt;
use std::sync::{Arc, Mutex, Weak};

const EVENT_REGISTER_NETWORK_LISTENER: i32 = 21;
const EVENT_REGISTER_NETWORK_REQUEST: i32 = 19;
const EVENT_RELEASE_NETWORK_REQUEST: i32 = 22;

// Both collections are original CS Handler-thread fields. They start empty in its constructor;
// the future NetworkAgent and NetworkOffer producers must insert their real objects here, not
// replace them with another registration-local snapshot.
struct LiveNetworkOfferInfo;

/// Mutable live network/offer collections shared by original CS event consumers.
pub struct LiveNetworkCollections {
    agents: Mutex<Vec<Arc<LiveNetworkAgentInfo>>>,
    offers: Mutex<Vec<LiveNetworkOfferInfo>>,
}

impl Default for LiveNetworkCollections {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveNetworkCollections {
    /// Constructor creates empty collections before any network agent or offer is registered.
    pub fn new() -> Self {
        Self {
            agents: Mutex::new(Vec::new()),
            offers: Mutex::new(Vec::new()),
        }
    }

    /// Reads the actual initially empty mNetworkAgentInfos collection, not a Binder query cache.
    pub fn has_agents(&self) -> bool {
        !self
            .agents
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    /// Original `getNetworkAgentInfoForNetId` membership, not a test of any agent being live.
    pub fn has_net_id(&self, net_id: i32) -> bool {
        self.agents.lock().unwrap_or_else(|e| e.into_inner())
            .iter().any(|agent| agent.net_id() == net_id)
    }

    fn has_offers(&self) -> bool {
        !self
            .offers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    /// NetdCallback forwards link-state changes to every actual mNetworkAgentInfos entry.
    /// Before the first agent producer the original loop is empty; a later nonempty collection
    /// must run each agent's ClatCoordinator and is not acknowledged by this initial slice.
    pub fn on_interface_link_state_changed(
        &self,
        _interface: &str,
        _up: bool,
    ) -> Result<(), RequestDispatchError> {
        if self.has_agents() {
            Err(RequestDispatchError::LiveNetworkMatching)
        } else {
            Ok(())
        }
    }

    /// Same original NetdCallback loop for interface removal, in mNetworkAgentInfos order.
    pub fn on_interface_removed(&self, _interface: &str) -> Result<(), RequestDispatchError> {
        if self.has_agents() {
            Err(RequestDispatchError::LiveNetworkMatching)
        } else {
            Ok(())
        }
    }
}

/// Explicit future-branch failure; the current constructor has no live network or offer, but
/// their later producers cannot be silently treated as absent once registered.
#[derive(Debug)]
pub enum RequestDispatchError {
    /// Original LocalLog or duplicate-Binder consistency check failed.
    Map(RequestMapError),
    /// NRI/request string conversion failed before an original diagnostic log.
    Request(NetworkRequestError),
    /// The original removal or decrement WTF failed while printing or reporting.
    Log(native_log_wtf::LogPrintFailure),
    /// Live NetworkAgent matching and callbacks require their actual producer/consumer pair.
    LiveNetworkMatching,
    /// Live NetworkOffer needed/unneeded callbacks require their actual registration path.
    LiveOfferMatching,
    /// The caller requested the unavailable callback path, not used by normal unregister.
    UnavailableCallback,
}

impl fmt::Display for RequestDispatchError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Map(error) => fmt::Display::fmt(error, out),
            Self::Request(error) => fmt::Display::fmt(error, out),
            Self::Log(error) => fmt::Display::fmt(error, out),
            Self::LiveNetworkMatching => out.write_str("live NetworkAgent matching is unpaired"),
            Self::LiveOfferMatching => out.write_str("live NetworkOffer matching is unpaired"),
            Self::UnavailableCallback => out.write_str("CALLBACK_UNAVAIL delivery is unpaired"),
        }
    }
}

impl Error for RequestDispatchError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Map(error) => Some(error),
            Self::Request(error) => Some(error),
            Self::Log(error) => Some(error),
            _ => None,
        }
    }
}

impl RequestDispatchError {
    fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Log(error) => error.into_callback_failure(),
            other => CallbackFailure::new(other),
        }
    }
}

enum Event {
    Register(Arc<NetworkRequestInfo<LiveNetworkAgentInfo>>),
    Release(NetworkRequest, i32, bool),
}

struct Core {
    authority: Arc<RequestAuthority>,
    collections: Arc<LiveNetworkCollections>,
    flags: Arc<ConnectivityFlags>,
}

impl Core {
    fn register(
        &self,
        nri: Arc<NetworkRequestInfo<LiveNetworkAgentInfo>>,
    ) -> Result<(), RequestDispatchError> {
        // Original order: REGISTER LocalLog, duplicate Binder check, map insertion, then the
        // per-request signal threshold pass and active satisfier, rematch, offer notification.
        self.authority
            .map()
            .register_listener(nri.clone())
            .map_err(RequestDispatchError::Map)?;
        if self.collections.has_agents() || nri.has_active_request() {
            return Err(RequestDispatchError::LiveNetworkMatching);
        }
        // The initial false flag selects rematchAll, but with the actual empty agent and offer
        // collections both variants compute no reassignment and issue no needs/callbacks.
        let _rematch_current_requests = self.flags.no_rematch_all_requests_on_register();
        if self.collections.has_offers() {
            return Err(RequestDispatchError::LiveOfferMatching);
        }
        Ok(())
    }

    fn release(
        &self,
        request: NetworkRequest,
        caller_uid: i32,
        call_on_unavailable: bool,
    ) -> Result<(), RequestDispatchError> {
        let nri = match self.authority.map().get_for_app(&request, caller_uid) {
            AppRequestLookup::Missing => return Ok(()),
            AppRequestLookup::Unowned(nri) => {
                let details = nri
                    .original_string()
                    .map_err(RequestDispatchError::Request)?;
                native_log_output::info(
                    native_log_output::MAIN,
                    "ConnectivityService",
                    &format!(
                        "UID {caller_uid} attempted to release NetworkRequest for unowned request {details}"
                    ),
                );
                return Ok(());
            }
            AppRequestLookup::Owned(nri) => nri,
        };

        // handleRemoveNetworkRequest: each key removal precedes listen-network effects. The
        // no-network initial case is real; a later live NAI must use its original removal path.
        for (req, present) in nri
            .requests()
            .iter()
            .zip(self.authority.map().remove_request_keys(&nri))
        {
            if !present {
                let text = req
                    .original_string()
                    .map_err(RequestDispatchError::Request)?;
                native_log_output::warning(
                    native_log_output::MAIN,
                    "ConnectivityService",
                    &format!("Attempted removal of untracked request {text}"),
                );
                continue;
            }
            if req.type_ordinal() == 1 && self.collections.has_agents() {
                return Err(RequestDispatchError::LiveNetworkMatching);
            }
        }
        if nri.unlink_death_recipient().is_err() {
            // BinderProxy.unlinkToDeath throws NoSuchElementException; CS catches it with WTF
            // and continues the removal. Do not roll back request-key removal.
            let details = nri
                .original_string()
                .map_err(RequestDispatchError::Request)?;
            native_log_wtf::wtf_message(
                native_log_wtf::SYSTEM,
                "ConnectivityService",
                &format!("unlinkToDeath for already unlinked NRI {details}"),
            )
            .map_err(RequestDispatchError::Log)?;
        }
        if self.authority.map().remove_default(&nri) && self.collections.has_agents() {
            return Err(RequestDispatchError::LiveNetworkMatching);
        }
        nri.decrement_count().map_err(RequestDispatchError::Log)?;
        self.authority
            .map()
            .log_release(&nri)
            .map_err(RequestDispatchError::Map)?;
        if nri.has_active_request() || self.collections.has_agents() {
            return Err(RequestDispatchError::LiveNetworkMatching);
        }
        if self.collections.has_offers() {
            return Err(RequestDispatchError::LiveOfferMatching);
        }
        if call_on_unavailable {
            return Err(RequestDispatchError::UnavailableCallback);
        }
        Ok(())
    }
}

impl TypedEventDispatcher<Event> for Core {
    fn dispatch(&self, event: Event) {
        if let Err(error) = self.try_dispatch(event) {
            native_log_output::error(
                native_log_output::MAIN,
                "ConnectivityService",
                &format!("request Handler callback failed: {error}"),
            );
        }
    }

    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        let result = match event {
            Event::Register(nri) => self.register(nri),
            Event::Release(request, uid, unavailable) => self.release(request, uid, unavailable),
        };
        result.map_err(RequestDispatchError::into_callback_failure)
    }
}

/// Original InternalHandler event producer. Its typed payload is an owner-local representation
/// of Message.obj, not a substitute for the public Messenger/Bundle transport.
pub struct RequestEvents {
    core: Arc<Core>,
    handler: TypedHandler<Event>,
}

impl RequestEvents {
    /// EVENT_CONFIGURE_ALWAYS_ON_NETWORKS runs on this same CS Handler, so it enters the same
    /// registration/removal core as ordinary app requests without enqueuing a second event.
    pub(crate) fn register_on_handler(
        &self,
        nri: Arc<NetworkRequestInfo<LiveNetworkAgentInfo>>,
    ) -> Result<(), CallbackFailure> {
        self.core.register(nri).map_err(RequestDispatchError::into_callback_failure)
    }

    pub(crate) fn release_on_handler(
        &self,
        request: NetworkRequest,
    ) -> Result<(), CallbackFailure> {
        self.core.release(request, 1000, false).map_err(RequestDispatchError::into_callback_failure)
    }

    /// Binds event 21/22 to the CS Handler created on its one HandlerThread.
    pub fn new(
        handler: &Handler,
        authority: Arc<RequestAuthority>,
        collections: Arc<LiveNetworkCollections>,
        flags: Arc<ConnectivityFlags>,
    ) -> Self {
        let core = Arc::new(Core {
            authority,
            collections,
            flags,
        });
        let dispatcher: Arc<dyn TypedEventDispatcher<Event>> = core.clone();
        Self {
            core,
            handler: handler.typed(dispatcher),
        }
    }

    /// `Handler.sendMessage(EVENT_REGISTER_NETWORK_LISTENER, nri)` ignores false, while a
    /// genuine Handler exception still escapes before the synchronous LISTEN return.
    pub fn enqueue_register(
        &self,
        nri: Arc<NetworkRequestInfo<LiveNetworkAgentInfo>>,
    ) -> Result<(), HandlerError> {
        match self.handler.send(
            Event::Register(nri),
            MessageOptions {
                what: EVENT_REGISTER_NETWORK_LISTENER,
                ..MessageOptions::default()
            },
        ) {
            Err(HandlerError::QueueClosed) => Ok(()),
            other => other,
        }
    }

    /// requestNetwork posts event 19, not LISTEN's event 21; both original Handler cases call
    /// the same handleRegisterNetworkRequests over this request authority.
    pub fn enqueue_request(&self, nri: Arc<NetworkRequestInfo<LiveNetworkAgentInfo>>)
        -> Result<(), HandlerError> {
        match self.handler.send(Event::Register(nri), MessageOptions {
            what: EVENT_REGISTER_NETWORK_REQUEST, ..MessageOptions::default() }) {
            Err(HandlerError::QueueClosed) => Ok(()),
            result => result,
        }
    }

    /// Binder release posts event 22 with the captured calling UID; death already executes on
    /// this Handler via NetworkRequestInfo's original posted Runnable.
    pub fn enqueue_release(
        &self,
        request: NetworkRequest,
        calling_uid: i32,
    ) -> Result<(), HandlerError> {
        match self.handler.send(
            Event::Release(request, calling_uid, false),
            MessageOptions {
                what: EVENT_RELEASE_NETWORK_REQUEST,
                ..MessageOptions::default()
            },
        ) {
            Err(HandlerError::QueueClosed) => Ok(()),
            other => other,
        }
    }

    /// Weak back-reference prevents RequestMap → NRI → BinderDeathRecipient → CS Arc cycles.
    /// The actual death Runnable retains the NRI and executes this closure on the CS Handler.
    pub fn death_release_callback(&self) -> Arc<NetworkRequestRelease> {
        let weak: Weak<Core> = Arc::downgrade(&self.core);
        Arc::new(move |request, uid, unavailable| {
            if let Some(core) = weak.upgrade() {
                core.release(request, uid, unavailable)
                    .map_err(RequestDispatchError::into_callback_failure)
            } else {
                Ok(())
            }
        })
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ConnectivityService.SettingsObserver: one original ContentObserver(null) registered for each
//! setting URI, with URI→event lookup and delivery onto the existing CS Handler.

use native_context_sdk::{Error as ContentError, ContentObserverChange,
    ContentUri, NativeContentObserverTransport};
use native_context_sdk::{Context as NativeApplicationContext};
use native_handler_runtime::{CallbackFailure, Handler};
use std::fmt;
use std::sync::{Arc, Mutex};

const TAG: &str = "ConnectivityService";
const EVENT_APPLY_GLOBAL_HTTP_PROXY: i32 = 9;
const EVENT_CONFIGURE_ALWAYS_ON_NETWORKS: i32 = 30;
const EVENT_PRIVATE_DNS_SETTINGS_CHANGED: i32 = 37;
const EVENT_MOBILE_DATA_PREFERRED_UIDS_CHANGED: i32 = 54;
const EVENT_INGRESS_RATE_LIMIT_CHANGED: i32 = 56;

/// Original Context/ContentResolver registration failures retain their owner.
#[derive(Debug)]
pub enum SettingsObserverError {
    /// The original Context's ContentResolver or LoadedApk information was unavailable.
    Context(ContentError),
    /// The ContentService rejected this observer registration.
    Content(ContentError),
}
impl fmt::Display for SettingsObserverError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Context(error) => {
                write!(output, "Connectivity SettingsObserver Context: {error}")
            }
            Self::Content(error) => write!(output, "Connectivity SettingsObserver: {error}"),
        }
    }
}
impl std::error::Error for SettingsObserverError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Context(error) => Some(error),
            Self::Content(error) => Some(error),
        }
    }
}

struct State {
    context: NativeApplicationContext,
    handler: Handler,
    // HashMap's only reached operation is put/get, not iteration. Keep insertion order for
    // duplicate put semantics without creating an unrelated global URI registry.
    events: Mutex<Vec<(ContentUri, i32)>>,
    dispatch: Arc<dyn Fn(i32) -> Result<(), CallbackFailure> + Send + Sync>,
}

/// One SettingsObserver instance retained by ConnectivityService across all five initial and
/// two private-DNS registrations. ContentService retains the same observer Binder on each URI.
pub struct SettingsObserver {
    state: Arc<State>,
    observer: Arc<NativeContentObserverTransport>,
}
impl SettingsObserver {
    /// Allocates the original empty map and ContentObserver(null) without contacting Settings.
    pub fn new(
        context: NativeApplicationContext,
        handler: Handler,
        dispatch: Arc<dyn Fn(i32) -> Result<(), CallbackFailure> + Send + Sync>,
    ) -> Result<Self, SettingsObserverError> {
        let state = Arc::new(State {
            context,
            handler,
            events: Mutex::new(Vec::new()),
            dispatch,
        });
        let changed = state.clone();
        let observer = NativeContentObserverTransport::new_fallible_direct_original(
            Arc::new(move |change: ContentObserverChange| {
                if change.uris.is_empty() {
                    native_log_wtf::wtf_message(
                        native_log_wtf::SYSTEM,
                        TAG,
                        "Should never be reached.",
                    )
                    .map_err(|error| error.into_callback_failure())?;
                    return Ok(());
                }
                for uri in &change.uris {
                    let event = changed
                        .events
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .iter()
                        .find(|(candidate, _)| candidate == uri)
                        .map(|(_, event)| *event);
                    if let Some(event) = event {
                        let dispatch = changed.dispatch.clone();
                        crate::handler_messages::send(&changed.handler, event, move || {
                            dispatch(event)
                        })
                        .map_err(CallbackFailure::new)?;
                    } else {
                        native_log_output::error(
                            native_log_output::SYSTEM,
                            TAG,
                            &format!("No matching event to send for URI={}", uri.encoded()),
                        );
                    }
                }
                Ok(())
            }),
        )
        .map_err(SettingsObserverError::Content)?;
        Ok(Self { state, observer })
    }

    /// `mUriEventMap.put` precedes `Context.getContentResolver` and registration. Every call
    /// registers again, even when the same URI already has a mapped event.
    pub fn observe(
        &self,
        uri: ContentUri,
        event: i32,
    ) -> Result<(), SettingsObserverError> {
        {
            let mut events = self
                .state
                .events
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some((_, previous)) = events.iter_mut().find(|(candidate, _)| candidate == &uri)
            {
                *previous = event;
            } else {
                events.push((uri.clone(), event));
            }
        }
        let resolver = self
            .state
            .context
            .content_resolver()
            .map_err(SettingsObserverError::Context)?;
        let target_sdk = self
            .state
            .context
            .application_target_sdk()
            .map_err(SettingsObserverError::Context)?;
        let content_service = resolver.retained_service().map_err(SettingsObserverError::Content)?;
        resolver
            .register_retained_content_observer(
                &content_service,
                &uri,
                false,
                self.observer.clone(),
                self.state.context.user_id() as i32,
                target_sdk,
            )
            .map_err(SettingsObserverError::Content)?;
        Ok(())
    }

    /// The five immediate `registerSettingsCallbacks` calls in original URI/event order.
    pub fn register_constructor_settings(
        &self,
    ) -> Result<(), SettingsObserverError> {
        for (uri, event) in [
            (
                "content://settings/global/http_proxy",
                EVENT_APPLY_GLOBAL_HTTP_PROXY,
            ),
            (
                "content://settings/global/mobile_data_always_on",
                EVENT_CONFIGURE_ALWAYS_ON_NETWORKS,
            ),
            (
                "content://settings/global/wifi_always_requested",
                EVENT_CONFIGURE_ALWAYS_ON_NETWORKS,
            ),
            (
                "content://settings/secure/mobile_data_preferred_uids",
                EVENT_MOBILE_DATA_PREFERRED_UIDS_CHANGED,
            ),
            (
                "content://settings/global/ingress_rate_limit_bytes_per_second",
                EVENT_INGRESS_RATE_LIMIT_CHANGED,
            ),
        ] {
            self.observe(
                ContentUri::parse(uri).map_err(SettingsObserverError::Content)?,
                event,
            )?;
        }
        Ok(())
    }

    /// The three DnsManager private-DNS settings URIs registered later in the constructor.
    pub fn register_private_dns_settings(
        &self,
    ) -> Result<(), SettingsObserverError> {
        for uri in [
            "content://settings/global/private_dns_default_mode",
            "content://settings/global/private_dns_mode",
            "content://settings/global/private_dns_specifier",
        ] {
            self.observe(
                ContentUri::parse(uri).map_err(SettingsObserverError::Content)?,
                EVENT_PRIVATE_DNS_SETTINGS_CHANGED,
            )?;
        }
        Ok(())
    }
}

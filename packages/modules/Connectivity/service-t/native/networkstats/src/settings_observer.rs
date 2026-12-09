// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NetworkStatsService's `mContentObserver` for `netstats_combine_subtype_enabled`.
//! Its Handler, ContentResolver, Settings and subscription monitor are the service's existing
//! objects. This module owns no alternate Settings cache, ContentService or callback thread.

use crate::settings::DefaultNetworkStatsSettings;
use crate::subscriptions_monitor::NetworkStatsSubscriptionsMonitor;
use native_context_sdk::{Error as ContentError, ContentObserverChange, ContentService, ContentUri,
    NativeContentObserverTransport, ContentResolver as NativeContentResolver};
use native_context_sdk::{Context as NativeApplicationContext};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use std::fmt;
use std::sync::{Arc, Mutex};

const COMBINE_SUBTYPE_URI: &str = "content://settings/global/netstats_combine_subtype_enabled";

/// The same NetworkStatsSettings instance supplied to NetworkStatsService. Every callback and
/// shutdown reads it again; the production implementation is the original constant `false`.
pub trait CombineSubtypeSettings: Send + Sync {
    /// Original `NetworkStatsSettings.getCombineSubtypeEnabled` query.
    fn combine_subtype_enabled(&self) -> bool;
}

impl CombineSubtypeSettings for DefaultNetworkStatsSettings {
    fn combine_subtype_enabled(&self) -> bool {
        DefaultNetworkStatsSettings::combine_subtype_enabled(self)
    }
}

/// An original ContentResolver or monitor failure; no registration or stop failure is converted
/// into a successful start, and a failed stop precedes (and prevents) shutdown unregister.
pub enum SettingsObserverError {
    /// ContextImpl had not completed its original ApplicationInfo binding.
    Context(ContentError),
    /// The process-shared ContentResolver service lookup failed.
    Service(ContentError),
    /// URI, registration or unregister failed in the original ContentResolver path.
    Content(ContentError),
    /// The original Handler post failed for a reason other than its ignored false result.
    Post(HandlerError),
    /// Subscription monitoring failed before shutdown could unregister this observer.
    Monitor(binder::Status),
}

impl fmt::Display for SettingsObserverError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Context(error) | Self::Service(error) => error.fmt(out),
            Self::Monitor(error) => error.fmt(out),
            Self::Content(error) => error.fmt(out),
            Self::Post(error) => error.fmt(out),
        }
    }
}
impl fmt::Debug for SettingsObserverError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, out)
    }
}
impl std::error::Error for SettingsObserverError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Context(error) | Self::Service(error) => Some(error),
            Self::Monitor(error) => Some(error),
            Self::Content(error) => Some(error),
            Self::Post(error) => Some(error),
        }
    }
}

struct ObserverRegistration {
    // The adapter retains the same Binder identity even if register returned false or threw:
    // Java ContentObserver.getContentObserver had already constructed its Transport.
    service: Option<ContentService>,
    transport: Option<Arc<NativeContentObserverTransport>>,
}

/// One service-owned `ContentObserver(handler)` instance, with lazy transport creation at the
/// first `registerContentObserver` call and release before unregister's ContentService IPC.
pub struct SettingsObserver {
    handler: Handler,
    settings: Arc<dyn CombineSubtypeSettings>,
    monitor: NetworkStatsSubscriptionsMonitor,
    registration: Mutex<ObserverRegistration>,
}

impl SettingsObserver {
    /// The original constructor only retains the supplied Handler, Settings and monitor. It
    /// does not query ContentService or register its Binder transport before `systemReady`.
    pub fn new(handler: Handler, settings: Arc<dyn CombineSubtypeSettings>,
        monitor: NetworkStatsSubscriptionsMonitor) -> Self {
        Self { handler, settings, monitor, registration: Mutex::new(ObserverRegistration {
            service: None, transport: None,
        }) }
    }

    /// `systemReady`: register the exact Global URI without descendants, then enqueue one
    /// onChange runnable on the original Handler. The register result boolean is ignored like
    /// ContentResolver's void API, so a legacy swallowed false still schedules the first read.
    pub fn register_and_post_initial(&self, resolver: &NativeContentResolver,
        context: &NativeApplicationContext) -> Result<(), SettingsObserverError> {
        let uri = ContentUri::parse(COMBINE_SUBTYPE_URI)
            .map_err(SettingsObserverError::Content)?;
        let user_id = context.user_id() as i32;
        let target_sdk = context.application_target_sdk()
            .map_err(SettingsObserverError::Context)?;
        // ContentResolver.getContentService runs before ContentObserver.getContentObserver.
        // The former may cross Binder, so do not hold the observer's transport lock there.
        let service = resolver.retained_service()
            .map_err(SettingsObserverError::Service)?;
        let (retained_service, transport) = {
            let mut registration = self.registration.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // Keep the first endpoint with the Binder identity registered through it. The
            // process-shared ContentResolver cache supplies the same service on later calls.
            if registration.service.is_none() {
                registration.service = Some(service);
            }
            let transport = match &registration.transport {
                Some(transport) => transport.clone(),
                None => {
                    let settings = self.settings.clone();
                    let monitor = self.monitor.clone();
                    let transport = NativeContentObserverTransport::new_fallible_handler(
                        self.handler.clone(),
                        Arc::new(move |change: ContentObserverChange| {
                            // ContentObserver's collection overload invokes onChange once per
                            // URI. The anonymous override ignores URI and selfChange.
                            for _uri in change.uris {
                                on_change(settings.as_ref(), &monitor)?;
                            }
                            Ok(())
                        }),
                    ).map_err(SettingsObserverError::Content)?;
                    registration.transport = Some(transport.clone());
                    transport
                }
            };
            (registration.service.as_ref()
                .expect("ContentService retained before transport").clone(), transport)
        };
        resolver.register_retained_content_observer(&retained_service, &uri, false, transport,
            user_id, target_sdk).map_err(SettingsObserverError::Content)?;

        let settings = self.settings.clone();
        let monitor = self.monitor.clone();
        match HandlerExecutor::new(&self.handler).execute_fallible(move || {
            on_change(settings.as_ref(), &monitor)
        }) {
            // Handler.post returns false after Looper quit; the original caller ignores it.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(SettingsObserverError::Post(error)),
        }
    }

    /// `shutdownLocked` evaluates the same Settings object afresh, stops monitoring only when
    /// subtype combining is disabled, and then unregisters. A stop failure prevents unregister.
    pub fn shutdown(&self, resolver: &NativeContentResolver)
        -> Result<(), SettingsObserverError> {
        if !self.settings.combine_subtype_enabled() {
            self.monitor.stop().map_err(SettingsObserverError::Monitor)?;
        }
        let (service, transport) = {
            let mut registration = self.registration.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (registration.service.take(), registration.transport.take())
        };
        if let Some(transport) = transport {
            if let Some(service) = service {
                resolver.unregister_retained_content_observer(&service, &transport)
                    .map_err(SettingsObserverError::Content)?;
            } else {
                // Registration never fetched ContentService; there is no Binder to unregister.
                drop(transport);
            }
        }
        Ok(())
    }
}

fn on_change(settings: &dyn CombineSubtypeSettings,
    monitor: &NetworkStatsSubscriptionsMonitor) -> Result<(), CallbackFailure> {
    if !settings.combine_subtype_enabled() {
        monitor.start().map_err(native_binder_failure_sdk::status_to_callback_failure)
    } else {
        monitor.stop().map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
}

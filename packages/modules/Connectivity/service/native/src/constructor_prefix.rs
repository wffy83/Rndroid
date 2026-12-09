// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The first contiguous portion of the original ConnectivityService constructor, ending at
//! Settings.Secure's pending-intent release delay read. No Binder is published from this stage;
//! the enclosing constructor must continue through NPMS registration and all later slots before
//! Host may publish its `IConnectivityManager` identity.

use crate::bpf::{BpfInitializationError, BpfNetMaps};
use crate::connectivity_flags::ConnectivityFlags;
use crate::connectivity_resources::{
    ConnectivityResourceValues, ConnectivityResources, ConnectivityResourcesError,
};
use crate::net_id_manager::NetIdManager;
use crate::permission_monitor::{PermissionMonitor, PermissionMonitorConstructionError};
use crate::request_authority::{RequestAuthority, RequestAuthorityError};
use crate::wakeup_mark::{validate_u_wakeup_mark, InvalidWakeupMark};
use binder::SpIBinder;
use native_settings_int_sdk::NativeSettingsIntClient;
use native_context_sdk::{Context as NativeApplicationContext};
use native_handler_runtime::{CallbackFailure, Handler, HandlerThread, THREAD_PRIORITY_DEFAULT};
use std::error::Error;
use std::fmt;
use std::io;
use std::sync::Arc;

const LINGER_DELAY_PROPERTY: &str = "persist.netmon.linger";
const DEFAULT_LINGER_DELAY_MS: i32 = 30_000;
const DEFAULT_NASCENT_DELAY_MS: i32 = 5_000;
const RELEASE_PENDING_INTENT_DELAY: &str = "connectivity_release_pending_intent_delay_ms";

/// Original operation whose failure stops the constructor without publishing the service.
#[derive(Debug)]
pub enum ConstructorPrefixError {
    /// Context.getSystemService(DnsResolverServiceManager) failed.
    DnsResolverManager(CallbackFailure),
    /// A null DnsResolverServiceManager is dereferenced before the main constructor body.
    NullDnsResolverManager,
    /// Context.NETD_SERVICE StaticServiceFetcher failed.
    Netd(CallbackFailure),
    /// Default request construction, counter, or LocalLog failed.
    Requests(RequestAuthorityError),
    /// Original property service failed at the linger-delay read.
    LingerProperty(native_system_properties::Error),
    /// Selected connectivity resources or a typed resource read failed.
    Resources(ConnectivityResourcesError),
    /// API-34 network wakeup mark/mask pair violated the overlay contract.
    WakeupMark(InvalidWakeupMark),
    /// Original BpfNetMaps constructor failed before HandlerThread allocation.
    Bpf(BpfInitializationError),
    /// HandlerThread construction or start failed at its original operation.
    Thread(io::Error),
    /// Original Handler(nullable getLooper) constructor failed.
    Handler(CallbackFailure),
    /// PermissionMonitor constructor's Context manager lookups failed.
    PermissionMonitor(PermissionMonitorConstructionError),
    /// Context.getContentResolver failed before Settings.Secure.getInt.
    ContentResolver(CallbackFailure),
    /// Same resolver's Settings.Secure.getInt failed.
    ReleaseDelay(CallbackFailure),
}

impl fmt::Display for ConstructorPrefixError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DnsResolverManager(error) | Self::Netd(error) | Self::ReleaseDelay(error)
                | Self::Handler(error) | Self::ContentResolver(error) => {
                fmt::Display::fmt(error, output)
            }
            Self::NullDnsResolverManager => output.write_str("DnsResolverServiceManager was null"),
            Self::Requests(error) => fmt::Display::fmt(error, output),
            Self::LingerProperty(error) => fmt::Display::fmt(error, output),
            Self::Resources(error) => fmt::Display::fmt(error, output),
            Self::WakeupMark(error) => fmt::Display::fmt(error, output),
            Self::Bpf(error) => fmt::Display::fmt(error, output),
            Self::Thread(error) => fmt::Display::fmt(error, output),
            Self::PermissionMonitor(error) => fmt::Display::fmt(error, output),
        }
    }
}
impl Error for ConstructorPrefixError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::DnsResolverManager(error) | Self::Netd(error) | Self::ReleaseDelay(error)
                | Self::Handler(error) | Self::ContentResolver(error) => {
                Some(error)
            }
            Self::Requests(error) => Some(error),
            Self::LingerProperty(error) => Some(error),
            Self::Resources(error) => Some(error),
            Self::WakeupMark(error) => Some(error),
            Self::Bpf(error) => Some(error),
            Self::Thread(error) => Some(error),
            Self::PermissionMonitor(error) => Some(error),
            Self::NullDnsResolverManager => None,
        }
    }
}

impl ConstructorPrefixError {
    /// Transfers an originating owner failure without recapturing its Throwable.
    pub(crate) fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::DnsResolverManager(error) | Self::Netd(error) | Self::ReleaseDelay(error)
                | Self::Handler(error) | Self::ContentResolver(error) => error,
            Self::Resources(error) => error.into_callback_failure(),
            Self::PermissionMonitor(error) => match error {
                PermissionMonitorConstructionError::Package(error)
                | PermissionMonitorConstructionError::User(error)
                | PermissionMonitorConstructionError::SystemConfig(error) => error.into_callback_failure(),
            },
            Self::Thread(error) => native_handler_runtime::callback_failure_from_io(error),
            Self::Requests(RequestAuthorityError::DefaultNri(error)) => match error {
                crate::network_request_info::NetworkRequestInfoError::Counter(error)
                | crate::network_request_info::NetworkRequestInfoError::DeathLink(error) =>
                    native_binder_failure_sdk::status_to_callback_failure(error),
                crate::network_request_info::NetworkRequestInfoError::DeathPost(
                    native_handler_runtime::HandlerError::CallbackFailed(error)) => error,
                other => CallbackFailure::new(other),
            },
            Self::Requests(RequestAuthorityError::Register(
                crate::request_map::RequestMapError::Request(error)
                | crate::request_map::RequestMapError::Timestamp(error))) =>
                    crate::constructor_tail::constructor_tail_failure(error),
            // These existing producers have only typed Native diagnostics, not an original
            // Throwable readout. Retain them without inventing a Java class or stack.
            other => CallbackFailure::new(other),
        }
    }
}

/// Constructor-owned state retained across the later NPMS/Pac/Netd/Settings continuation.
/// These are original service fields, not a second request or permission authority.
#[allow(dead_code)] // Consumed by the enclosing constructor once its shared NPMS edge lands.
pub struct ConstructorPrefix {
    pub(crate) context: NativeApplicationContext,
    pub(crate) dns_resolver: SpIBinder,
    pub(crate) netd: Option<SpIBinder>,
    pub(crate) flags: Arc<ConnectivityFlags>,
    pub(crate) net_ids: NetIdManager,
    pub(crate) resources: Arc<ConnectivityResources>,
    pub(crate) requests: Arc<RequestAuthority>,
    pub(crate) linger_delay_ms: i32,
    pub(crate) nascent_delay_ms: i32,
    pub(crate) cellular_radio_timesharing_capable: bool,
    pub(crate) wakeup_mark: i32,
    pub(crate) wakeup_mask: i32,
    pub(crate) bpf: Arc<BpfNetMaps>,
    pub(crate) handler_thread: Arc<HandlerThread>,
    pub(crate) permission_monitor: Arc<PermissionMonitor>,
    pub(crate) handler: Handler,
    pub(crate) tracker_handler: Handler,
    pub(crate) diagnostics_handler: Handler,
    pub(crate) release_pending_intent_delay_ms: i32,
}

impl ConstructorPrefix {
    /// Evaluates the public constructor's DNS/netd arguments, then the main body in Java order
    /// through the secure setting. Three distinct Handlers share the one started HandlerThread.
    pub fn begin(
        context: NativeApplicationContext,
        settings: &NativeSettingsIntClient,
    ) -> Result<Self, ConstructorPrefixError> {
        let dns_manager = context
            .dns_resolver_service_manager()
            .map_err(|error| ConstructorPrefixError::DnsResolverManager(error.into_callback_failure()))?
            .ok_or(ConstructorPrefixError::NullDnsResolverManager)?;
        let dns_resolver = unsafe {
            native_framework::native_dns_resolver_service_manager::get_service(
                dns_manager.as_abi())
        }.map_err(|error| ConstructorPrefixError::DnsResolverManager(
            native_binder_failure_sdk::status_to_callback_failure(error)))?;
        // `new IpConnectivityLog()` has no constructor effects; its lazy service lookup occurs
        // only at a later logging consumer, after this current LISTEN path.
        let netd = context
            .netd_service()
            .map_err(|error| ConstructorPrefixError::Netd(error.into_callback_failure()))?;

        let flags = Arc::new(ConnectivityFlags::new());
        let net_ids = NetIdManager::new();
        let resources = Arc::new(ConnectivityResources::new(context.clone()));
        let requests =
            Arc::new(RequestAuthority::new(&context).map_err(ConstructorPrefixError::Requests)?);

        let linger_delay_ms =
            native_system_properties::get_int(LINGER_DELAY_PROPERTY, DEFAULT_LINGER_DELAY_MS)
                .map_err(ConstructorPrefixError::LingerProperty)?;
        let nascent_delay_ms = DEFAULT_NASCENT_DELAY_MS;
        let selected = resources
            .get()
            .map_err(ConstructorPrefixError::Resources)?;
        let values = ConnectivityResourceValues::new(&selected);
        let cellular_radio_timesharing_capable = values
            .boolean(crate::resource_ids::CONFIG_CELLULAR_RADIO_TIMESHARING_CAPABLE)
            .map_err(ConstructorPrefixError::Resources)?;
        let mark = values
            .integer(crate::resource_ids::CONFIG_NETWORKWAKEUPPACKETMARK)
            .map_err(ConstructorPrefixError::Resources)?;
        let mask = values
            .integer(crate::resource_ids::CONFIG_NETWORKWAKEUPPACKETMASK)
            .map_err(ConstructorPrefixError::Resources)?;
        let (wakeup_mark, wakeup_mask) =
            validate_u_wakeup_mark(mark, mask).map_err(ConstructorPrefixError::WakeupMark)?;

        let bpf = Arc::new(
            BpfNetMaps::new(context.clone(), netd.clone()).map_err(ConstructorPrefixError::Bpf)?,
        );
        let handler_thread = Arc::new(
            HandlerThread::construct("ConnectivityServiceThread", THREAD_PRIORITY_DEFAULT)
                .map_err(ConstructorPrefixError::Thread)?,
        );
        let permission_monitor = Arc::new(
            PermissionMonitor::new(
                context.clone(),
                netd.clone(),
                bpf.clone(),
                handler_thread.clone(),
            )
            .map_err(ConstructorPrefixError::PermissionMonitor)?,
        );
        handler_thread
            .start_constructed()
            .map_err(ConstructorPrefixError::Thread)?;
        let queue = handler_thread.looper_queue();
        let handler = Handler::new_on_queue(queue.as_ref()).map_err(ConstructorPrefixError::Handler)?;
        let queue = handler_thread.looper_queue();
        let tracker_handler = Handler::new_on_queue(queue.as_ref()).map_err(ConstructorPrefixError::Handler)?;
        let queue = handler_thread.looper_queue();
        let diagnostics_handler = Handler::new_on_queue(queue.as_ref()).map_err(ConstructorPrefixError::Handler)?;

        let _resolver = context
            .content_resolver()
            .map_err(|error| ConstructorPrefixError::ContentResolver(error.into_callback_failure()))?;
        let release_pending_intent_delay_ms = settings
            .secure_for_user(
                RELEASE_PENDING_INTENT_DELAY,
                5_000,
                context.user_id() as i32,
            )
            .map_err(ConstructorPrefixError::ReleaseDelay)?;

        Ok(Self {
            context,
            dns_resolver,
            netd,
            flags,
            net_ids,
            resources,
            requests,
            linger_delay_ms,
            nascent_delay_ms,
            cellular_radio_timesharing_capable,
            wakeup_mark,
            wakeup_mask,
            bpf,
            handler_thread,
            permission_monitor,
            handler,
            tracker_handler,
            diagnostics_handler,
            release_pending_intent_delay_ms,
        })
    }
}

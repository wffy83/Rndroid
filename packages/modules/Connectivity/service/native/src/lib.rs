// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native ConnectivityService owner modules. The service authority is published only after
//! its original constructor and network-request registration path have been paired.

/// Original automatic keepalive constructor and daily wakeup metrics callback.
pub mod automatic_on_off_keepalive_tracker;
/// Reached IConnectivityManager local/remote Binder transactions over the same CS authority.
pub mod binder_service;
/// Original pinned BPF map initialization and mature TrafficController startup, shared with
/// NetworkStatsFactory through one stateless client and the same C++ map owner.
pub use native_connectivity_bpf_client as bpf;
/// Original BpfNetMaps statsd pull callback on process-shared BackgroundThread.
mod bpf_pull;
/// Constructor-time carrier-service UID authority and Telephony callback lifecycle.
pub mod carrier_privilege_authenticator;
/// No-service NetworkAgentInfo's real ClatCoordinator pinned-map initialization.
pub mod clat_coordinator;
/// API-34 companion-device proxy's lazy manager lookup boundary.
pub mod companion_device_proxy;
/// Original constructor-default flags, loaded at ConnectivityService.systemReady.
pub mod connectivity_flags;
/// ConnectivityResources package selection and resource reads.
pub use native_connectivity_resources as connectivity_resources;
/// Constructor-tail module-version-gated frozen-socket callback decision.
pub mod constructor_feature;
/// Original Stats/Policy/Pac/Telephony/AppOps/Carrier constructor continuation.
pub mod constructor_policy;
/// Original WakeLock/legacy-network/User.ALL receiver constructor continuation.
pub mod constructor_post_policy;
/// Original public/protected constructor prefix through the first secure Settings read.
pub mod constructor_prefix;
/// User.ALL user and package broadcast registrations at their original constructor slots.
pub mod constructor_receivers;
/// Original Netd/Settings/MPT/no-service/feature constructor tail and one Binder identity.
pub mod constructor_tail;
/// Constructor-time default NetworkRequest values and request ID sequence.
pub mod default_requests;
/// Frozen V11 IDnsResolver listener retained by the same ConnectivityService.
mod dns_resolver_callback;
/// DnsManager constructor and per-network state with original framework value owners.
pub mod dns_manager;
/// DSCP policy pinned map initialization.
pub mod dscp;
/// Exact Handler.post/Message.sendToTarget false-return semantics for CS-owned callbacks.
pub mod handler_messages;
/// Original signed 64-bit Settings.Global ingress rate read.
pub mod ingress_rate_limit;
/// Original ConnectivityServiceInitializer and its same-authority SystemService lifecycle.
pub mod initializer;
/// Constructor-time socket-keepalive overlay parsing and slot values.
pub mod keepalive_resources;
/// Keepalive subscription caches and the original BackgroundThread/direct-listener path.
pub mod keepalive_stats_tracker;
/// Constructor-reached KeepaliveTracker and TcpKeepaliveController initial state.
pub mod keepalive_tracker;
/// Original legacy network type support slots.
pub mod legacy_type_tracker;
/// Constructor-time notification rate limiting and original selected Resources.
pub mod linger_monitor;
/// Synchronous listenForNetwork permission and NetworkCapabilities transformations.
pub mod listen_request;
/// Initial selected-subscription policy values and subsequent original listener state.
pub mod multinetwork_policy_tracker;
/// ConnectivityService's one NetIdManager and reservation sequence.
pub mod net_id_manager;
/// Original generated-AIDL INetd unsolicited listener with retained CS callback identity.
pub mod netd_callback;
/// Constructor-time netd activity state and shared RemoteCallbackList identity.
pub mod network_activity_tracker;
/// NetworkAgentInfo's never-published no-service sentinel and actual constructor effects.
pub mod network_agent_info;
/// Constructor-time User.ALL notification manager and initial notification state.
pub mod network_notification_manager;
/// Original volatile ranker configuration, initially read from MPT.
pub mod network_ranker;
/// Original NetworkRequestInfo counter, Binder death and Handler-release state.
pub mod network_request_info;
/// PermissionMonitor constructor state and LISTEN's synchronized UID permission query.
pub mod permission_monitor;
/// Original CS mPolicyCallback and Handler event 51, sharing the live NAI collection.
pub mod policy_callback;
/// PacProxyManager listener and initial proxy tracking.
pub mod proxy_tracker;
/// QosCallbackTracker initial Handler/counter identity and callback state.
pub mod qos_callback_tracker;
/// Original CS request sequence/counters/table with default registration order.
pub mod request_authority;
/// Original regular and privileged network request counters.
pub mod request_counter;
/// Original CS InternalHandler register/release events over the same request authority.
pub mod request_dispatch;
/// The one ConnectivityService request map and default-request set.
pub mod request_map;
/// ConnectivityService's one URI-event observer and ContentService registrations.
pub mod settings_observer;
/// Original post-publication ConnectivityService.systemReady sequence.
mod system_ready;
/// Constructor-time API-34 packet-wakeup overlay validation.
pub mod wakeup_mark;

// Compiled ServiceConnectivityResources IDs; only this service owner reads them.
#[allow(dead_code)] // Consumed as each original constructor resource read is paired below.
mod resource_ids {
    include!(concat!(
        env!("OUT_DIR"),
        "/connectivity_service_resource_ids.rs"
    ));
}

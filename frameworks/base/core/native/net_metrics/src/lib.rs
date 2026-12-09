// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.net.metrics values and generated interfaces for the selected service.
//! Service state remains in its original SS owners; there is no new global logger.
mod network;
pub use network::{NetworkMetrics,Summary,summary_reference};
mod default;
pub use default::{DefaultNetworkEvent,default_event_reference};
/// Original INetdEventCallback.Stub.asInterface and its local/remote method dispatch.
pub mod netd_callback;
/// Original final APF event, Builder, CREATOR and same-object Parcelable issuer.
pub mod apf;
mod event;
pub use event::{ConnectivityMetricsEvent,RateLimitKey,event_reference};
/// Original generated netd listener Stub and its finite service override seam.
pub mod netd_listener;
/// Original generated IIpConnectivityMetrics local/remote interface and Stub.
pub mod connmetrics;
/// Original packet-wakeup event and per-interface statistics values.
pub mod wakeup;

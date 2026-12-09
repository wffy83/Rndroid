// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original LingerMonitor constructor and notification rate-limit state.

use crate::connectivity_resources::{ConnectivityResources, ConnectivityResourcesError};
use crate::network_notification_manager::NetworkNotificationManager;
use native_context_sdk::{Context as NativeApplicationContext};
use native_system_resources_client::Resources;
use std::sync::{Arc, Mutex};

/// The constructor retains the selected package Resources and the same notifier object used by
/// ConnectivityService. Network-switch producers update these maps later on the service thread.
#[allow(dead_code)] // Constructed by the paired ConnectivityService original constructor.
pub struct LingerMonitor {
    context: NativeApplicationContext,
    resources: Option<Resources>,
    notifier: Arc<NetworkNotificationManager>,
    daily_limit: i32,
    rate_limit_millis: i64,
    first_notification_millis: Mutex<i64>,
    last_notification_millis: Mutex<i64>,
    notification_counter: Mutex<i32>,
    notifications: Mutex<Vec<(i32, i32)>>,
    ever_notified: Mutex<Vec<(i32, bool)>>,
}

impl LingerMonitor {
    /// `new ConnectivityResources(context).get()` is eager here, unlike the notifier's lazy
    /// resource member. The initial last-notification timestamp is `-rateLimitMillis`.
    pub fn new(
        context: NativeApplicationContext,
        notifier: Arc<NetworkNotificationManager>,
        daily_limit: i32,
        rate_limit_millis: i64,
    ) -> Result<Self, ConnectivityResourcesError> {
        let resources = ConnectivityResources::new(context.clone()).get()?;
        Ok(Self {
            context,
            resources,
            notifier,
            daily_limit,
            rate_limit_millis,
            first_notification_millis: Mutex::new(0),
            last_notification_millis: Mutex::new(rate_limit_millis.wrapping_neg()),
            notification_counter: Mutex::new(0),
            notifications: Mutex::new(Vec::new()),
            ever_notified: Mutex::new(Vec::new()),
        })
    }
}

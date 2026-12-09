// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! `NetworkNotificationManager` constructor state reached by ConnectivityService startup.

use crate::connectivity_resources::ConnectivityResources;
use native_context_sdk::{Context as NativeApplicationContext, NotificationManager as NativeContextNotificationManager, TelephonyManager as NativeContextTelephonyManager};
use std::sync::Mutex;

/// Retains the current-user Context, Telephony manager, User.ALL Notification manager, and
/// initially empty SparseIntArray from the original constructor. Notification-producing paths
/// must mutate this same instance; construction does not post or display a notification.
#[allow(dead_code)] // The network event producers follow service construction.
pub struct NetworkNotificationManager {
    context: NativeApplicationContext,
    telephony: NativeContextTelephonyManager,
    notification_manager: Option<NativeContextNotificationManager>,
    notification_types: Mutex<Vec<(i32, i32)>>,
    resources: ConnectivityResources,
}

impl NetworkNotificationManager {
    /// Executes `createContextAsUser(UserHandle.ALL, 0).getSystemService(NOTIFICATION_SERVICE)`
    /// before allocating the empty notification-type map and lazy ConnectivityResources.
    pub fn new(
        context: NativeApplicationContext,
        telephony: NativeContextTelephonyManager,
    ) -> Result<Self, native_context_sdk::Error> {
        let all_users_context = context.create_system_context_for_all_users()?;
        let notification_manager = all_users_context.notification_manager()?;
        let notification_types = Mutex::new(Vec::new());
        let resources = ConnectivityResources::new(context.clone());
        Ok(Self {
            context,
            telephony,
            notification_manager,
            notification_types,
            resources,
        })
    }
}

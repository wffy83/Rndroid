// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NotificationManagerService authority in system_server.
//!
//! Construction, policy recovery, Binder publication and LocalService registration belong to
//! this one owner. The subordinate modules never publish an independently ready service.

mod adjustment_ingress;
mod archive;
mod calendar_tracker;
mod condition_ingress;
mod countdown_condition_provider;
mod event_condition_provider;
mod group_helper;
mod notification_assistants;
mod notification_binder_service;
mod notification_channel_logger;
mod notification_record_logger;
mod notification_post_report;
mod notification_post_tracker;
mod notification_rate_estimator;
mod notification_review_permissions_receiver;
mod notification_history_manager;
mod notification_enqueue;
mod notification_listeners;
mod notification_lists;
mod notification_record;
mod notification_settings_observer;
mod notification_signal_extractors;
mod notification_subservice_effects;
mod notification_usage_stats;
mod notification_worker;
mod notification_comparator;
mod policy_xml;
mod preferences_helper;
mod ranking_handler;
mod ranking_helper;
mod role_observer;
mod schedule_condition_provider;
mod shortcut_helper;
mod sbn_holder;
mod snooze_helper;
mod vibrator_helper;
mod validate_notification_people;

// ConditionProviders and ZenModeHelper retain their original distinct owners and modules;
// this alias only gives the NMS condition Binder ingress its existing source path.
use crate::native_condition_providers as condition_providers;

// Generated IDs are included once in their original NMS crate. Consumers keep their resource
// lookups at the original statements; these modules introduce no state or resource cache.
mod resource_ids {
    pub(super) mod service {
        include!(concat!(env!("OUT_DIR"), "/notification_service_resource_ids.rs"));
    }
    pub(super) mod record {
        include!(concat!(env!("OUT_DIR"), "/notification_record_resource_ids.rs"));
    }
}

mod service;
pub use service::NotificationManagerServiceProduction;

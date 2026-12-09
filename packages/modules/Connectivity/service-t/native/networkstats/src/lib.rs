// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original NetworkStatsService owner. Factory accounting is paired with its mature BPF
//! producer; construction and phase550 share the same service authority. Host integration
//! and real consumer validation remain pending.
pub mod service;
pub mod initializer;
mod observers;
mod bpf_reader;
pub mod dependencies;
pub mod factory;
pub mod interface_map_updater;
pub mod maps;
pub mod persistent_int;
pub mod settings;
pub mod sk_destroy_listener;
pub mod subscriptions_monitor;
pub mod recorder;
pub mod settings_observer;
pub mod non_monotonic_observer;
mod uid_stats;

mod resource_ids {
    include!(concat!(env!("OUT_DIR"), "/network_stats_resource_ids.rs"));
}

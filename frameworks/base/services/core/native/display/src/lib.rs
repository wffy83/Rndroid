// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original DMS server in progress: constructor, onStart and phase-100 startup path connected.
//! LocalDisplayDevice's mode state is not a replacement display authority or a readiness gate.
pub mod local_display_adapter;
pub mod virtual_display_adapter;
pub mod display_adapter;
pub mod display_device;
pub mod display_device_info;
pub mod display_device_config;
pub mod persistent_data_store;
pub mod brightness_setting;
mod brightness_tracker;
pub mod high_brightness_mode_metadata;
pub mod wakelock_controller;
pub mod proximity_state_controller;
pub mod display_state_controller;
pub mod display_power_controller2;
mod automatic_brightness_controller;
mod display_power_state;
mod color_fade;
mod ramp_animator;
pub mod automatic_brightness_strategy;
pub mod brightness_event;
pub mod high_brightness_mode_controller;
pub mod brightness_throttler;
pub mod display_brightness_controller;
pub mod color;
pub mod white_balance;
mod brightness_mapping_strategy;
mod power_trace;
pub mod display_blanker;
pub mod display_device_repository;
pub mod logical_display;
pub mod display_group;
pub mod layout;
pub mod device_state_to_layout_map;
pub mod logical_display_mapper;
pub mod mode;
pub mod service;
pub(crate) mod local_service;
mod binder_service;
pub use binder_service::DisplayLifecycle;
mod config_resources { include!(concat!(env!("OUT_DIR"), "/display_config_resource_ids.rs")); }
/// Original DisplayManagerService.SyncRoot, shared with repository, mapper and every adapter.
/// Data Mutex borrows must end before Binder calls or monitor waits/reentrant callbacks.
pub use native_monitor_client::Monitor as SyncRoot;

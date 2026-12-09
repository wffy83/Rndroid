// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original SystemUI Keyguard screen/wake component, statically part of its APK image.
//! KeyguardService receives its scoped Mediator and animations from SysUIComponent.
#![allow(missing_docs)]
#![deny(unsafe_op_in_unsafe_fn)]
pub mod dump_manager;
pub mod status_bar_window_controller;
pub mod status_bar_content_insets_geometry;
pub mod status_bar_content_insets_provider;
pub mod status_bar_window_view;
#[cfg(feature = "wallpaper-diagnostic-image")]
mod phone_status_bar_view;
mod declared_views;
mod collapsed_status_bar_views;
pub mod collapsed_status_bar_visibility;
mod light_bar_controller;
pub mod light_bar_transitions;
pub mod navigation_mode_controller;
pub mod device_provisioned_controller;
pub mod navigation_bar;
mod edge_back_gesture_handler;
mod back_panel;
mod back_panel_controller;
pub mod key_button_view;
mod nearest_touch_frame;
mod navigation_handle;
mod key_button_drawable;
mod navigation_dead_zone;
mod navigation_button_effects;
mod navigation_bar_lifecycle;
mod navigation_bar_transitions;
mod nav_bar_helper;
mod navigation_bar_controller;
mod navigation_bar_inflater_view;
mod navigation_bar_view;
mod reverse_linear_layout;
pub mod overview_proxy_service;
pub mod overview_proxy_recents;
pub mod sys_ui_state;
pub mod phone_status_bar_transitions;
pub mod status_bar_initializer;
pub mod keyguard_lifecycles_dispatcher;
mod keyguard_security_model;
mod keyguard_slice_provider;
mod keyguard_bypass_controller;
mod device_posture_controller;
mod doze_parameters;
mod doze_service;
mod tuner_service;
mod zen_mode_controller;
mod keyguard_slice_view;
pub mod keyguard_service;
pub mod keyguard_service_screen_receiver;
pub mod keyguard_view_mediator;
mod status_bar_keyguard_view_manager;
#[cfg(target_os = "android")]
mod lock_pattern_checker;
#[cfg(target_os = "android")]
mod keyguard_pin_view;
#[cfg(target_os = "android")]
mod keyguard_pin_layout;
#[cfg(target_os = "android")]
mod keyguard_primary_bouncer;
mod keyguard_update_monitor;
mod next_alarm_controller;
mod keyguard_power;
mod keyguard_alarms;
pub mod pending_tasks_container;
pub mod screen_lifecycle;
pub mod screen_on_coordinator;
pub mod wakefulness_lifecycle;
mod resources { include!(concat!(env!("OUT_DIR"), "/systemui_keyguard_resource_ids.rs")); }
// Original SystemUI package compilation, sharing the above same DumpManager and
// PendingTasks objects. Concrete factory/Mediator/Shell assembly is not supplied here.
pub mod application_startables;
pub mod configuration_controller;
pub mod status_bar_window_state_controller;
mod status_bar_hide_icons_for_bouncer_manager;
mod status_bar_bounds_provider;
mod letterbox_appearance_calculator;
mod letterbox_background_provider;
pub mod status_bar_icon_list;
pub mod status_bar_icon_controller;
pub mod status_bar_icon_view;
mod status_bar_clock;
mod broadcast_dispatcher;
mod battery_controller;
mod battery_meter_view;
mod accessorized_battery_drawable;
mod status_icon_container;
pub mod dark_icon_dispatcher;
pub mod dark_icon_manager;
mod status_bar_icon_tuning;
pub mod boot_complete_cache;
pub mod core_startable;
pub mod init_controller;
pub mod notification_channels;
pub mod system_ui_application;
pub mod system_ui_app_component_factory;
pub mod image_application;
pub mod image_service;
pub mod system_ui_service;
// Actual ImageWallpaper package bodies. This does not supply a factory/image
// or replace the still-unfinished injected UserTracker/Initializer graph.
pub mod concurrency { pub mod executor_impl; }
pub mod settings { pub mod user_tracker; pub mod user_tracker_impl; pub mod display_tracker; }
pub mod log { pub mod logcat_echo_tracker; pub mod log_buffer; }
pub mod media_nearby_devices_logger;
pub mod nearby_media_devices_manager;
pub mod command_queue;
pub mod central_surfaces_status_bar;
mod primary_ui_windows;
mod primary_overview;
mod notification_shade_window_controller;
mod notification_shade_window_view;
mod notification_shade_window_view_controller;
mod notification_panel_view;
mod notification_listener;
mod keyguard_status_view;
mod scrim_view;
mod back_drop_view;
mod light_reveal_scrim;
mod auth_keyguard_message_area;
mod keyguard_state_controller;
mod keyguard_unlock_animation;
mod shade_expansion_state_manager;
mod status_bar_state_controller;
pub mod proto_tracer;
pub mod log_buffer_eulogizer;
pub mod dump_handler;
pub mod context_component_resolver;
pub mod file_provider;
#[cfg(feature = "wallpaper-diagnostic-image")]
mod image_file_provider;
pub mod startup_provider;
pub mod image_startup_provider;
pub mod reference_component_providers;
/// Original Dependency lazy-field installation and class publication.
pub mod dependency;
/// Original thirteen-binding SysUI component builder and provider caches.
pub mod reference_sys_ui_component;
pub mod reference_wm_component;
mod wm_shell_callbacks;
mod log_buffer_freezer;
/// Original test/user/process initialization predicate.
pub mod initialization_checker;
/// Original initializer's ordered component construction and partial commits.
pub mod system_ui_initializer;
/// Actual single SystemUI APP artifact entry, not an installed helper library.
#[cfg(feature = "wallpaper-diagnostic-image")]
mod wallpaper_image;
pub mod flags { pub(super) mod boolean_serializer; pub mod debug_reads; }
pub mod command_registry;
pub mod media_mute_await_connection_cli;
pub mod unfold_latency_tracker;
pub mod wallpapers {
    pub mod image_wallpaper;
    pub(super) mod canvas_engine;
    pub(super) mod local_color_extractor;
}
mod application_resource_ids {
    include!(concat!(env!("OUT_DIR"), "/systemui_application_resource_ids.rs"));
}
mod sysui_initialization_ids {
    include!(concat!(env!("OUT_DIR"), "/sysui_initialization_resource_ids.rs"));
}


#[cfg(test)]
#[path = "../tests/transition_values.rs"]
mod transition_values_tests;

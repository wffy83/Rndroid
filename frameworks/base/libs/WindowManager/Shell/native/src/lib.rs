// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WMShell package/component code, statically carried in SystemUI.
//! This is not an installed library, second Looper, or placeholder Shell graph.
pub mod handler_executor;
/// Original singleton wrapper and actual Pinned listener registration path.
pub mod window_manager_shell_wrapper;
/// Original same-executor Pinned callback fan-out used by PiP/Bubbles.
pub mod pinned_stack_listener_forwarder;
pub mod shell_init;
pub mod shell_protolog;
pub mod shell_command_handler;
pub mod shell_controller;
/// Original CompatUI ctor/registrations and reached task removal routes.
pub mod compat_ui_controller;
/// Original eager dock-reader construction; querying is owned by its actual layout consumer.
pub mod dock_state_reader;
/// Original PiP display/size/bounds resource-state construction, not positive PiP operation APIs.
pub mod pip_display_layout_state;
/// Same selected PiP size-spec source and resource state.
pub mod pip_size_spec_handler;
/// Same initial bounds state and aspect-ratio assignment.
pub mod pip_bounds_state;
/// Original bounds-algorithm resource constructor.
pub mod pip_bounds_algorithm;
/// Original keep-clear constructor property/resource state.
pub mod phone_pip_keep_clear_algorithm;
/// Original empty snap constructor object.
pub mod pip_snap_algorithm;
/// Original PiP media receiver/four action/cached manager construction.
pub mod pip_media_controller;
/// Original concrete logger constructor and initial package state.
pub mod pip_ui_event_logger;
/// Original Phone PiP menu constructor, retaining its actual provider inputs.
pub mod phone_pip_menu_controller;
/// Original display-change construction, registration and executor callbacks.
pub mod display_change_controller;
/// Original display geometry/insets calculation on the Shell queue.
pub mod display_layout;
pub mod display_controller;
pub mod device_posture_controller;
pub mod hide_display_cutout_controller;
mod hide_display_cutout_organizer;
pub mod tabletop_mode_controller;
mod display_policy_resources {
    include!(concat!(env!("OUT_DIR"), "/display_policy_resource_ids.rs"));
}
/// Original per-display Insets Binder callbacks and Shell queue dispatch.
pub mod display_insets_controller;
/// Original four-slot transaction pool, retaining mature Frame transactions.
pub mod transaction_pool;
/// Original eager IME display listener, callbacks and shared Frame animations.
pub mod display_ime_controller;
/// Original task registration and same-object Executor lifecycle callbacks.
pub mod shell_task_organizer;
/// Original default-TDA registration, notifications and same-token Resources consumer.
pub mod root_task_display_area_organizer;
/// Same Transitions declaring class flags; no eager instance graph is constructed here.
pub mod transition_class;
mod sorted_map;
/// Original SyncTransactionQueue construction and reached runInSync consumer.
pub mod sync_transaction_queue;
/// Original eager fullscreen listener and same-Task lifecycle callbacks.
pub mod fullscreen_task_listener;
/// Original shared task-stack Stub and Shell same-Looper callback routing.
pub mod task_stack_listener_impl;
/// Original conditional RecentTasksController provider and actual task notifications.
pub mod recent_tasks_controller;
pub mod recents_transition_handler;
mod recents_atms;
/// Original DesktopModeStatus declaring-class property initializer.
pub mod desktop_mode_status;
/// Original task-operation constructor state within the Shell owner.
pub mod task_operations;
/// Original nonnull Caption constructor and current fullscreen Task callbacks.
pub mod caption_window_decor_view_model;
/// Original Freeform provider object and actual feature/settings predicate.
pub mod freeform_components;
/// Original optional-init Freeform listener and reached initial task registration.
pub mod freeform_task_listener;
/// Original Freeform transition constructor and same-decorator starter assignment.
pub mod freeform_task_transition_handler;
/// Original Freeform observer constructor and actual same-Arc registration.
pub mod freeform_task_transition_observer;
/// Original phone Freeform providers; argument evaluation precedes external filtering.
pub mod wm_shell_module;
/// Original BubblePositioner constructor and actual initial WindowMetrics geometry.
pub mod bubble_positioner;
/// Original eager Bubble fields and cached Framework constructor inputs.
pub mod bubble_logger;
/// Original eager inflater/resource construction, not future expanded-view inflation.
pub mod bubble_overflow;
/// Original empty-state BubbleData and live initial Locus replay.
pub mod bubble_data;
/// Original Bubble object interface; no fabricated positive Bubble producer.
pub mod bubble_entity;
/// Original repository's real empty concurrent snapshot and PM dependency.
pub mod bubble_volatile_repository;
/// Original tagged AtomicFile construction, without a startup XML load.
pub mod bubble_persistent_repository;
/// Original same repository graph and task scope fields.
pub mod bubble_data_repository;
/// Original cached BubblesImpl fields, distinct actual Core collections.
pub mod bubbles_impl;
/// Original controller/provider/onInit registrations; Root remains separately paired.
pub mod bubble_controller;
/// Original Drag controller add/remove facet, with no placeholder owner/registry.
pub mod drag_and_drop_listener;
/// Original singleton constructor's actual Core HashMap and Boolean field.
pub mod floating_content_coordinator;
/// Original OneHanded background WindowlessWindowManager construction.
pub mod background_window_manager;
/// Original OneHanded constructor/provider and reached ShellInit/registrations.
pub mod one_handed_controller;
/// Original OneHanded settings reads and explicit-user observers.
pub mod one_handed_settings_util;
/// Original AccessibilityManager/resource construction.
pub mod one_handed_accessibility_util;
/// Original same-Shell queue timeout owner.
pub mod one_handed_timeout_handler;
/// Original mutable OneHanded class state/listener list.
pub mod one_handed_state;
/// Original tutorial construction, not future drawing.
pub mod one_handed_tutorial_handler;
/// Original animator-map/helper construction and reached reset branch.
pub mod one_handed_animation_controller;
/// Original conditional gesture monitor/Receiver construction and release.
pub mod one_handed_touch_handler;
/// Original feature3 organizer and same-token map/registration/release.
pub mod one_handed_display_area_organizer;
/// Original OneHanded UiEventLogger event projection.
pub mod one_handed_ui_event_logger;
/// Original corner/crop resource reads and same Frame transaction operations.
pub mod one_handed_surface_transaction_helper;
/// Original same-instance transition bounds callback interface.
pub mod one_handed_transition_callback;
/// Original Shell-main Choreographer provider using the same Shell executor/Looper.
pub mod wm_shell_concurrency_module;
/// Original selected constructor bindings within this same APP's WM component.
pub mod wm_shell_base_module;
/// Original FEATURE_ROOT registration and same DisplayArea info/leash lifecycle.
pub mod root_display_area_organizer;
/// Original display-area helper, retaining the actual root organizer and executor.
pub mod display_area_helper_controller;
/// Original TaskView factory constructor; positive create remains in its later path.
pub mod task_view_factory_controller;
/// Original phone starting-window algorithm allocation, not a fake drawing implementation.
pub mod starting_window_type_algorithm;
/// Original splash icon drawable factory (ImmobileIconDrawable, MaskBackgroundDrawable, AdaptiveForegroundDrawable).
mod splashscreen_icon_drawable_factory;
/// Original worker/cache/receiver construction and splash content drawing.
pub mod splashscreen_content_drawer;
/// Original splash creator fields and queued same-Shell Choreographer.
pub mod splashscreen_window_creator;
/// Original record-manager allocations with distinct Frame RemovalInfo objects.
pub mod starting_surface_drawer;
/// Original StartingSurface controller constructor/onInit and same inner getter.
pub mod starting_window_controller;
/// Original eager default-transition constructor/init and enterprise receiver.
pub mod default_transition_handler;
/// Original eager Transitions constructor/onInit and actual player registration.
pub mod transitions;
mod transition_surfaces;
/// Original constructor-only remote handler and inherited scale setting.
pub mod remote_transition_handler;
/// Original Tracer field initialization with its same custom shared buffer.
pub mod transition_tracer;
/// Original unconditional Keyguard handler ctor/init and typed inner getter.
pub mod keyguard_transition_handler;
/// Original Shell trigger ProtoLog controller constructor/init registration.
pub mod proto_log_controller;
pub mod system_windows;
/// Original CompatUI resources/DeviceConfig registration and same cached preference objects.
pub mod compat_ui_configuration;
/// Original CompatUI command constructor and onInit registration.
pub mod compat_ui_shell_command_handler;
/// Original split controller construction and onInit three-root producer.
mod single_instance_remote_listener;
pub mod split_screen_controller;
mod split_screen_external;
/// Original three-root lifecycle and its shared WindowContainerTransaction.
pub mod stage_coordinator;
/// Original MainStage/SideStage task listener allocations and inactive release.
pub mod stage_task_listener;
/// Original initial split geometry and display/insets registration owner.
pub mod split_layout;
/// Original uninflated decor constructor and release.
pub mod split_decor_manager;
/// Original split transitions constructor; positive animations remain unpaired.
pub mod split_screen_transitions;
/// Original same Framework InstanceIdSequence constructor consumer.
pub mod splitscreen_event_logger;

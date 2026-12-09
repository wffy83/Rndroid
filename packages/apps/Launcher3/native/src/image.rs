// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher3QuickStep's selected CoreComponentFactory and genuine component image.
//! Default Application stays the single Framework object. Its image component retains
//! this LoadedApk's original Launcher class-static fields before Provider construction.
// Native APP AOT static reachability does not replace Android behavior coverage.
// Keep original fields/methods and their strong roots; other lints remain enforced.
#![allow(dead_code)]
#![deny(unsafe_op_in_unsafe_fn)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub(crate) mod accessibility {
    pub(crate) mod launcher_accessibility_delegate;
}
pub(crate) mod abstract_floating_view;
pub(crate) mod activity_image;
pub(crate) mod alarm;
pub(crate) mod all_apps {
    pub(crate) mod discovery_bounce;
    pub(crate) mod adapter_holder;
    pub(crate) mod adapter_item;
    pub(crate) mod all_apps_grid_adapter;
    pub(crate) mod all_apps_recycler_view;
    pub(crate) mod all_apps_store;
    pub(crate) mod all_apps_transition_controller;
    pub(crate) mod alphabetical_apps_list;
    pub(crate) mod app_info_comparator;
    pub(crate) mod base_all_apps_adapter;
    pub(crate) mod base_search_config;
    pub(crate) mod floating_header_row;
    pub(crate) mod floating_header_view;
    pub(crate) mod header_plugin_listener;
    pub(crate) mod launcher_all_apps_container_view;
    pub(crate) mod search {
        pub(crate) mod all_apps_search_bar_controller;
        pub(crate) mod apps_search_container_layout;
        pub(crate) mod default_search_adapter_provider;
    }
    pub(crate) mod search_transition_controller;
    pub(crate) mod work_profile_manager;
}
pub(crate) mod androidx {
    pub(crate) mod path_parser;
}
pub(crate) mod anim {
    pub(crate) mod alpha_update_listener;
    pub(crate) mod animator_listeners;
    pub(crate) mod animated_float;
    pub(crate) mod interpolators;
    pub(crate) mod property_setter;
    pub(crate) mod pending_animation;
}
pub(crate) mod app_filter;
pub(crate) mod appprediction {
    pub(crate) mod apps_divider_view;
    pub(crate) mod prediction_row_view;
}
pub(crate) mod bubble_text_view;
pub(crate) mod button_drop_target;
pub(crate) mod cell_layout;
pub(crate) mod celllayout {
    pub(crate) mod cell_layout_layout_params;
    pub(crate) mod cell_pos_mapper;
}
pub(crate) mod check_long_press_helper;
pub(crate) mod compat {
    pub(crate) mod alphabetic_index_compat;
}
pub(crate) mod config {
    pub(crate) mod feature_flags;
}
pub(crate) mod device_paddings;
pub(crate) mod device_profile;
pub(crate) mod device_profile_cell;
pub(crate) mod delete_drop_target;
pub(crate) mod drop_target_bar;
pub(crate) mod drop_target_handler;
pub(crate) mod dot {
    pub(crate) mod dot_info;
}
pub(crate) mod dragndrop {
    pub(crate) mod drag_layer;
    pub(crate) mod fling_to_delete_helper;
    pub(crate) mod launcher_drag_controller;
    pub(crate) mod spring_loaded_drag_controller;
}
pub(crate) mod extended_edit_text;
pub(crate) mod ffi;
pub(crate) mod folder {
    pub(crate) mod folder_grid_organizer;
    pub(crate) mod folder_name_infos;
    pub(crate) mod folder_name_provider;
    pub(crate) mod preview_background;
}
pub(crate) mod graphics {
    pub(crate) mod fast_scroll_thumb_drawable;
    pub(crate) mod graphics_utils;
    pub(crate) mod icon_shape;
    pub(crate) mod scrim;
    pub(crate) mod sys_ui_scrim;
    pub(crate) mod tinted_drawable_span;
}
pub(crate) mod hotseat;
pub(crate) mod hybridhotseat {
    pub(crate) mod hotseat_prediction_controller;
    pub(crate) mod hotseat_restore_helper;
}
pub(crate) mod icons {
    pub(crate) mod base_icon_cache;
    pub(crate) mod base_icon_factory;
    pub(crate) mod bitmap_info;
    pub(crate) mod bitmap_renderer;
    pub(crate) mod caching_logic;
    pub(crate) mod color_extractor;
    pub(crate) mod component_with_label_and_icon;
    pub(crate) mod fast_bitmap_drawable;
    pub(crate) mod fixed_scale_drawable;
    pub(crate) mod handler_runnable;
    pub(crate) mod icon_cache;
    pub(crate) mod icon_cache_update_handler;
    pub(crate) mod icon_db;
    pub(crate) mod icon_normalizer;
    pub(crate) mod icon_provider;
    pub(crate) mod launcher_activity_caching_logic;
    pub(crate) mod launcher_icon_provider;
    pub(crate) mod launcher_icons;
    pub(crate) mod noop_drawable;
    pub(crate) mod place_holder_icon_drawable;
    pub(crate) mod shadow_generator;
    pub(crate) mod shortcut_caching_logic;
}
pub(crate) mod insettable_frame_layout;
pub(crate) mod interruptible_in_out_animator;
pub(crate) mod invariant_device_profile;
pub(crate) mod keyboard {
    pub(crate) mod focused_item_decorator;
    pub(crate) mod view_group_focus_helper;
}
pub(crate) mod launcher;
pub(crate) mod launcher_anim_utils;
pub(crate) mod launcher_app_state;
pub(crate) mod launcher_model;
pub(crate) mod launcher_animation_runner;
pub(crate) mod quickstep_transition_manager;
pub(crate) mod launcher_state_depth;
pub(crate) mod launcher_prefs;
pub(crate) mod launcher_root_view;
pub(crate) mod launcher_settings;
pub(crate) mod launcher_state;
pub(crate) mod secondary_drop_target;
pub(crate) mod logger {
    pub(crate) mod launcher_atom;
}
pub(crate) mod logging {
    pub(crate) mod file_log;
    pub(crate) mod instance_id;
    pub(crate) mod instance_id_sequence;
    pub(crate) mod startup_latency_logger;
    pub(crate) mod stats_log_compat_manager;
    pub(crate) mod stats_log_manager;
}
pub(crate) mod main_process_initializer;
pub(crate) mod model {
    pub(crate) mod wellbeing_model;
    pub(crate) mod all_apps_list;
    pub(crate) mod app_event_producer;
    pub(crate) mod base_launcher_binder;
    pub(crate) mod bg_data_model;
    pub(crate) mod cache_data_updated_task;
    pub(crate) mod data {
        pub(crate) mod app_info;
        pub(crate) mod folder_info;
        pub(crate) mod icon_request_info;
        pub(crate) mod item_info;
        pub(crate) mod item_info_ref;
        pub(crate) mod item_info_with_icon;
        pub(crate) mod launcher_app_widget_info;
        pub(crate) mod package_item_info;
        pub(crate) mod workspace_item_info;
    }
    pub(crate) mod database_helper;
    pub(crate) mod db_downgrade_helper;
    pub(crate) mod device_grid_state;
    pub(crate) mod first_screen_broadcast;
    pub(crate) mod item_install_queue;
    pub(crate) mod launcher_binder;
    pub(crate) mod loader_cursor;
    pub(crate) mod loader_memory_logger;
    pub(crate) mod loader_task;
    pub(crate) mod grid_backup_table;
    pub(crate) mod model_db_controller;
    mod default_workspace;
    pub(crate) mod model_delegate;
    pub(crate) mod model_utils;
    pub(crate) mod model_writer;
    pub(crate) mod string_cache;
    pub(crate) mod user_manager_state;
    pub(crate) mod widget_item;
    pub(crate) mod widgets_model;
}
pub(crate) mod model_item_tag;
pub(crate) mod notification {
    pub(crate) mod notification_listener;
    pub(crate) mod notification_key_data;
}
pub(crate) mod notification_dot {
    pub(crate) mod dot_renderer;
}
pub(crate) mod paged_view;
pub(crate) mod pageindicators {
    pub(crate) mod page_indicator;
    pub(crate) mod page_indicator_dots;
}
pub(crate) mod pm {
    pub(crate) mod install_session_helper;
    pub(crate) mod install_session_tracker;
    pub(crate) mod shortcut_config_activity_info;
    pub(crate) mod user_cache;
}
pub(crate) mod popup {
    pub(crate) mod popup_data_provider;
}
pub(crate) mod provider {
    pub(crate) mod launcher_db_utils;
}
pub(crate) mod provider_image;
pub(crate) mod service_image;
pub(crate) mod qsb {
    pub(crate) mod qsb_container_view;
    pub(crate) mod qsb_fragment;
}
pub(crate) mod quickstep {
    pub(crate) mod cold_actions;
    pub(crate) mod recents_animation_device_state;
    pub(crate) mod overview_component_observer;
    pub(crate) mod rotation_touch_helper;
    pub(crate) mod orientation_touch_transformer;
    pub(crate) mod orientation_rect_f;
    pub(crate) mod fallback_activity_interface;
    pub(crate) mod fallback {
        pub(crate) mod recents_state;
    }
    pub(crate) mod recents_view_state_controller;
    pub(crate) mod base_activity_interface;
    pub(crate) mod launcher_activity_interface;
    pub(crate) mod quickstep_process_initializer;
    pub(crate) mod recent_tasks_list;
    pub(crate) mod recents_executor;
    pub(crate) mod recents_filter_state;
    pub(crate) mod recents_model;
    pub(crate) mod system_ui_proxy;
    pub(crate) mod top_task_tracker;
    pub(crate) mod touch_interaction_service;
    pub(crate) mod overview_command_helper;
    pub(crate) mod task_animation_manager;
    pub(crate) mod transition_activity;
    pub(crate) mod launcher_back_animation_controller;
    pub(crate) mod task_icon_cache;
    pub(crate) mod task_overlay_factory;
    pub(crate) mod task_thumbnail_cache;
    pub(crate) mod util {
        pub(crate) mod app_pairs_controller;
        pub(crate) mod base_depth_controller;
        pub(crate) mod blur_utils;
        pub(crate) mod border_animator;
        pub(crate) mod quickstep_onboarding_prefs;
        pub(crate) mod nav_bar_position;
        pub(crate) mod recents_oriented_state;
        pub(crate) mod split_animation_controller;
        pub(crate) mod split_select_data_holder;
        pub(crate) mod split_select_state_controller;
        pub(crate) mod split_with_keyboard_shortcut_controller;
        pub(crate) mod split_to_workspace_controller;
        pub(crate) mod surface_transaction_applier;
        pub(crate) mod task_key_lru_cache;
        pub(crate) mod tis_bind_helper;
    }
    pub(crate) mod views {
        pub(crate) mod clear_all_button;
        pub(crate) mod desktop_task_view;
        pub(crate) mod digital_well_being_toast;
        pub(crate) mod fullscreen_draw_params;
        pub(crate) mod icon_view;
        pub(crate) mod overview_actions_view;
        pub(crate) mod pinned_stack_animation_listener;
        pub(crate) mod recents_activity;
        pub(crate) mod recents_empty_state;
        pub(crate) mod recents_view;
        pub(crate) mod task_thumbnail_view;
        pub(crate) mod task_view;
    }
}
pub(crate) mod search {
    pub(crate) mod string_matcher_utility;
}
pub(crate) mod shortcut_and_widget_container;
pub(crate) mod shortcuts {
    pub(crate) mod shortcut_util;
    pub(crate) mod shortcut_key;
    pub(crate) mod shortcut_request;
}
pub(crate) mod statehandlers {
    pub(crate) mod desktop_visibility_controller;
    pub(crate) mod depth_controller;
}
pub(crate) mod statemanager {
    pub(crate) mod state_manager;
    pub(crate) mod stateful_activity;
}
pub(crate) mod states {
    pub(crate) mod state_animation_config;
    pub(crate) mod rotation_helper;
}
pub(crate) mod systemui {
    pub(crate) mod shared {
        pub(crate) mod system {
            pub(crate) mod system_gesture_exclusion_listener_compat;
            pub(crate) mod package_manager_wrapper;
            pub(crate) mod task_stack_change_listeners;
        }
    }
}
pub(crate) mod testing {
    pub(crate) mod test_protocol;
}
pub(crate) mod touch {
    pub(crate) mod abstract_state_change_touch_controller;
    pub(crate) mod base_swipe_detector;
    pub(crate) mod gestural_touch_controllers;
    pub(crate) mod item_click_listener;
    pub(crate) mod item_long_click_listener;
    pub(crate) mod launcher_task_view_controller;
    pub(crate) mod portrait_states_touch_controller;
    pub(crate) mod all_apps_swipe_config;
    pub(crate) mod quick_switch_touch_controller;
    pub(crate) mod single_axis_swipe_detector;
    pub(crate) mod status_bar_touch_controller;
    pub(crate) mod two_button_navbar_touch_controller;
    pub(crate) mod workspace_touch_listener;
}
pub(crate) mod uioverrides {
    pub(crate) mod flags {
        pub(crate) mod flags_factory;
    }
    pub(crate) mod plugins {
        pub(crate) mod plugin_enabler_impl;
        pub(crate) mod plugin_manager_wrapper;
    }
}
pub(crate) mod util {
    pub(crate) mod touch_util;
    pub(crate) mod activity_result_info;
    pub(crate) mod activity_tracker;
    mod listener_list;
    pub(crate) mod bg_object_with_looper;
    pub(crate) mod component_key;
    pub(crate) mod content_writer;
    pub(crate) mod display_controller;
    pub(crate) mod edge_effect_compat;
    pub(crate) mod executors;
    pub(crate) mod flag_op;
    pub(crate) mod fling_block_check;
    pub(crate) mod grid_occupancy;
    pub(crate) mod instant_app_resolver;
    pub(crate) mod int_array;
    pub(crate) mod int_set;
    pub(crate) mod int_sparse_array_map;
    pub(crate) mod io_utils;
    pub(crate) mod item_info_matcher;
    pub(crate) mod label_comparator;
    pub(crate) mod locked_user_state;
    pub(crate) mod looper_executor;
    pub(crate) mod looper_idle_lock;
    pub(crate) mod main_thread_initialized_object;
    pub(crate) mod multi_property_factory;
    pub(crate) mod multi_scale_property_factory;
    pub(crate) mod multi_translate_delegate;
    pub(crate) mod multi_value_alpha;
    pub(crate) mod onboarding_prefs;
    pub(crate) mod package_manager_helper;
    pub(crate) mod package_user_key;
    pub(crate) mod partner;
    pub(crate) mod persisted_item_array;
    pub(crate) mod preconditions;
    pub(crate) mod resource_utils;
    pub(crate) mod runnable_list;
    pub(crate) mod screen_on_tracker;
    pub(crate) mod settings_cache;
    pub(crate) mod simple_broadcast_receiver;
    pub(crate) mod sqlite_cache_helper;
    pub(crate) mod system_ui_controller;
    pub(crate) mod themes;
    pub(crate) mod trace_helper;
    pub(crate) mod transforming_touch_delegate;
    pub(crate) mod translate_edge_effect;
    pub(crate) mod vibrator_wrapper;
    pub(crate) mod view_cache;
    pub(crate) mod view_on_draw_executor;
    pub(crate) mod view_pool;
    pub(crate) mod wallpaper_offset_interpolator;
    pub(crate) mod window {
        pub(crate) mod cached_display_info;
        pub(crate) mod window_manager_proxy;
    }
    pub(crate) mod window_bounds;
}
pub(crate) mod utilities;
pub(crate) mod utilities_bound;
pub(crate) mod utilities_prefixed_text;
pub(crate) mod utilities_system_properties;
pub(crate) mod utilities_text_height;
pub(crate) mod views {
    pub(crate) mod compose_initializer;
    pub(crate) mod activity_context;
    pub(crate) mod base_drag_layer;
    pub(crate) mod declared_view;
    pub(crate) mod accessibility_actions_view;
    pub(crate) mod floating_icon_view;
    pub(crate) mod recycler_view_fast_scroller;
    pub(crate) mod scrim_view;
    pub(crate) mod double_shadow_bubble_text_view;
    pub(crate) mod spring_relative_layout;
}
pub(crate) mod widget {
    pub(crate) mod custom {
        pub(crate) mod custom_widget_manager;
    }
    pub(crate) mod launcher_app_widget_provider_info;
    pub(crate) mod launcher_widget_holder;
    pub(crate) mod model {
        pub(crate) mod widgets_list_base_entry;
    }
    pub(crate) mod widget_manager_helper;
    pub(crate) mod widget_sections;
}
pub(crate) mod workprofile {
    pub(crate) mod personal_work_sliding_tab_strip;
}
pub(crate) mod workspace;
pub(crate) mod workspace_state_transition_animation;
pub(crate) mod r {
    include!(concat!(env!("OUT_DIR"),"/native_launcher3_resource_ids.rs"));
    pub(crate) mod framework {
        include!(concat!(env!("OUT_DIR"),"/native_launcher3_framework_resource_ids.rs"));
    }
}

use native_application_client::{
    image_factory::{self, ApplicationComponent as ImageComponent, Component, FactoryRequest},
    Application,
};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

/// Original Launcher static fields, rooted by the same Application image component.
/// The weak slot is only the finite class's name binding; it is not an object registry
/// and cannot construct replacement state from a getter after retirement.
pub struct LauncherClassStatics {
    fields: launcher_app_state::LauncherClassFields,
    main_values: native_view_client::MainValueFactory,
    pub(crate) root_view_fields:launcher_root_view::LauncherRootViewClassFields,
    pub(crate) page_indicator_dots_fields:pageindicators::page_indicator_dots::PageIndicatorDotsClassFields,
    pub(crate) workspace_fields:workspace::WorkspaceClassFields,
    pub(crate) cell_layout_fields:cell_layout::CellLayoutClassFields,
    pub(crate) wallpaper_offset_fields:util::wallpaper_offset_interpolator::WallpaperOffsetClassFields,
    pub(crate) bubble_text_view_fields:bubble_text_view::BubbleTextViewClassFields,
    pub(crate) cell_pos_mapper_fields:celllayout::cell_pos_mapper::CellPosMapperClassFields,
    pub(crate) recycler_view_fields:native_androidx_recyclerview::recycler_view::RecyclerViewClassFields,
    pub(crate) all_apps_recycler_fields:all_apps::all_apps_recycler_view::AllAppsRecyclerClassFields,
    pub(crate) fast_scroll_thumb_fields:graphics::fast_scroll_thumb_drawable::ClassFields,
    pub(crate) button_drop_target_fields:button_drop_target::ButtonDropTargetClassFields,
    pub(crate) drop_target_bar_fields:drop_target_bar::DropTargetBarClassFields,
    pub(crate) desktop_task_fields:quickstep::views::task_view::DesktopClassFields,
    pub(crate) task_thumbnail_fields:quickstep::views::task_thumbnail_view::TaskThumbnailClassFields,
    pub(crate) digital_well_being_fields:quickstep::views::digital_well_being_toast::DigitalWellBeingClassFields,
    pub(crate) transforming_touch_delegate_fields:util::transforming_touch_delegate::TransformingTouchDelegateClassFields,
    pub(crate) launcher_activity_interface_fields:quickstep::launcher_activity_interface::LauncherActivityInterfaceClassFields,
    pub(crate) fallback_activity_interface_fields:quickstep::fallback_activity_interface::FallbackActivityInterfaceClassFields,
    pub(crate) recents_state_fields:quickstep::fallback::recents_state::RecentsStateClassFields,
    pub(crate) package_manager_wrapper_fields:systemui::shared::system::package_manager_wrapper::ClassStatics,
    pub(crate) task_overlay_factory_fields:quickstep::task_overlay_factory::TaskOverlayFactoryClassFields,
    pub(crate) task_shortcut_factory_fields:quickstep::task_overlay_factory::TaskShortcutFactoryClassFields,
    pub(crate) test_protocol_fields:testing::test_protocol::TestProtocolStatics,
    pub(crate) task_animation_manager_fields:quickstep::task_animation_manager::TaskAnimationManagerClassFields,
    pub(crate) quickstep_transition_fields:quickstep_transition_manager::ClassStatics,
    pub(crate) property_setter_fields:anim::property_setter::PropertySetterClassFields,
    pub(crate) floating_icon_fields:views::floating_icon_view::FloatingIconClassFields,
    item_click_listener:Mutex<Option<Arc<touch::item_click_listener::ItemClickListener>>>,
    item_long_click_all_apps:Mutex<Option<Arc<touch::item_long_click_listener::ItemLongClickListener>>>,
    item_long_click_workspace:Mutex<Option<Arc<touch::item_long_click_listener::ItemLongClickListener>>>,
    allow_rotation_default_cache:Arc<Mutex<Option<bool>>>,
    /// Original Launcher.sIsNewProcess, read/written only by MAIN onCreate.
    pub(crate) is_new_process:std::sync::atomic::AtomicBool,
    pub(crate) launcher_static_properties:launcher::LauncherStaticProperties,
    pip_keep_clear_algorithm:once_cell::sync::OnceCell<Result<bool,CallbackFailure>>,
    view_capture_statics:once_cell::sync::OnceCell<Arc<native_view_capture::ViewCaptureStatics>>,
    fast_scroller_exclusion_rect:once_cell::sync::OnceCell<native_rect_client::Rect>,
    notification_listener_statics:once_cell::sync::OnceCell<notification::notification_listener::ClassStatics>,
    wellbeing_model_statics:once_cell::sync::OnceCell<model::wellbeing_model::ClassStatics>,
    pub(crate) interpolator_fields:anim::interpolators::InterpolatorsClassFields,
    activity_tracker:once_cell::sync::OnceCell<Arc<util::activity_tracker::ActivityTracker<launcher::Launcher>>>,
    widget_holder_statics:once_cell::sync::OnceCell<Arc<widget::launcher_widget_holder::HolderStatics>>,
    system_ui_proxy:Arc<util::main_thread_initialized_object::MainThreadInitializedObject<quickstep::system_ui_proxy::SystemUiProxy>>,
    top_task_tracker: Arc<util::main_thread_initialized_object::MainThreadInitializedObject<quickstep::top_task_tracker::TopTaskTracker>>,
    vibrator_wrapper:Arc<util::main_thread_initialized_object::MainThreadInitializedObject<util::vibrator_wrapper::VibratorWrapper>>,
    workspace_scale_factory:once_cell::sync::OnceCell<Arc<util::multi_scale_property_factory::MultiScalePropertyFactory>>,
    hotseat_scale_factory:once_cell::sync::OnceCell<Arc<util::multi_scale_property_factory::MultiScalePropertyFactory>>,
    workspace_state_scale_properties:once_cell::sync::OnceCell<[Arc<util::multi_scale_property_factory::MultiScaleProperty>;2]>,
    application_binding: Mutex<Option<native_application_abi::SourceBinding>>,
    pub(crate) recents_model_fields:quickstep::recents_model::ClassStatics,
    pub(crate) recent_tasks_list_fields:quickstep::recent_tasks_list::ClassStatics,
    pub(crate) task_stack_change_listeners_fields:systemui::shared::system::task_stack_change_listeners::ClassStatics,
}
impl std::ops::Deref for LauncherClassStatics {
    type Target = launcher_app_state::LauncherClassFields;
    fn deref(&self) -> &Self::Target { &self.fields }
}
static CLASS_FIELDS: Mutex<Option<Weak<LauncherClassStatics>>> = Mutex::new(None);
impl LauncherClassStatics {
    /// RecyclerViewFastScroller's original static final Rect, not one Rect per draw/View.
    pub(crate) fn fast_scroller_exclusion_rect(&self)->Result<native_rect_client::Rect,CallbackFailure>{
        self.fast_scroller_exclusion_rect.get_or_try_init(native_rect_client::Rect::new).cloned()
    }
    fn for_application_component(main_values: native_view_client::MainValueFactory) -> Arc<Self> {
        if let Some(fields) = CLASS_FIELDS.lock().unwrap().as_ref().and_then(Weak::upgrade) {
            return fields;
        }
        // Only empty original MainThreadInitializedObject slots are created here;
        // Resources, Context callbacks and model construction occur after attach.
        let fields = Arc::new(Self { fields: launcher_app_state::LauncherClassFields::new(), main_values,
            root_view_fields:launcher_root_view::LauncherRootViewClassFields::new(),
            page_indicator_dots_fields:pageindicators::page_indicator_dots::PageIndicatorDotsClassFields::new(),
            workspace_fields:workspace::WorkspaceClassFields::new(),
            cell_layout_fields:cell_layout::CellLayoutClassFields::new(),
            wallpaper_offset_fields:util::wallpaper_offset_interpolator::WallpaperOffsetClassFields::new(),
            bubble_text_view_fields:bubble_text_view::BubbleTextViewClassFields::new(),
            cell_pos_mapper_fields:celllayout::cell_pos_mapper::CellPosMapperClassFields::new(),
            recycler_view_fields:native_androidx_recyclerview::recycler_view::RecyclerViewClassFields::new(),
            all_apps_recycler_fields:all_apps::all_apps_recycler_view::AllAppsRecyclerClassFields::new(),
            fast_scroll_thumb_fields:graphics::fast_scroll_thumb_drawable::ClassFields::new(),
            button_drop_target_fields:button_drop_target::ButtonDropTargetClassFields::new(),
            drop_target_bar_fields:drop_target_bar::DropTargetBarClassFields::new(),
            desktop_task_fields:quickstep::views::task_view::DesktopClassFields::new(),
            task_thumbnail_fields:quickstep::views::task_thumbnail_view::TaskThumbnailClassFields::new(),
            digital_well_being_fields:quickstep::views::digital_well_being_toast::DigitalWellBeingClassFields::new(),
            transforming_touch_delegate_fields:util::transforming_touch_delegate::TransformingTouchDelegateClassFields::new(),
            launcher_activity_interface_fields:quickstep::launcher_activity_interface::LauncherActivityInterfaceClassFields::new(),
            fallback_activity_interface_fields:quickstep::fallback_activity_interface::FallbackActivityInterfaceClassFields::new(),
            recents_state_fields:quickstep::fallback::recents_state::RecentsStateClassFields::new(),
            package_manager_wrapper_fields:systemui::shared::system::package_manager_wrapper::ClassStatics::new(),
            task_overlay_factory_fields:quickstep::task_overlay_factory::TaskOverlayFactoryClassFields::new(),
            task_shortcut_factory_fields:quickstep::task_overlay_factory::TaskShortcutFactoryClassFields::new(),
            test_protocol_fields:testing::test_protocol::TestProtocolStatics::new(),
            task_animation_manager_fields:quickstep::task_animation_manager::TaskAnimationManagerClassFields::new(),
            quickstep_transition_fields:quickstep_transition_manager::ClassStatics::new(),
            property_setter_fields:anim::property_setter::PropertySetterClassFields::new(),
            floating_icon_fields:views::floating_icon_view::FloatingIconClassFields::new(),
            item_click_listener:Mutex::new(None),item_long_click_all_apps:Mutex::new(None),item_long_click_workspace:Mutex::new(None),
            allow_rotation_default_cache:Arc::new(Mutex::new(None)),
            is_new_process:std::sync::atomic::AtomicBool::new(true),
            launcher_static_properties:launcher::LauncherStaticProperties::new(),
            pip_keep_clear_algorithm:once_cell::sync::OnceCell::new(),
            view_capture_statics:once_cell::sync::OnceCell::new(),
            fast_scroller_exclusion_rect:once_cell::sync::OnceCell::new(),
            notification_listener_statics:once_cell::sync::OnceCell::new(),
            wellbeing_model_statics:once_cell::sync::OnceCell::new(),
            interpolator_fields:anim::interpolators::InterpolatorsClassFields::new(),
            activity_tracker:once_cell::sync::OnceCell::new(),
            widget_holder_statics:once_cell::sync::OnceCell::new(),
            system_ui_proxy:Arc::new(util::main_thread_initialized_object::MainThreadInitializedObject::new(
                quickstep::system_ui_proxy::SystemUiProxy::new)),
            top_task_tracker: Arc::new(util::main_thread_initialized_object::MainThreadInitializedObject::new(
                quickstep::top_task_tracker::TopTaskTracker::new)),
            vibrator_wrapper:Arc::new(util::main_thread_initialized_object::MainThreadInitializedObject::new(
                util::vibrator_wrapper::VibratorWrapper::new)),
            workspace_scale_factory:once_cell::sync::OnceCell::new(),hotseat_scale_factory:once_cell::sync::OnceCell::new(),
            workspace_state_scale_properties:once_cell::sync::OnceCell::new(),
            application_binding: Mutex::new(None),
            recents_model_fields:quickstep::recents_model::ClassStatics::new(),
            recent_tasks_list_fields:quickstep::recent_tasks_list::ClassStatics::new(),
            task_stack_change_listeners_fields:systemui::shared::system::task_stack_change_listeners::ClassStatics::new() });
        let mut slot = CLASS_FIELDS.lock().unwrap();
        if let Some(existing) = slot.as_ref().and_then(Weak::upgrade) {
            drop(slot);
            drop(fields);
            return existing;
        }
        *slot = Some(Arc::downgrade(&fields));
        drop(slot);
        fields
    }

    /// The existing Application ABI4 supplies the actual published object issuer.
    /// Provider startup uses its already-published Attachment issuer directly;
    /// Activity startup follows onCreate and may borrow this same captured issuer.
    pub fn application_source_binding(&self) -> Result<native_application_abi::SourceBinding, CallbackFailure> {
        self.application_binding.lock().unwrap().clone()
            .ok_or_else(|| boundary("Application issuer has not reached its lifecycle callback"))
    }

    /// The Framework operation for this image's self-owned MAIN data values.
    pub fn main_value_factory(&self) -> native_view_client::MainValueFactory {
        self.main_values
    }
    pub(crate) fn pip_keep_clear_algorithm(&self)->Result<bool,CallbackFailure>{
        self.pip_keep_clear_algorithm.get_or_init(||native_system_properties_read_sdk::get_boolean(
            "persist.wm.debug.enable_pip_keep_clear_algorithm",true)).clone()
    }
    pub(crate) unsafe fn view_capture(&self,context:&native_view_client::ConstructorContext)
        ->Result<native_view_capture::ViewCaptureLease,CallbackFailure>{
        let binding=self.application_source_binding()?;
        let statics=self.view_capture_statics.get_or_try_init(native_view_capture::ViewCaptureStatics::new)?;
        unsafe { statics.get_instance(context,&binding) }
    }
    pub(crate) fn notification_listener(&self)->Result<&notification::notification_listener::ClassStatics,CallbackFailure>{
        Ok(self.notification_listener_statics.get_or_init(notification::notification_listener::ClassStatics::new))
    }
    pub(crate) fn wellbeing_model(&self)->Result<&model::wellbeing_model::ClassStatics,CallbackFailure>{
        self.wellbeing_model_statics.get_or_try_init(model::wellbeing_model::ClassStatics::new)
    }
    pub(crate) fn item_click_listener(&self)->Arc<touch::item_click_listener::ItemClickListener>{
        let mut slot=self.item_click_listener.lock().unwrap();
        slot.get_or_insert_with(touch::item_click_listener::ItemClickListener::new).clone()
    }
    pub(crate) fn item_long_click_all_apps(&self)->Arc<touch::item_long_click_listener::ItemLongClickListener>{
        self.item_long_click_all_apps.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(touch::item_long_click_listener::ItemLongClickListener::new_all_apps).clone()
    }
    pub(crate) fn item_long_click_workspace(&self)->Arc<touch::item_long_click_listener::ItemLongClickListener>{
        self.item_long_click_workspace.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(touch::item_long_click_listener::ItemLongClickListener::new_workspace).clone()
    }
    pub(crate) fn allow_rotation_default_cache(&self)->Arc<Mutex<Option<bool>>>{
        self.allow_rotation_default_cache.clone()
    }
    /// Same original Launcher.ACTIVITY_TRACKER field, initialized only once.
    pub(crate) fn activity_tracker(&self)->Result<Arc<util::activity_tracker::ActivityTracker<launcher::Launcher>>,CallbackFailure>{
        // ACTIVITY_TRACKER's initializer precedes the two original Launcher
        // desktop property captures. Keep the successfully allocated prefix
        // if a following original property/Utilities initialization fails.
        let tracker = self.activity_tracker
            .get_or_init(|| Arc::new(util::activity_tracker::ActivityTracker::new())).clone();
        self.launcher_static_properties.get()?;Ok(tracker)
    }
    /// Original QuickstepWidgetHolder class fields. The once-only child is
    /// owned by this SAME Application class-static component, not a registry.
    pub(crate) fn widget_holder_statics(&self)->Result<Arc<widget::launcher_widget_holder::HolderStatics>,CallbackFailure>{
        self.widget_holder_statics.get_or_try_init(widget::launcher_widget_holder::HolderStatics::new).cloned()
    }
    pub(crate) fn system_ui_proxy_no_create(&self)->Option<Arc<quickstep::system_ui_proxy::SystemUiProxy>>{
        self.system_ui_proxy.get_no_create()
    }
    pub(crate) fn top_task_tracker(&self, context: &native_application_client::InwardApplicationContext)
        -> Result<Arc<quickstep::top_task_tracker::TopTaskTracker>, CallbackFailure> {
        self.top_task_tracker.get(context)
    }
    /// Caller has evaluated the real incoming Context.getApplicationContext
    /// and verified its same issuer. Use the original common MTI object, not a
    /// second singleton/queue or a forced MAIN hop in the provider itself.
    pub(crate) fn system_ui_proxy(&self,context:&native_application_client::InwardApplicationContext)
        ->Result<Arc<quickstep::system_ui_proxy::SystemUiProxy>,CallbackFailure>{
        self.system_ui_proxy.get(context)
    }
    pub(crate) fn vibrator_wrapper(&self,context:&native_application_client::InwardApplicationContext)
        ->Result<Arc<util::vibrator_wrapper::VibratorWrapper>,CallbackFailure>{self.vibrator_wrapper.get(context)}
    /// The two original LauncherAnimUtils static factories, followed by the
    /// two WorkspaceStateTransitionAnimation property initializers. Every
    /// successful original prefix stays resident if a later initializer fails.
    pub(crate) fn workspace_state_scale_properties(&self)
        ->Result<[Arc<util::multi_scale_property_factory::MultiScaleProperty>;2],CallbackFailure>{
        self.workspace_state_scale_properties.get_or_try_init(||{
            let workspace=self.workspace_scale_factory.get_or_try_init(||util::multi_scale_property_factory::MultiScalePropertyFactory::new(
                "workspace_scale_property"))?.clone();
            let hotseat=self.hotseat_scale_factory.get_or_try_init(||util::multi_scale_property_factory::MultiScalePropertyFactory::new(
                "hotseat_scale_property"))?.clone();
            
            let workspace=workspace.get(2)?;let hotseat=hotseat.get(2)?;Ok([workspace,hotseat])
        }).cloned()
    }

    fn capture_application_binding(&self, source: &native_application_abi::SourceBinding)
        -> Result<(), CallbackFailure> {
        let incoming = source.rooted().ok_or_else(|| boundary("Application lifecycle issuer retired"))?;
        let previous = self.application_binding.lock().unwrap().clone();
        if let Some(previous) = previous {
            let current = previous.rooted().ok_or_else(|| boundary("published Application issuer retired"))?;
            if current.as_ptr() != incoming.as_ptr() { return Err(boundary("class fields received another Application issuer")); }
            return Ok(());
        }
        let binding = source.clone();
        let old = self.application_binding.lock().unwrap().replace(binding);
        drop(old);
        Ok(())
    }
}
impl Drop for LauncherClassStatics {
    fn drop(&mut self) {
        let mut slot = CLASS_FIELDS.lock().unwrap();
        if slot.as_ref().map_or(false, |weak| weak.as_ptr() == self as *const Self) {
            *slot = None;
        }
        // Component/queued/public sources retain an Arc to this SAME root. Only
        // its final Arc may clear the finite weak name, never Application's early Drop.
    }
}

/// Returns the already-published class fields, never a second Application/cache.
pub fn class_fields() -> Result<Arc<LauncherClassStatics>, CallbackFailure> {
    CLASS_FIELDS.lock().unwrap().as_ref().and_then(Weak::upgrade)
        .ok_or_else(|| boundary("Launcher class fields have no live Application component"))
}
/// Same crate's explicit original image endpoint, not another authority/module.
pub mod image { pub use super::{class_fields, LauncherClassStatics}; }

struct ApplicationComponent {
    base: Application,
    // Last: original base/client release has returned before APP static fields retire.
    fields: Arc<LauncherClassStatics>,
}

impl ImageComponent for ApplicationComponent {
    const PACKAGE: &'static str = "com.android.launcher3";
    const CLASS: &'static str = "android.app.Application";
    const FACTORY: &'static str = "androidx.core.app.CoreComponentFactory";
    const DECLARED_DRAWABLE: Option<fn(&[u16]) -> Result<Option<native_application_abi::Reference>, CallbackFailure>> =
        Some(create_declared_drawable);

    fn base(&self) -> &Application { &self.base }

    fn on_create(&self, source: Option<&native_application_abi::SourceBinding>) -> Result<(), CallbackFailure> {
        let source = source.ok_or_else(|| boundary("Application.onCreate lost its published issuer"))?;
        self.fields.capture_application_binding(source)?;
        self.base.on_create();
        Ok(())
    }
}

// DrawableInflater selects the original class before invoking its default constructor.
fn create_declared_drawable(name: &[u16]) -> Result<Option<native_application_abi::Reference>, CallbackFailure> {
    if !name.iter().copied().eq("com.android.launcher3.icons.FixedScaleDrawable".encode_utf16()) {
        return Ok(None);
    }
    let drawable = crate::icons::fixed_scale_drawable::FixedScaleDrawable::new()?;
    Ok(Some(drawable.drawable().as_reference().clone()))
}

#[derive(Debug)]
struct Boundary(&'static str);
impl std::fmt::Display for Boundary {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "NativeBoundary: Launcher3 image {}", self.0)
    }
}
impl std::error::Error for Boundary {}
fn boundary(message: &'static str) -> CallbackFailure { CallbackFailure::new(Boundary(message)) }

/// Original CoreComponentFactory selection of the manifest's default Application.
///
/// # Safety
/// The original loaded image host lends the factory request and writable result.
// API: M:android.app.AppComponentFactory#instantiateApplication(ClassLoader,String)
#[no_mangle]
pub unsafe extern "C" fn native_launcher3_instantiate_application_v2(
    request: *const FactoryRequest, output: *mut Component,
) -> i32 {
    unsafe {
        image_factory::instantiate(request, output, |base| {
            let fields = LauncherClassStatics::for_application_component(
                base.main_value_factory().expect("Application constructor supplied its MAIN value operation"));
            Ok(ApplicationComponent { base, fields })
        })
    }
}

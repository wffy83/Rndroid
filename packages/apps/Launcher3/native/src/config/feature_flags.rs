// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FeatureFlags static fields, in this tree's declaration order.
//! IS_DEBUG_DEVICE=false is the actual src_build_config product constant.
//! Release flags still read the shared DeviceConfig class; no private provider/cache.
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original src_build_config BuildConfig.QSB_ON_FIRST_SCREEN, also exposed by
/// this deprecated FeatureFlags alias; not a runtime DeviceConfig flag.
pub const QSB_ON_FIRST_SCREEN: bool = true;
/// Original selected src_build_config BuildConfig.IS_STUDIO_BUILD alias.
pub const IS_STUDIO_BUILD: bool = false;

pub struct FeatureFlags { values: [bool; 76] }
impl FeatureFlags {
    pub fn new(context: &InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        // Referencing FlagsFactory initializes its INSTANCE, listener and
        // TEAMFOOD_FLAG before the first FeatureFlags initializer expression.
        let factory = crate::image::class_fields()?.flags_factory(context)?;
        let fields = [
            ("ENABLE_ONE_SEARCH_MOTION", true, true),
            ("ENABLE_SEARCH_RESULT_BACKGROUND_DRAWABLES", true, false),
            ("ENABLE_SEARCH_RESULT_LAUNCH_TRANSITION", true, false),
            ("ENABLE_MULTI_DISPLAY_PARTIAL_DEPTH", false, false),
            ("ENABLE_DISMISS_PREDICTION_UNDO", false, false),
            ("CONTINUOUS_VIEW_TREE_CAPTURE", false, true),
            ("ENABLE_WORKSPACE_LOADING_OPTIMIZATION", false, false),
            ("CHANGE_MODEL_DELEGATE_LOADING_ORDER", false, false),
            ("ENABLE_FLOATING_SEARCH_BAR", true, false),
            ("ENABLE_ALL_APPS_FROM_OVERVIEW", false, false),
            ("ENABLE_SHOW_KEYBOARD_OPTION_IN_ALL_APPS", true, true),
            ("ENABLE_TWOLINE_DEVICESEARCH", false, false),
            ("ENABLE_ICON_IN_TEXT_HEADER", false, false),
            ("ENABLE_PREMIUM_HAPTICS_ALL_APPS", false, false),
            ("ENABLE_ALL_APPS_SEARCH_IN_TASKBAR", false, false),
            ("SECONDARY_DRAG_N_DROP_TO_PIN", false, false),
            ("ENABLE_FORCED_MONO_ICON", false, false),
            ("ENABLE_MATERIAL_U_POPUP", false, true),
            ("ENABLE_DOWNLOAD_APP_UX_V2", true, true),
            ("ENABLE_DOWNLOAD_APP_UX_V3", false, true),
            ("SHOW_DOT_PAGINATION", false, true),
            ("LARGE_SCREEN_WIDGET_PICKER", false, true),
            ("MULTI_SELECT_EDIT_MODE", false, false),
            ("ENABLE_BACK_SWIPE_LAUNCHER_ANIMATION", false, false),
            ("ENABLE_TWO_PANEL_HOME", false, true),
            ("FOLDABLE_WORKSPACE_REORDER", false, false),
            ("FOLDABLE_SINGLE_PAGE", false, false),
            ("ENABLE_MULTI_INSTANCE", false, false),
            ("ENABLE_DEVICE_SEARCH_PERFORMANCE_LOGGING", true, false),
            ("NOTIFY_CRASHES", false, false),
            ("ENABLE_TRANSIENT_TASKBAR", false, true),
            ("PROMISE_APPS_IN_ALL_APPS", false, false),
            ("KEYGUARD_ANIMATION", false, false),
            ("ENABLE_DEVICE_SEARCH", true, true),
            ("ENABLE_HIDE_HEADER", true, true),
            ("ENABLE_EXPANDING_PAUSE_WORK_BUTTON", false, false),
            ("COLLECT_SEARCH_HISTORY", true, false),
            ("ENABLE_TWOLINE_ALLAPPS", false, false),
            ("IME_STICKY_SNACKBAR_EDU", false, true),
            ("ENABLE_PEOPLE_TILE_PREVIEW", false, false),
            ("FOLDER_NAME_MAJORITY_RANKING", false, true),
            ("INJECT_FALLBACK_APP_CORPUS_RESULTS", true, false),
            ("ENABLE_TASKBAR_PINNING", false, false),
            ("ENABLE_LAUNCH_FROM_STAGED_APP", false, true),
            ("ENABLE_APP_PAIRS", false, false),
            ("SCROLL_TOP_TO_RESET", true, true),
            ("ENABLE_SEARCH_UNINSTALLED_APPS", true, false),
            ("ENABLE_SCRIM_FOR_APP_LAUNCH", false, false),
            ("ENABLE_BACK_SWIPE_HOME_ANIMATION", false, true),
            ("ENABLE_APP_ICON_IN_INLINE_SHORTCUTS", false, false),
            ("RECEIVE_UNFOLD_EVENTS_FROM_SYSUI", false, true),
            ("ENABLE_WIDGET_TRANSITION_FOR_RESIZING", false, false),
            ("PREEMPTIVE_UNFOLD_ANIMATION_START", false, true),
            ("ENABLE_GRID_ONLY_OVERVIEW", false, false),
            ("ENABLE_CURSOR_HOVER_STATES", false, false),
            ("ENABLE_NEW_MIGRATION_LOGIC", false, true),
            ("ENABLE_CACHED_WIDGET", false, true),
            ("ENABLE_NEW_GESTURE_NAV_TUTORIAL", false, true),
            ("ENABLE_WIDGET_HOST_IN_BACKGROUND", false, true),
            ("ENABLE_OVERLAY_CONNECTION_OPTIM", false, false),
            ("ENABLE_REGION_SAMPLING", false, false),
            ("ALWAYS_USE_HARDWARE_OPTIMIZATION_FOR_FOLDER_ANIMATIONS", false, false),
            ("SEPARATE_RECENTS_ACTIVITY", false, false),
            ("ENABLE_ENFORCED_ROUNDED_CORNERS", true, true),
            ("ENABLE_ICON_LABEL_AUTO_SCALING", false, true),
            ("USE_LOCAL_ICON_OVERRIDES", false, true),
            ("ENABLE_SPLIT_FROM_WORKSPACE", false, true),
            ("ENABLE_SPLIT_FROM_FULLSCREEN_SHORTCUT", false, false),
            ("ENABLE_SPLIT_FROM_WORKSPACE_TO_WORKSPACE", false, false),
            ("ENABLE_TRACKPAD_GESTURE", false, false),
            ("ENABLE_ALL_APPS_BUTTON_IN_HOTSEAT", false, false),
            ("ENABLE_KEYBOARD_QUICK_SWITCH", false, true),
            ("ENABLE_KEYBOARD_TASKBAR_TOGGLE", false, true),
            ("USE_SEARCH_REQUEST_TIMEOUT_OVERRIDES", false, false),
            ("ENABLE_SPLIT_LAUNCH_DATA_REFACTOR", false, true),
            ("ENABLE_RESPONSIVE_WORKSPACE", false, false),
        ];
        let mut values = [false; 76];
        for (slot, (key, release, default)) in values.iter_mut().zip(fields) {
            *slot = if release { factory.release_flag(key, default)? } else { default };
        }
        Ok(Arc::new(Self { values }))
    }
    pub fn enable_one_search_motion(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[0])
    }
    pub fn enable_search_result_background_drawables(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[1])
    }
    pub fn enable_search_result_launch_transition(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[2])
    }
    pub fn enable_multi_display_partial_depth(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[3])
    }
    pub fn enable_dismiss_prediction_undo(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[4])
    }
    pub fn continuous_view_tree_capture(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[5])
    }
    pub fn enable_workspace_loading_optimization(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[6])
    }
    pub fn change_model_delegate_loading_order(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[7])
    }
    pub fn enable_floating_search_bar(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[8])
    }
    pub fn enable_all_apps_from_overview(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[9])
    }
    pub fn enable_show_keyboard_option_in_all_apps(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[10])
    }
    pub fn enable_twoline_devicesearch(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[11])
    }
    pub fn enable_icon_in_text_header(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[12])
    }
    pub fn enable_premium_haptics_all_apps(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[13])
    }
    pub fn enable_all_apps_search_in_taskbar(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[14])
    }
    pub fn secondary_drag_n_drop_to_pin(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[15])
    }
    pub fn enable_forced_mono_icon(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[16])
    }
    pub fn enable_material_u_popup(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[17])
    }
    pub fn enable_download_app_ux_v2(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[18])
    }
    pub fn enable_download_app_ux_v3(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[19])
    }
    pub fn show_dot_pagination(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[20])
    }
    pub fn large_screen_widget_picker(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[21])
    }
    pub fn multi_select_edit_mode(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[22])
    }
    pub fn enable_back_swipe_launcher_animation(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[23])
    }
    pub fn enable_two_panel_home(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[24])
    }
    pub fn foldable_workspace_reorder(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[25])
    }
    pub fn foldable_single_page(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[26])
    }
    pub fn enable_multi_instance(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[27])
    }
    pub fn enable_device_search_performance_logging(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[28])
    }
    pub fn notify_crashes(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[29])
    }
    pub fn enable_transient_taskbar(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[30])
    }
    pub fn promise_apps_in_all_apps(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[31])
    }
    pub fn keyguard_animation(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[32])
    }
    pub fn enable_device_search(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[33])
    }
    pub fn enable_hide_header(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[34])
    }
    pub fn enable_expanding_pause_work_button(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[35])
    }
    pub fn collect_search_history(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[36])
    }
    pub fn enable_twoline_allapps(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[37])
    }
    pub fn ime_sticky_snackbar_edu(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[38])
    }
    pub fn enable_people_tile_preview(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[39])
    }
    pub fn folder_name_majority_ranking(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[40])
    }
    pub fn inject_fallback_app_corpus_results(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[41])
    }
    pub fn enable_taskbar_pinning(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[42])
    }
    pub fn enable_launch_from_staged_app(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[43])
    }
    pub fn enable_app_pairs(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[44])
    }
    pub fn scroll_top_to_reset(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[45])
    }
    pub fn enable_search_uninstalled_apps(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[46])
    }
    pub fn enable_scrim_for_app_launch(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[47])
    }
    pub fn enable_back_swipe_home_animation(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[48])
    }
    pub fn enable_app_icon_in_inline_shortcuts(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[49])
    }
    pub fn receive_unfold_events_from_sysui(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[50])
    }
    pub fn enable_widget_transition_for_resizing(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[51])
    }
    pub fn preemptive_unfold_animation_start(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[52])
    }
    pub fn enable_grid_only_overview(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[53])
    }
    pub fn enable_cursor_hover_states(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[54])
    }
    pub fn enable_new_migration_logic(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[55])
    }
    pub fn enable_cached_widget(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[56])
    }
    pub fn enable_new_gesture_nav_tutorial(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[57])
    }
    pub fn enable_widget_host_in_background(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[58])
    }
    pub fn enable_overlay_connection_optim(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[59])
    }
    pub fn enable_region_sampling(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[60])
    }
    pub fn always_use_hardware_optimization_for_folder_animations(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[61])
    }
    pub fn separate_recents_activity(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[62])
    }
    pub fn enable_enforced_rounded_corners(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[63])
    }
    pub fn enable_icon_label_auto_scaling(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[64])
    }
    pub fn use_local_icon_overrides(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[65])
    }
    pub fn enable_split_from_workspace(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[66])
    }
    pub fn enable_split_from_fullscreen_shortcut(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[67])
    }
    pub fn enable_split_from_workspace_to_workspace(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[68])
    }
    pub fn enable_trackpad_gesture(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[69])
    }
    pub fn enable_all_apps_button_in_hotseat(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[70])
    }
    pub fn enable_keyboard_quick_switch(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[71])
    }
    pub fn enable_keyboard_taskbar_toggle(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[72])
    }
    pub fn use_search_request_timeout_overrides(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[73])
    }
    pub fn enable_split_launch_data_refactor(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[74])
    }
    pub fn enable_responsive_workspace(context: &InwardApplicationContext) -> Result<bool, CallbackFailure> {
        Ok(crate::image::class_fields()?.feature_flags(context)?.values[75])
    }
}


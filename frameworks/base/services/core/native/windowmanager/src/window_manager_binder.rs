// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original IWindowManager Binder identity. Transactions are admitted only after their
//! original WMS authority and observable behavior are connected; unsupported calls fail.

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
use crate::window_manager::wms_instance::WindowManagerService;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{ExceptionCode, Interface, SpIBinder, Status, StatusCode};
use native_framework::native_context_abi::StatusRef;
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_window_manager_global_client::{
    BlastResult, LocalWindowManager, ScaleResult, DESCRIPTOR,
};
use std::ffi::c_void;
use std::sync::{Arc, Once, Weak};

const USE_BLAST: TransactionCode = 5;
const OPEN_SESSION: TransactionCode = 4;
// Original API-34 sequential AIDL declaration 20.
const SET_DISPLAY_CHANGE_WINDOW_CONTROLLER: TransactionCode = 20;
const REGISTER_DISPLAY_WINDOW_LISTENER: TransactionCode = 88;
const REGISTER_PINNED_TASK_LISTENER: TransactionCode = 79;
const REGISTER_SYSTEM_GESTURE_EXCLUSION: TransactionCode = 66;
const UNREGISTER_SYSTEM_GESTURE_EXCLUSION: TransactionCode = 67;
const SET_DISPLAY_WINDOW_INSETS_CONTROLLER: TransactionCode = 111;
const UPDATE_DISPLAY_WINDOW_REQUESTED_VISIBLE_TYPES: TransactionCode = 112;
// Original API-34 sequential declaration following requested-visible-types.
const UPDATE_STATIC_PRIVACY_INDICATOR_BOUNDS: TransactionCode = 71;
const GET_LETTERBOX_BACKGROUND_COLOR: TransactionCode = 138;
const IS_LETTERBOX_BACKGROUND_MULTI_COLORED: TransactionCode = 139;
const GET_WINDOW_INSETS: TransactionCode = 113;
const GET_POSSIBLE_DISPLAY_INFO: TransactionCode = 114;
const GET_CURRENT_ANIMATOR_SCALE: TransactionCode = 42;
const SET_IN_TOUCH_MODE: TransactionCode = 43;
const SET_RECENTS_VISIBILITY: TransactionCode = 70;
const GET_DEFAULT_DISPLAY_ROTATION: TransactionCode = 49;
const WATCH_ROTATION: TransactionCode = 50;
const REMOVE_ROTATION_WATCHER: TransactionCode = 51;
const GET_PREFERRED_OPTIONS_PANEL_GRAVITY: TransactionCode = 53;
const FREEZE_ROTATION: TransactionCode = 54;
const THAW_ROTATION: TransactionCode = 55;
const IS_ROTATION_FROZEN: TransactionCode = 56;
const FREEZE_DISPLAY_ROTATION: TransactionCode = 57;
const THAW_DISPLAY_ROTATION: TransactionCode = 58;
const IS_DISPLAY_ROTATION_FROZEN: TransactionCode = 59;
const SET_FIXED_TO_USER_ROTATION: TransactionCode = 60;
const REGISTER_WALLPAPER_VISIBILITY: TransactionCode = 64;
const UNREGISTER_WALLPAPER_VISIBILITY: TransactionCode = 65;
const HAS_NAVIGATION_BAR: TransactionCode = 73;
const SET_NAV_BAR_VIRTUAL_KEY_HAPTIC: TransactionCode = 72;
const LOCK_NOW: TransactionCode = 74;
const IS_SAFE_MODE_ENABLED: TransactionCode = 75;
const REFRESH_SCREEN_CAPTURE_DISABLED: TransactionCode = 48;
const GET_IME_DISPLAY_ID: TransactionCode = 130;
const REGISTER_CROSS_WINDOW_BLUR: TransactionCode = 127;
const UNREGISTER_CROSS_WINDOW_BLUR: TransactionCode = 128;
const ATTACH_WINDOW_CONTEXT_TO_DISPLAY_AREA: TransactionCode = 123;
const ATTACH_WINDOW_CONTEXT_TO_WINDOW_TOKEN: TransactionCode = 124;
const DETACH_WINDOW_CONTEXT_FROM_WINDOW_CONTAINER: TransactionCode = 126;
// API-34 generated IWindowManager Stub: FIRST_CALL_TRANSACTION + 33/+34.
const EXIT_KEYGUARD_SECURELY: TransactionCode = 30;
const IS_KEYGUARD_LOCKED: TransactionCode = 31;
const IS_KEYGUARD_SECURE: TransactionCode = 32;
const ADD_KEYGUARD_LOCKED_STATE_LISTENER: TransactionCode = 34;
const REMOVE_KEYGUARD_LOCKED_STATE_LISTENER: TransactionCode = 35;
// The 144 declarations in this API-34 AIDL are sequential (the first three fixed at 1..=3).
// A known but not yet Native-implemented method must return an exception in its reply, never
// UNKNOWN_TRANSACTION: Java proxies can ignore a false transact and read a default scalar.
const LAST_DECLARED_TRANSACTION: TransactionCode = 144;

struct WindowManagerBinder {
    // ServiceManager's Binder handle keeps its original WMS authority alive. WMS caches only a
    // WpIBinder, so the owner and Binder do not form a native refcount cycle.
    owner: Arc<WindowManagerService>,
}
impl Interface for WindowManagerBinder {}

struct LocalContext {
    owner: Weak<WindowManagerService>,
}

unsafe extern "C" fn release_local(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<LocalContext>()));
}

unsafe extern "C" fn local_animator_scale(
    context: *mut c_void,
    complete: ScaleResult,
    output: *mut c_void,
) {
    let result = (*context.cast::<LocalContext>())
        .owner
        .upgrade()
        .ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))
        .and_then(|owner| owner.current_animator_scale());
    match result {
        Ok(scale) => complete(output, StatusRef::OK, scale),
        Err(error) => complete(output, StatusRef::borrow(&error), 0.0),
    }
}

unsafe extern "C" fn local_use_blast(
    context: *mut c_void,
    complete: BlastResult,
    output: *mut c_void,
) {
    let result = (*context.cast::<LocalContext>())
        .owner
        .upgrade()
        .ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))
        .and_then(|owner| owner.use_blast());
    match result {
        Ok(enabled) => complete(output, StatusRef::OK, enabled),
        Err(error) => complete(output, StatusRef::borrow(&error), false),
    }
}

unsafe fn local_is_safe_mode_enabled(context: *mut c_void)
    -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
    let owner = (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_failure_sdk::status_to_callback_failure(
            Status::from(StatusCode::DEAD_OBJECT)))?;
    Ok(owner.is_safe_mode_enabled())
}

unsafe fn local_set_in_touch_mode(context: *mut c_void, in_touch: bool, display: i32)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    let owner = (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_failure_sdk::status_to_callback_failure(Status::from(StatusCode::DEAD_OBJECT)))?;
    owner.set_in_touch_mode(in_touch, display)
}

unsafe fn local_has_navigation_bar(context: *mut c_void, display_id: i32)
    -> binder::Result<bool> {
    (*context.cast::<LocalContext>()).owner.upgrade()
        .ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))?
        .has_navigation_bar(display_id)
}

unsafe fn local_set_nav_bar_virtual_key_haptic(context: *mut c_void, enabled: bool)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_failure_sdk::status_to_callback_failure(Status::from(StatusCode::DEAD_OBJECT)))?
        .set_nav_bar_virtual_key_haptic_feedback_enabled(enabled)
}

unsafe fn local_open_session(context: *mut c_void,
    callback: Option<native_framework::native_window_session_client::WindowSessionCallback>)
    -> binder::Result<SpIBinder> {
    (*context.cast::<LocalContext>()).owner.upgrade()
        .ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))?
        .open_session(callback)
        .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
}

unsafe fn local_get_ime_display_id(context: *mut c_void)
    -> Result<i32, native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<LocalContext>()).owner.upgrade()
        .ok_or_else(|| native_framework::native_binder_death::failure::status_to_callback_failure(
            Status::from(StatusCode::DEAD_OBJECT)))?
        .get_ime_display_id()
}

unsafe fn local_refresh_screen_capture_disabled(context: *mut c_void)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<LocalContext>()).owner.upgrade()
        .ok_or_else(|| native_framework::native_binder_death::failure::status_to_callback_failure(
            Status::from(StatusCode::DEAD_OBJECT)))?
        .refresh_screen_capture_disabled()
}

unsafe fn local_attach_window_context_to_display_area(context: *mut c_void, client: Option<&SpIBinder>,
    window_type: i32, display_id: i32, options: Option<&native_framework::native_bundle_object::BundleReference>)
    -> Result<Option<native_framework::native_configuration::ConfigurationReference>, native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_death::failure::status_to_callback_failure(Status::from(StatusCode::DEAD_OBJECT)))?
        .attach_window_context_to_display_area(client, window_type, display_id, options)
}

unsafe fn local_attach_window_context_to_window_token(context: *mut c_void, client: Option<&SpIBinder>, token: Option<&SpIBinder>)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_death::failure::status_to_callback_failure(Status::from(StatusCode::DEAD_OBJECT)))?
        .attach_window_context_to_window_token(client, token)
}

unsafe fn local_detach_window_context_from_window_container(context: *mut c_void, client: Option<&SpIBinder>)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_death::failure::status_to_callback_failure(Status::from(StatusCode::DEAD_OBJECT)))?
        .detach_window_context_from_window_container(client)
}

unsafe fn local_set_display_change_window_controller(context: *mut c_void,
    controller: Option<Arc<native_framework::native_display_change::Controller>>)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_failure_sdk::status_to_callback_failure(
            Status::from(StatusCode::DEAD_OBJECT)))?
        .set_display_change_window_controller(controller)
}

unsafe fn local_register_display_window_listener(context: *mut c_void,
    listener: Option<Arc<native_framework::native_display_window_listener::Listener>>)
    -> Result<Option<Vec<i32>>, native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_failure_sdk::status_to_callback_failure(
            Status::from(StatusCode::DEAD_OBJECT)))?
        .register_display_window_listener(listener)
}

unsafe fn local_register_pinned_task_listener(context: *mut c_void, display: i32,
    listener: Option<Arc<native_framework::native_pinned_task_listener::Listener>>)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_failure_sdk::status_to_callback_failure(Status::from(StatusCode::DEAD_OBJECT)))?
        .register_pinned_task_listener(display, listener)
}

unsafe fn local_register_cross_window_blur(context:*mut c_void,listener:Option<SpIBinder>)->binder::Result<bool>{
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||Status::from(StatusCode::DEAD_OBJECT))?
        .register_cross_window_blur_listener(listener)
}
unsafe fn local_unregister_cross_window_blur(context:*mut c_void,listener:Option<&SpIBinder>)->binder::Result<()>{
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||Status::from(StatusCode::DEAD_OBJECT))?
        .unregister_cross_window_blur_listener(listener)
}
unsafe fn local_letterbox_background_color(context: *mut c_void) -> Result<i32, WatcherFailure> {
    navigation_watcher_owner(context)?.letterbox_background_color()
}

unsafe fn local_letterbox_background_is_multi_colored(context: *mut c_void) -> Result<bool, WatcherFailure> {
    navigation_watcher_owner(context)?.letterbox_background_is_multi_colored()
}

unsafe fn local_update_static_privacy_indicator_bounds(context: *mut c_void, display: i32,
    bounds: native_framework::native_privacy_indicator_bounds::StaticBounds)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_failure_sdk::status_to_callback_failure(Status::from(StatusCode::DEAD_OBJECT)))?
        .update_static_privacy_indicator_bounds(display, bounds)
}
type WatcherFailure = native_framework::native_handler_runtime::CallbackFailure;

unsafe fn navigation_watcher_owner(context: *mut c_void) -> Result<Arc<WindowManagerService>, WatcherFailure> {
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_failure_sdk::status_to_callback_failure(
            Status::from(StatusCode::DEAD_OBJECT)))
}

unsafe fn local_watch_rotation(context: *mut c_void, watcher: Option<SpIBinder>,
    display: i32) -> Result<i32, WatcherFailure> {
    navigation_watcher_owner(context)?.watch_rotation(watcher, display)
}

unsafe fn local_remove_rotation_watcher(context: *mut c_void, watcher: Option<&SpIBinder>)
    -> Result<(), WatcherFailure> {
    navigation_watcher_owner(context)?.remove_rotation_watcher(watcher)
}

unsafe fn local_preferred_options_panel_gravity(context: *mut c_void, display: i32)
    -> Result<i32, WatcherFailure> {
    navigation_watcher_owner(context)?.preferred_options_panel_gravity(display)
}

unsafe fn local_register_wallpaper_visibility(context: *mut c_void,
    listener: Option<SpIBinder>, display: i32) -> Result<bool, WatcherFailure> {
    navigation_watcher_owner(context)?.register_wallpaper_visibility_listener(listener, display)
}

unsafe fn local_unregister_wallpaper_visibility(context: *mut c_void,
    listener: Option<&SpIBinder>, display: i32) -> Result<(), WatcherFailure> {
    navigation_watcher_owner(context)?.unregister_wallpaper_visibility_listener(listener, display)
}

static LOCAL: LocalWindowManager = LocalWindowManager {
    watch_rotation: local_watch_rotation,
    remove_rotation_watcher: local_remove_rotation_watcher,
    preferred_options_panel_gravity: local_preferred_options_panel_gravity,
    register_wallpaper_visibility_listener: local_register_wallpaper_visibility,
    unregister_wallpaper_visibility_listener: local_unregister_wallpaper_visibility,
    update_static_privacy_indicator_bounds: local_update_static_privacy_indicator_bounds,
    letterbox_background_color: local_letterbox_background_color,
    letterbox_background_is_multi_colored: local_letterbox_background_is_multi_colored,
    set_in_touch_mode: local_set_in_touch_mode,
    gesture_exclusion_listener:local_gesture_exclusion_listener,
    is_safe_mode_enabled: local_is_safe_mode_enabled,
    get_window_insets: local_get_window_insets,
    animator_scale: local_animator_scale,
    use_blast: local_use_blast,
    has_navigation_bar: local_has_navigation_bar,
    set_nav_bar_virtual_key_haptic_feedback_enabled: local_set_nav_bar_virtual_key_haptic,
    refresh_screen_capture_disabled: local_refresh_screen_capture_disabled,
    open_session: local_open_session,
    get_ime_display_id: local_get_ime_display_id,
    attach_window_context_to_display_area: local_attach_window_context_to_display_area,
    attach_window_context_to_window_token: local_attach_window_context_to_window_token,
    detach_window_context_from_window_container: local_detach_window_context_from_window_container,
    set_display_change_window_controller: local_set_display_change_window_controller,
    register_display_window_listener: local_register_display_window_listener,
    set_display_window_insets_controller: local_set_display_window_insets_controller,
    update_display_window_requested_visible_types: local_update_display_window_requested_visible_types,
    register_pinned_task_listener: local_register_pinned_task_listener,
    register_cross_window_blur_listener: local_register_cross_window_blur,
    unregister_cross_window_blur_listener: local_unregister_cross_window_blur,
    possible_display_info:local_possible_display_info,
};

unsafe fn local_possible_display_info(context:*mut c_void,display_id:i32)
    ->Result<native_framework::native_window_manager_global_client::PossibleDisplayInfos,
        native_framework::native_handler_runtime::CallbackFailure>{
    let owner=(*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_failure_sdk::status_to_callback_failure(Status::from(StatusCode::DEAD_OBJECT)))?;
    let values=owner.possible_display_info(display_id)?;
    let mut result=Vec::new();
    result.try_reserve_exact(values.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    for value in values{result.push(Some(value));}
    Ok(Some(result))
}

unsafe fn local_get_window_insets(context: *mut c_void, display: i32, token: Option<&SpIBinder>,
    output: &mut native_framework::InsetsState)
    -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_failure_sdk::status_to_callback_failure(Status::from(StatusCode::DEAD_OBJECT)))?
        .get_window_insets(display, token, output)
}

unsafe fn local_gesture_exclusion_listener(context:*mut c_void,display:i32,
    listener:Option<Arc<native_framework::native_system_gesture_exclusion_listener::Listener>>,register:bool)
    ->Result<(),native_framework::native_handler_runtime::CallbackFailure>{
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_failure_sdk::status_to_callback_failure(StatusCode::DEAD_OBJECT.into()))?
        .gesture_exclusion_listener(display,listener,register)
}

unsafe fn local_update_display_window_requested_visible_types(context: *mut c_void, display: i32, types: i32)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_failure_sdk::status_to_callback_failure(Status::from(StatusCode::DEAD_OBJECT)))?
        .update_display_window_requested_visible_types(display, types)
}

unsafe fn local_set_display_window_insets_controller(context: *mut c_void, display: i32,
    controller: Option<Arc<native_framework::native_display_window_insets::Controller>>)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    (*context.cast::<LocalContext>()).owner.upgrade().ok_or_else(||
        native_framework::native_binder_failure_sdk::status_to_callback_failure(Status::from(StatusCode::DEAD_OBJECT)))?
        .set_display_window_insets_controller(display, controller)
}

pub(in crate::window_manager) fn new(owner: Arc<WindowManagerService>) -> SpIBinder {
    // Binder and the local table both refer to the same WMS allocation. The table uses a
    // weak reference so the local-interface lease cannot create a Binder/owner cycle.
    let local = Box::new(LocalContext {
        owner: Arc::downgrade(&owner),
    });
    let binder = Binder::new(WindowManagerBinder { owner });
    let handle = binder.as_binder();
    assert!(
        unsafe {
            native_framework::native_framework_binder_client::attach_interface(
                &handle,
                DESCRIPTOR,
                Box::into_raw(local).cast(),
                (&LOCAL as *const LocalWindowManager).cast(),
                release_local,
            )
        },
        "IWindowManager local interface must attach to its original Binder"
    );
    handle
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        GET_LETTERBOX_BACKGROUND_COLOR => ("getLetterboxBackgroundColorInArgb",
            "AIDL::java::IWindowManager::getLetterboxBackgroundColorInArgb::server"),
        IS_LETTERBOX_BACKGROUND_MULTI_COLORED => ("isLetterboxBackgroundMultiColored",
            "AIDL::java::IWindowManager::isLetterboxBackgroundMultiColored::server"),
        UPDATE_STATIC_PRIVACY_INDICATOR_BOUNDS => ("updateStaticPrivacyIndicatorBounds",
            "AIDL::java::IWindowManager::updateStaticPrivacyIndicatorBounds::server"),
        OPEN_SESSION => ("openSession", "AIDL::java::IWindowManager::openSession::server"),
        SET_DISPLAY_CHANGE_WINDOW_CONTROLLER => ("setDisplayChangeWindowController",
            "AIDL::java::IWindowManager::setDisplayChangeWindowController::server"),
        REGISTER_DISPLAY_WINDOW_LISTENER => ("registerDisplayWindowListener",
            "AIDL::java::IWindowManager::registerDisplayWindowListener::server"),
        REGISTER_PINNED_TASK_LISTENER => ("registerPinnedTaskListener",
            "AIDL::java::IWindowManager::registerPinnedTaskListener::server"),
        REGISTER_SYSTEM_GESTURE_EXCLUSION => ("registerSystemGestureExclusionListener",
            "AIDL::java::IWindowManager::registerSystemGestureExclusionListener::server"),
        UNREGISTER_SYSTEM_GESTURE_EXCLUSION => ("unregisterSystemGestureExclusionListener",
            "AIDL::java::IWindowManager::unregisterSystemGestureExclusionListener::server"),
        SET_DISPLAY_WINDOW_INSETS_CONTROLLER => ("setDisplayWindowInsetsController",
            "AIDL::java::IWindowManager::setDisplayWindowInsetsController::server"),
        UPDATE_DISPLAY_WINDOW_REQUESTED_VISIBLE_TYPES => ("updateDisplayWindowRequestedVisibleTypes",
            "AIDL::java::IWindowManager::updateDisplayWindowRequestedVisibleTypes::server"),
        GET_WINDOW_INSETS => ("getWindowInsets", "AIDL::java::IWindowManager::getWindowInsets::server"),
        GET_POSSIBLE_DISPLAY_INFO => ("getPossibleDisplayInfo", "AIDL::java::IWindowManager::getPossibleDisplayInfo::server"),
        SET_IN_TOUCH_MODE => ("setInTouchMode", "AIDL::java::IWindowManager::setInTouchMode::server"),
        SET_RECENTS_VISIBILITY => ("setRecentsVisibility",
            "AIDL::java::IWindowManager::setRecentsVisibility::server"),
        GET_CURRENT_ANIMATOR_SCALE => (
            "getCurrentAnimatorScale",
            "AIDL::java::IWindowManager::getCurrentAnimatorScale::server",
        ),
        USE_BLAST => ("useBLAST", "AIDL::java::IWindowManager::useBLAST::server"),
        IS_SAFE_MODE_ENABLED => ("isSafeModeEnabled",
            "AIDL::java::IWindowManager::isSafeModeEnabled::server"),
        GET_DEFAULT_DISPLAY_ROTATION => ("getDefaultDisplayRotation",
            "AIDL::java::IWindowManager::getDefaultDisplayRotation::server"),
        WATCH_ROTATION => ("watchRotation", "AIDL::java::IWindowManager::watchRotation::server"),
        REMOVE_ROTATION_WATCHER => ("removeRotationWatcher",
            "AIDL::java::IWindowManager::removeRotationWatcher::server"),
        GET_PREFERRED_OPTIONS_PANEL_GRAVITY => ("getPreferredOptionsPanelGravity",
            "AIDL::java::IWindowManager::getPreferredOptionsPanelGravity::server"),
        FREEZE_ROTATION => ("freezeRotation", "AIDL::java::IWindowManager::freezeRotation::server"),
        THAW_ROTATION => ("thawRotation", "AIDL::java::IWindowManager::thawRotation::server"),
        IS_ROTATION_FROZEN => ("isRotationFrozen", "AIDL::java::IWindowManager::isRotationFrozen::server"),
        FREEZE_DISPLAY_ROTATION => ("freezeDisplayRotation",
            "AIDL::java::IWindowManager::freezeDisplayRotation::server"),
        THAW_DISPLAY_ROTATION => ("thawDisplayRotation",
            "AIDL::java::IWindowManager::thawDisplayRotation::server"),
        IS_DISPLAY_ROTATION_FROZEN => ("isDisplayRotationFrozen",
            "AIDL::java::IWindowManager::isDisplayRotationFrozen::server"),
        SET_FIXED_TO_USER_ROTATION => ("setFixedToUserRotation", "AIDL::java::IWindowManager::setFixedToUserRotation::server"),
        REGISTER_WALLPAPER_VISIBILITY => ("registerWallpaperVisibilityListener",
            "AIDL::java::IWindowManager::registerWallpaperVisibilityListener::server"),
        UNREGISTER_WALLPAPER_VISIBILITY => ("unregisterWallpaperVisibilityListener",
            "AIDL::java::IWindowManager::unregisterWallpaperVisibilityListener::server"),
        HAS_NAVIGATION_BAR => ("hasNavigationBar",
            "AIDL::java::IWindowManager::hasNavigationBar::server"),
        SET_NAV_BAR_VIRTUAL_KEY_HAPTIC => ("setNavBarVirtualKeyHapticFeedbackEnabled",
            "AIDL::java::IWindowManager::setNavBarVirtualKeyHapticFeedbackEnabled::server"),
        LOCK_NOW => ("lockNow", "AIDL::java::IWindowManager::lockNow::server"),
        REFRESH_SCREEN_CAPTURE_DISABLED => ("refreshScreenCaptureDisabled",
            "AIDL::java::IWindowManager::refreshScreenCaptureDisabled::server"),
        REGISTER_CROSS_WINDOW_BLUR => ("registerCrossWindowBlurEnabledListener",
            "AIDL::java::IWindowManager::registerCrossWindowBlurEnabledListener::server"),
        UNREGISTER_CROSS_WINDOW_BLUR => ("unregisterCrossWindowBlurEnabledListener",
            "AIDL::java::IWindowManager::unregisterCrossWindowBlurEnabledListener::server"),
        GET_IME_DISPLAY_ID => ("getImeDisplayId",
            "AIDL::java::IWindowManager::getImeDisplayId::server"),
        ATTACH_WINDOW_CONTEXT_TO_DISPLAY_AREA => ("attachWindowContextToDisplayArea",
            "AIDL::java::IWindowManager::attachWindowContextToDisplayArea::server"),
        ATTACH_WINDOW_CONTEXT_TO_WINDOW_TOKEN => ("attachWindowContextToWindowToken",
            "AIDL::java::IWindowManager::attachWindowContextToWindowToken::server"),
        DETACH_WINDOW_CONTEXT_FROM_WINDOW_CONTAINER => ("detachWindowContextFromWindowContainer",
            "AIDL::java::IWindowManager::detachWindowContextFromWindowContainer::server"),
        ADD_KEYGUARD_LOCKED_STATE_LISTENER => ("addKeyguardLockedStateListener",
            "AIDL::java::IWindowManager::addKeyguardLockedStateListener::server"),
        REMOVE_KEYGUARD_LOCKED_STATE_LISTENER => ("removeKeyguardLockedStateListener",
            "AIDL::java::IWindowManager::removeKeyguardLockedStateListener::server"),
        EXIT_KEYGUARD_SECURELY => ("exitKeyguardSecurely", "AIDL::java::IWindowManager::exitKeyguardSecurely::server"),
        IS_KEYGUARD_LOCKED => ("isKeyguardLocked", "AIDL::java::IWindowManager::isKeyguardLocked::server"),
        IS_KEYGUARD_SECURE => ("isKeyguardSecure", "AIDL::java::IWindowManager::isKeyguardSecure::server"),
        1..=LAST_DECLARED_TRANSACTION => ("nativeUnimplementedTransaction", ""),
        _ => return None,
    };
    Some(Endpoint {
        binder_class: "com.android.server.wm.WindowManagerService",
        method_name,
        transaction_code: code as i32,
        trace_name: (!trace_name.is_empty()).then_some(trace_name),
    })
}

impl WindowManagerBinder {
    fn on_rotation_transaction(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::{native_binder_death::proxy, native_binder_failure_sdk as wire};
        let has_display = matches!(code, GET_PREFERRED_OPTIONS_PANEL_GRAVITY
            | FREEZE_DISPLAY_ROTATION | THAW_DISPLAY_ROTATION
            | IS_DISPLAY_ROTATION_FROZEN | SET_FIXED_TO_USER_ROTATION);
        let display = if has_display { proxy::read_int(data) } else { 0 };
        let rotation = matches!(code, FREEZE_ROTATION | FREEZE_DISPLAY_ROTATION | SET_FIXED_TO_USER_ROTATION)
            .then(|| proxy::read_int(data));
        if has_display || rotation.is_some() { native_framework::native_parcel_owner::enforce_no_data_avail(data)?; }
        let value = match code {
            GET_DEFAULT_DISPLAY_ROTATION => Some(self.owner.default_display_rotation()?),
            GET_PREFERRED_OPTIONS_PANEL_GRAVITY => Some(self.owner.preferred_options_panel_gravity(display)?),
            FREEZE_ROTATION | FREEZE_DISPLAY_ROTATION => {
                self.owner.freeze_display_rotation(display, rotation.expect("rotation argument"))?;
                None
            }
            THAW_ROTATION | THAW_DISPLAY_ROTATION => {
                self.owner.thaw_display_rotation(display)?;
                None
            }
            IS_ROTATION_FROZEN | IS_DISPLAY_ROTATION_FROZEN => {
                Some(i32::from(self.owner.is_display_rotation_frozen(display)?))
            }
            SET_FIXED_TO_USER_ROTATION => {
                self.owner.set_fixed_to_user_rotation(display, rotation.expect("fixed-to-user mode"))?;
                None
            }
            _ => unreachable!("original rotation endpoint selected"),
        };
        proxy::write_no_exception(reply).map_err(wire::status_to_callback_failure)?;
        if let Some(value) = value { wire::write_int(reply, value)?; }
        Ok(())
    }
}

extern "C" fn before_header(
    code: u32,
    _input: *const c_void,
    _output: *mut c_void,
    flags: u32,
    _context: *mut c_void,
) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry| {
        native_framework::native_framework_binder_dispatch_client::preopen(entry, flags)
    })
}

impl Remotable for WindowManagerBinder {
    fn get_descriptor() -> &'static str {
        DESCRIPTOR
    }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("IWindowManager Binder class initialized") }
    }

    fn on_transact(
        &self,
        code: TransactionCode,
        data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>,
    ) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else {
            return Err(StatusCode::UNKNOWN_TRANSACTION);
        };
        let mut dispatch = Transaction::enter(entry)?;
        let navigation_watcher = matches!(code, WATCH_ROTATION | REMOVE_ROTATION_WATCHER
            | REGISTER_WALLPAPER_VISIBILITY | UNREGISTER_WALLPAPER_VISIBILITY);
        let rotation = matches!(code, GET_DEFAULT_DISPLAY_ROTATION | GET_PREFERRED_OPTIONS_PANEL_GRAVITY
            | FREEZE_ROTATION | THAW_ROTATION
            | IS_ROTATION_FROZEN | FREEZE_DISPLAY_ROTATION | THAW_DISPLAY_ROTATION | IS_DISPLAY_ROTATION_FROZEN
            | SET_FIXED_TO_USER_ROTATION);
        if navigation_watcher || rotation || code == UPDATE_STATIC_PRIVACY_INDICATOR_BOUNDS || code == SET_IN_TOUCH_MODE || code == IS_SAFE_MODE_ENABLED || code == HAS_NAVIGATION_BAR || code == SET_NAV_BAR_VIRTUAL_KEY_HAPTIC || code == OPEN_SESSION || code == SET_DISPLAY_CHANGE_WINDOW_CONTROLLER
            || code == REGISTER_DISPLAY_WINDOW_LISTENER
            || code == SET_RECENTS_VISIBILITY
            || code == GET_LETTERBOX_BACKGROUND_COLOR || code == IS_LETTERBOX_BACKGROUND_MULTI_COLORED
            || code == SET_DISPLAY_WINDOW_INSETS_CONTROLLER
            || code == UPDATE_DISPLAY_WINDOW_REQUESTED_VISIBLE_TYPES
            || code == GET_WINDOW_INSETS || code == GET_POSSIBLE_DISPLAY_INFO
            || code == REGISTER_CROSS_WINDOW_BLUR || code == UNREGISTER_CROSS_WINDOW_BLUR
            || code == REGISTER_SYSTEM_GESTURE_EXCLUSION || code == UNREGISTER_SYSTEM_GESTURE_EXCLUSION
            || code == REFRESH_SCREEN_CAPTURE_DISABLED || code == GET_IME_DISPLAY_ID
            || code == LOCK_NOW
            || code == EXIT_KEYGUARD_SECURELY || code == IS_KEYGUARD_LOCKED || code == IS_KEYGUARD_SECURE
            || code == ATTACH_WINDOW_CONTEXT_TO_DISPLAY_AREA || code == ATTACH_WINDOW_CONTEXT_TO_WINDOW_TOKEN
            || code == DETACH_WINDOW_CONTEXT_FROM_WINDOW_CONTAINER
            || code == ADD_KEYGUARD_LOCKED_STATE_LISTENER || code == REMOVE_KEYGUARD_LOCKED_STATE_LISTENER {
            use native_framework::native_framework_binder_dispatch_owner::OriginalSyncReply;
            use native_framework::native_binder_death::failure as failure_sdk;
            let result = (|| {
                if rotation { return self.on_rotation_transaction(code, data, reply); }
                if code == GET_LETTERBOX_BACKGROUND_COLOR || code == IS_LETTERBOX_BACKGROUND_MULTI_COLORED {
                    let value = if code == GET_LETTERBOX_BACKGROUND_COLOR {
                        self.owner.letterbox_background_color()?
                    } else {
                        i32::from(self.owner.letterbox_background_is_multi_colored()?)
                    };
                    native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    return failure_sdk::write_int(reply, value);
                }

                if code == UPDATE_STATIC_PRIVACY_INDICATOR_BOUNDS {
                    use native_framework::{native_binder_death::proxy, native_rect::Rect};
                    let display = proxy::read_int(data);
                    let count = proxy::read_int(data);
                    let bounds = if count < 0 { None } else {
                        let mut bounds = Vec::new();
                        bounds.try_reserve_exact(count as usize).map_err(|_|
                            native_framework::native_throwable_sdk::out_of_memory_failure())?;
                        for _ in 0..count {
                            bounds.push(if proxy::read_int(data) == 0 { None } else {
                                Some(Arc::new(std::sync::Mutex::new(Rect::read_from_parcel(data))))
                            });
                        }
                        Some(Arc::new(bounds))
                    };
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    return self.owner.update_static_privacy_indicator_bounds(display, bounds);
                }

                if code==GET_POSSIBLE_DISPLAY_INFO{
                    let display_id=native_framework::native_binder_death::proxy::read_int(data);
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    let values=self.owner.possible_display_info(display_id)?;
                    native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    // Original generated writeTypedList result: captured size, then each
                    // same DisplayInfo member with PARCELABLE_WRITE_RETURN_VALUE.
                    return native_framework::native_parcel_owner::typed::write_typed_list(
                        reply, Some(&values), 1, &|values| Ok(values.len() as i32),
                        &|values, index| Ok(Some(values[index as usize].clone())),
                        &|value, reply, flags| value.write_original_to_parcel(reply, flags));
                }
                if code==REGISTER_SYSTEM_GESTURE_EXCLUSION||code==UNREGISTER_SYSTEM_GESTURE_EXCLUSION{
                    let listener=native_framework::native_binder_death::proxy::read_strong_binder(data)
                        .map(|binder|Arc::new(native_framework::native_system_gesture_exclusion_listener::ListenerReference::from_binder(binder)));
                    let display=native_framework::native_binder_death::proxy::read_int(data);
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.gesture_exclusion_listener_from_binder(display,listener,code==REGISTER_SYSTEM_GESTURE_EXCLUSION)?;
                    return native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure);
                }
                if code == REGISTER_CROSS_WINDOW_BLUR || code == UNREGISTER_CROSS_WINDOW_BLUR {
                    let listener=native_framework::native_binder_death::proxy::read_strong_binder(data);
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    if code==REGISTER_CROSS_WINDOW_BLUR {
                        let enabled=self.owner.register_cross_window_blur_listener(listener)
                            .map_err(failure_sdk::status_to_callback_failure)?;
                        native_framework::native_binder_death::proxy::write_no_exception(reply)
                            .map_err(failure_sdk::status_to_callback_failure)?;
                        return native_framework::native_binder_death::proxy::write_int(reply,i32::from(enabled))
                            .map_err(failure_sdk::status_to_callback_failure);
                    }
                    self.owner.unregister_cross_window_blur_listener(listener.as_ref())
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    return native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure);
                }
                if code == SET_IN_TOUCH_MODE {
                    let in_touch = native_framework::native_binder_death::proxy::read_int(data) != 0;
                    let display = native_framework::native_binder_death::proxy::read_int(data);
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.set_in_touch_mode(in_touch, display)?;
                    return native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure);
                }
                if code == SET_RECENTS_VISIBILITY {
                    let visible = native_framework::native_binder_death::proxy::read_int(data) != 0;
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    return self.owner.set_recents_visibility(visible);
                }
                if code == IS_SAFE_MODE_ENABLED {
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    let enabled = self.owner.is_safe_mode_enabled();
                    native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    return native_framework::native_binder_death::proxy::write_int(reply, i32::from(enabled))
                        .map_err(failure_sdk::status_to_callback_failure);
                }
                if code == GET_WINDOW_INSETS {
                    let display = native_framework::native_binder_death::proxy::read_int(data);
                    let token = native_framework::native_binder_death::proxy::read_strong_binder(data);
                    let mut state = native_framework::InsetsState::new();
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    let consumed = self.owner.get_window_insets(display, token.as_ref(), &mut state)?;
                    native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    native_framework::native_binder_death::proxy::write_int(reply, i32::from(consumed))
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    native_framework::native_binder_death::proxy::write_int(reply, 1)
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    return state.write_to_parcel(reply, 1);
                }
                if code == UPDATE_DISPLAY_WINDOW_REQUESTED_VISIBLE_TYPES {
                    let display = native_framework::native_binder_death::proxy::read_int(data);
                    let types = native_framework::native_binder_death::proxy::read_int(data);
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.update_display_window_requested_visible_types(display, types)?;
                    return native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure);
                }
                if code == SET_DISPLAY_WINDOW_INSETS_CONTROLLER {
                    let display = native_framework::native_binder_death::proxy::read_int(data);
                    let controller = native_framework::native_binder_death::proxy::read_strong_binder(data)
                        .map(native_framework::native_display_window_insets::Controller::from_binder);
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.set_display_window_insets_controller(display, controller)?;
                    return native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure);
                }
                if code == REGISTER_PINNED_TASK_LISTENER {
                    let display = native_framework::native_binder_death::proxy::read_int(data);
                    let listener = native_framework::native_binder_death::proxy::read_strong_binder(data)
                        .map(native_framework::native_pinned_task_listener::Listener::from_binder);
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.register_pinned_task_listener(display, listener)?;
                    return native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure);
                }
                if code == REGISTER_DISPLAY_WINDOW_LISTENER {
                    let listener = native_framework::native_binder_death::proxy::read_strong_binder(data)
                        .map(native_framework::native_display_window_listener::Listener::from_binder);
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    let ids = self.owner.register_display_window_listener(listener)?;
                    native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    native_framework::native_binder_death::proxy::write_int(reply,
                        ids.as_ref().map_or(-1, |values| values.len() as i32))
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    if let Some(ids) = ids {
                        for id in ids {
                            native_framework::native_binder_death::proxy::write_int(reply, id)
                                .map_err(failure_sdk::status_to_callback_failure)?;
                        }
                    }
                    return Ok(());
                }
                if code == SET_DISPLAY_CHANGE_WINDOW_CONTROLLER {
                    let controller = native_framework::native_binder_death::proxy::read_strong_binder(data)
                        .map(native_framework::native_display_change::Controller::from_binder);
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.set_display_change_window_controller(controller)?;
                    return native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure);
                }
                if code == EXIT_KEYGUARD_SECURELY {
                    let callback = native_framework::native_binder_death::proxy::read_strong_binder(data)
                        .map(native_framework::native_keyguard_client::window_exit_result_from_binder)
                        .transpose().map_err(failure_sdk::status_to_callback_failure)?;
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.exit_keyguard_securely(callback)?;
                    return native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure);
                }
                if code == IS_KEYGUARD_LOCKED || code == IS_KEYGUARD_SECURE {
                    let enabled = if code == IS_KEYGUARD_SECURE {
                        let user = native_framework::native_binder_death::proxy::read_int(data);
                        native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                        self.owner.is_keyguard_secure_for_controller(user)?
                    } else {
                        self.owner.is_keyguard_locked()?
                    };
                    native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    return native_framework::native_binder_failure_sdk::write_int(reply, i32::from(enabled));
                }
                if code == LOCK_NOW {
                    use native_framework::native_bundle_object::BundleReference;
                    let options = if native_framework::native_binder_death::proxy::read_int(data) != 0 {
                        BundleReference::read_nullable(data)?
                    } else { None };
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.lock_now(options)?;
                    return native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure);
                }
                if code == ADD_KEYGUARD_LOCKED_STATE_LISTENER || code == REMOVE_KEYGUARD_LOCKED_STATE_LISTENER {
                    // Original Stub.asInterface precedes EOF validation and the permission check.
                    let listener = native_framework::native_binder_death::proxy::read_strong_binder(data)
                        .map(native_framework::native_keyguard_client::locked_state_listener_from_binder)
                        .transpose().map_err(failure_sdk::status_to_callback_failure)?;
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    if code == ADD_KEYGUARD_LOCKED_STATE_LISTENER {
                        self.owner.add_keyguard_locked_state_listener(listener.as_ref())?;
                    } else {
                        self.owner.remove_keyguard_locked_state_listener(listener.as_ref())?;
                    }
                    return native_framework::native_binder_death::proxy::write_no_exception(reply)
                        .map_err(failure_sdk::status_to_callback_failure);
                }
                if code == ATTACH_WINDOW_CONTEXT_TO_DISPLAY_AREA {
                    let client = native_framework::native_binder_death::proxy::read_strong_binder(data);
                    let window_type = native_framework::native_binder_death::proxy::read_int(data);
                    let display_id = native_framework::native_binder_death::proxy::read_int(data);
                    let options = if native_framework::native_binder_death::proxy::read_int(data) == 0 { None }
                        else {
                            let options = native_framework::native_bundle_object::BundleReference::new();
                            options.read_from_parcel(data)?;
                            Some(options)
                        };
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    let configuration = self.owner.attach_window_context_to_display_area(
                        client.as_ref(), window_type, display_id, options.as_ref())?;
                    reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure)?;
                    native_framework::native_binder_death::proxy::write_int(reply, i32::from(configuration.is_some()))
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    if let Some(configuration) = configuration {
                        configuration.write_to_parcel(reply, 1)?;
                    }
                    return Ok(());
                }
                if code == ATTACH_WINDOW_CONTEXT_TO_WINDOW_TOKEN || code == DETACH_WINDOW_CONTEXT_FROM_WINDOW_CONTAINER {
                    let client = native_framework::native_binder_death::proxy::read_strong_binder(data);
                    if code == ATTACH_WINDOW_CONTEXT_TO_WINDOW_TOKEN {
                        let token = native_framework::native_binder_death::proxy::read_strong_binder(data);
                        native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                        self.owner.attach_window_context_to_window_token(client.as_ref(), token.as_ref())?;
                    } else {
                        native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                        self.owner.detach_window_context_from_window_container(client.as_ref())?;
                    }
                    return reply.write(&Status::ok()).map_err(Status::from).map_err(failure_sdk::status_to_callback_failure);
                }
                if code == GET_IME_DISPLAY_ID {
                    // Generated no-argument Stub does not reject trailing request data.
                    let display_id = self.owner.get_ime_display_id()?;
                    reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    return native_framework::native_binder_death::proxy::write_int(reply, display_id)
                        .map_err(failure_sdk::status_to_callback_failure);
                }
                if code == REFRESH_SCREEN_CAPTURE_DISABLED {
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.refresh_screen_capture_disabled()?;
                    return reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure);
                }
                if code == OPEN_SESSION {
                    // Stub.asInterface precedes enforceNoDataAvail and constructor calls.
                    let callback = native_framework::native_binder_death::proxy::read_strong_binder(data)
                        .map(native_framework::native_window_session_client::WindowSessionCallback::from_binder)
                        .transpose().map_err(failure_sdk::status_to_callback_failure)?;
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    let session = self.owner.open_session(callback)?;
                    reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure)?;
                    return native_framework::native_binder_death::proxy::write_strong_binder(
                        reply, Some(&session)).map_err(failure_sdk::status_to_callback_failure);
                }
                if navigation_watcher {
                    return dispatch_navigation_watcher(&self.owner, code, data, reply);
                }

                if code == SET_NAV_BAR_VIRTUAL_KEY_HAPTIC {
                    let enabled = native_framework::native_binder_death::proxy::read_int(data) != 0;
                    native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                    self.owner.set_nav_bar_virtual_key_haptic_feedback_enabled(enabled)?;
                    return reply.write(&Status::ok()).map_err(Status::from)
                        .map_err(failure_sdk::status_to_callback_failure);
                }
                // Original Stub reads the Java int, enforces the consumed body,
                // then calls the same WMS receiver. Boolean is an int on this wire.
                let display_id = native_framework::native_binder_death::proxy::read_int(data);
                native_framework::native_parcel_owner::enforce_no_data_avail(data)?;
                let enabled = self.owner.has_navigation_bar(display_id)
                    .map_err(failure_sdk::status_to_callback_failure)?;
                reply.write(&Status::ok()).map_err(Status::from)
                    .map_err(failure_sdk::status_to_callback_failure)?;
                native_framework::native_binder_death::proxy::write_int(reply, i32::from(enabled))
                    .map_err(failure_sdk::status_to_callback_failure)
            })();
            if let Err(failure) = result {
                // Binder accepts actual FLAG_ONEWAY even for a declared synchronous
                // method; preserve its original report and NDK finally in that mode.
                let original = failure_sdk::callback_failure_local_exception(failure.clone());
                match dispatch.report_original_oneway_exception(&original, false) {
                    Some(true) => { dispatch.finish(data, reply); return Ok(()); }
                    Some(false) => return Err(StatusCode::UNKNOWN_TRANSACTION),
                    None => {}
                }
                let completed = unsafe {
                    native_framework::native_framework_binder_dispatch_owner::recover_original_sync_failure(
                        dispatch.platform_session(), failure, reply)
                };
                let completed = match completed {
                    Ok(completed) => Ok(completed),
                    Err(failure) => unsafe {
                        native_framework::native_framework_binder_dispatch_owner::escape_original_sync_failure(
                            dispatch.platform_session(), failure)
                    },
                };
                match completed {
                    Ok(OriginalSyncReply::Written) => {
                        dispatch.finish(data, reply);
                        return Ok(());
                    }
                    Ok(OriginalSyncReply::Escaped(status)) => return Err(status),
                    // Actual local client uses the typed slot above, not this
                    // StatusCode-only Remotable path. No missing mode is success.
                    Err(_failure) => return Err(StatusCode::INVALID_OPERATION),
                }
            }
            dispatch.finish(data, reply);
            return Ok(());
        }
        let result = (|| {
            // API-34's two connected methods have no parameters. The generated Java Stub does
            // not append enforceNoDataAvail to such methods, so neither may this native Stub.
            match code {
                GET_CURRENT_ANIMATOR_SCALE => match self.owner.current_animator_scale() {
                    Ok(scale) => {
                        reply.write(&Status::ok())?;
                        reply.write(&scale)
                    }
                    Err(error) => dispatch.recover_service_failure(&error, reply),
                },
                USE_BLAST => match self.owner.use_blast() {
                    Ok(enabled) => {
                        reply.write(&Status::ok())?;
                        reply.write(&(enabled as i32))
                    }
                    Err(error) => dispatch.recover_service_failure(&error, reply),
                },
                1..=LAST_DECLARED_TRANSACTION => {
                    let error = Status::new_exception_str(
                        ExceptionCode::UNSUPPORTED_OPERATION,
                        Some(&format!(
                            "IWindowManager transaction {code} is declared but its Native WMS owner is unfinished"
                        )),
                    );
                    dispatch.recover_service_failure(&error, reply)
                }
                _ => unreachable!("endpoint admitted only declared WMS transactions"),
            }
        })();
        dispatch.finish(data, reply);
        result
    }

    fn on_dump(&self, file: &std::fs::File, args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        self.owner.dump_windows_to_binder(file, args)
    }
}

fn dispatch_navigation_watcher(owner: &WindowManagerService, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
    -> Result<(), WatcherFailure> {
    use native_framework::{
        native_binder_death::proxy, native_binder_failure_sdk::status_to_callback_failure,
        native_parcel_owner::enforce_no_data_avail,
    };
    let listener = proxy::read_strong_binder(data);
    let display = if code == REMOVE_ROTATION_WATCHER { None } else { Some(proxy::read_int(data)) };
    enforce_no_data_avail(data)?;
    let result = match (code, display) {
        (WATCH_ROTATION, Some(display)) => Some(owner.watch_rotation(listener, display)?),
        (REMOVE_ROTATION_WATCHER, None) => {
            owner.remove_rotation_watcher(listener.as_ref())?;
            None
        }
        (REGISTER_WALLPAPER_VISIBILITY, Some(display)) =>
            Some(i32::from(owner.register_wallpaper_visibility_listener(listener, display)?)),
        (UNREGISTER_WALLPAPER_VISIBILITY, Some(display)) => {
            owner.unregister_wallpaper_visibility_listener(listener.as_ref(), display)?;
            None
        }
        _ => unreachable!("only navigation watcher methods dispatch here"),
    };
    proxy::write_no_exception(reply).map_err(status_to_callback_failure)?;
    if let Some(result) = result {
        proxy::write_int(reply, result).map_err(status_to_callback_failure)?;
    }
    Ok(())
}

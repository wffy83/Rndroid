// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityOptions.java
// Copyright (C) 2012 The Android Open Source Project

//! android.app.ActivityOptions basic constructor and Alarm's inherited BAL setter/toBundle.
//! Home's basic selector values preserve their original Bundle/fromBundle object boundary;
//! non-basic animation payloads remain outside this path. Default splash style -1 is
//! explicitly emitted. ComponentOptions remains
//! its original shared implementation, not reimplemented in ActivityOptions or Alarm.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_activity_options;
#[cfg(not(native_framework_libcore))]
extern crate native_component_options;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
extern crate native_bundle;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
extern crate native_bundle_object;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
extern crate native_remote_animation;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
extern crate native_remote_transition;

use crate::native_component_options::State as ComponentOptions;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};
#[cfg(target_os = "android")]
mod launch_options;
#[cfg(target_os = "android")]
pub use launch_options::{from_launch_bundle, from_recents_launch_bundle, snapshot_from_bundle,
    to_launch_bundle, transient_launch_requested, ANIM_REMOTE_ANIMATION};
#[cfg(target_os = "android")]
use binder::SpIBinder;

/// Original basic toBundle fields used by the in-process PendingIntent path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Snapshot {
    /// Absent differs from explicitly false.
    pub background_activity_launch_allowed: Option<bool>,
    /// The original explicitly emitted basic splash style.
    pub splash_screen_style: i32,
}

/// Home's ActivityOptions fields at the original toBundle/fromBundle boundary.
#[cfg(target_os = "android")]
pub struct ParsedHomeOptions {
    /// The selected display, or INVALID_DISPLAY when absent.
    pub launch_display_id: i32,
    /// The same WMS TaskDisplayArea token as an owned Binder reference.
    pub task_display_area: Option<SpIBinder>,
    /// The requested windowing mode, or undefined when absent.
    pub launch_windowing_mode: i32,
    /// The requested activity type, or undefined when absent.
    pub launch_activity_type: i32,
    /// The original splash style.
    pub splash_screen_style: i32,
}

struct ActivityOptions {
    #[cfg(target_os="android")]
    object_hash: std::sync::atomic::AtomicI32,
    // Original fields of admitted makeBasic/fromBundle: animation payload setters
    // are not selected, so their actual constructor values remain here.
    #[cfg(target_os="android")]
    package_name: Option<Arc<Vec<u16>>>,
    #[cfg(target_os="android")]
    animation_bounds: [i32;4],
    component: ComponentOptions,
    // Original ANIM_UNDEFINED. Home makeBasic does not emit KEY_ANIM_TYPE.
    animation_type: i32,
    splash_screen_style: i32,
    launch_windowing_mode: i32,
    launch_activity_type: i32,
    launch_display_id: i32,
    #[cfg(target_os = "android")]
    launch_task_display_area: Option<SpIBinder>,
    launched_from_bubble: bool,
    // Original mAvoidMoveToFront. The admitted makeBasic/fromBundle input has no
    // KEY_AVOID_MOVE_TO_FRONT; its absent-key constructor value is false.
    avoid_move_to_front: bool,
    dismiss_keyguard: bool,
    pending_intent_creator_background_activity_start_mode: i32,
    #[cfg(target_os = "android")]
    freeze_recent_tasks_reordering: bool,
    #[cfg(target_os = "android")]
    transient_launch: bool,
    #[cfg(target_os = "android")]
    disable_starting_window: bool,
    #[cfg(target_os = "android")]
    launch_cookie: Option<binder::SpIBinder>,
    #[cfg(target_os = "android")]
    launch_root_task: Option<binder::SpIBinder>,
    #[cfg(target_os = "android")]
    disallow_enter_picture_in_picture_while_launching: bool,
    #[cfg(target_os = "android")]
    remote_animation: Option<Arc<crate::native_remote_animation::RemoteAnimationAdapter>>,
    #[cfg(target_os = "android")]
    remote_transition: Option<Arc<crate::native_remote_transition::RemoteTransition>>,
}
/// Original makeBasic allocates an ActivityOptions, then returns it unchanged.
#[no_mangle]
pub extern "C" fn native_activity_options_new() -> *mut c_void {
    Box::into_raw(Box::new(default_fields())).cast()
}

/// # Safety
/// Adapter and transition loans are null or belong to their original Framework owners.
/// `output` is writable and adopts the new ActivityOptions on success.
#[cfg(target_os = "android")]
// API: M:android.app.ActivityOptions#makeRemoteAnimation(android.view.RemoteAnimationAdapter,android.window.RemoteTransition)
#[no_mangle]
pub unsafe extern "C" fn native_activity_options_make_remote_animation(
    adapter: *const native_application_abi::Reference,
    transition: *const native_application_abi::Reference, output: *mut *mut c_void) -> *mut c_void {
    let result = (|| {
        let adapter = crate::native_remote_animation::adapter_from_sdk_reference(adapter)?;
        let transition = crate::native_remote_transition::retain_remote_transition(transition)?;
        let mut options = default_fields();
        options.animation_type = ANIM_REMOTE_ANIMATION;
        options.remote_animation = adapter;
        options.remote_transition = transition;
        output.write(Box::into_raw(Box::new(options)).cast());
        Ok::<_, native_handler_runtime::CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// # Safety
/// The live ActivityOptions SDK borrow covers writing and `output` adopts the result.
#[cfg(target_os = "android")]
// API: M:android.app.ActivityOptions#toBundle()
#[no_mangle]
pub unsafe extern "C" fn native_activity_options_to_bundle(handle: *const c_void,
    output: *mut *const c_void) -> *mut c_void {
    let fields = &*handle.cast::<ActivityOptions>();
    match launch_options::LaunchOptionsFields::capture(fields).to_bundle() {
        Ok(bundle) => {
            output.write(crate::native_bundle_object::BundleReference::from_parcelled(bundle).into_owned_handle());
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}

fn default_fields() -> ActivityOptions {
    ActivityOptions {
        #[cfg(target_os="android")]
        object_hash: std::sync::atomic::AtomicI32::new(0),
        #[cfg(target_os="android")]
        package_name: None,
        #[cfg(target_os="android")]
        animation_bounds: [0;4],
        component: ComponentOptions::default(), animation_type: -1, splash_screen_style: -1,
        launch_windowing_mode: 0, launch_activity_type: 0, launch_display_id: -1,
        #[cfg(target_os = "android")]
        launch_task_display_area: None,
        launched_from_bubble: false,
        avoid_move_to_front: false,
        dismiss_keyguard: false,
        pending_intent_creator_background_activity_start_mode: 0,
        #[cfg(target_os = "android")]
        freeze_recent_tasks_reordering: false,
        #[cfg(target_os = "android")]
        transient_launch: false,
        #[cfg(target_os = "android")]
        disable_starting_window: false,
        #[cfg(target_os = "android")]
        launch_cookie: None,
        #[cfg(target_os = "android")]
        launch_root_task: None,
        #[cfg(target_os = "android")]
        disallow_enter_picture_in_picture_while_launching: false,
        #[cfg(target_os = "android")]
        remote_animation: None,
        #[cfg(target_os = "android")]
        remote_transition: None,
    }
}

/// The original ActivityOptions object constructed by Home's Bundle/fromBundle roundtrip.
/// H, Activity.mPendingOptions and TransitionState retain this same allocation; taking the
/// pending slot does not destroy it before Decor or a subsequent original receiver executes.
#[derive(Clone)]
pub struct ActivityOptionsReference(Arc<Mutex<ActivityOptions>>);

/// Creates the original new options allocation produced by Home's fromBundle.
#[cfg(target_os = "android")]
pub fn from_home_bundle_values(values: ParsedHomeOptions) -> ActivityOptionsReference {
    ActivityOptionsReference(Arc::new(Mutex::new(ActivityOptions {
        launch_display_id: values.launch_display_id,
        launch_task_display_area: values.task_display_area,
        launch_windowing_mode: values.launch_windowing_mode,
        launch_activity_type: values.launch_activity_type,
        splash_screen_style: values.splash_screen_style,
        ..default_fields()
    })))
}

/// Reads Home's original fields and retains the same stored Binder token.
#[cfg(target_os = "android")]
pub fn home_options_from_reference(options: &ActivityOptionsReference) -> ParsedHomeOptions {
    options.home_options()
}

impl ActivityOptionsReference {
    /// Original makeBasic, including the unmodified creator BAL default.
    pub fn make_basic() -> Self { Self(Arc::new(Mutex::new(default_fields()))) }

    /// RecentsAnimation supplies these two original ActivityOptions fields to its background start.
    pub fn make_recents_preload(launch_activity_type: i32) -> Self {
        let mut fields = default_fields();
        fields.launch_activity_type = launch_activity_type;
        fields.avoid_move_to_front = true;
        Self(Arc::new(Mutex::new(fields)))
    }

    /// Original setter stores the caller's integer unchanged; it does not validate or
    /// replace other modes with DENIED. The current Wallpaper caller supplies mode 2.
    pub fn set_pending_intent_creator_background_activity_start_mode(&self, mode: i32) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_intent_creator_background_activity_start_mode = mode;
    }

    /// Reads the original same-object creator mode retained by SafeActivityOptions.
    pub fn pending_intent_creator_background_activity_start_mode(&self) -> i32 {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_intent_creator_background_activity_start_mode
    }
    /// Original deprecated ComponentOptions BAL setter on this same object.
    pub fn set_pending_intent_background_activity_launch_allowed(&self, allowed: bool) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .component.set_bal(allowed);
    }

    /// Original makeBasic toBundle projection for the current PendingIntent fields.
    pub fn snapshot(&self) -> Snapshot {
        let fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Snapshot {
            background_activity_launch_allowed: fields.component.bal_allowed(),
            splash_screen_style: fields.splash_screen_style,
        }
    }

    /// Sets Home's requested windowing mode on the original makeBasic object.
    pub fn set_launch_windowing_mode(&self, mode: i32) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_windowing_mode = mode;
    }

    /// Sets Home's requested activity type on the same object.
    pub fn set_launch_activity_type(&self, kind: i32) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_activity_type = kind;
    }

    /// Sets the display selected by WMS for this same launch.
    pub fn set_launch_display_id(&self, display: i32) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).launch_display_id = display;
    }

    /// Retains the same WMS token before releasing the previous token outside the lock.
    #[cfg(target_os = "android")]
    pub fn set_launch_task_display_area(&self, token: &SpIBinder) {
        let old = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .launch_task_display_area.replace(token.clone());
        drop(old);
    }

    /// Original getAnimationType on this fromBundle object. No client/default snapshot
    /// substitutes the state: Home's actual absent animation key initialized this field.
    pub fn animation_type(&self) -> i32 {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).animation_type
    }

    /// Original getSplashScreenStyle reads this same fromBundle object's field.
    pub fn splash_screen_style(&self) -> i32 {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).splash_screen_style
    }

    /// Original getLaunchedFromBubble on this same options object.
    pub fn launched_from_bubble(&self) -> bool {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).launched_from_bubble
    }

    /// Original getAvoidMoveToFront on this same ActivityOptions allocation.
    pub fn avoid_move_to_front(&self) -> bool {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).avoid_move_to_front
    }

    /// Original getDismissKeyguard on this same ActivityOptions allocation.
    pub fn dismiss_keyguard(&self) -> bool {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dismiss_keyguard
    }

    /// Snapshots the five Home fields at the original evaluation point.
    #[cfg(target_os = "android")]
    pub fn home_options(&self) -> ParsedHomeOptions {
        let fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        ParsedHomeOptions {
            launch_windowing_mode: fields.launch_windowing_mode,
            launch_activity_type: fields.launch_activity_type,
            launch_display_id: fields.launch_display_id,
            task_display_area: fields.launch_task_display_area.clone(),
            splash_screen_style: fields.splash_screen_style,
        }
    }

    /// Identity of the same original fromBundle ActivityOptions allocation.
    pub fn same_instance(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }
}
/// # Safety
/// The caller holds the original live ActivityOptions exclusively.
// API: M:android.app.ActivityOptions#setSplashScreenStyle(int)
#[no_mangle]
pub unsafe extern "C" fn native_activity_options_set_splash_screen_style(handle: *mut c_void, style: i32) {
    (*handle.cast::<ActivityOptions>()).splash_screen_style = style;
}
/// Sets the original display ID for the SDK caller.
/// # Safety
/// `handle` owns a live ActivityOptions exclusively borrowed for this call.
#[no_mangle]
pub unsafe extern "C" fn native_activity_options_set_launch_display_id(
    handle: *mut c_void, display_id: i32) {
    (*handle.cast::<ActivityOptions>()).launch_display_id = display_id;
}
/// # Safety
/// The unique handle is released after all borrows end.
#[no_mangle]
pub unsafe extern "C" fn native_activity_options_release(handle: *mut c_void) {
    drop(Box::from_raw(handle.cast::<ActivityOptions>()));
}

#[cfg(target_os="android")]
impl ActivityOptionsReference {
    /// Original ActivityOptions.toString on this same allocation, not its SDK wrapper.
    pub fn to_string_original(&self)->Result<Vec<u16>,native_handler_runtime::CallbackFailure>{
        use std::fmt::Write;
        let (hash,package,animation,bounds,display)={
            let fields=self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let hash=native_core_oj::native_java_lang_object::identity_hash_code(&fields.object_hash);
            (hash,fields.package_name.clone(),fields.animation_type,fields.animation_bounds,fields.launch_display_id)
        };
        struct Text(Vec<u16>);
        impl std::fmt::Write for Text {fn write_str(&mut self,s:&str)->std::fmt::Result{
            self.0.extend(s.encode_utf16());Ok(())}}
        let length=package.as_ref().map_or(4,|s|s.len()).checked_add(512)
            .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
        let mut text=Text(Vec::new());text.0.try_reserve_exact(length)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        write!(&mut text,"ActivityOptions({hash}), mPackageName=").expect("pre-reserved numeric text");
        text.0.extend_from_slice(package.as_ref().map_or(&[110,117,108,108][..],|s|s.as_slice()));
        write!(&mut text,", mAnimationType={animation}, mStartX={}, mStartY={}, mWidth={}, mHeight={}, mLaunchDisplayId={display}",
            bounds[0],bounds[1],bounds[2],bounds[3]).expect("pre-reserved numeric text");
        Ok(text.0)
    }
}

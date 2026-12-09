// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/animation/ValueAnimator.java
// Copyright (C) 2010 The Android Open Source Project

//! ValueAnimator's shared state reached by pre-fork resource construction.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_value_animator;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_thread_package_manager;
#[cfg(not(native_framework_libcore))]
extern crate native_animation_handler;
#[cfg(not(native_framework_libcore))]
extern crate native_animation_utils_interpolator_client;
#[cfg(not(native_framework_libcore))]
extern crate native_handler_runtime_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_state_set;

use std::sync::Mutex;
#[allow(missing_docs)]
pub(crate) mod object_abi;
mod object_animator;
#[cfg(native_framework_libcore)]
pub(crate) use object_animator::{
    native_object_animator_add_first_listener,
};
#[cfg(target_os = "android")]
pub use object_animator::PlatformObjectAnimator;
#[allow(missing_docs)]
pub(crate) mod duration_abi;
mod duration_scale;
#[cfg(target_os = "android")]
mod value_animator;
#[cfg(target_os = "android")]
pub use value_animator::{AnimatorListener, AnimatorUpdateListener, ValueAnimator};
#[cfg(target_os = "android")]
mod value_sdk;
#[cfg(target_os = "android")]
pub mod animator_inflater;
#[cfg(target_os = "android")]
pub mod state_list_animator;
#[cfg(target_os = "android")]
mod animator_set;
#[cfg(native_framework_libcore)]
pub(crate) mod animator_set_abi;

use crate::native_animation_handler::native_animation_handler_animation_count;
/// ValueAnimator.getCurrentAnimationsCount delegates to the original shared TLS owner.
#[no_mangle]
pub extern "C" fn native_value_animator_current_animations_count() -> i32 {
    native_animation_handler_animation_count()
}

// Keep initialization in the original owner, shared by all consumers of the DSO.
static STATE: Mutex<Option<State>> = Mutex::new(None);

struct State {
    duration_scale: f32,
    // Read during original class initialization; consumed only by later frame tracing.
    #[allow(dead_code)]
    trace_fraction: bool,
}

#[cfg(target_os = "android")]
fn trace_fraction_enabled() -> bool {
    initialize(&mut STATE.lock().expect("ValueAnimator initialization lock")).trace_fraction
}

/// Reads the original process-wide duration scale without creating an animation handler.
#[no_mangle]
pub extern "C" fn native_value_animator_duration_scale() -> f32 { duration_scale() }

/// Same process-wide duration scale for internal Rust owners; does not create a Handler.
pub fn duration_scale() -> f32 {
    let mut state = STATE.lock().expect("ValueAnimator initialization lock");
    initialize(&mut state).duration_scale
}
/// Original ValueAnimator.areAnimatorsEnabled over the same shared class state.
pub fn are_animators_enabled() -> bool { duration_scale() != 0.0 }

fn initialize(state: &mut Option<State>) -> &mut State {
    state.get_or_insert_with(|| State {
            trace_fraction: rustutils::system_properties::read_bool(
                "persist.debug.animator.trace_fraction",
                false,
            )
            .expect("fixed ValueAnimator property name"),
            duration_scale: 1.0,
        })
}

/// Legacy standalone entry for the original animator-scale setter.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_value_animator_set_duration_scale(scale: f32) -> *mut std::ffi::c_void {
    set_duration_scale(scale).err().map_or(std::ptr::null_mut(),
        native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// Updates the original process-wide scale before notifying listeners on this caller.
pub fn set_duration_scale(scale: f32) -> Result<(), native_handler_runtime::CallbackFailure> {
    initialize(&mut STATE.lock().expect("ValueAnimator initialization lock")).duration_scale = scale;
    duration_scale::notify(scale)
}

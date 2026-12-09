// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/animation/AnimationUtils.java
// Copyright (C) 2007 The Android Open Source Project

//! Android 14 AnimationUtils' process-shared, thread-local animation clock.

#[cfg(not(native_framework_libcore))]
extern crate self as native_animation_utils;

use std::cell::RefCell;

#[derive(Default)]
struct AnimationState {
    animation_clock_locked: bool,
    current_vsync_time_millis: i64,
    last_reported_time_millis: i64,
}
thread_local! {
    static ANIMATION_STATE: RefCell<AnimationState> = RefCell::new(AnimationState::default());
}

/// Original non-reference-counted lock on the calling thread.
pub fn lock_animation_clock(vsync_millis: i64) {
    ANIMATION_STATE.with(|slot| {
        let mut state = slot.borrow_mut();
        state.animation_clock_locked = true;
        state.current_vsync_time_millis = vsync_millis;
    });
}

/// Any unlock releases the current thread's clock, even if another caller locked it first.
pub fn unlock_animation_clock() {
    ANIMATION_STATE.with(|slot| slot.borrow_mut().animation_clock_locked = false);
}

/// Original no-rewind rule while locked; unlocked calls update the last reported uptime.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_animation_utils_lock_animation_clock(vsync_millis: i64) {
    lock_animation_clock(vsync_millis);
}

#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_animation_utils_unlock_animation_clock() {
    unlock_animation_clock();
}

#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_animation_utils_current_animation_time_millis() -> i64 {
    current_animation_time_millis()
}

/// Same original TLS clock for platform Rust consumers, without an internal C hop.
pub fn current_animation_time_millis() -> i64 {
    ANIMATION_STATE.with(|slot| {
        let mut state = slot.borrow_mut();
        if state.animation_clock_locked {
            state.current_vsync_time_millis.max(state.last_reported_time_millis)
        } else {
            state.last_reported_time_millis = native_handler_runtime::uptime_millis() as i64;
            state.last_reported_time_millis
        }
    })
}

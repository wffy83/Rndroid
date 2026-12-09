// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/view/WindowManagerPolicyThread.java
// Copyright (C) 2010 The Android Open Source Project

//! One shared owner for WindowManagerPolicyThread.mThread/mLooper.

use native_handler_runtime::{current_thread_tid, MessageQueue};
use std::sync::{Mutex, MutexGuard};
use std::thread::Thread;

struct State {
    thread: Thread,
    tid: i32,
    looper: MessageQueue,
}

static POLICY_THREAD: Mutex<Option<State>> = Mutex::new(None);

fn state() -> MutexGuard<'static, Option<State>> {
    POLICY_THREAD.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Stores the current policy Thread and its existing Looper.
pub fn set_current(looper: MessageQueue) {
    *state() = Some(State {
        thread: std::thread::current(),
        tid: current_thread_tid(),
        looper,
    });
}

/// Stable Linux identity of the retained policy Thread after assignment.
pub fn get_thread_tid() -> Option<i32> {
    state().as_ref().map(|value| value.tid).filter(|tid| *tid >= 0)
}

/// Retains the original policy Looper after assignment.
pub fn get_looper() -> Option<MessageQueue> {
    state().as_ref().map(|value| value.looper.clone())
}

/// Compares the caller against the original retained policy Thread.
pub fn is_current_thread() -> bool {
    state().as_ref().is_some_and(|value| value.thread.id() == std::thread::current().id())
}

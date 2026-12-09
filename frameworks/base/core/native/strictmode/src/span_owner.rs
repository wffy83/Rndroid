// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/StrictMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! StrictMode's original per-thread critical spans, shared across loaded consumers.
//! Only explicit finish removes a span; dropping a Native reference is not an implicit finish.
#[cfg(native_framework_libcore)]
use crate::native_build_time;

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

const MAX_SPAN_TAGS: usize = 20;
const MAX_FREE_SPANS: usize = 5;

struct Node;
struct ActiveSpan {
    node: Arc<Node>,
    name: String,
}
#[derive(Default)]
struct ThreadSpanState {
    active: Vec<ActiveSpan>,
    free: Vec<Arc<Node>>,
}
struct Span {
    state: Arc<Mutex<ThreadSpanState>>,
    node: Arc<Node>,
}

thread_local! {
    static STATE: RefCell<Arc<Mutex<ThreadSpanState>>> =
        RefCell::new(Arc::new(Mutex::new(ThreadSpanState::default())));
}

fn enter(name: &str) -> Span {
    let state = STATE.with(|state| Arc::clone(&state.borrow()));
    let node = {
        let mut guard = state.lock().unwrap_or_else(|error| error.into_inner());
        let node = guard.free.pop().unwrap_or_else(|| Arc::new(Node));
        guard.active.insert(
            0,
            ActiveSpan {
                node: Arc::clone(&node),
                name: name.to_owned(),
            },
        );
        node
    };
    Span { state, node }
}

impl Span {
    fn finish(&self) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(index) = state
            .active
            .iter()
            .position(|item| Arc::ptr_eq(&item.node, &self.node))
        {
            let item = state.active.remove(index);
            if state.free.len() < MAX_FREE_SPANS {
                state.free.push(item.node);
            }
        }
    }
}

#[no_mangle]
unsafe extern "C" fn native_strictmode_span_enter(
    bytes: *const u8,
    length: usize,
    result: *mut *mut c_void,
    context: *mut c_void,
    error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize),
) -> bool {
    *result = std::ptr::null_mut();
    // The user-build no-op precedes null/empty-name validation in AOSP.
    match native_build_time::is_user() {
        Ok(true) => return true,
        Ok(false) => {}
        Err(cause) => {
            error(
                context,
                cause.code,
                cause.message.as_ptr(),
                cause.message.len(),
            );
            return false;
        }
    }
    if bytes.is_null() || length == 0 {
        let message = "name must be non-null and non-empty";
        error(context, 10, message.as_ptr(), message.len());
        return false;
    }
    let name = std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, length));
    *result = Box::into_raw(Box::new(enter(name))).cast();
    true
}

#[no_mangle]
unsafe extern "C" fn native_strictmode_span_finish(span: *const c_void) {
    if !span.is_null() {
        (*span.cast::<Span>()).finish();
    }
}

#[no_mangle]
unsafe extern "C" fn native_strictmode_span_release(span: *mut c_void) {
    if !span.is_null() {
        drop(Box::from_raw(span.cast::<Span>()));
    }
}

#[no_mangle]
unsafe extern "C" fn native_strictmode_span_tags(
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
) {
    let state = STATE.with(|state| Arc::clone(&state.borrow()));
    let tags: Vec<String> = {
        let state = state.lock().unwrap_or_else(|error| error.into_inner());
        state
            .active
            .iter()
            .take(MAX_SPAN_TAGS)
            .map(|item| item.name.clone())
            .collect()
    };
    // In particular, never call a consumer while holding the cross-thread finish lock.
    for tag in tags {
        receive(context, tag.as_ptr(), tag.len());
    }
}

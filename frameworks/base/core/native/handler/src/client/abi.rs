// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Internal C declarations matching include/native_handler/runtime.h; no Rust ABI imports.
use super::{c_void, MessageDispatchInfo};
pub(super) type Release = unsafe extern "C" fn(*mut c_void);
pub(super) type TypedDispatch = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
pub(super) type Start = unsafe extern "C" fn(*mut c_void, *const MessageDispatchInfo, *mut u64) -> *mut c_void;
pub(super) type Finish = unsafe extern "C" fn(*mut c_void, u64, *const MessageDispatchInfo) -> *mut c_void;
pub(super) type Failed = unsafe extern "C" fn(*mut c_void, u64, *const MessageDispatchInfo, *const c_void) -> *mut c_void;
pub(super) type Idle = unsafe extern "C" fn(*mut c_void, *mut bool) -> *mut c_void;
pub(super) type Fd = unsafe extern "C" fn(*mut c_void, i32, i32, *mut i32) -> *mut c_void;
#[repr(C)]
pub(super) struct SchedulingOptions {
    pub what: i32, pub flags: u32, pub object_token: u64, pub equality_key: u64, pub callback_token: u64,
}
extern "C" {
    pub(super) fn native_handler_runtime_uptime_millis() -> u64;
    pub(super) fn native_handler_runtime_elapsed_realtime_millis() -> u64;
    pub(super) fn native_handler_runtime_current_tid() -> i32;
    pub(super) fn native_handler_runtime_move_thread_to_system_cpuset(tid: i32) -> i32;
    pub(super) fn native_handler_runtime_move_thread_to_top_app_sched_group(tid: i32) -> i32;
    pub(super) fn native_handler_runtime_prepare(main: bool, name: *const u8, length: usize, output: *mut *mut c_void) -> i32;
    pub(super) fn native_handler_runtime_looper_release(looper: *mut c_void);
    pub(super) fn native_handler_runtime_looper_queue(looper: *const c_void) -> *const c_void;
    pub(super) fn native_handler_runtime_current_queue() -> *const c_void;
    pub(super) fn native_handler_runtime_new_current(output: *mut *const c_void) -> *mut c_void;
    pub(super) fn native_handler_runtime_main_handler() -> *const c_void;
    pub(super) fn native_handler_runtime_main_queue() -> *const c_void;
    pub(super) fn native_handler_runtime_has_main_looper() -> bool;
    pub(super) fn native_handler_runtime_is_current_main_thread() -> bool;
    pub(super) fn native_handler_runtime_queue_retain(queue: *const c_void);
    pub(super) fn native_handler_runtime_queue_release(queue: *const c_void);
    pub(super) fn native_handler_runtime_handler_retain(handler: *const c_void);
    pub(super) fn native_handler_runtime_handler_release(handler: *const c_void);
    pub(super) fn native_handler_runtime_executor_rejected(handler: *const c_void,
        class_name: *const u8, class_name_length: usize) -> *mut c_void;
    pub(super) fn native_handler_runtime_queue_handler(
    queue: *const c_void, asynchronous: bool, shared: bool,
) -> *const c_void;
    pub(super) fn native_handler_runtime_derive_handler(
    handler: *const c_void, asynchronous: bool, shared: bool,
    local: *const super::LocalDispatcherBinding,
) -> *const c_void;
    pub(super) fn native_handler_runtime_same_queue(a: *const c_void, b: *const c_void) -> bool;
    pub(super) fn native_handler_runtime_handler_queue(handler: *const c_void) -> *const c_void;
    pub(super) fn native_handler_runtime_same_looper(a: *const c_void, b: *const c_void) -> bool;
    pub(super) fn native_handler_runtime_same_handler(a: *const c_void, b: *const c_void) -> bool;
    pub(super) fn native_handler_runtime_queue_on_current_thread(queue: *const c_void) -> bool;
    pub(super) fn native_handler_sdk_looper_get_thread(queue: *const c_void) -> *const c_void;
    pub(super) fn native_handler_sdk_looper_to_string(queue: *const c_void,
        context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool) -> *mut c_void;
    pub(super) fn native_handler_runtime_handler_on_current_thread(handler: *const c_void) -> bool;
    pub(super) fn native_handler_runtime_queue_idle(queue: *const c_void) -> bool;
    pub(super) fn native_handler_runtime_queue_polling(queue: *const c_void) -> bool;
    pub(super) fn native_handler_runtime_queue_thread_name(queue: *const c_void,
        callback: unsafe extern "C" fn(*mut c_void, *const u8, usize), context: *mut c_void);
    pub(super) fn native_handler_runtime_queue_trace_configure(queue: *const c_void, trace_tag: u64);
    pub(super) fn native_handler_runtime_queue_slow_configure(
    queue: *const c_void, slow_dispatch_ms: u64, slow_delivery_ms: u64,
);
    pub(super) fn native_handler_runtime_barrier_post(
    queue: *const c_void, at_current_time: bool, when_ms: u64, token: *mut i32,
) -> i32;
    pub(super) fn native_handler_runtime_barrier_remove(queue: *const c_void, token: i32) -> i32;
    pub(super) fn native_handler_runtime_object_token() -> u64;
    pub(super) fn native_handler_runtime_callback_token() -> u64;
    pub(super) fn native_handler_runtime_enqueue(
    handler: *const c_void, options: *const SchedulingOptions, schedule: u32, when: u64,
    context: *mut c_void, dispatch: Option<TypedDispatch>, release: Option<Release>,
    error: *mut *mut c_void,
    source: *const native_application_abi::Reference,
) -> i32;
    pub(super) fn native_handler_runtime_poll_once(
    looper: *const c_void, maximum_wait_ms: i32, error: *mut *mut c_void,
) -> i32;
    pub(super) fn native_handler_runtime_run(looper: *const c_void, error: *mut *mut c_void) -> i32;
    pub(super) fn native_handler_runtime_quit(queue: *const c_void, safely: bool) -> i32;
    pub(super) fn native_handler_runtime_has_pending(handler: *const c_void) -> bool;
    pub(super) fn native_handler_runtime_has_messages(handler: *const c_void, what: i32, has_token: bool, token: u64) -> bool;
    pub(super) fn native_handler_runtime_has_equal_messages(handler: *const c_void, what: i32, has_key: bool, key: u64) -> bool;
    pub(super) fn native_handler_runtime_has_callback(handler: *const c_void, callback: u64, has_token: bool, token: u64) -> bool;
    pub(super) fn native_handler_runtime_remove_messages(handler: *const c_void, what: i32, count: *mut usize) -> i32;
    pub(super) fn native_handler_runtime_remove_messages_with_token(handler: *const c_void, what: i32, has_token: bool, token: u64, count: *mut usize) -> i32;
    pub(super) fn native_handler_runtime_remove_equal_messages(handler: *const c_void, what: i32, has_key: bool, key: u64, count: *mut usize) -> i32;
    pub(super) fn native_handler_runtime_remove_callbacks(handler: *const c_void, callback: u64, has_token: bool, token: u64, count: *mut usize) -> i32;
    pub(super) fn native_handler_runtime_remove_callbacks_and_messages(handler: *const c_void, has_token: bool, token: u64, count: *mut usize) -> i32;
    pub(super) fn native_handler_runtime_remove_callbacks_and_equal_messages(handler: *const c_void, has_key: bool, key: u64, count: *mut usize) -> i32;
    pub(super) fn native_handler_runtime_set_observer(
    context: *mut c_void, start: Option<Start>, finish: Option<Finish>, failed: Option<Failed>,
    release: Option<Release>,
) -> i32;
    pub(super) fn native_handler_runtime_clear_observer();
    pub(super) fn native_handler_runtime_add_idle(
    queue: *const c_void, context: *mut c_void, callback: Option<Idle>, release: Option<Release>,
    local: bool, token: *mut u64, source: *const native_application_abi::Reference,
) -> i32;
    pub(super) fn native_handler_runtime_remove_idle(queue: *const c_void, token: u64) -> bool;
    pub(super) fn native_handler_runtime_add_fd(
    queue: *const c_void, fd: i32, events: i32, context: *mut c_void,
    callback: Option<Fd>, release: Option<Release>,
) -> i32;
    pub(super) fn native_handler_runtime_remove_fd(queue: *const c_void, fd: i32) -> bool;
}

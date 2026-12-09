// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! SimpleTimeZone(raw, id), backed by shared ICU4C; freeze/ownership remain here.
use native_icu_time_zone_abi::{Operations, Query, Reference, Text};
use parking_lot::Mutex;
use std::{
    ffi::c_void,
    mem::ManuallyDrop,
    ptr,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Weak,
    },
};
extern "C" {
    fn native_icu_simple_fixed_engine_create(raw: i32, id: *const u16, length: i32) -> *mut c_void;
    fn native_icu_simple_fixed_engine_clone(zone: *const c_void) -> *mut c_void;
    fn native_icu_simple_fixed_engine_release(zone: *mut c_void);
    fn native_icu_simple_fixed_engine_id(
        zone: *const c_void,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, i32),
    );
    fn native_icu_simple_fixed_engine_offsets(
        zone: *const c_void,
        date: i64,
        local: bool,
        offsets: *mut i32,
    ) -> i32;
}
struct Engine(*mut c_void);
unsafe impl Send for Engine {}
impl Drop for Engine {
    fn drop(&mut self) {
        unsafe {
            native_icu_simple_fixed_engine_release(self.0);
        }
    }
}
struct Fixed {
    engine: Mutex<Engine>,
    frozen: AtomicBool,
}
static OPS: Operations = Operations {
    retain,
    release: native_icu_simple_fixed_release,
    is_frozen,
    freeze,
    clone_thawed,
    id,
    offsets,
};
#[no_mangle]
pub unsafe extern "C" fn native_icu_simple_fixed_create(
    raw: i32,
    id: *const u16,
    length: usize,
) -> *const c_void {
    if length > i32::MAX as usize {
        return ptr::null();
    }
    let engine = native_icu_simple_fixed_engine_create(raw, id, length as i32);
    if engine.is_null() {
        return ptr::null();
    }
    Arc::into_raw(Arc::new(Fixed {
        engine: Mutex::new(Engine(engine)),
        frozen: AtomicBool::new(false),
    }))
    .cast()
}
unsafe extern "C" fn retain(zone: *const c_void) {
    Arc::increment_strong_count(zone.cast::<Fixed>());
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_simple_fixed_release(zone: *const c_void) {
    drop(Arc::from_raw(zone.cast::<Fixed>()));
}
unsafe extern "C" fn is_frozen(zone: *const c_void) -> bool {
    (*zone.cast::<Fixed>()).frozen.load(Ordering::Acquire)
}
unsafe extern "C" fn freeze(zone: *const c_void) {
    (*zone.cast::<Fixed>())
        .frozen
        .store(true, Ordering::Release);
}
unsafe extern "C" fn clone_thawed(zone: *const c_void) -> *const c_void {
    let engine = native_icu_simple_fixed_engine_clone((*zone.cast::<Fixed>()).engine.lock().0);
    if engine.is_null() {
        return ptr::null();
    }
    Arc::into_raw(Arc::new(Fixed {
        engine: Mutex::new(Engine(engine)),
        frozen: AtomicBool::new(false),
    }))
    .cast()
}
unsafe extern "C" fn copy_id(context: *mut c_void, text: *const u16, length: i32) {
    *context.cast::<Vec<u16>>() = std::slice::from_raw_parts(text, length as usize).to_vec();
}
unsafe extern "C" fn id(zone: *const c_void, context: *mut c_void, receive: Text) {
    let mut name = Vec::<u16>::new();
    native_icu_simple_fixed_engine_id(
        (*zone.cast::<Fixed>()).engine.lock().0,
        (&mut name as *mut Vec<u16>).cast(),
        copy_id,
    );
    // No engine/field lock across caller callbacks.
    receive(context, name.as_ptr(), name.len());
}
unsafe extern "C" fn offsets(
    zone: *const c_void,
    date: i64,
    local: bool,
    values: *mut i32,
) -> Query {
    let code = native_icu_simple_fixed_engine_offsets(
        (*zone.cast::<Fixed>()).engine.lock().0,
        date,
        local,
        values,
    );
    Query {
        code: code.max(0),
        index: 0,
        length: 0,
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_simple_fixed_as_timezone(zone: *const c_void) -> Reference {
    Reference {
        object: zone,
        operations: &OPS,
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_simple_fixed_weak(zone: *const c_void) -> *mut c_void {
    let strong = ManuallyDrop::new(Arc::from_raw(zone.cast::<Fixed>()));
    Box::into_raw(Box::new(Arc::downgrade(&strong))).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_simple_fixed_weak_upgrade(
    weak: *const c_void,
) -> *const c_void {
    (*weak.cast::<Weak<Fixed>>())
        .upgrade()
        .map_or(ptr::null(), |s| Arc::into_raw(s).cast())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_simple_fixed_weak_release(weak: *mut c_void) {
    drop(Box::from_raw(weak.cast::<Weak<Fixed>>()));
}

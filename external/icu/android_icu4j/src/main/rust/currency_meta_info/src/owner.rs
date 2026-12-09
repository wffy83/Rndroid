// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! CurrencyMetaInfo's original singleton; concrete data remains in ICUCurrencyMetaInfo.
#![allow(missing_docs)]
use native_icu_binary_abi as binary;
use native_icu_currency_meta_data_abi as concrete;
use native_icu_currency_meta_info_abi::{Failure, Strings, View};
use parking_lot::ReentrantMutex;
use std::{
    cell::RefCell,
    ffi::c_void,
    mem::MaybeUninit,
    ptr,
    sync::atomic::{AtomicBool, AtomicPtr, Ordering},
};
struct State {
    loading: bool,
}
// The final singleton owns the concrete instance for the process lifetime.
// Its Bundle nodes are immutable references to the original shared resource owner.
static STATE: ReentrantMutex<RefCell<State>> =
    ReentrantMutex::new(RefCell::new(State { loading: false }));
static READY: AtomicBool = AtomicBool::new(false);
static INSTANCE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
struct Outcome {
    code: i32,
    has_data: bool,
    source: *const c_void,
    constructed: *mut c_void,
    query: *mut c_void,
    caught_data: *mut c_void,
}
impl Outcome {
    fn new() -> Self {
        Self {
            code: 0,
            has_data: false,
            source: ptr::null(),
            constructed: ptr::null_mut(),
            query: ptr::null_mut(),
            caught_data: ptr::null_mut(),
        }
    }
    unsafe fn instance(&mut self) -> Option<*const c_void> {
        // After publication getInstance reads the final field, not a per-query monitor.
        if READY.load(Ordering::Acquire) {
            return Some(INSTANCE.load(Ordering::Relaxed));
        }
        let monitor = STATE.lock();
        if READY.load(Ordering::Acquire) {
            return Some(INSTANCE.load(Ordering::Relaxed));
        }
        {
            let state = monitor.borrow();
            if state.loading {
                self.code = 2;
                return None;
            }
        }
        monitor.borrow_mut().loading = true;
        self.constructed = concrete::native_icu_currency_meta_data_create();
        let mut view = MaybeUninit::uninit();
        concrete::native_icu_currency_meta_data_view(self.constructed, view.as_mut_ptr());
        let view = view.assume_init();
        let instance = if view.code == 0 {
            concrete::native_icu_currency_meta_data_take(self.constructed)
        } else {
            // The reflective class carrier disappears, but its catch(Throwable)
            // still catches real resource construction exceptions. Query errors
            // after successful construction do NOT enter this catch.
            self.caught_data = concrete::native_icu_currency_meta_data_take_error(self.constructed);
            if !self.caught_data.is_null()
                && !binary::native_icu_binary_file_data_discard_caught_error(self.caught_data)
            {
                monitor.borrow_mut().loading = false;
                self.code = 3;
                self.source = self.caught_data;
                return None;
            }
            ptr::null()
        };
        INSTANCE.store(instance as *mut c_void, Ordering::Relaxed);
        monitor.borrow_mut().loading = false;
        READY.store(true, Ordering::Release);
        Some(instance)
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_region(
    region: *const u16,
    length: usize,
    tender: bool,
) -> *mut c_void {
    let mut out = Outcome::new();
    if let Some(instance) = out.instance() {
        out.has_data = !instance.is_null();
        if out.has_data {
            out.query =
                concrete::native_icu_currency_meta_data_region(instance, region, length, tender);
            let mut view = MaybeUninit::uninit();
            concrete::native_icu_currency_meta_data_view(out.query, view.as_mut_ptr());
            if view.assume_init().code != 0 {
                out.code = 1;
                out.source = out.query;
            }
        } // Original base CurrencyMetaInfo.currencies returns an immutable empty list.
    }
    Box::into_raw(Box::new(out)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_view(result: *const c_void, view: *mut View) {
    let out = &*result.cast::<Outcome>();
    *view = View {
        code: out.code,
        source: out.source,
        has_data: out.has_data,
    };
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_list(
    result: *const c_void,
    context: *mut c_void,
    receive: Strings,
) {
    let out = &*result.cast::<Outcome>();
    if !out.query.is_null() {
        concrete::native_icu_currency_meta_data_list(out.query, context, receive);
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_take_error(result: *mut c_void) -> *mut c_void {
    let out = &mut *result.cast::<Outcome>();
    if out.code == 3 {
        std::mem::replace(&mut out.caught_data, ptr::null_mut())
    } else if out.code == 1 {
        concrete::native_icu_currency_meta_data_take_error(out.query)
    } else {
        ptr::null_mut()
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    let out = &mut *result.cast::<Outcome>();
    for p in [out.constructed, out.query] {
        if !p.is_null() && concrete::native_icu_currency_meta_data_cleanup_next(p, failure) {
            return true;
        }
    }
    if !out.caught_data.is_null() && out.code != 3 {
        if binary::native_icu_binary_file_data_cleanup_next(out.caught_data, failure) {
            return true;
        }
        assert!(binary::native_icu_binary_file_data_release(out.caught_data));
        out.caught_data = ptr::null_mut();
    }
    false
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_drained(result: *const c_void) -> bool {
    let out = &*result.cast::<Outcome>();
    out.caught_data.is_null()
        && [out.constructed, out.query]
            .iter()
            .all(|p| p.is_null() || concrete::native_icu_currency_meta_data_drained(*p))
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_currency_meta_result_release(result: *mut c_void) -> bool {
    if !native_icu_currency_meta_drained(result) {
        return false;
    }
    let out = Box::from_raw(result.cast::<Outcome>());
    for p in [out.constructed, out.query] {
        if !p.is_null() {
            assert!(concrete::native_icu_currency_meta_data_result_release(p));
        }
    }
    true
}

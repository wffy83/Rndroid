// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original ICU TimeZone factory/default path, not ICU4C's global default.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_icu_time_zone_default_owner::{Owned, CLASS_MONITOR, DEFAULT_ZONE};
#[cfg(not(native_icu_date_core))]
use native_icu_olson_abi as olson;
#[cfg(not(native_icu_date_core))]
use native_icu_simple_time_zone_abi as simple;
use native_icu_time_zone_abi::{Failure, Operations, Query, Reference, Text, View};
#[cfg(not(native_icu_date_core))]
use native_icu_zone_meta_abi as meta;
use native_time_zone_abi as libcore;
use once_cell::sync::Lazy;
use std::{
    ffi::c_void,
    mem::MaybeUninit,
    ptr,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
fn null_zone() -> Reference {
    Reference {
        object: ptr::null(),
        operations: ptr::null(),
    }
}

// Original private ConstantZone, not a SimpleTimeZone alias or another owner.
struct ConstantZone {
    id: Arc<Vec<u16>>,
    frozen: AtomicBool,
    #[cfg(native_icu_date_core)]
    engine_id: Option<Arc<Vec<u16>>>,
    #[cfg(native_icu_date_core)]
    offset: i32,
}
static UNKNOWN: Lazy<Arc<ConstantZone>> = Lazy::new(|| {
    Arc::new(ConstantZone {
        id: Arc::new("Etc/Unknown".to_utf16_vec()),
        frozen: AtomicBool::new(true),
        #[cfg(native_icu_date_core)]
        engine_id: None,
        #[cfg(native_icu_date_core)]
        offset: 0,
    })
});
static CONSTANT_OPS: Operations = Operations {
    retain: constant_retain,
    release: constant_release,
    is_frozen: constant_is_frozen,
    freeze: constant_freeze,
    clone_thawed: constant_clone,
    id: constant_id,
    offsets: constant_offsets,
};
unsafe extern "C" fn constant_retain(z: *const c_void) {
    Arc::increment_strong_count(z.cast::<ConstantZone>());
}
unsafe extern "C" fn constant_release(z: *const c_void) {
    drop(Arc::from_raw(z.cast::<ConstantZone>()));
}
unsafe extern "C" fn constant_is_frozen(z: *const c_void) -> bool {
    (*z.cast::<ConstantZone>()).frozen.load(Ordering::Acquire)
}
unsafe extern "C" fn constant_freeze(z: *const c_void) {
    (*z.cast::<ConstantZone>())
        .frozen
        .store(true, Ordering::Release);
}
unsafe extern "C" fn constant_clone(z: *const c_void) -> *const c_void {
    Arc::into_raw(Arc::new(ConstantZone {
        id: (*z.cast::<ConstantZone>()).id.clone(),
        frozen: AtomicBool::new(false),
        #[cfg(native_icu_date_core)]
        engine_id: (*z.cast::<ConstantZone>()).engine_id.clone(),
        #[cfg(native_icu_date_core)]
        offset: (*z.cast::<ConstantZone>()).offset,
    }))
    .cast()
}
unsafe extern "C" fn constant_id(z: *const c_void, context: *mut c_void, receive: Text) {
    let id = &(*z.cast::<ConstantZone>()).id;
    receive(context, id.as_ptr(), id.len());
}
unsafe extern "C" fn constant_offsets(z: *const c_void, date: i64, local: bool, out: *mut i32) -> Query {
    #[cfg(not(native_icu_date_core))]
    let _ = (z, date, local);
    #[cfg(native_icu_date_core)]
    if let Some(id) = &(*z.cast::<ConstantZone>()).engine_id {
        let mut status = 0;
        let calendar = ucal_open_72(id.as_ptr(), id.len() as i32, b"en\0".as_ptr().cast(), 1, &mut status);
        if status > 0 { if !calendar.is_null() { ucal_close_72(calendar); }
            return Query { code: status, index: 0, length: 0 }; }
        if calendar.is_null() { return Query { code: 7, index: 0, length: 0 }; }
        ucal_setMillis_72(calendar, date as f64, &mut status);
        if local {
            // OlsonTimeZone's default non-existing/duplicated local-time options.
            ucal_getTimeZoneOffsetFromLocal_72(calendar, 4, 12, out, out.add(1), &mut status);
        } else {
            *out = ucal_get_72(calendar, 15, &mut status);
            *out.add(1) = ucal_get_72(calendar, 16, &mut status);
        }
        ucal_close_72(calendar);
        return Query { code: if status > 0 { status } else { 0 }, index: 0, length: 0 };
    }
    #[cfg(native_icu_date_core)]
    { *out = (*z.cast::<ConstantZone>()).offset; }
    #[cfg(not(native_icu_date_core))]
    { *out = 0; }
    *out.add(1) = 0;
    Query::default()
}
struct ResultValue {
    zone: Option<Owned>,
    code: i32,
    detail: i32,
    source: *const c_void,
    libcore: *mut c_void,
    #[cfg(not(native_icu_date_core))]
    system: *mut c_void,
    #[cfg(not(native_icu_date_core))]
    custom: *mut c_void,
    #[cfg(native_icu_date_core)]
    failure: MaybeUninit<native_block_guard_abi::Failure>,
    #[cfg(native_icu_date_core)]
    has_failure: bool,
    #[cfg(native_icu_date_core)]
    transferred: bool,
}
impl ResultValue {
    fn new() -> Self {
        Self {
            zone: None,
            code: 0,
            detail: 0,
            source: ptr::null(),
            libcore: ptr::null_mut(),
            #[cfg(not(native_icu_date_core))]
            system: ptr::null_mut(),
            #[cfg(not(native_icu_date_core))]
            custom: ptr::null_mut(),
            #[cfg(native_icu_date_core)]
            failure: MaybeUninit::uninit(),
            #[cfg(native_icu_date_core)]
            has_failure: false,
            #[cfg(native_icu_date_core)]
            transferred: false,
        }
    }
    unsafe fn factory(&mut self, id: *const u16, length: usize) {
        #[cfg(native_icu_date_core)]
        {
            if id.is_null() { self.fail(native_throwable_reference_sdk::null_pointer()
                .map_or_else(|e| e.into_original(), |e| e.into_original())); return; }
            let id = std::slice::from_raw_parts(id, length);
            // ICU4C's canonicalizer uses its unrelated process-default NumberFormat
            // for custom GMT IDs. First preserve ZoneMeta's system-ID lookup; on a
            // genuine miss use the original FORMAT factory below instead.
            let custom_prefix = id.len() > 3 && id[..3].iter().zip([71, 77, 84])
                .all(|(unit, upper)| *unit == upper || *unit == upper + 32);
            if custom_prefix {
                let mut status = 0;
                let names = ucal_openTimeZones_72(&mut status);
                let mut found = false;
                if status <= 0 && !names.is_null() {
                    loop {
                        let mut count = 0;
                        let name = uenum_unext_72(names, &mut count, &mut status);
                        if name.is_null() || status > 0 { break; }
                        if std::slice::from_raw_parts(name, count as usize) == id { found = true; break; }
                    }
                }
                if !names.is_null() { uenum_close_72(names); }
                if status > 0 { self.icu_failure(2, status); return; }
                if names.is_null() { self.fail(native_throwable_reference_sdk::out_of_memory()
                    .map_or_else(|e| e.into_original(), |e| e.into_original())); return; }
                if !found {
                    self.custom_factory(id);
                    if self.code == 0 && self.zone.is_none() { self.unknown(); }
                    return;
                }
            }
            let mut canonical = Vec::<u16>::new();
            let capacity = id.len().saturating_add(1).max(32);
            if canonical.try_reserve(capacity).is_err() {
                self.fail(native_throwable_reference_sdk::out_of_memory()
                    .map_or_else(|e| e.into_original(), |e| e.into_original())); return;
            }
            canonical.resize(capacity, 0);
            let mut system = 0;
            let length = loop {
                let mut status = 0;
                // This entry rejects null/zero-capacity preflight. extract() returns
                // the required size on overflow of an actual positive-capacity buffer.
                let length = ucal_getCanonicalTimeZoneID_72(id.as_ptr(), id.len() as i32,
                    canonical.as_mut_ptr(), canonical.len() as i32, &mut system, &mut status);
                if status == 15 {
                    let capacity = length as usize + 1;
                    if canonical.try_reserve(capacity - canonical.len()).is_err() {
                        self.fail(native_throwable_reference_sdk::out_of_memory()
                            .map_or_else(|e| e.into_original(), |e| e.into_original())); return;
                    }
                    canonical.resize(capacity, 0);
                    continue;
                }
                if status > 0 {
                    if status == 1 { self.unknown(); } else { self.icu_failure(2, status); }
                    return;
                }
                break length;
            };
            canonical.truncate(length as usize);
            let display = if system != 0 { id.to_vec() } else { canonical.clone() };
            self.zone = Some(Owned(Reference {
                object: Arc::into_raw(Arc::new(ConstantZone { id: Arc::new(display),
                    frozen: AtomicBool::new(true), engine_id: Some(Arc::new(canonical)), offset: 0 })).cast(),
                operations: &CONSTANT_OPS,
            }));
        }
        #[cfg(not(native_icu_date_core))]
        {
        if id.is_null() {
            self.code = 5;
            return;
        }
        self.system = meta::native_icu_zone_meta_system(id, length);
        let mut v = MaybeUninit::uninit();
        meta::native_icu_zone_meta_view(self.system, v.as_mut_ptr());
        let v = v.assume_init();
        if v.code != 0 {
            self.code = 2;
            self.detail = v.code;
            self.source = self.system;
            return;
        }
        if !v.zone.is_null() {
            let zone = meta::native_icu_zone_meta_take(self.system);
            self.zone = Some(Owned(olson::native_icu_olson_as_timezone(zone)));
            return;
        }
        self.custom = meta::native_icu_zone_meta_custom_zone(id, length);
        let mut v = MaybeUninit::uninit();
        meta::native_icu_zone_meta_custom_view(self.custom, v.as_mut_ptr());
        let v = v.assume_init();
        if v.code != 0 {
            self.code = 3;
            self.detail = v.code;
            self.source = self.custom;
            return;
        }
        self.zone = Some(if v.zone.is_null() {
            Owned(Reference {
                object: Arc::into_raw(UNKNOWN.clone()).cast(),
                operations: &CONSTANT_OPS,
            })
        } else {
            Owned(simple::native_icu_simple_fixed_as_timezone(
                meta::native_icu_zone_meta_custom_take_zone(self.custom),
            ))
        });
        }
    }
    unsafe fn thaw(&mut self) {
        if let Some(frozen) = self.zone.take() {
            let object = ((*frozen.0.operations).clone_thawed)(frozen.0.object);
            if object.is_null() {
                self.code = 4;
            } else {
                self.zone = Some(Owned(Reference {
                    object,
                    operations: frozen.0.operations,
                }));
            }
        }
    }
    unsafe fn drained(&self) -> bool {
        #[cfg(native_icu_date_core)]
        { true }
        #[cfg(not(native_icu_date_core))]
        {
        (self.system.is_null() || meta::native_icu_zone_meta_result_drained(self.system))
            && (self.custom.is_null() || meta::native_icu_zone_meta_custom_drained(self.custom))
        }
    }
    #[cfg(native_icu_date_core)]
    fn fail(&mut self, error: native_block_guard_abi::Failure) {
        self.code = 100; self.failure.write(error); self.has_failure = true;
    }
    #[cfg(native_icu_date_core)]
    fn icu_failure(&mut self, code: i32, status: i32) {
        if status == 7 { self.fail(native_throwable_reference_sdk::out_of_memory()
            .map_or_else(|e| e.into_original(), |e| e.into_original())); }
        else { self.code = code; self.detail = status; }
    }
    #[cfg(native_icu_date_core)]
    fn unknown(&mut self) {
        self.zone = Some(Owned(Reference { object: Arc::into_raw(UNKNOWN.clone()).cast(),
            operations: &CONSTANT_OPS }));
    }
    #[cfg(native_icu_date_core)]
    unsafe fn custom_factory(&mut self, id: &[u16]) {
        use native_icu_number_format_abi as format;
        let sign: i32 = match id[3] { 45 => -1, 43 => 1, _ => return };
        struct FormatResult(*mut c_void);
        impl Drop for FormatResult { fn drop(&mut self) { unsafe {
            format::native_icu_number_format_instance_release(self.0);
        } } }
        let result = FormatResult(format::native_icu_number_format_get(ptr::null(), 0));
        let mut view = MaybeUninit::uninit();
        format::native_icu_number_format_instance_view(result.0, view.as_mut_ptr());
        let view = view.assume_init();
        if view.code != 0 {
            if view.code == 100 {
                let original = format::native_icu_number_format_instance_take_data_error(result.0)
                    .cast::<native_block_guard_abi::Failure>();
                if !original.is_null() { self.fail(ptr::read(original)); return; }
            }
            self.code = 3; self.detail = view.detail; return;
        }
        let status = format::native_icu_number_format_set_integer_only(view.object, true);
        if status > 0 { self.icu_failure(3, status); return; }
        let parse = |index| format::native_icu_number_format_parse_int_value(
            view.object, id.as_ptr(), id.len(), index, -1);
        let first = parse(4);
        if first.code != 0 { self.icu_failure(3, first.detail); return; }
        if !first.found || first.index == 4 { return; }
        let mut hour = first.value; let mut minute = 0; let mut second = 0;
        let mut index = first.index as usize;
        if index < id.len() {
            if index - 4 > 2 || id[index] != 58 { return; }
            let start = index + 1;
            let parsed = parse(start as i32);
            if parsed.code != 0 { self.icu_failure(3, parsed.detail); return; }
            if !parsed.found || parsed.index as usize - start != 2 { return; }
            minute = parsed.value; index = parsed.index as usize;
            if index < id.len() {
                if id[index] != 58 { return; }
                let start = index + 1;
                let parsed = parse(start as i32);
                if parsed.code != 0 { self.icu_failure(3, parsed.detail); return; }
                if !parsed.found || parsed.index as usize != id.len()
                    || parsed.index as usize - start != 2 { return; }
                second = parsed.value;
            }
        } else {
            match index - 4 {
                1 | 2 => (),
                3 | 4 => { minute = hour % 100; hour /= 100; },
                5 | 6 => { second = hour % 100; minute = (hour / 100) % 100; hour /= 10000; },
                _ => return,
            }
        }
        if hour > 23 || minute > 59 || second > 59 { return; }
        let mut normalized = Vec::new();
        // Three signed i32 decimal fields, their padding and original punctuation.
        if normalized.try_reserve(42).is_err() {
            self.fail(native_throwable_reference_sdk::out_of_memory()
                .map_or_else(|e| e.into_original(), |e| e.into_original())); return;
        }
        normalized.extend([71, 77, 84]);
        if hour != 0 || minute != 0 {
            normalized.push(if sign < 0 { 45 } else { 43 });
            fn append(out: &mut Vec<u16>, value: i32) {
                if value < 10 { out.push(48); }
                let mut digits = [0u16; 10]; let mut count = 0;
                let mut absolute = i64::from(value).abs();
                loop { digits[count] = 48 + (absolute % 10) as u16; count += 1;
                    absolute /= 10; if absolute == 0 { break; } }
                if value < 0 { out.push(45); }
                out.extend(digits[..count].iter().rev().copied());
            }
            append(&mut normalized, hour); normalized.push(58); append(&mut normalized, minute);
            if second != 0 { normalized.push(58); append(&mut normalized, second); }
        }
        let offset = sign.wrapping_mul(hour.wrapping_mul(60).wrapping_add(minute)
            .wrapping_mul(60).wrapping_add(second).wrapping_mul(1000));
        self.zone = Some(Owned(Reference { object: Arc::into_raw(Arc::new(ConstantZone {
            id: Arc::new(normalized), frozen: AtomicBool::new(true), engine_id: None, offset })).cast(),
            operations: &CONSTANT_OPS }));
    }
}
#[cfg(native_icu_date_core)]
extern "C" {
    fn ucal_openTimeZones_72(status: *mut i32) -> *mut c_void;
    fn uenum_unext_72(names: *mut c_void, length: *mut i32, status: *mut i32) -> *const u16;
    fn uenum_close_72(names: *mut c_void);
    fn ucal_getCanonicalTimeZoneID_72(id: *const u16, length: i32, result: *mut u16,
        capacity: i32, system: *mut i8, status: *mut i32) -> i32;
    fn ucal_open_72(zone: *const u16, length: i32, locale: *const std::os::raw::c_char,
        kind: i32, status: *mut i32) -> *mut c_void;
    fn ucal_close_72(calendar: *mut c_void);
    fn ucal_setMillis_72(calendar: *mut c_void, millis: f64, status: *mut i32);
    fn ucal_get_72(calendar: *const c_void, field: i32, status: *mut i32) -> i32;
    fn ucal_getTimeZoneOffsetFromLocal_72(calendar: *const c_void, nonexisting: i32,
        duplicate: i32, raw: *mut i32, dst: *mut i32, status: *mut i32);
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_timezone_get(
    id: *const u16,
    length: usize,
    frozen: bool,
) -> *mut c_void {
    let mut r = ResultValue::new();
    r.factory(id, length);
    if !frozen {
        r.thaw();
    }
    Box::into_raw(Box::new(r)).cast()
}
struct LibcoreMonitor(*mut c_void);
/// # Safety
/// Name is borrowed from a successful original ULocale conversion throughout this call.
#[no_mangle]
pub unsafe extern "C" fn native_icu_timezone_for_ulocale(name: *const u16, length: usize) -> *mut c_void {
    unsafe extern "C" fn receive(c: *mut c_void, p: *const u16, n: usize) {
        let (text, allocated) = &mut *c.cast::<(Vec<u16>, bool)>();
        *allocated = text.try_reserve(n).is_ok();
        if *allocated { text.extend_from_slice(std::slice::from_raw_parts(p, n)); }
    }
    let mut keyword = (Vec::<u16>::new(), true);
    let key = [116, 105, 109, 101, 122, 111, 110, 101]; // timezone
    let present = native_icu_ulocale_abi::native_icu_ulocale_keyword_value(name, length,
        key.as_ptr(), key.len(), (&mut keyword as *mut (Vec<u16>, bool)).cast(), receive);
    if !keyword.1 {
        let mut r = ResultValue::new();
        #[cfg(native_icu_date_core)]
        r.fail(native_throwable_reference_sdk::out_of_memory()
            .map_or_else(|e| e.into_original(), |e| e.into_original()));
        #[cfg(not(native_icu_date_core))]
        { r.code = 4; }
        return Box::into_raw(Box::new(r)).cast();
    }
    if present { native_icu_timezone_get(keyword.0.as_ptr(), keyword.0.len(), false) }
    else { native_icu_timezone_default() }
}
impl Drop for LibcoreMonitor {
    fn drop(&mut self) {
        unsafe {
            libcore::native_time_zone_monitor_exit(self.0);
        }
    }
}
unsafe fn cached() -> Option<Owned> {
    let zone = super::native_icu_timezone_default_cached();
    if zone.object.is_null() {
        None
    } else {
        Some(Owned(zone))
    }
}
unsafe extern "C" fn copy_libcore_id(context: *mut c_void, bytes: *const u8, length: usize) {
    // libcore's reached system/fixed IDs are UTF-8; convert to the ICU UTF-16 boundary.
    *context.cast::<Vec<u16>>() =
        String::from_utf8_lossy(std::slice::from_raw_parts(bytes, length))
            .to_utf16_vec();
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_timezone_default() -> *mut c_void {
    let mut r = ResultValue::new();
    r.zone = cached();
    if r.zone.is_none() {
        let _libcore = LibcoreMonitor(libcore::native_time_zone_monitor_enter());
        let _icu = CLASS_MONITOR.lock();
        r.zone = cached();
        if r.zone.is_none() {
            r.libcore = libcore::native_time_zone_default();
            let mut v = MaybeUninit::uninit();
            libcore::native_time_zone_default_view(r.libcore, v.as_mut_ptr());
            let v = v.assume_init();
            if v.code != 0 {
                r.code = 1;
                r.detail = v.code;
                r.source = r.libcore;
                #[cfg(native_icu_date_core)]
                {
                    let original = if v.code == 2 { v.supplier }
                        else if v.code == 3 && !v.file.is_null() { (*v.file).policy }
                        else { ptr::null() };
                    if let Some(original) = original.as_ref() {
                        // Transfer the original owning TimeZone outcome, not its borrowed
                        // supplier/policy payload. Its existing release protects the original
                        // Throwable context and destroys that same cause once.
                        let failure = native_block_guard_abi::Failure { payload: r.libcore,
                            destroy: Some(libcore::native_time_zone_default_release), describe: None,
                            runtime_exception: original.runtime_exception, readout: original.readout };
                        r.libcore = ptr::null_mut();
                        r.fail(failure);
                    } else if v.code == 4 {
                        r.fail(native_throwable_reference_sdk::out_of_memory()
                            .map_or_else(|e| e.into_original(), |e| e.into_original()));
                    }
                }
            } else {
                let mut id = Vec::<u16>::new();
                libcore::native_time_zone_id(
                    v.zone,
                    (&mut id as *mut Vec<u16>).cast(),
                    copy_libcore_id,
                );
                r.factory(id.as_ptr(), id.len());
                if let Some(zone) = &r.zone {
                    ((*zone.0.operations).retain)(zone.0.object);
                    let old = DEFAULT_ZONE.lock().replace(Owned(zone.0));
                    drop(old);
                }
            }
        }
    }
    // Both original class monitors are released before the defensive clone.
    r.thaw();
    Box::into_raw(Box::new(r)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_timezone_result_view(result: *const c_void, out: *mut View) {
    let r = &*result.cast::<ResultValue>();
    *out = View {
        code: r.code,
        detail: r.detail,
        source: {
            #[cfg(native_icu_date_core)]
            { if r.has_failure && !r.transferred { r.failure.as_ptr().cast() }
                else if r.has_failure { ptr::null() } else { r.source } }
            #[cfg(not(native_icu_date_core))]
            { r.source }
        },
        zone: r.zone.as_ref().map_or(null_zone(), |z| z.0),
    };
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_timezone_result_take(result: *mut c_void) -> Reference {
    let r = &mut *result.cast::<ResultValue>();
    match r.zone.take() {
        Some(zone) => {
            let value = zone.0;
            std::mem::forget(zone);
            value
        }
        None => null_zone(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_timezone_result_take_libcore_failure(
    result: *mut c_void,
) -> *const c_void {
    let r = &mut *result.cast::<ResultValue>();
    if r.libcore.is_null() {
        ptr::null()
    } else {
        libcore::native_time_zone_default_take_zone_failure(r.libcore)
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_timezone_result_take_data_error(
    result: *mut c_void,
) -> *mut c_void {
    #[cfg(native_icu_date_core)]
    {
        let result = &mut *result.cast::<ResultValue>();
        if !result.has_failure || result.transferred { return ptr::null_mut(); }
        result.transferred = true;
        result.failure.as_mut_ptr().cast()
    }
    #[cfg(not(native_icu_date_core))]
    {
    let r = &mut *result.cast::<ResultValue>();
    if !r.system.is_null() {
        let p = meta::native_icu_zone_meta_take_data_error(r.system);
        if !p.is_null() {
            return p;
        }
    }
    if !r.custom.is_null() {
        return meta::native_icu_zone_meta_custom_take_data_error(r.custom);
    }
    ptr::null_mut()
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_timezone_result_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    #[cfg(native_icu_date_core)]
    { let _ = (result, failure); false }
    #[cfg(not(native_icu_date_core))]
    {
    let r = &mut *result.cast::<ResultValue>();
    (!r.system.is_null() && meta::native_icu_zone_meta_cleanup_next(r.system, failure))
        || (!r.custom.is_null()
            && meta::native_icu_zone_meta_custom_cleanup_next(r.custom, failure))
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_timezone_result_release(result: *mut c_void) -> bool {
    let r = &*result.cast::<ResultValue>();
    if !r.drained() {
        return false;
    }
    #[cfg(not(native_icu_date_core))]
    if !r.system.is_null() {
        assert!(meta::native_icu_zone_meta_result_release(r.system));
    }
    #[cfg(not(native_icu_date_core))]
    if !r.custom.is_null() {
        assert!(meta::native_icu_zone_meta_custom_release(r.custom));
    }
    if !r.libcore.is_null() {
        libcore::native_time_zone_default_release(r.libcore);
    }
    #[cfg(native_icu_date_core)]
    if r.has_failure && !r.transferred {
        let original = r.failure.assume_init_read();
        if let Some(destroy) = original.destroy { destroy(original.payload); }
    }
    drop(Box::from_raw(result.cast::<ResultValue>()));
    true
}

/// Same original factory outcome retained by a platform Rust caller. It owns any
/// original libcore/policy failure until it is transferred or this outcome drops.
#[cfg(native_icu_date_core)]
pub struct LookupError { result: *mut c_void, pub code: i32, pub detail: i32 }
#[cfg(native_icu_date_core)]
unsafe impl Send for LookupError {}
#[cfg(native_icu_date_core)]
unsafe impl Sync for LookupError {}
#[cfg(native_icu_date_core)]
impl LookupError {
    /// A concrete ICU algorithm status, without an invented Android error class.
    pub fn status(code:i32)->Self { Self { result:ptr::null_mut(),code,detail:0 } }
    /// Transfers the factory's original producer-issued failure, without recapture.
    pub fn take_original(&mut self) -> Option<native_block_guard_abi::Failure> {
        if self.result.is_null() { return None; }
        let value = unsafe { native_icu_timezone_result_take_data_error(self.result) };
        if value.is_null() { None } else { Some(unsafe { ptr::read(value.cast()) }) }
    }
    /// Transfers the original ZoneInfoDb initialization failure, if that was the cause.
    pub fn take_zone_info_failure(&mut self) -> *const c_void {
        if self.result.is_null() { ptr::null() }
        else { unsafe { native_icu_timezone_result_take_libcore_failure(self.result) } }
    }
}
#[cfg(native_icu_date_core)]
impl std::fmt::Display for LookupError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "ICU TimeZone lookup {}/{}", self.code, self.detail)
    }
}
#[cfg(native_icu_date_core)]
impl std::fmt::Debug for LookupError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Display::fmt(self, out) }
}
#[cfg(native_icu_date_core)]
impl std::error::Error for LookupError {}
#[cfg(native_icu_date_core)]
impl Drop for LookupError {
    fn drop(&mut self) { if !self.result.is_null() { unsafe { native_icu_timezone_result_release(self.result); } } }
}

/// Immutable query lease issued by the same ICU TimeZone factory/default owner.
/// - zone / original concrete owned reference / ID and offsets / final lease drop.
/// This view exposes no mutation; the default's defensive clone cannot escape to a mutator.
#[cfg(native_icu_date_core)]
pub struct QueryTimeZone { zone: Owned }
#[cfg(native_icu_date_core)]
unsafe impl Send for QueryTimeZone {}
#[cfg(native_icu_date_core)]
unsafe impl Sync for QueryTimeZone {}
#[cfg(native_icu_date_core)]
impl QueryTimeZone {
    unsafe fn acquire(result: *mut c_void) -> Result<Self, LookupError> {
        let mut view = MaybeUninit::uninit();
        native_icu_timezone_result_view(result, view.as_mut_ptr());
        let view = view.assume_init();
        if view.code != 0 { return Err(LookupError { result, code: view.code, detail: view.detail }); }
        let zone = Owned(native_icu_timezone_result_take(result));
        native_icu_timezone_result_release(result);
        Ok(Self { zone })
    }
    /// Original getFrozenTimeZone, with no replacement database/default state.
    pub fn frozen(id: &[u16]) -> Result<Self, LookupError> {
        unsafe { Self::acquire(native_icu_timezone_get(id.as_ptr(), id.len(), true)) }
    }
    /// Original ICU getDefault, including its separate cache and libcore-default miss path.
    pub fn default_value() -> Result<Self, LookupError> {
        unsafe { Self::acquire(native_icu_timezone_default()) }
    }
    /// Original concrete ID, retaining aliases instead of canonicalizing the returned spelling.
    pub fn id(&self) -> Vec<u16> {
        // API: M:android.icu.util.TimeZone#getID()
        unsafe extern "C" fn copy(out: *mut c_void, value: *const u16, length: usize) {
            (*out.cast::<Vec<u16>>()).extend_from_slice(std::slice::from_raw_parts(value, length));
        }
        let mut id = Vec::new();
        unsafe { ((*self.zone.0.operations).id)(self.zone.0.object, (&mut id as *mut Vec<u16>).cast(), copy); }
        id
    }
    /// Original getOffset(when,false,offsets); DST is the actual daylight offset.
    pub fn offsets(&self, millis: i64) -> Result<[i32; 2], LookupError> {
        let mut offsets = [0; 2];
        let query = unsafe { ((*self.zone.0.operations).offsets)(self.zone.0.object, millis, false, offsets.as_mut_ptr()) };
        if query.code == 0 { Ok(offsets) }
        else { Err(LookupError { result: ptr::null_mut(), code: query.code, detail: query.index }) }
    }
}

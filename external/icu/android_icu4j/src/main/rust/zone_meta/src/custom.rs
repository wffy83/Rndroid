// Copyright (C) 2007-2016 IBM; 2016 and later Unicode, Inc.
// License & terms of use: http://www.unicode.org/copyright.html
//! ZoneMeta.parseCustomID: Android locale-aware NumberFormat consumer.
use native_icu_number_format_abi as nf;
use native_icu_simple_time_zone_abi as simple;
use native_icu_zone_meta_abi::{CustomView, Failure};
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::{collections::HashMap, ffi::c_void, mem::MaybeUninit, ptr};
struct WeakZone(*mut c_void);
unsafe impl Send for WeakZone {}
impl Drop for WeakZone {
    fn drop(&mut self) {
        unsafe { simple::native_icu_simple_fixed_weak_release(self.0) }
    }
}
static CUSTOM_ZONES: Lazy<Mutex<HashMap<i32, WeakZone>>> = Lazy::new(|| Mutex::new(HashMap::new()));

fn normalized([sign, hour, minute, second]: [i32; 4]) -> Vec<u16> {
    let mut name = String::from("GMT");
    // Original formatCustomID ignores seconds when hour and minute are both 0.
    if hour != 0 || minute != 0 {
        name.push(if sign < 0 { '-' } else { '+' });
        if hour < 10 {
            name.push('0');
        }
        name.push_str(&hour.to_string());
        name.push(':');
        if minute < 10 {
            name.push('0');
        }
        name.push_str(&minute.to_string());
        if second != 0 {
            name.push(':');
            if second < 10 {
                name.push('0');
            }
            name.push_str(&second.to_string());
        }
    }
    name.encode_utf16().collect()
}
unsafe fn cached_zone(fields: [i32; 4]) -> *const c_void {
    let [sign, hour, minute, second] = fields;
    let key = sign.wrapping_mul(hour | minute.wrapping_shl(5) | second.wrapping_shl(11));
    {
        let cache = CUSTOM_ZONES.lock();
        if let Some(weak) = cache.get(&key) {
            let value = simple::native_icu_simple_fixed_weak_upgrade(weak.0);
            if !value.is_null() {
                return value;
            }
        }
    }
    let id = normalized(fields);
    let raw = sign
        .wrapping_mul(
            hour.wrapping_mul(60)
                .wrapping_add(minute)
                .wrapping_mul(60)
                .wrapping_add(second),
        )
        .wrapping_mul(1000);
    let value = simple::native_icu_simple_fixed_create(raw, id.as_ptr(), id.len());
    if value.is_null() {
        return value;
    }
    let reference = simple::native_icu_simple_fixed_as_timezone(value);
    ((*reference.operations).freeze)(value);
    let mut cache = CUSTOM_ZONES.lock();
    if let Some(weak) = cache.get(&key) {
        let winner = simple::native_icu_simple_fixed_weak_upgrade(weak.0);
        if !winner.is_null() {
            simple::native_icu_simple_fixed_release(value);
            return winner;
        }
    }
    cache.insert(key, WeakZone(simple::native_icu_simple_fixed_weak(value)));
    value
}
struct Outcome {
    format: *mut c_void,
    view: CustomView,
}
impl Outcome {
    unsafe fn parse(&mut self, id: &[u16]) -> bool {
        if id.len() <= 3
            || !id[..3]
                .iter()
                .zip(b"GMT")
                .all(|(a, b)| *a == u16::from(*b) || *a == u16::from(*b + 32))
        {
            return false;
        }
        let sign = match id[3] {
            45 => -1,
            43 => 1,
            _ => return false,
        };
        // getInstance(NUMBERSTYLE), then setParseIntegerOnly. Not INTEGERSTYLE.
        self.format = nf::native_icu_number_format_get(ptr::null(), 0);
        let mut v = MaybeUninit::uninit();
        nf::native_icu_number_format_instance_view(self.format, v.as_mut_ptr());
        let v = v.assume_init();
        if v.code != 0 {
            self.view.code = 1;
            self.view.detail = v.code;
            self.view.source = self.format;
            return false;
        }
        let status = nf::native_icu_number_format_set_integer_only(v.object, true);
        if status > 0 {
            self.view.code = 2;
            self.view.detail = status;
            return false;
        }
        let mut index = 4;
        let mut error_index = -1;
        let mut parse = |this: &mut Self, start: &mut i32| -> Option<i32> {
            let parsed = nf::native_icu_number_format_parse_int_value(
                v.object,
                id.as_ptr(),
                id.len(),
                *start,
                error_index,
            );
            if parsed.code != 0 {
                this.view.code = 3;
                this.view.detail = parsed.code;
                this.view.parse_detail = parsed.detail;
                this.view.source = this.format;
                return None;
            }
            *start = parsed.index;
            error_index = parsed.error_index;
            if parsed.found {
                Some(parsed.value)
            } else {
                None
            }
        };
        let mut hour = match parse(self, &mut index) {
            Some(v) => v,
            None => return false,
        };
        let (mut minute, mut second) = (0, 0);
        if (index as usize) < id.len() {
            if index - 4 > 2 || id[index as usize] != 58 {
                return false;
            }
            index += 1;
            let old = index;
            minute = match parse(self, &mut index) {
                Some(v) => v,
                None => return false,
            };
            if index - old != 2 {
                return false;
            }
            if (index as usize) < id.len() {
                if id[index as usize] != 58 {
                    return false;
                }
                index += 1;
                let old = index;
                second = match parse(self, &mut index) {
                    Some(v) => v,
                    None => return false,
                };
                if index as usize != id.len() || index - old != 2 {
                    return false;
                }
            }
        } else {
            match index - 4 {
                1 | 2 => (),
                3 | 4 => {
                    minute = hour % 100;
                    hour /= 100;
                }
                5 | 6 => {
                    second = hour % 100;
                    minute = (hour / 100) % 100;
                    hour /= 10000;
                }
                _ => return false,
            }
        }
        // AOSP checks upper bounds only; do not impose a new lower bound.
        if hour > 23 || minute > 59 || second > 59 {
            return false;
        }
        self.view.fields = [sign, hour, minute, second];
        true
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_parse_custom(
    id: *const u16,
    length: usize,
) -> *mut c_void {
    let mut out = Outcome {
        format: ptr::null_mut(),
        view: CustomView {
            code: 0,
            detail: 0,
            parse_detail: 0,
            source: ptr::null(),
            valid: false,
            fields: [0; 4],
            zone: ptr::null(),
        },
    };
    if !id.is_null() {
        out.view.valid = out.parse(std::slice::from_raw_parts(id, length));
    }
    Box::into_raw(Box::new(out)).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_custom_zone(
    id: *const u16,
    length: usize,
) -> *mut c_void {
    let result = native_icu_zone_meta_parse_custom(id, length);
    let r = &mut *result.cast::<Outcome>();
    if r.view.valid {
        r.view.zone = cached_zone(r.view.fields);
        if r.view.zone.is_null() {
            r.view.code = 4;
        }
    }
    result
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_custom_take_zone(
    result: *mut c_void,
) -> *const c_void {
    std::mem::replace(&mut (*result.cast::<Outcome>()).view.zone, ptr::null())
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_custom_view(
    result: *const c_void,
    view: *mut CustomView,
) {
    let v = &(*result.cast::<Outcome>()).view;
    *view = CustomView {
        code: v.code,
        detail: v.detail,
        parse_detail: v.parse_detail,
        source: v.source,
        valid: v.valid,
        fields: v.fields,
        zone: v.zone,
    };
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_custom_take_data_error(
    result: *mut c_void,
) -> *mut c_void {
    let r = &mut *result.cast::<Outcome>();
    if r.format.is_null() {
        ptr::null_mut()
    } else {
        nf::native_icu_number_format_instance_take_data_error(r.format)
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_custom_cleanup_next(
    result: *mut c_void,
    failure: *mut Failure,
) -> bool {
    let r = &mut *result.cast::<Outcome>();
    !r.format.is_null() && nf::native_icu_number_format_instance_cleanup_next(r.format, failure)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_custom_drained(result: *const c_void) -> bool {
    let r = &*result.cast::<Outcome>();
    r.format.is_null() || nf::native_icu_number_format_instance_drained(r.format)
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_zone_meta_custom_release(result: *mut c_void) -> bool {
    let r = &mut *result.cast::<Outcome>();
    if !r.format.is_null() && !nf::native_icu_number_format_instance_release(r.format) {
        return false;
    }
    if !r.view.zone.is_null() {
        simple::native_icu_simple_fixed_release(r.view.zone);
    }
    drop(Box::from_raw(result.cast::<Outcome>()));
    true
}

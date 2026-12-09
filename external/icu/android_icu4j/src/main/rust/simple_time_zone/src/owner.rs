// Copyright (C) 1996-2014 IBM; 2016 and later Unicode, Inc.
// License & terms of use: http://www.unicode.org/copyright.html
//! Original SimpleTimeZone final-rule construction and offset computation.
//! No ICU4C default cache or Olson-local substitute.
#![allow(missing_docs)]
mod fixed;
use native_icu_grego_abi as grego;
use std::{cmp::Ordering, ffi::c_void, ptr};
const DAY: i32 = 86400000;
#[derive(Clone)]
struct Rule {
    month: i32,
    day: i32,
    dow: i32,
    time: i32,
    time_mode: i32,
    mode: i32,
}
impl Rule {
    fn decode(&mut self) -> Result<(), ()> {
        if self.day == 0 {
            return Ok(());
        }
        if !(0..=11).contains(&self.month)
            || !(0..=DAY).contains(&self.time)
            || !(0..=2).contains(&self.time_mode)
        {
            return Err(());
        }
        if self.dow == 0 {
            self.mode = 1;
        } else {
            if self.dow > 0 {
                self.mode = 2;
            } else {
                self.dow = self.dow.wrapping_neg();
                if self.day > 0 {
                    self.mode = 3;
                } else {
                    self.day = self.day.wrapping_neg();
                    self.mode = 4;
                }
            }
            if self.dow > 7 {
                return Err(());
            }
        }
        if self.mode == 2 {
            if !(-5..=5).contains(&self.day) {
                return Err(());
            }
        } else if self.day < 1
            || self.day > unsafe { grego::native_icu_grego_month_length(2000, self.month) }
        {
            return Err(());
        }
        Ok(())
    }
    fn compare(
        &self,
        mut month: i32,
        month_len: i32,
        previous: i32,
        mut dom: i32,
        mut dow: i32,
        mut millis: i32,
        delta: i32,
    ) -> Ordering {
        millis = millis.wrapping_add(delta);
        while millis >= DAY {
            millis -= DAY;
            dom += 1;
            dow = 1 + dow % 7;
            if dom > month_len {
                dom = 1;
                month += 1;
            }
        }
        while millis < 0 {
            dom -= 1;
            dow = 1 + (dow + 5) % 7;
            if dom < 1 {
                dom = previous;
                month -= 1;
            }
            millis += DAY;
        }
        if month != self.month {
            return month.cmp(&self.month);
        }
        let day = self.day.min(month_len);
        let rule_dom = match self.mode {
            1 => day,
            2 if day > 0 => 1 + (day - 1) * 7 + (7 + self.dow - (dow - dom + 1)) % 7,
            2 => month_len + (day + 1) * 7 - (7 + (dow + month_len - dom) - self.dow) % 7,
            3 => day + (49 + self.dow - day - dow + dom) % 7,
            4 => day - (49 - self.dow + day + dow - dom) % 7,
            _ => unreachable!(),
        };
        dom.cmp(&rule_dom).then(millis.cmp(&self.time))
    }
}
#[derive(Clone)]
struct Zone {
    // Retain the original object's ID even though this current call path only queries offsets.
    _id: Vec<u16>,
    raw: i32,
    start: Rule,
    end: Rule,
    dst: i32,
    use_daylight: bool,
}
impl Zone {
    fn new(raw: i32, id: &[u16], r: &[i32]) -> Result<Self, ()> {
        let mut start = Rule {
            month: r[0],
            day: r[1],
            dow: r[2],
            time: r[3].wrapping_mul(1000),
            time_mode: r[4],
            mode: 1,
        };
        let mut end = Rule {
            month: r[5],
            day: r[6],
            dow: r[7],
            time: r[8].wrapping_mul(1000),
            time_mode: r[9],
            mode: 1,
        };
        let dst = r[10].wrapping_mul(1000);
        let use_daylight = start.day != 0 && end.day != 0;
        start.decode()?;
        end.decode()?;
        if dst == 0 {
            return Err(());
        }
        Ok(Self {
            _id: id.to_vec(),
            raw,
            start,
            end,
            dst,
            use_daylight,
        })
    }
    unsafe fn fields_offset(&self, f: &[i32]) -> Result<i32, ()> {
        let (year, month, dom, dow, millis) = (f[0], f[1], f[2], f[3], f[5]);
        if !(0..=11).contains(&month) {
            return Err(());
        }
        let length = grego::native_icu_grego_month_length(year, month);
        let previous = if month == 0 {
            31
        } else {
            grego::native_icu_grego_month_length(year, month - 1)
        };
        if dom < 1 || dom > length || !(1..=7).contains(&dow) || !(0..DAY).contains(&millis) {
            return Err(());
        }
        // The inherited instant getter passes AD, and original startYear is zero.
        if !self.use_daylight || year < 0 {
            return Ok(self.raw);
        }
        let southern = self.start.month > self.end.month;
        let start = self.start.compare(
            month,
            length,
            previous,
            dom,
            dow,
            millis,
            if self.start.time_mode == 2 {
                self.raw.wrapping_neg()
            } else {
                0
            },
        );
        let mut end = Ordering::Equal;
        if southern != (start != Ordering::Less) {
            end = self.end.compare(
                month,
                length,
                previous,
                dom,
                dow,
                millis,
                if self.end.time_mode == 0 {
                    self.dst
                } else if self.end.time_mode == 2 {
                    self.raw.wrapping_neg()
                } else {
                    0
                },
            );
        }
        let daylight = if southern {
            start != Ordering::Less || end == Ordering::Less
        } else {
            start != Ordering::Less && end == Ordering::Less
        };
        Ok(if daylight {
            self.raw.wrapping_add(self.dst)
        } else {
            self.raw
        })
    }
}
unsafe extern "C" fn fields(zone: *const c_void, f: *const i32, output: *mut i32) -> i32 {
    match (*zone.cast::<Zone>()).fields_offset(std::slice::from_raw_parts(f, 6)) {
        Ok(value) => {
            *output = value;
            0
        }
        Err(()) => 1,
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_simple_zone_create(
    raw: i32,
    id: *const u16,
    length: usize,
    rules: *const i32,
    output: *mut *const c_void,
) -> i32 {
    *output = ptr::null();
    match Zone::new(
        raw,
        std::slice::from_raw_parts(id, length),
        std::slice::from_raw_parts(rules, 11),
    ) {
        Ok(zone) => {
            *output = Box::into_raw(Box::new(zone)).cast();
            0
        }
        Err(()) => 1,
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_simple_zone_clone(zone: *const c_void) -> *const c_void {
    Box::into_raw(Box::new((*zone.cast::<Zone>()).clone())).cast()
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_simple_zone_release(zone: *const c_void) {
    drop(Box::from_raw(zone.cast::<Zone>().cast_mut()));
}
#[no_mangle]
pub unsafe extern "C" fn native_icu_simple_zone_offsets(
    zone: *const c_void,
    date: i64,
    local: bool,
    offsets: *mut i32,
) -> i32 {
    native_icu_time_zone_abi::native_icu_timezone_base_offsets(
        zone,
        (*zone.cast::<Zone>()).raw,
        date,
        local,
        fields,
        offsets,
    )
}

// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! java.util.GregorianCalendar's reached date/clock-field and day-add operations.
//! Calendar.getInstance/locale selection is a separate, still-unfinished factory.
//! No ICU Calendar/default, Gregorian API replacement, or alarm-specific arithmetic.
#![allow(missing_docs)]

#[cfg(not(native_core_oj_image))]
extern crate self as native_gregorian_calendar;

use parking_lot::Mutex;
use std::ffi::c_void;
#[cfg(native_icu_date_core)]
use crate::native_core_oj::{native_core_libart::native_zone_info::Offsets, native_time_zone::TimeZone};
mod default_constructor;
mod fields;
#[cfg(native_icu_date_core)]
mod platform;
#[cfg(native_icu_date_core)]
pub use platform::PlatformCalendar;
const DAY: i64 = 86_400_000;
// These layouts are the original TimeZone instant-query C boundary, not copied data owners.
#[cfg(not(native_icu_date_core))]
#[repr(C)]
#[derive(Default)]
struct Offsets {
    total: i32,
    raw: i32,
    dst: i32,
    is_daylight: i32,
}
#[cfg(not(native_icu_date_core))]
#[repr(C)]
#[derive(Default)]
struct ZoneState {
    raw_offset: i32,
    dst_savings: i32,
    use_dst: i32,
}
#[cfg(not(native_icu_date_core))]
extern "C" {
    fn native_time_zone_retain(zone: *const c_void);
    fn native_time_zone_release(zone: *const c_void);
    fn native_time_zone_offsets(zone: *const c_void, time: i64, out: *mut Offsets);
    fn native_time_zone_state(zone: *const c_void, out: *mut ZoneState);
    fn native_time_zone_id(zone: *const c_void, context: *mut c_void,
        value: unsafe extern "C" fn(*mut c_void, *const u8, usize));
}
#[cfg(native_icu_date_core)]
#[derive(Clone)]
struct Zone(TimeZone);
#[cfg(not(native_icu_date_core))]
struct Zone(*const c_void);
#[cfg(not(native_icu_date_core))]
unsafe impl Send for Zone {}
#[cfg(not(native_icu_date_core))]
impl Drop for Zone {
    fn drop(&mut self) {
        unsafe {
            native_time_zone_release(self.0);
        }
    }
}
impl Zone {
    unsafe fn retain_borrowed(zone: *const c_void) -> Self {
        #[cfg(native_icu_date_core)]
        { Self(unsafe { TimeZone::retain_borrowed(zone) }) }
        #[cfg(not(native_icu_date_core))]
        { unsafe { native_time_zone_retain(zone); } Self(zone) }
    }

    #[cfg(native_icu_date_core)]
    fn offsets(&self, time: i64) -> Offsets { self.0.offsets(time) }

    #[cfg(not(native_icu_date_core))]
    fn offsets(&self, time: i64) -> Offsets {
        let mut offsets = Offsets::default();
        unsafe {
            native_time_zone_offsets(self.0, time, &mut offsets);
        }
        offsets
    }
    // Android GregorianCalendar.adjustForZoneAndDaylightSavingsTime(tzMask=0).
    fn resolve_wall_time(&self, wall: i64) -> i64 {
        #[cfg(native_icu_date_core)]
        let raw_offset = self.0.raw_offset();
        #[cfg(not(native_icu_date_core))]
        let raw_offset = {
            let mut state = ZoneState::default();
            unsafe { native_time_zone_state(self.0, &mut state); }
            state.raw_offset
        };
        let standard = wall.wrapping_sub(i64::from(raw_offset));
        let offsets = self.offsets(standard);
        let mut dst = offsets.dst;
        // Original adjustDstOffsetForInvalidWallClock uses inDaylightTime, not dst != 0.
        if dst != 0
            && self
                .offsets(standard.wrapping_sub(i64::from(dst)))
                .is_daylight
                == 0
        {
            dst = 0;
        }
        wall.wrapping_sub(i64::from(offsets.raw))
            .wrapping_sub(i64::from(dst))
    }
}
struct GregorianCalendar {
    zone: Zone,
    time: i64,
    // GregorianCalendar.computeFields' fixed date, with EPOCH_OFFSET factored out.
    // Date-field projection below uses this same fixed date and the original default cutover.
    // Week fields and custom cutovers are not exposed by the current Native client.
    day: i64,
    clock: [i32; 4],
    // Original computed ZONE_OFFSET / DST_OFFSET fields, from the same instant
    // lookup as day/clock. Keep them until field invalidation, including when an
    // aliased TimeZone changes without Calendar.setTimeZone being called.
    zone_offsets: [i32; 2],
    time_set: bool,
    pending: Option<fields::Pending>,
    week: [i32; 2],
}
impl GregorianCalendar {
    fn normalized_year(fixed: i64) -> i64 {
        if fixed >= 577_736 {
            let d0 = fixed - 1;
            let n400 = d0.div_euclid(146_097);
            let d1 = d0.rem_euclid(146_097);
            let n100 = d1 / 36_524;
            let d2 = d1 % 36_524;
            let n4 = d2 / 1_461;
            let d3 = d2 % 1_461;
            let n1 = d3 / 365;
            400 * n400 + 100 * n100 + 4 * n4 + n1
                + i64::from(n100 != 4 && n1 != 4)
        } else {
            (4 * (fixed + 1) + 1_464).div_euclid(1_461)
        }
    }
    fn january_first(year: i64) -> i64 {
        let previous = year - 1;
        // The default 1582 cutover occurs after January 1; computeTime after
        // clear()/set(YEAR) and DAY_OF_YEAR both use the Julian January 1 then.
        if year <= 1582 {
            -1 + 365 * previous + previous.div_euclid(4)
        } else {
            1 + 365 * previous + previous.div_euclid(4) - previous.div_euclid(100)
                + previous.div_euclid(400)
        }
    }
    fn year_and_day_of_year(&mut self) -> [i32; 2] {
        self.complete();
        let fixed = self.day + 719_163;
        let year = Self::normalized_year(fixed);
        let year_of_era = if year <= 0 { 1 - year } else { year };
        [year_of_era as i32, (fixed - Self::january_first(year) + 1) as i32]
    }
    fn clear_and_set_year(&mut self, year: i32) {
        // Calendar.clear() unsets the old clock/date fields; set(YEAR) leaves
        // January 1 00:00 at the default AD era to be completed on the next get.
        self.pending = None;
        self.day = Self::january_first(i64::from(year)) - 719_163;
        self.clock = [0; 4];
        self.time_set = false;
    }
    fn day_of_week(&mut self) -> i32 {
        self.complete();
        // BaseCalendar.getDayOfWeekFromFixedDate: Sunday=1 through Saturday=7.
        // `day` is the already zone-adjusted local epoch day, so this retains the same
        // Gregorian/Julian cutover and TimeZone authority as the other Calendar fields.
        ((self.day + 719_163).rem_euclid(7) + 1) as i32
    }
    fn date_and_clock_fields(&mut self) -> [i32; 6] {
        self.complete();
        self.raw_date_and_clock_fields()
    }
    fn raw_date_and_clock_fields(&self) -> [i32; 6] {
        // GregorianCalendar.computeFields: EPOCH_OFFSET and default Gregorian cutover.
        let fixed = self.day + 719_163;
        let gregorian = fixed >= 577_736;
        let year = if gregorian {
            // BaseCalendar.getGregorianYearFromFixedDate. Euclidean quotient/remainder
            // preserves CalendarUtils.floorDivide/mod, including negative fixed dates.
            let d0 = fixed - 1;
            let n400 = d0.div_euclid(146_097);
            let d1 = d0.rem_euclid(146_097);
            let n100 = d1 / 36_524;
            let d2 = d1 % 36_524;
            let n4 = d2 / 1_461;
            let d3 = d2 % 1_461;
            let n1 = d3 / 365;
            400 * n400 + 100 * n100 + 4 * n4 + n1
                + i64::from(n100 != 4 && n1 != 4)
        } else {
            // JulianCalendar.getCalendarDateFromFixedDate, JULIAN_EPOCH == -1.
            (4 * (fixed + 1) + 1_464).div_euclid(1_461)
        };
        let previous = year - 1;
        let leap = year % 4 == 0 && (!gregorian || year % 100 != 0 || year % 400 == 0);
        let jan1 = if gregorian {
            1 + 365 * previous + previous.div_euclid(4) - previous.div_euclid(100)
                + previous.div_euclid(400)
        } else {
            -1 + 365 * previous + previous.div_euclid(4)
        };
        // Original BaseCalendar/JulianCalendar month/date projection; no proleptic-Gregorian
        // replacement. The omitted private lookup cache does not change these field values.
        let mut prior_days = fixed - jan1;
        if fixed >= jan1 + 31 + 28 + i64::from(leap) {
            prior_days += if leap { 1 } else { 2 };
        }
        let month = (12 * prior_days + 373).div_euclid(367);
        const ACCUMULATED: [i64; 13] = [0, 0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
        let month1 = jan1 + ACCUMULATED[month as usize] + i64::from(leap && month >= 3);
        // Calendar.YEAR is year-of-era: normalized year zero is 1 BCE, not year zero.
        let year_of_era = if year <= 0 { 1 - year } else { year };
        [year_of_era as i32, (month - 1) as i32, (fixed - month1 + 1) as i32,
            self.clock[0], self.clock[1], self.clock[2]]
    }
    fn set_time(&mut self, time: i64) {
        self.pending = None;
        self.time = time;
        let offsets = self.zone.offsets(time);
        self.zone_offsets = [offsets.raw, offsets.dst];
        let offset = i64::from(offsets.total);
        // Original computeFields splits time and offset before addition, avoiding overflow
        // even at Long.MIN_VALUE/MAX_VALUE. Java division/remainder truncate toward zero.
        let mut day = offset / DAY + time / DAY;
        let mut clock = offset % DAY + time % DAY;
        if clock >= DAY {
            clock -= DAY;
            day += 1;
        }
        while clock < 0 {
            clock += DAY;
            day -= 1;
        }
        self.day = day;
        self.clock = [
            (clock / 3_600_000) as i32,
            ((clock / 60_000) % 60) as i32,
            ((clock / 1000) % 60) as i32,
            (clock % 1000) as i32,
        ];
        self.time_set = true;
    }
    fn clock_millis(&self) -> i64 {
        ((i64::from(self.clock[0]) * 60 + i64::from(self.clock[1])) * 60 + i64::from(self.clock[2]))
            * 1000
            + i64::from(self.clock[3])
    }
    fn complete(&mut self) {
        if let Some(pending) = self.pending.take() {
            self.complete_pending(pending);
            return;
        }
        if !self.time_set {
            let wall = self.day.wrapping_mul(DAY).wrapping_add(self.clock_millis());
            self.set_time(self.zone.resolve_wall_time(wall));
        }
    }
    fn set_clock(&mut self, clock: [i32; 4]) {
        if self.pending.is_some() {
            for (field, value) in (11..=14).zip(clock) { self.set_field(field, value); }
            return;
        }
        // Compound boundary for the original four set calls: no intermediate complete().
        self.clock = clock;
        self.time_set = false;
    }
    fn next_day_clock(&mut self, clock: [i32; 4]) {
        // get(DAY_OF_YEAR) first completes fields. With the original default cutover,
        // getFixedDate(year, DAY_OF_YEAR + 1) is the next fixed date, including year end
        // and the Julian/Gregorian cutover. Keep the edit pending: unlike add(), do not
        // normalize a DST gap using the old clock before the four clock setters.
        self.complete();
        self.day = self.day.wrapping_add(1);
        self.set_clock(clock);
    }
    fn set_hour(&mut self, hour: i32) {
        if self.pending.is_some() { self.set_field(11, hour); return; }
        // Calendar.set doesn't complete pending fields. Preserve normalized minute/second
        // fields left by a preceding getTimeInMillis (including non-hour DST gaps).
        self.clock[0] = hour;
        self.time_set = false;
    }
    fn add_days(&mut self, amount: i32) {
        if amount == 0 {
            return;
        } // Original add returns before complete for zero.
        self.complete();
        let day = self.day.wrapping_add(i64::from(amount));
        let wall = day.wrapping_mul(DAY).wrapping_add(self.clock_millis());
        self.set_time(self.zone.resolve_wall_time(wall));
    }
}
#[no_mangle]
/// # Safety
/// zone is a live original TimeZone reference, borrowed through this call; release the result once.
pub unsafe extern "C" fn native_gregorian_calendar_create(
    zone: *const c_void,
    time: i64,
) -> *mut c_void {
    Box::into_raw(new_calendar(Zone::retain_borrowed(zone), time, [1, 1])).cast()
}
// The one original state construction; the C language boundary and platform
// Rust factory both own exactly this allocation and the same retained zone.
fn new_calendar(zone: Zone, time: i64, week: [i32; 2])
    -> Box<Mutex<GregorianCalendar>> {
    // The explicit constructor retains the caller's original zone, not a factory by ID.
    let mut value = GregorianCalendar {
        zone,
        time,
        day: 0,
        clock: [0; 4],
        zone_offsets: [0; 2],
        time_set: false,
        pending: None,
        // Calendar passes its already-selected original week data. The old raw
        // instant language constructor retains its existing [1,1] initial values.
        week,
    };
    value.set_time(time);
    Box::new(Mutex::new(value))
}

#[cfg(native_icu_date_core)]
unsafe fn create_with_week(zone: *const c_void, time: i64, week: [i32; 2]) -> *mut c_void {
    let calendar = native_gregorian_calendar_create(zone, time);
    (*calendar.cast::<Mutex<GregorianCalendar>>()).lock().week = week;
    calendar
}
#[no_mangle]
/// # Safety
/// calendar is an unreleased handle from create and is not concurrently released.
pub unsafe extern "C" fn native_gregorian_calendar_set_time(calendar: *mut c_void, time: i64) {
    (*calendar.cast::<Mutex<GregorianCalendar>>())
        .lock()
        .set_time(time);
}
#[no_mangle]
/// # Safety
/// calendar is live; fields points to four readable clock values throughout the call.
pub unsafe extern "C" fn native_gregorian_calendar_set_clock(
    calendar: *mut c_void,
    fields: *const i32,
) {
    let fields = std::slice::from_raw_parts(fields, 4);
    (*calendar.cast::<Mutex<GregorianCalendar>>())
        .lock()
        .set_clock(fields.try_into().unwrap());
}
#[no_mangle]
/// # Safety
/// calendar is an unreleased handle from create and is not concurrently released.
pub unsafe extern "C" fn native_gregorian_calendar_add_days(calendar: *mut c_void, days: i32) {
    (*calendar.cast::<Mutex<GregorianCalendar>>())
        .lock()
        .add_days(days);
}
#[no_mangle]
/// # Safety
/// calendar is live and fields contains four readable clock values.
pub unsafe extern "C" fn native_gregorian_calendar_next_day_clock(calendar: *mut c_void, fields: *const i32) {
    (*calendar.cast::<Mutex<GregorianCalendar>>()).lock()
        .next_day_clock(std::slice::from_raw_parts(fields, 4).try_into().unwrap());
}
#[no_mangle]
/// # Safety
/// calendar is live and is not concurrently released.
pub unsafe extern "C" fn native_gregorian_calendar_set_hour(calendar: *mut c_void, hour: i32) {
    (*calendar.cast::<Mutex<GregorianCalendar>>()).lock().set_hour(hour);
}
#[no_mangle]
/// # Safety
/// calendar is an unreleased handle from create and is not concurrently released.
pub unsafe extern "C" fn native_gregorian_calendar_time(calendar: *mut c_void) -> i64 {
    let mut value = (*calendar.cast::<Mutex<GregorianCalendar>>()).lock();
    value.complete();
    value.time
}
#[no_mangle]
/// # Safety
/// calendar is a live handle; output points to six writable i32 values for this call.
pub unsafe extern "C" fn native_gregorian_calendar_date_clock(
    calendar: *mut c_void, output: *mut i32,
) {
    let fields = (*calendar.cast::<Mutex<GregorianCalendar>>()).lock().date_and_clock_fields();
    std::ptr::copy_nonoverlapping(fields.as_ptr(), output, fields.len());
}
/// # Safety
/// `calendar` is live and `output` points to two writable i32 values.
#[no_mangle]
pub unsafe extern "C" fn native_gregorian_calendar_year_day(
    calendar: *mut c_void, output: *mut i32,
) {
    let fields = (*calendar.cast::<Mutex<GregorianCalendar>>()).lock().year_and_day_of_year();
    std::ptr::copy_nonoverlapping(fields.as_ptr(), output, fields.len());
}
/// # Safety
/// `calendar` is live and is not concurrently released.
#[no_mangle]
pub unsafe extern "C" fn native_gregorian_calendar_clear_set_year(calendar: *mut c_void, year: i32) {
    (*calendar.cast::<Mutex<GregorianCalendar>>()).lock().clear_and_set_year(year);
}
/// # Safety
/// `calendar` is live; `value` borrows the original selected TimeZone ID only for this call.
#[no_mangle]
pub unsafe extern "C" fn native_gregorian_calendar_zone_id(calendar: *const c_void,
    context: *mut c_void, value: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let calendar = (*calendar.cast::<Mutex<GregorianCalendar>>()).lock();
    #[cfg(native_icu_date_core)]
    {
        let id = calendar.zone.0.id();
        value(context, id.as_ptr(), id.len());
    }
    #[cfg(not(native_icu_date_core))]
    native_time_zone_id(calendar.zone.0, context, value);
}
#[no_mangle]
/// # Safety
/// `calendar` is live; the returned TimeZone has one retained owner reference and must be
/// released through the original TimeZone owner after the caller finishes with it.
pub unsafe extern "C" fn native_gregorian_calendar_get_zone(calendar: *const c_void)
    -> *const c_void {
    let calendar = (*calendar.cast::<Mutex<GregorianCalendar>>()).lock();
    #[cfg(native_icu_date_core)]
    { calendar.zone.0.clone().into_raw() }
    #[cfg(not(native_icu_date_core))]
    { native_time_zone_retain(calendar.zone.0); calendar.zone.0 }
}
#[no_mangle]
/// # Safety
/// calendar is a live handle and is not concurrently released.
pub unsafe extern "C" fn native_gregorian_calendar_day_of_week(calendar: *mut c_void) -> i32 {
    (*calendar.cast::<Mutex<GregorianCalendar>>()).lock().day_of_week()
}
#[no_mangle]
/// # Safety
/// `calendar` is live and exclusively borrowed; `zone` is a live original TimeZone reference
/// retained by this owner before the caller may release it.
pub unsafe extern "C" fn native_gregorian_calendar_set_zone(calendar: *mut c_void,
    zone: *const c_void) {
    let zone = Zone::retain_borrowed(zone);
    let previous = (*calendar.cast::<Mutex<GregorianCalendar>>()).lock().replace_zone(zone);
    drop(previous);
}

impl GregorianCalendar {
    fn replace_zone(&mut self, zone: Zone) -> Zone {
        let previous = std::mem::replace(&mut self.zone, zone);
        // Calendar.setTimeZone keeps its absolute instant but invalidates local fields.
        // Pending field edits remain pending and resolve against the newly selected zone.
        if self.time_set {
            self.set_time(self.time);
        }
        previous
    }
}
#[no_mangle]
/// # Safety
/// calendar is owned from create, used by no other call, and has not already been released.
pub unsafe extern "C" fn native_gregorian_calendar_release(calendar: *mut c_void) {
    drop(Box::from_raw(calendar.cast::<Mutex<GregorianCalendar>>()));
}

#[cfg(native_icu_date_core)]
fn reached_field(field: i32) -> Result<usize, native_handler_runtime::CallbackFailure> {
    match field {
        1 | 2 | 3 | 5 | 6 | 7 | 11 | 12 | 13 | 14 => Ok(field as usize),
        _ => Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "GregorianCalendar field is outside the issued Time consumer"))),
    }
}
// Reading the two computed zone fields does not issue their set/add/maximum
// surfaces. Those operations keep their existing narrower admission and stamps.
#[cfg(native_icu_date_core)]
fn reached_read_field(field: i32) -> Result<usize, native_handler_runtime::CallbackFailure> {
    match field {
        15 | 16 => Ok(field as usize),
        _ => reached_field(field),
    }
}
/// # Safety
/// Calendar is a live original owner handle, exclusively borrowed through this call.
// API: M:java.util.Calendar#clear()
#[cfg(native_icu_date_core)]
#[no_mangle]
pub unsafe extern "C" fn native_gregorian_calendar_clear(calendar: *mut c_void) {
    (*calendar.cast::<Mutex<GregorianCalendar>>()).lock().clear_fields();
}
/// # Safety
/// Calendar is live. The reached field belongs to Calendar's original integer field space;
/// any returned failure transfers one original Runtime lease.
// API: M:java.util.Calendar#set(int,int)
#[cfg(native_icu_date_core)]
#[no_mangle]
pub unsafe extern "C" fn native_gregorian_calendar_set_field(calendar: *mut c_void,
    field: i32, value: i32) -> *mut c_void {
    match reached_field(field) {
        Ok(field) => { (*calendar.cast::<Mutex<GregorianCalendar>>()).lock().set_field(field, value);
            std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
/// # Safety
/// Calendar is live and output is one writable integer. It is written only on success.
// API: M:java.util.Calendar#get(int)
#[cfg(native_icu_date_core)]
#[no_mangle]
pub unsafe extern "C" fn native_gregorian_calendar_get_field(calendar: *mut c_void,
    field: i32, output: *mut i32) -> *mut c_void {
    match reached_read_field(field) {
        Ok(field) => { output.write((*calendar.cast::<Mutex<GregorianCalendar>>()).lock().field(field));
            std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
/// # Safety
/// Calendar is live for the entire original synchronous mutation.
// API: M:java.util.GregorianCalendar#add(int,int)
#[cfg(native_icu_date_core)]
#[no_mangle]
pub unsafe extern "C" fn native_gregorian_calendar_add_field(calendar: *mut c_void,
    field: i32, amount: i32) -> *mut c_void {
    // Original amount==0 returns even before the field's validity check.
    if amount == 0 { return std::ptr::null_mut(); }
    // FileLog's original Calendar.HOUR is now an actual add consumer. Keep
    // the existing Time-only set/get gate unchanged; the same add algorithm
    // already implements both HOUR and HOUR_OF_DAY.
    match if field == 10 { Ok(10) } else { reached_field(field) } {
        Ok(field) => { (*calendar.cast::<Mutex<GregorianCalendar>>()).lock().add_field(field, amount);
            std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
/// # Safety
/// Calendar is live and output is writable. Unissued maxima remain explicit Native gaps,
/// not invented Gregorian values or an ArrayIndex exception assigned to a valid field.
// API: M:java.util.Calendar#getActualMaximum(int)
#[cfg(native_icu_date_core)]
#[no_mangle]
pub unsafe extern "C" fn native_gregorian_calendar_maximum_field(calendar: *mut c_void,
    field: i32, output: *mut i32) -> *mut c_void {
    let result = reached_field(field).and_then(|field| {
        let value = (*calendar.cast::<Mutex<GregorianCalendar>>()).lock().maximum_field(field);
        value.ok_or_else(|| native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "GregorianCalendar maximum is outside the issued Time consumer")))
    });
    match result { Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle() }
}
/// # Safety
/// Calendar is live; the original selected Time clears its fields before these week rules.
// API: M:java.util.Calendar#setFirstDayOfWeek(int)
#[cfg(native_icu_date_core)]
#[no_mangle]
pub unsafe extern "C" fn native_gregorian_calendar_first_day(calendar: *mut c_void, value: i32) {
    (*calendar.cast::<Mutex<GregorianCalendar>>()).lock().week[0] = value;
}
/// # Safety
/// Same original Calendar and cleared-field calling contract as setFirstDayOfWeek.
// API: M:java.util.Calendar#setMinimalDaysInFirstWeek(int)
#[cfg(native_icu_date_core)]
#[no_mangle]
pub unsafe extern "C" fn native_gregorian_calendar_minimal_days(calendar: *mut c_void, value: i32) {
    (*calendar.cast::<Mutex<GregorianCalendar>>()).lock().week[1] = value;
}

/// # Safety
/// Both references are live original Calendars. The right millis is evaluated before left,
/// and the two short field loans never overlap (including comparison with the same object).
// API: M:java.util.Calendar#compareTo(java.util.Calendar)
#[cfg(native_icu_date_core)]
#[no_mangle]
pub unsafe extern "C" fn native_gregorian_calendar_compare(left: *const c_void,
    right: *const c_void) -> i32 {
    let right = (*right.cast::<Mutex<GregorianCalendar>>()).lock().millis_without_changing_fields();
    let left = (*left.cast::<Mutex<GregorianCalendar>>()).lock().millis_without_changing_fields();
    match left.cmp(&right) {
        std::cmp::Ordering::Greater => 1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Less => -1,
    }
}

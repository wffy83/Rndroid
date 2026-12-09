// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original lenient Calendar field selection and GregorianCalendar fixed-date arithmetic.
//! The reached Time consumer edits fields on the SAME shared calendar, never an APP engine.
use super::{GregorianCalendar, DAY};

const ERA: usize = 0;
const YEAR: usize = 1;
const MONTH: usize = 2;
const WOY: usize = 3;
const WOM: usize = 4;
const DOM: usize = 5;
const DOY: usize = 6;
const DOW: usize = 7;
const DOWIM: usize = 8;
const AMPM: usize = 9;
const HOUR: usize = 10;
const HOD: usize = 11;
const MINUTE: usize = 12;
const SECOND: usize = 13;
const MILLISECOND: usize = 14;

#[derive(Clone)]
pub(super) struct Pending {
    values: [i32; 15],
    stamps: [u32; 15],
    next: u32,
    was_gregorian: bool,
}
impl Pending {
    pub(super) fn clear() -> Self {
        Self { values: [0; 15], stamps: [0; 15], next: 2, was_gregorian: true }
    }
    fn set(&mut self, field: usize, value: i32) {
        self.values[field] = value;
        self.stamps[field] = self.next;
        self.next += 1;
        if self.next == i32::MAX as u32 {
            // Calendar.adjustStamp retains relative user-set order; COMPUTED stays 1.
            let mut order: Vec<_> = self.stamps.iter().copied().filter(|s| *s >= 2).collect();
            order.sort_unstable(); order.dedup();
            for stamp in &mut self.stamps {
                if *stamp >= 2 { *stamp = order.binary_search(stamp).unwrap() as u32 + 2; }
            }
            self.next = order.len() as u32 + 2;
        }
    }
    fn selected(&self) -> u32 {
        fn aggregate(a: u32, b: u32) -> u32 { if a == 0 || b == 0 { 0 } else { a.max(b) } }
        let s = &self.stamps;
        let mut mask = 1 << YEAR;
        if s[ERA] != 0 { mask |= 1 << ERA; }
        let dow = s[DOW];
        let mut dom = s[DOM];
        let mut wom = aggregate(s[WOM], dow);
        let mut dowim = aggregate(s[DOWIM], dow);
        let doy = s[DOY];
        let mut woy = aggregate(s[WOY], dow);
        let mut best = dom.max(wom).max(dowim).max(doy).max(woy);
        if best == 0 {
            wom = s[WOM]; dowim = s[DOWIM].max(dow); woy = s[WOY];
            best = wom.max(dowim).max(woy);
            if best == 0 { dom = s[MONTH]; best = dom; }
        }
        if best == dom || (best == wom && s[WOM] >= s[WOY])
            || (best == dowim && s[DOWIM] >= s[WOY]) {
            mask |= 1 << MONTH;
            if best == dom { mask |= 1 << DOM; }
            else {
                if dow != 0 { mask |= 1 << DOW; }
                if wom == dowim {
                    mask |= if s[WOM] >= s[DOWIM] { 1 << WOM } else { 1 << DOWIM };
                } else if best == wom { mask |= 1 << WOM; }
                else if s[DOWIM] != 0 { mask |= 1 << DOWIM; }
            }
        } else if best == doy { mask |= 1 << DOY; }
        else { mask |= 1 << WOY; if dow != 0 { mask |= 1 << DOW; } }
        let hour_day = s[HOD];
        let hour = aggregate(s[HOUR], s[AMPM]);
        let mut best = hour.max(hour_day);
        if best == 0 { best = s[HOUR].max(s[AMPM]); }
        if best != 0 {
            if best == hour_day { mask |= 1 << HOD; }
            else { mask |= 1 << HOUR; if s[AMPM] != 0 { mask |= 1 << AMPM; } }
        }
        for field in [MINUTE, SECOND, MILLISECOND] {
            if s[field] != 0 { mask |= 1 << field; }
        }
        mask
    }
}

fn fixed(year: i32, month: i32, day: i64, gregorian: bool) -> i64 {
    let year = year.wrapping_add(month.div_euclid(12));
    let month = month.rem_euclid(12);
    let previous = i64::from(year) - 1;
    let jan = if gregorian {
        1 + 365 * previous + previous.div_euclid(4) - previous.div_euclid(100)
            + previous.div_euclid(400)
    } else { -1 + 365 * previous + previous.div_euclid(4) };
    const ACCUMULATED: [i64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    jan + ACCUMULATED[month as usize] + i64::from(month >= 2 && leap(year, gregorian)) + day - 1
}
fn leap(year: i32, gregorian: bool) -> bool {
    year % 4 == 0 && (!gregorian || year % 100 != 0 || year % 400 == 0)
}
fn month_length(year: i32, month: i32) -> i32 {
    // Default Gregorian cutover is in October; February 1582 is Julian and not leap.
    const MONTHS: [i32; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    MONTHS[month as usize] + i32::from(month == 1 && leap(year, year > 1582))
}
fn on_or_before(day: i64, weekday: i32) -> i64 {
    day - (day - i64::from(weekday.wrapping_sub(1))).rem_euclid(7)
}
fn week_start(day: i64, first: i32, minimal: i32) -> i64 {
    let mut start = on_or_before(day + 6, first);
    if start - day >= i64::from(minimal) { start -= 7; }
    start
}
fn week_number(day1: i64, day: i64, week: [i32; 2]) -> i32 {
    // Original getWeekNumber narrows the normalized period to int before floorDivide.
    let period = (day - week_start(day1, week[0], week[1])) as i32;
    period.div_euclid(7) + 1
}

impl GregorianCalendar {
    #[cfg(native_icu_date_core)]
    fn field_clone(&self) -> Self {
        Self { zone: self.zone.clone(), time: self.time, day: self.day,
            clock: self.clock, zone_offsets: self.zone_offsets, time_set: self.time_set,
            pending: self.pending.clone(), week: self.week }
    }
    #[cfg(native_icu_date_core)]
    pub(super) fn millis_without_changing_fields(&self) -> i64 {
        if self.time_set { return self.time; }
        let mut normalized = self.field_clone();
        normalized.complete();
        normalized.time
    }
    fn computed_fields(&self) -> [i32; 15] {
        let [year, month, dom, hour, minute, second] = self.raw_date_and_clock_fields();
        let day = self.day + 719_163;
        let normalized = Self::normalized_year(day) as i32;
        let jan1 = Self::january_first(i64::from(normalized));
        let month1 = if normalized == 1582 && month == 9 { fixed(normalized, month, 1, false) }
            else { day - i64::from(dom) + 1 };
        let mut woy = week_number(jan1, day, self.week);
        if woy == 0 {
            let previous = Self::normalized_year(jan1 - 1);
            woy = week_number(Self::january_first(previous), jan1 - 1, self.week);
        } else if woy >= 52 && day >= week_start(Self::january_first(i64::from(normalized) + 1),
            self.week[0], self.week[1]) { woy = 1; }
        [i32::from(normalized > 0), year, month, woy, week_number(month1, day, self.week),
            dom, (day - jan1 + 1) as i32, (day.rem_euclid(7) + 1) as i32,
            ((day - month1) / 7 + 1) as i32, hour / 12, hour % 12,
            hour, minute, second, self.clock[3]]
    }
    #[cfg(native_icu_date_core)]
    pub(super) fn field(&mut self, field: usize) -> i32 {
        self.complete();
        // GregorianCalendar.computeFields stores the instant's standard/DST split;
        // Calendar.get completes pending date edits before reading these same fields.
        match field {
            15 => self.zone_offsets[0],
            16 => self.zone_offsets[1],
            _ => self.computed_fields()[field],
        }
    }
    #[cfg(native_icu_date_core)]
    pub(super) fn clear_fields(&mut self) {
        self.pending = Some(Pending::clear()); self.time_set = false;
    }
    pub(super) fn set_field(&mut self, field: usize, value: i32) {
        if self.pending.is_none() {
            self.pending = Some(Pending { values: self.computed_fields(), stamps: [1; 15],
                next: 2, was_gregorian: self.day + 719_163 >= 577_736 });
        }
        self.pending.as_mut().unwrap().set(field, value);
        self.time_set = false;
    }
    pub(super) fn complete_pending(&mut self, pending: Pending) {
        let mask = pending.selected();
        let has = |field: usize| mask & (1u32 << field) != 0;
        let f = &pending.values;
        let year = if pending.stamps[YEAR] == 0 { 1970 } else { f[YEAR] };
        // The reached setters do not expose ERA. Existing computed ERA is always 0 or 1.
        let year = if pending.stamps[ERA] != 0 && f[ERA] == 0 { 1i32.wrapping_sub(year) } else { year };
        let hours = if has(HOD) { i64::from(f[HOD]) }
            else { i64::from(f[HOUR]) + if has(AMPM) { i64::from(12i32.wrapping_mul(f[AMPM])) } else { 0 } };
        let clock = ((hours * 60 + i64::from(f[MINUTE])) * 60 + i64::from(f[SECOND])) * 1000
            + i64::from(f[MILLISECOND]);
        let days = clock.div_euclid(DAY);
        let date = |gregorian| {
            let month = if has(MONTH) { f[MONTH] } else { 0 };
            let start = fixed(year, month, 1, gregorian);
            if has(MONTH) {
                if has(DOM) {
                    if pending.stamps[DOM] == 0 { start } else { start + i64::from(f[DOM]) - 1 }
                } else if has(WOM) {
                    let mut first = week_start(start, self.week[0], self.week[1]);
                    if has(DOW) { first = on_or_before(first + 6, f[DOW]); }
                    first + i64::from(7i32.wrapping_mul(f[WOM].wrapping_sub(1)))
                } else {
                    let dow = if has(DOW) { f[DOW] } else { self.week[0] };
                    let ordinal = if has(DOWIM) { f[DOWIM] } else { 1 };
                    let last = if ordinal >= 0 { 7i32.wrapping_mul(ordinal) }
                        else {
                            let normalized = year.wrapping_add(month.div_euclid(12));
                            let m = month.rem_euclid(12);
                            let len = if m == 1 { 28 + i32::from(leap(normalized, gregorian)) }
                                else { month_length(normalized, m) };
                            len.wrapping_add(7i32.wrapping_mul(ordinal.wrapping_add(1)))
                        };
                    on_or_before(start + i64::from(last) - 1, dow)
                }
            } else if has(DOY) { start + i64::from(f[DOY]) - 1 }
            else {
                let mut first = week_start(start, self.week[0], self.week[1]);
                if has(DOW) && f[DOW] != self.week[0] { first = on_or_before(first + 6, f[DOW]); }
                first + 7 * (i64::from(f[WOY]) - 1)
            }
        };
        // GregorianCalendar.computeTime's default-cutover selection, including missing dates
        // and a date relative to the start of the Julian cutover year.
        let gregorian = days + date(true);
        let julian = days + date(false);
        let selected = if year < 1582 { julian }
            else if year > 1582 && gregorian >= 577_736 { gregorian }
            else if year == 1582 && (has(DOY) || has(WOY)) { julian }
            else if gregorian >= 577_736 {
                if julian >= 577_736 || pending.was_gregorian { gregorian } else { julian }
            } else { julian };
        let wall = (selected - 719_163).wrapping_mul(DAY).wrapping_add(clock.rem_euclid(DAY));
        self.set_time(self.zone.resolve_wall_time(wall));
    }
    #[cfg(native_icu_date_core)]
    pub(super) fn add_field(&mut self, field: usize, amount: i32) {
        if amount == 0 { return; }
        self.complete();
        if field == YEAR || field == MONTH {
            let f = self.computed_fields();
            let years = if field == YEAR { amount } else { f[MONTH].wrapping_add(amount).div_euclid(12) };
            let year = if f[ERA] == 1 { f[YEAR].wrapping_add(years) } else { f[YEAR].wrapping_sub(years) };
            if years != 0 {
                self.set_field(YEAR, if year > 0 { year } else { 1i32.wrapping_sub(year) });
                if year <= 0 { self.set_field(ERA, 1 - f[ERA]); }
            }
            let month = if field == MONTH { f[MONTH].wrapping_add(amount).rem_euclid(12) } else { f[MONTH] };
            if field == MONTH { self.set_field(MONTH, month); }
            let pending = self.pending.as_ref();
            let y = pending.map_or(f[YEAR], |p| p.values[YEAR]);
            let era = pending.map_or(f[ERA], |p| p.values[ERA]);
            let normalized = if era == 1 { y } else { 1i32.wrapping_sub(y) };
            let max = month_length(normalized, month);
            if f[DOM] > max { self.set_field(DOM, max); }
        } else if field >= HOUR {
            let factor = match field { HOUR | HOD => 3_600_000, MINUTE => 60_000, SECOND => 1000, _ => 1 };
            self.set_time(self.time.wrapping_add(i64::from(amount) * factor));
        } else {
            let days = if matches!(field, WOY | WOM | DOWIM) { i64::from(amount) * 7 } else { i64::from(amount) };
            let wall = self.day.wrapping_add(days).wrapping_mul(DAY).wrapping_add(self.clock_millis());
            self.set_time(self.zone.resolve_wall_time(wall));
        }
    }
    #[cfg(native_icu_date_core)]
    pub(super) fn maximum_field(&mut self, field: usize) -> Option<i32> {
        // Original fixed maxima return before normalizing any pending field values.
        match field { HOD => return Some(23), MINUTE | SECOND => return Some(59), DOW => return Some(7),
            MILLISECOND => return Some(999), _ => {} }
        // getNormalizedCalendar completes a clone when original fields are pending.
        // The original Calendar, its stamps and partial setter prefix remain untouched.
        if !self.time_set || self.pending.is_some() {
            let mut normalized = self.field_clone();
            normalized.complete();
            return normalized.maximum_field(field);
        }
        self.complete();
        let f = self.computed_fields();
        let year = if f[ERA] == 1 { f[YEAR] } else { 1 - f[YEAR] };
        Some(match field {
            MONTH => 11,
            DOM => month_length(year, f[MONTH]),
            DOY => (Self::january_first(i64::from(year) + 1) - Self::january_first(i64::from(year))) as i32,
            WOY => {
                let end = Self::january_first(i64::from(year) + 1) - 1;
                let mut value = week_number(Self::january_first(i64::from(year)), end, self.week);
                if end >= week_start(end + 1, self.week[0], self.week[1]) {
                    value = week_number(Self::january_first(i64::from(year)), end - 7, self.week);
                }
                value
            }
            _ => return None,
        })
    }
}

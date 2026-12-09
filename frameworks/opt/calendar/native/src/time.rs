// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! calendar-common Time's original GregorianCalendar facade. Every calendar, timezone,
//! locale and formatter stays in its original shared owner; this APP library holds fields
//! and performs only its original sequencing, not a replacement date/time engine.
use crate::error::{Error, Result};
use native_gregorian_calendar_client::GregorianCalendar;
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use native_time_zone_client::TimeZone;
use std::sync::{Arc, Mutex};

/// Original SECOND field selector.
pub const SECOND: i32 = 1;
/// Original MINUTE selector.
pub const MINUTE: i32 = 2;
/// Original HOUR selector.
pub const HOUR: i32 = 3;
/// Original MONTH_DAY selector.
pub const MONTH_DAY: i32 = 4;
/// Original zero-based MONTH selector.
pub const MONTH: i32 = 5;
/// Original YEAR selector.
pub const YEAR: i32 = 6;
/// Original zero-based WEEK_DAY selector.
pub const WEEK_DAY: i32 = 7;
/// Original zero-based YEAR_DAY selector.
pub const YEAR_DAY: i32 = 8;
/// Original WEEK_NUM selector.
pub const WEEK_NUM: i32 = 9;
/// Original UTC identifier, not the device default.
pub const TIMEZONE_UTC: &[u16] = &[85, 84, 67];

/// The original Time fields. Mutable borrows last only for field access, not across
/// timezone/Locale/Calendar/format callbacks or an error object's final retirement.
pub struct Fields {
    /// Cached year, month, monthDay, hour, minute, second, in original order.
    pub date_clock: [i32; 6],
    /// Original private yearDay, distinct from Calendar.DAY_OF_YEAR.
    pub year_day: i32,
    /// Original private weekDay, distinct from Calendar.DAY_OF_WEEK.
    pub week_day: i32,
    /// Original private nullable timezone argument (switchTimezone does not overwrite it).
    pub timezone: Option<Arc<Vec<u16>>>,
    /// Original all-day flag.
    pub all_day: bool,
    /// Original disabled-DST-adjustment bookkeeping.
    pub dst_changed_by_field: i32,
}
/// One original Time with its final original GregorianCalendar allocation.
pub struct Time { calendar: GregorianCalendar, fields: Mutex<Fields> }

fn text(value: &str) -> Vec<u16> { value.encode_utf16().collect() }
fn illegal(message: &[u16]) -> Error {
    Error::Original(native_throwable_sdk::illegal_argument_message(Some(message)))
}
fn locale_failure(mut error: native_locale_client::DefaultError) -> CallbackFailure {
    if let Some(readout) = error.exception_readout() {
        if let Some(original) = error.take_original_failure() {
            // SAFETY: move the same original guard/readout once, preserving cause and code.
            return unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
                error: native_thread_abi::Failure { payload: original.payload,
                    destroy: original.destroy, describe: original.describe },
                thread_death: readout.operations.thread_death,
                print_stack: readout.operations.print_stack, readout,
            }) };
        }
    }
    CallbackFailure::new(error)
}
fn calendar_field(field: i32) -> Result<i32> {
    match field {
        SECOND => Ok(13), MINUTE => Ok(12), HOUR => Ok(11), MONTH_DAY => Ok(5), MONTH => Ok(2),
        YEAR => Ok(1), WEEK_DAY => Ok(7), YEAR_DAY => Ok(6), WEEK_NUM => Ok(3),
        _ => Err(Error::Original(native_throwable_sdk::runtime_exception_message(Some(
            &text(&format!("bad field={field}")))))),
    }
}
impl Time {
    /// Original TimeZone.getDefault().getID argument, then the explicit-zone constructor.
    pub fn new_default() -> Result<Self> {
        let id: Vec<_> = TimeZone::get_default().map_err(|e| Error::Original(e.into_callback_failure()))?
            .id().encode_utf16().collect();
        Self::new(Some(&id))
    }
    /// Original timezone-null check, timezone factory, default (not FORMAT) Locale,
    /// GregorianCalendar constructor, then clear(this.timezone), in that order.
    pub fn new(zone_id: Option<&[u16]>) -> Result<Self> {
        let zone_id = zone_id.ok_or_else(|| Error::Original(native_throwable_sdk::null_pointer_message(
            Some(&text("timezone cannot be null.")))))?;
        let zone = TimeZone::get(zone_id).map_err(|e| Error::Original(native_time_zone_client::into_callback_failure(e)))?;
        let locale = LocaleValue::default_value().map_err(|e| Error::Original(locale_failure(e)))?;
        let calendar = GregorianCalendar::with_zone_and_locale(&zone, &locale)
            .map_err(|e| Error::Original(e.into_callback_failure()))?;
        let time = Self { calendar, fields: Mutex::new(Fields { date_clock: [0; 6], year_day: 0,
            week_day: 0, timezone: Some(Arc::new(zone_id.to_vec())), all_day: false,
            dst_changed_by_field: -1 }) };
        time.clear(Some(zone_id))?;
        Ok(time)
    }
    fn update(&self, f: impl FnOnce(&mut Fields)) {
        f(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    }
    fn zone_from_field(&self) -> Result<TimeZone> {
        let id = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).timezone.clone();
        match id {
            Some(id) => TimeZone::get(&id).map_err(|e| Error::Original(native_time_zone_client::into_callback_failure(e))),
            None => TimeZone::get_default().map_err(|e| Error::Original(e.into_callback_failure())),
        }
    }
    fn clear_calendar(&self) -> Result<()> {
        self.update(|f| f.dst_changed_by_field = -1);
        self.calendar.clear();
        self.calendar.set_field(11, 0)?;
        let zone = self.zone_from_field()?;
        self.calendar.set_time_zone(&zone);
        self.calendar.set_first_day_of_week(2);
        self.calendar.set_minimal_days_in_first_week(4);
        Ok(())
    }
    fn read_fields(&self) -> Result<()> {
        for (slot, field) in [1, 2, 5, 11, 12, 13].into_iter().enumerate() {
            let value = self.calendar.field(field)?;
            self.update(|f| f.date_clock[slot] = value);
        }
        Ok(())
    }
    fn write_fields(&self) -> Result<()> {
        self.clear_calendar()?;
        let values = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).date_clock;
        for (field, value) in [1, 2, 5, 11, 12, 13].into_iter().zip(values) {
            self.calendar.set_field(field, value)?;
        }
        self.calendar.set_field(14, 0)?;
        Ok(())
    }
    fn in_dst(&self) -> bool {
        let zone = self.calendar.time_zone();
        zone.in_daylight_time(self.calendar.time_in_millis())
    }
    /// Original add evaluates isInDst even though APPLY_DST_CHANGE_LOGIC is false.
    pub fn add(&self, field: i32, amount: i32) -> Result<()> {
        let _was_dst = self.in_dst();
        self.calendar.add_field(calendar_field(field)?, amount)?;
        Ok(())
    }
    /// Original absolute setter, including clear before setTimeInMillis.
    pub fn set_millis(&self, millis: i64) -> Result<()> {
        self.clear_calendar()?;
        self.calendar.set_time_in_millis(millis);
        self.read_fields()
    }
    /// Original set(Time): the source's private getTimeZone is evaluated after clear.
    /// It deliberately does not copy either object's private timezone/allDay field.
    pub fn set_from(&self, other: &Self) -> Result<()> {
        self.clear_calendar()?;
        self.calendar.set_time_zone(&other.zone_from_field()?);
        self.calendar.set_time_in_millis(other.calendar.time_in_millis());
        self.read_fields()
    }
    /// Original three-field Calendar.set overload and its separate getter stores.
    pub fn set_date(&self, day: i32, month: i32, year: i32) -> Result<()> {
        self.clear_calendar()?;
        for (field, value) in [(1, year), (2, month), (5, day)] { self.calendar.set_field(field, value)?; }
        self.read_fields()
    }
    /// Original second/minute/hour/day/month/year setter.
    pub fn set(&self, second: i32, minute: i32, hour: i32, day: i32, month: i32, year: i32) -> Result<()> {
        self.clear_calendar()?;
        for (field, value) in [(1, year), (2, month), (5, day), (11, hour), (12, minute), (13, second)] {
            self.calendar.set_field(field, value)?;
        }
        self.read_fields()
    }
    /// Original approximate Julian day, GMT correction, zero clock, write and normalize.
    pub fn set_julian_day(&self, julian: i32) -> Result<i64> {
        let millis = i64::from(julian.wrapping_sub(2_440_588)) * 86_400_000;
        self.calendar.set_time_in_millis(millis);
        self.read_fields()?;
        let correction = julian.wrapping_sub(Self::get_julian_day(millis, self.gmt_offset()));
        self.update(|f| { f.date_clock[2] = f.date_clock[2].wrapping_add(correction);
            f.date_clock[3] = 0; f.date_clock[4] = 0; f.date_clock[5] = 0; });
        self.write_fields()?;
        self.normalize()
    }
    /// Original android.text.format.Time shared static API, not another local date algorithm.
    pub fn get_julian_day(millis: i64, offset: i64) -> i32 {
        native_text_format_time_client::get_julian_day(millis, offset)
    }
    /// Original ISO week getter.
    pub fn week_number(&self) -> Result<i32> { Ok(self.calendar.field(3)?) }
    /// Original Calendar maximum for the mapped selected field.
    pub fn actual_maximum(&self, field: i32) -> Result<i32> {
        Ok(self.calendar.actual_maximum(calendar_field(field)?)?)
    }
    /// Original switchTimezone preserves instant and does NOT change the private timezone.
    pub fn switch_timezone(&self, id: &[u16]) -> Result<()> {
        let millis = self.calendar.time_in_millis();
        let zone = TimeZone::get(id).map_err(|e| Error::Original(native_time_zone_client::into_callback_failure(e)))?;
        self.calendar.set_time_zone(&zone);
        self.calendar.set_time_in_millis(millis);
        self.update(|f| f.dst_changed_by_field = -1);
        self.read_fields()
    }
    /// Normalization's original readback. Disabled DST-adjustment adds no extra timezone reads.
    pub fn normalize(&self) -> Result<i64> {
        let millis = self.calendar.time_in_millis(); self.read_fields()?; Ok(millis)
    }
    /// Original normalizeApplyDst is identical while the original constant is false.
    pub fn normalize_apply_dst(&self) -> Result<i64> { self.normalize() }
    /// Original toMillis, completing Calendar but not copying its fields back to Time.
    pub fn to_millis(&self) -> i64 { self.calendar.time_in_millis() }
    /// Original toMillisApplyDst with the original disabled adjustment constant.
    pub fn to_millis_apply_dst(&self) -> i64 { self.calendar.time_in_millis() }
    /// Original Calendar.compareTo, including normalization on clones and right-first order.
    pub fn compare_to(&self, other: &Self) -> i32 { self.calendar.compare_to(&other.calendar) }
    /// Original clear uses the old private zone before assigning the new nullable ID.
    pub fn clear(&self, id: Option<&[u16]>) -> Result<()> {
        self.clear_calendar()?; self.read_fields()?; self.set_timezone(id)
    }
    /// Original setTimezone publishes its nullable field before the real timezone factory.
    pub fn set_timezone(&self, id: Option<&[u16]>) -> Result<()> {
        self.update(|f| f.timezone = id.map(|id| Arc::new(id.to_vec())));
        self.calendar.set_time_zone(&self.zone_from_field()?);
        Ok(())
    }
    /// Original getTimezone returns Calendar's selected zone, not the private argument.
    pub fn timezone(&self) -> Vec<u16> { self.calendar.time_zone().id().encode_utf16().collect() }
    /// Original getGmtOffset's getTimeZone-before-getTimeInMillis and truncating /1000.
    pub fn gmt_offset(&self) -> i64 {
        let zone = self.calendar.time_zone();
        i64::from(zone.offset(self.calendar.time_in_millis()) / 1000)
    }
    /// Original all-day field, independent of Calendar's clock values.
    pub fn is_all_day(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).all_day
    }
    /// Original all-day store does not normalize or zero the clock.
    pub fn set_all_day(&self, value: bool) { self.update(|f| f.all_day = value); }
    /// Original normalized YEAR getter.
    pub fn year(&self) -> Result<i32> { Ok(self.calendar.field(1)?) }
    /// Original zero-based MONTH getter.
    pub fn month(&self) -> Result<i32> { Ok(self.calendar.field(2)?) }
    /// Original DAY_OF_MONTH getter.
    pub fn day(&self) -> Result<i32> { Ok(self.calendar.field(5)?) }
    /// Original HOUR_OF_DAY getter.
    pub fn hour(&self) -> Result<i32> { Ok(self.calendar.field(11)?) }
    /// Original MINUTE getter.
    pub fn minute(&self) -> Result<i32> { Ok(self.calendar.field(12)?) }
    /// Original SECOND getter.
    pub fn second(&self) -> Result<i32> { Ok(self.calendar.field(13)?) }
    fn set_cached(&self, slot: usize, field: i32, value: i32) -> Result<()> {
        self.update(|f| f.date_clock[slot] = value); self.calendar.set_field(field, value)?; Ok(())
    }
    /// Original private-field store before Calendar.YEAR.
    pub fn set_year(&self, value: i32) -> Result<()> { self.set_cached(0, 1, value) }
    /// Original private-field store before Calendar.MONTH.
    pub fn set_month(&self, value: i32) -> Result<()> { self.set_cached(1, 2, value) }
    /// Original private-field store before Calendar.DAY_OF_MONTH.
    pub fn set_day(&self, value: i32) -> Result<()> { self.set_cached(2, 5, value) }
    /// Original private-field store before Calendar.HOUR_OF_DAY.
    pub fn set_hour(&self, value: i32) -> Result<()> { self.set_cached(3, 11, value) }
    /// Original private-field store before Calendar.MINUTE.
    pub fn set_minute(&self, value: i32) -> Result<()> { self.set_cached(4, 12, value) }
    /// Original private-field store before Calendar.SECOND.
    pub fn set_second(&self, value: i32) -> Result<()> { self.set_cached(5, 13, value) }
    /// Original zero-based year-day getter from the actual Calendar, not its cached private field.
    pub fn year_day(&self) -> Result<i32> { Ok(self.calendar.field(6)?.wrapping_sub(1)) }
    /// Original private store followed by the +1 Calendar field projection.
    pub fn set_year_day(&self, value: i32) -> Result<()> {
        self.update(|f| f.year_day = value); self.calendar.set_field(6, value.wrapping_add(1))?; Ok(())
    }
    /// Original zero-based weekday getter.
    pub fn week_day(&self) -> Result<i32> { Ok(self.calendar.field(7)?.wrapping_sub(1)) }
    /// Original private store followed by the +1 Calendar field projection.
    pub fn set_week_day(&self, value: i32) -> Result<()> {
        self.update(|f| f.week_day = value); self.calendar.set_field(7, value.wrapping_add(1))?; Ok(())
    }
    fn digit(input: &[u16], pos: usize, multiplier: i32) -> Result<i32> {
        let unit = input[pos];
        if !native_character_client::is_digit_char(unit) {
            return Err(illegal(&text(&format!("Parse error at pos={pos}"))));
        }
        // For the already-tested Nd property, Character.getNumericValue and digit(10)
        // use the identical shared ICU decimal value. Letters/numeric fractions never enter.
        Ok(native_character_client::digit_char(unit, 10) * multiplier)
    }
    fn check_char(input: &[u16], pos: usize, expected: u16) -> Result<()> {
        if input[pos] == expected { return Ok(()); }
        use native_string_format_client::Argument;
        let message = native_string_format_client::format(
            &text("Unexpected character 0x%02d at pos=%d.  Expected 0x%02d ('%c')."),
            &[Argument::Integer(Some(i32::from(input[pos]))), Argument::Integer(Some(pos as i32)),
                Argument::Integer(Some(i32::from(expected))), Argument::Character(Some(expected))])?;
        Err(illegal(&message))
    }
    /// Original fixed-length parser and individual prefix stores. There is no RFC3339 test
    /// adapter, ASCII-only replacement, or validation stricter than this original method.
    pub fn parse(&self, input: Option<&[u16]>) -> Result<()> {
        let input = input.ok_or_else(|| Error::Original(native_throwable_sdk::null_pointer_message(
            Some(&text("time string is null")))))?;
        if input.len() < 8 || (input.len() > 8 && input.len() < 15) {
            let mut message = text("String is too short: \""); message.extend_from_slice(input);
            message.extend(text(if input.len() < 8 { "\" Expected at least 8 characters." }
                else { "\" If there are more than 8 characters there must be at least 15." }));
            return Err(illegal(&message));
        }
        let year = Self::digit(input, 0, 1000)? + Self::digit(input, 1, 100)?
            + Self::digit(input, 2, 10)? + Self::digit(input, 3, 1)?;
        self.update(|f| f.date_clock[0] = year);
        let month = Self::digit(input, 4, 10)? + Self::digit(input, 5, 1)? - 1;
        self.update(|f| f.date_clock[1] = month);
        let day = Self::digit(input, 6, 10)? + Self::digit(input, 7, 1)?;
        self.update(|f| f.date_clock[2] = day);
        if input.len() > 8 {
            Self::check_char(input, 8, 84)?;
            self.set_all_day(false);
            for (slot, start) in [(3, 9), (4, 11), (5, 13)] {
                let value = Self::digit(input, start, 10)? + Self::digit(input, start + 1, 1)?;
                self.update(|f| f.date_clock[slot] = value);
            }
            if input.len() > 15 {
                Self::check_char(input, 15, 90)?;
                self.update(|f| f.timezone = Some(Arc::new(TIMEZONE_UTC.to_vec())));
            }
        } else {
            self.set_all_day(true);
            self.update(|f| { f.date_clock[3] = 0; f.date_clock[4] = 0; f.date_clock[5] = 0; });
        }
        self.update(|f| { f.week_day = 0; f.year_day = 0; });
        self.write_fields()
    }
    /// Original format2445 overwrites Calendar from cached fields before selecting its pattern.
    pub fn format2445(&self) -> Result<Vec<u16>> {
        self.write_fields()?;
        let pattern = if self.is_all_day() { "yyyyMMdd" }
            else if self.timezone() == TIMEZONE_UTC { "yyyyMMdd'T'HHmmss'Z'" }
            else { "yyyyMMdd'T'HHmmss" };
        let mut format = native_simple_date_format_client::SimpleDateFormat::new(Some(&text(pattern)))?;
        format.set_time_zone(&self.zone_from_field()?)?;
        Ok(format.format(self.calendar.time_in_millis())?)
    }
    /// Original error-log format uses default Locale (not FORMAT), and leaves the formatter's
    /// captured default zone intact instead of setting this Time's zone on it.
    pub fn format(&self) -> Result<Vec<u16>> {
        let locale = LocaleValue::default_value().map_err(|e| Error::Original(locale_failure(e)))?;
        let mut format = native_simple_date_format_client::SimpleDateFormat::with_locale(
            Some(&text("EEE, MMM dd, yyyy hh:mm a")), &locale)?;
        Ok(format.format(self.calendar.time_in_millis())?)
    }
}

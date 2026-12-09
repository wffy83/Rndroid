// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached LocalDateTime.now().toString() path, not a migration of java.time's class graph.
//! Clock's VM nano-adjustment is only its realtime-clock mechanism, not an Android dependency.

#[cfg(not(native_framework_libcore))]
extern crate self as native_java_time;
#[cfg(not(native_framework_libcore))]
extern crate native_throwable_sdk_owner;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use chrono::{Datelike, Timelike};
use native_time_zone_abi as timezone;
use std::{ffi::c_void, fmt};
extern "C" {
    fn native_icu_time_zone_engine_create(id: *const u16, length: i32) -> *mut c_void;
    fn native_icu_time_zone_engine_offset(
        handle: *const c_void,
        millis: f64,
        seconds: *mut i32,
    ) -> i32;
    fn native_icu_time_zone_engine_release(handle: *mut c_void);
}
struct DefaultZone(*mut c_void);
// The outcome is immutable; failure borrows remain owned until Drop, including supplier/I/O causes.
unsafe impl Send for DefaultZone {}
unsafe impl Sync for DefaultZone {}
impl Drop for DefaultZone {
    fn drop(&mut self) {
        unsafe {
            timezone::native_time_zone_default_release(self.0);
        }
    }
}
/// Original default-zone failure is retained, not replaced by UTC or an empty log timestamp.
pub struct Error {
    message: String,
    _default: Option<DefaultZone>,
}
impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DateTimeError").field(&self.message).finish()
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Error {}
fn error(message: String) -> Error {
    Error {
        message,
        _default: None,
    }
}
struct Rules(*mut c_void);
impl Drop for Rules {
    fn drop(&mut self) {
        unsafe {
            native_icu_time_zone_engine_release(self.0);
        }
    }
}
fn default_id() -> Result<String, Error> {
    let outcome = DefaultZone(unsafe { timezone::native_time_zone_default() });
    let mut view = std::mem::MaybeUninit::<timezone::View>::uninit();
    unsafe {
        timezone::native_time_zone_default_view(outcome.0, view.as_mut_ptr());
    }
    let view = unsafe { view.assume_init() };
    if view.code != 0 {
        // Do not erase the actual default supplier / IoUtils / ZoneInfo failure. Its complete
        // Throwable readout still belongs to that producer, not a fabricated DateTimeException.
        return Err(Error {
            message: format!(
                "TimeZone.getDefault failed: kind={}, detail={} (original outcome retained)",
                view.code, view.detail
            ),
            _default: Some(outcome),
        });
    }
    unsafe extern "C" fn receive(output: *mut c_void, bytes: *const u8, length: usize) {
        *output.cast::<String>() =
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, length)).to_owned();
    }
    let mut id = String::new();
    unsafe {
        timezone::native_time_zone_id(view.zone, (&mut id as *mut String).cast(), receive);
    }
    Ok(id)
}
// TimeZone.toZoneId uses ZoneId.SHORT_IDS; do not trust ICU's potentially different aliases.
fn short_id(id: &str) -> &str {
    match id {
        "EST" => "GMT-05:00",
        "HST" => "GMT-10:00",
        "MST" => "GMT-07:00",
        "ACT" => "Australia/Darwin",
        "AET" => "Australia/Sydney",
        "AGT" => "America/Argentina/Buenos_Aires",
        "ART" => "Africa/Cairo",
        "AST" => "America/Anchorage",
        "BET" => "America/Sao_Paulo",
        "BST" => "Asia/Dhaka",
        "CAT" => "Africa/Harare",
        "CNT" => "America/St_Johns",
        "CST" => "America/Chicago",
        "CTT" => "Asia/Shanghai",
        "EAT" => "Africa/Addis_Ababa",
        "ECT" => "Europe/Paris",
        "IET" => "America/Indiana/Indianapolis",
        "IST" => "Asia/Kolkata",
        "JST" => "Asia/Tokyo",
        "MIT" => "Pacific/Apia",
        "NET" => "Asia/Yerevan",
        "NST" => "Pacific/Auckland",
        "PLT" => "Asia/Karachi",
        "PNT" => "America/Phoenix",
        "PRT" => "America/Puerto_Rico",
        "PST" => "America/Los_Angeles",
        "SST" => "Pacific/Guadalcanal",
        "VST" => "Asia/Ho_Chi_Minh",
        other => other,
    }
}
/// Immutable local calendar value, kept only inside its original core-oj product.
pub struct LocalDateTime(chrono::NaiveDateTime);

impl LocalDateTime {
    /// Snapshots the original default zone, samples realtime once, then applies that zone's
    /// rules. No libc TZ or ICU global-default substitution is made.
    pub fn now() -> Result<Self, Error> {
        sample_local_date_time().map(Self)
    }

    /// ZipUtils.javaEpochToLocalDateTime uses the captured realtime instant,
    /// then ZoneId.systemDefault (TimeZone ID + SHORT_IDS + shared rules).
    /// This deliberately ignores a custom TimeZone object's offset overrides.
    pub fn fields_at_epoch_millis(millis: i64) -> Result<[i32; 6], native_handler_runtime::CallbackFailure> {
        let zone = native_time_zone_client::TimeZone::get_default()
            .map_err(|error| error.into_callback_failure())?;
        let id = zone.id();
        let offset = zone_id_offset(short_id(&id), millis)?;
        // LocalDateTime.ofEpochSecond + LocalDate.ofEpochDay, from the original
        // java.time source. Keep its full long-millisecond range; chrono's date
        // storage has a narrower range and is not a substitute for this input.
        let local_second = millis.div_euclid(1000) + i64::from(offset);
        let epoch_day = local_second.div_euclid(86400);
        let second_of_day = local_second.rem_euclid(86400);
        let mut zero_day = epoch_day + 719528 - 60;
        let mut adjust = 0;
        if zero_day < 0 {
            let cycles = (zero_day + 1) / 146097 - 1;
            adjust = cycles * 400;
            zero_day -= cycles * 146097;
        }
        let mut year = (400 * zero_day + 591) / 146097;
        let mut day = zero_day - (365 * year + year / 4 - year / 100 + year / 400);
        if day < 0 {
            year -= 1;
            day = zero_day - (365 * year + year / 4 - year / 100 + year / 400);
        }
        year += adjust;
        let march_month = (day * 5 + 2) / 153;
        let month = (march_month + 2) % 12;
        let day = day - (march_month * 306 + 5) / 10 + 1;
        year += march_month / 10;
        Ok([year as i32, month as i32, day as i32,
            (second_of_day / 3600) as i32, ((second_of_day / 60) % 60) as i32,
            (second_of_day % 60) as i32])
    }

    /// Reached `LocalDateTime.plus(millis, ChronoUnit.MILLIS)` operation on this same value.
    /// The adjustment follows zone conversion; no clock or DST rule is queried again.
    /// Other TemporalUnits and complete Java calendar-range errors are not covered here.
    pub fn plus_millis(&self, millis: i64) -> Result<Self, Error> {
        let date = if millis == 0 {
            self.0
        } else {
            self.0
                .checked_add_signed(chrono::Duration::milliseconds(millis))
                .ok_or_else(|| error("Native LocalDateTime calendar range exceeded".to_owned()))?
        };
        Ok(Self(date))
    }

    /// Original ISO representation of this immutable local date-time.
    pub fn iso_string(&self) -> String {
        format_local_date_time(&self.0)
    }
}

// Only ZoneId.systemDefault's ID/offset resolution needed by ZipUtils. Rules
// and data remain in the same shared timezone engine; no new cache or owner.
fn date_error(message: String, cause: Option<native_handler_runtime::CallbackFailure>)
    -> native_handler_runtime::CallbackFailure {
    let message = message.to_utf16_vec();
    let Some(cause) = cause else {
        return native_throwable_sdk::runtime_exception_declared_message("java.time.DateTimeException", Some(&message));
    };
    let Some(cause) = native_throwable_sdk::retained_cause(&cause) else { return cause; };
    let result = unsafe { crate::native_throwable_sdk_owner::runtime_declared_message_cause(
        "java.time.DateTimeException", Some(&message), cause) };
    let cause = match unsafe { native_throwable_reference_sdk::constructor_result(result) } {
        Ok(original) => original.into_cause(), Err(original) => original.into_cause(),
    };
    let readout = cause.readout;
    unsafe { native_handler_runtime::CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: cause.context, destroy: cause.release, describe: cause.describe },
        readout, thread_death: readout.operations.thread_death, print_stack: None,
    }) }
}
fn offset_id(value: &str) -> Result<i32, native_handler_runtime::CallbackFailure> {
    if value == "Z" { return Ok(0); }
    let mut units = value.to_utf16_vec();
    if units.len() == 2 { units.insert(1, u16::from(b'0')); }
    let normalized = String::from_utf16_lossy(&units);
    let fail = |reason: &str| date_error(format!("Invalid ID for ZoneOffset, {reason}: {normalized}"), None);
    let bytes = &units;
    let number = |index: usize, colon: bool| -> Result<i32, native_handler_runtime::CallbackFailure> {
        if colon && bytes[index - 1] != u16::from(b':') { return Err(fail("colon not found when expected")); }
        if !(48..=57).contains(&bytes[index]) || !(48..=57).contains(&bytes[index + 1]) {
            return Err(fail("non numeric characters found"));
        }
        Ok(i32::from(bytes[index] - 48) * 10 + i32::from(bytes[index + 1] - 48))
    };
    let (hour, minute, second) = match bytes.len() {
        3 => (number(1, false)?, 0, 0),
        5 => (number(1, false)?, number(3, false)?, 0),
        6 => (number(1, false)?, number(4, true)?, 0),
        7 => (number(1, false)?, number(3, false)?, number(5, false)?),
        9 => (number(1, false)?, number(4, true)?, number(7, true)?),
        _ => return Err(fail("invalid format")),
    };
    let sign = match bytes[0] { 43 => 1, 45 => -1, _ => return Err(fail("plus/minus not found when expected")) };
    for (name, actual, limit) in [("hours", hour, 18), ("minutes", minute, 59), ("seconds", second, 59)] {
        if actual > limit {
            return Err(date_error(format!("Zone offset {name} not in valid range: value {} is not in the range -{limit} to {limit}", actual * sign), None));
        }
    }
    if hour == 18 && (minute | second) != 0 {
        return Err(date_error("Zone offset not in valid range: -18:00 to +18:00".to_owned(), None));
    }
    Ok(sign * (hour * 3600 + minute * 60 + second))
}
fn zone_id_offset(id: &str, millis: i64) -> Result<i32, native_handler_runtime::CallbackFailure> {
    if id.encode_utf16().count() <= 1 || id.starts_with(['+', '-']) { return offset_id(id); }
    let prefix = if id.starts_with("UTC") || id.starts_with("GMT") { 3 }
        else if id.starts_with("UT") { 2 } else { 0 };
    if prefix != 0 {
        if id.len() == prefix { return Ok(0); }
        if matches!(id.as_bytes()[prefix], b'+' | b'-') {
            return offset_id(&id[prefix..]).map_err(|cause| {
                // The original catch is DateTimeException only. An OOME or
                // another failed constructor completion escapes without wrapping.
                let matches = unsafe { native_throwable_sdk::borrowed_readout(&cause)
                    .and_then(|value| value.root()).and_then(|root| root.description.as_ref())
                    .map_or(false, |value| value.class_name() == Some("java.time.DateTimeException")) };
                if matches { date_error(format!("Invalid ID for offset-based ZoneId: {id}"), Some(cause)) }
                else { cause }
            });
        }
    }
    if id.len() < 2 || !id.bytes().enumerate().all(|(index, c)| c.is_ascii_alphabetic()
        || (index != 0 && (c.is_ascii_digit() || b"/~._+-".contains(&c)))) {
        return Err(date_error(format!("Invalid ID for region-based ZoneId, invalid format: {id}"), None));
    }
    let units = id.to_utf16_vec();
    let rules = Rules(unsafe { native_icu_time_zone_engine_create(units.as_ptr(), units.len() as i32) });
    if rules.0.is_null() {
        return Err(native_throwable_sdk::runtime_exception_declared_message(
            "java.time.zone.ZoneRulesException", Some(&format!("Unknown time-zone ID: {id}").to_utf16_vec())));
    }
    rules_offset(&rules, id, millis).map_err(|error| date_error(error.message, None))
}

fn sample_local_date_time() -> Result<chrono::NaiveDateTime, Error> {
    let id = default_id()?;
    let units: Vec<u16> = short_id(&id).to_utf16_vec();
    let rules = Rules(unsafe { native_icu_time_zone_engine_create(units.as_ptr(), units.len() as i32) });
    if rules.0.is_null() { return Err(error(format!("Unknown time-zone ID: {id}"))); }
    let now = chrono::Utc::now();
    let offset = rules_offset(&rules, &id, now.timestamp_millis())?;
    now.naive_utc().checked_add_signed(chrono::Duration::seconds(i64::from(offset)))
        .ok_or_else(|| error("Native LocalDateTime calendar range exceeded".to_owned()))
}
fn rules_offset(rules: &Rules, id: &str, millis: i64) -> Result<i32, Error> {
    let mut offset = 0;
    let code = unsafe { native_icu_time_zone_engine_offset(rules.0, millis as f64, &mut offset) };
    if code != 0 { return Err(error(format!("ICU rules offset query failed for {id}: {code}"))); }
    if !(-64800..=64800).contains(&offset) {
        return Err(error(format!("Zone offset not in valid range: {offset}")));
    }
    Ok(offset)
}

fn format_local_date_time(date: &chrono::NaiveDateTime) -> String {
    let year = date.year();
    let year = if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else if year < 0 {
        format!("-{:04}", -year)
    } else {
        format!("+{year}")
    };
    let mut text = format!(
        "{year}-{:02}-{:02}T{:02}:{:02}",
        date.month(),
        date.day(),
        date.hour(),
        date.minute()
    );
    let nano = date.nanosecond();
    if date.second() != 0 || nano != 0 {
        text.push_str(&format!(":{:02}", date.second()));
    }
    if nano != 0 {
        if nano % 1_000_000 == 0 {
            text.push_str(&format!(".{:03}", nano / 1_000_000));
        } else if nano % 1000 == 0 {
            text.push_str(&format!(".{:06}", nano / 1000));
        } else {
            text.push_str(&format!(".{nano:09}"));
        }
    }
    text
}

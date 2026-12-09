// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Calendar.getWeekDataForRegion and constructor setWeekData/fw selection.
//! Data and missing-region fallback use the original shared Bundle, with ULocale owning
//! region inference. The selected Calendar factory uses the same owner and shared ICU4C.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(not(native_icu_date_core))]
mod full {
#[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use native_icu_resource_bundle_client::{Access, Error};
use native_icu_ulocale_abi as locale;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::{ffi::c_void, mem::MaybeUninit, ptr};
static WEEK_DATA_CACHE: Lazy<Mutex<HashMap<Vec<u16>, [i32; 6]>>> =
    Lazy::new(|| Mutex::new(HashMap::new()));
struct Outcome {
    region: *mut c_void,
    resources: Access,
    error: Option<Error>,
    region_error: i32,
    short_vector: Option<usize>,
    fields: [i32; 6],
}
#[repr(C)]
pub struct View {
    /// 0 success, 1 ULocale, 2 Bundle, 3 resource query, 4 allocation, 5 short vector.
    pub code: i32,
    pub detail: i32,
    pub query_code: i32,
    pub source: *const c_void,
    pub fields: [i32; 6],
}
fn units(s: &str) -> Vec<u16> { s.to_utf16_vec() }
impl Outcome {
    fn new() -> Self { Self { region: ptr::null_mut(), resources: Access::default(),
        error: None, region_error: 0, short_vector: None, fields: [0; 6] } }
    unsafe fn read(&mut self, region: &[u16]) {
        if let Some(fields) = WEEK_DATA_CACHE.lock().get(region).copied() {
            self.fields = fields;
            return;
        }
        self.error = (|| -> Result<(), Error> {
            let root = self.resources.open(&units("supplementalData"), 0)?;
            let table = self.resources.get(root, &units("weekData"))?;
            let selected = match self.resources.get(table, region) {
                Ok(found) => found,
                Err(e) if e.is_missing() && region != units("001") =>
                    self.resources.get(table, &units("001"))?,
                Err(e) => return Err(e),
            };
            let values = self.resources.vector(selected)?;
            // ICU4J accesses exactly the first six entries, with no ICU4C-style validation
            // or conversion of missing data into a success warning/default week.
            if values.len() < 6 { self.short_vector = Some(values.len()); }
            else {
                self.fields.copy_from_slice(&values[..6]);
                // Original cache publishes only a complete successful vector; construction
                // and resource cleanup remain outside this short cache lock.
                WEEK_DATA_CACHE.lock().insert(region.to_vec(), self.fields);
            }
            Ok(())
        })().err();
        self.resources.finish();
    }
}
/// Original public region getter constructs WeekData directly, not a default Calendar.
/// # Safety
/// Non-null region is readable for length UTF-16 units; null selects original "001".
#[no_mangle]
pub unsafe extern "C" fn native_icu_calendar_week_for_region(region: *const u16,
    length: usize) -> *mut c_void {
    let mut r = Outcome::new();
    r.read(if region.is_null() { &[48,48,49] } else { std::slice::from_raw_parts(region, length) });
    Box::into_raw(Box::new(r)).cast()
}
/// Original constructor week-data phase: inferred region, 001 if empty, then exact fw override.
/// Not getInstance: timezone selection, calendar type and object construction are separate.
/// # Safety
/// Name is readable and borrowed from a successful ULocale conversion for this call.
#[no_mangle]
pub unsafe extern "C" fn native_icu_calendar_constructor_week(name: *const u16,
    length: usize) -> *mut c_void {
    let mut r = Outcome::new();
    r.region = locale::native_icu_ulocale_supplemental_region(name, length, true);
    let mut view = MaybeUninit::uninit();
    locale::native_icu_ulocale_view(r.region, view.as_mut_ptr());
    let view = view.assume_init();
    if view.code != 0 { r.region_error = view.code; }
    else {
        let region = std::slice::from_raw_parts(view.name.data, view.name.length);
        r.read(if region.is_empty() { &[48,48,49] } else { region });
        if r.error.is_none() && r.short_vector.is_none() {
            unsafe extern "C" fn fw(c: *mut c_void, p: *const u16, n: usize) {
                let value = std::slice::from_raw_parts(p,n);
                for (i, word) in ["sun","mon","tue","wed","thu","fri","sat"].iter().enumerate() {
                    if value == units(word) { *c.cast::<i32>() = i as i32 + 1; break; }
                }
            }
            locale::native_icu_ulocale_keyword_value(name, length, [102,119].as_ptr(), 2,
                (&mut r.fields[0] as *mut i32).cast(), fw);
        }
    }
    Box::into_raw(Box::new(r)).cast()
}
/// # Safety
/// Result is live and output writable; source is borrowed until release.
#[no_mangle]
pub unsafe extern "C" fn native_icu_calendar_week_view(result: *const c_void, output: *mut View) {
    let r = &*result.cast::<Outcome>();
    let mut v = View { code: 0, detail: 0, query_code: 0, source: ptr::null(), fields: r.fields };
    if r.region_error != 0 { v.code=1; v.detail=r.region_error; v.source=r.region; }
    else if let Some(e) = &r.error {
        match e {
            Error::Bundle(p) => { v.code=2; v.source=*p; },
            Error::Query { code, detail } => { v.code=3; v.query_code=*code; v.detail=*detail; },
            Error::Allocation => v.code=4,
        }
    } else if let Some(n) = r.short_vector { v.code=5; v.detail=n as i32; }
    *output=v;
}
/// # Safety
/// Exclusively borrow result; transfer the owned original error to its original consumer.
#[no_mangle]
pub unsafe extern "C" fn native_icu_calendar_week_take_error(result: *mut c_void) -> *mut c_void {
    let r = &*result.cast::<Outcome>();
    if let Some(e) = &r.error { e.take_data_error() }
    else if !r.region.is_null() { locale::native_icu_ulocale_take_data_error(r.region) }
    else { ptr::null_mut() }
}
/// # Safety
/// Exclusively borrow result; handle each original failure before requesting another step.
#[no_mangle]
pub unsafe extern "C" fn native_icu_calendar_week_cleanup_next(result: *mut c_void,
    failure: *mut locale::Failure) -> bool {
    let r = &mut *result.cast::<Outcome>();
    r.resources.cleanup(failure) || (!r.region.is_null() && locale::native_icu_ulocale_cleanup_next(r.region, failure))
}
/// # Safety
/// Result is exclusively owned. False retains it for original cleanup; true consumes it.
#[no_mangle]
pub unsafe extern "C" fn native_icu_calendar_week_release(result: *mut c_void) -> bool {
    let p = result.cast::<Outcome>();
    if !(*p).resources.drained() || (!(*p).region.is_null() &&
        !locale::native_icu_ulocale_result_drained((*p).region)) { return false; }
    (*p).resources.release();
    if !(*p).region.is_null() { assert!(locale::native_icu_ulocale_result_release((*p).region)); }
    drop(Box::from_raw(p)); true
}
}

#[cfg(native_icu_date_core)]
mod selected {
    #[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use native_block_guard_abi as guard;
    use native_icu_ulocale_abi as locale;
    use native_icu_ulocale_owner::DateLocaleError;
    use native_icu_time_zone_abi as zone;
    use native_locale_client::LocaleValue;
    use once_cell::sync::Lazy;
    use parking_lot::Mutex;
    use std::{collections::HashMap, ffi::{c_char, c_void, CString}, mem::MaybeUninit, ptr, sync::Arc};
    // This is the original Calendar WEEK_DATA_CACHE, not a second resource/data cache.
    static WEEK_DATA_CACHE: Lazy<Mutex<HashMap<Vec<u16>, [i32; 6]>>> =
        Lazy::new(|| Mutex::new(HashMap::new()));
    extern "C" {
        fn ures_openDirect_72(path: *const c_char, name: *const c_char, status: *mut i32) -> *mut c_void;
        fn ures_getByKey_72(bundle: *const c_void, key: *const c_char,
            fill: *mut c_void, status: *mut i32) -> *mut c_void;
        fn ures_getIntVector_72(bundle: *const c_void, length: *mut i32, status: *mut i32) -> *const i32;
        fn ures_close_72(bundle: *mut c_void);
        fn ucal_open_72(zone: *const u16, length: i32, locale: *const c_char,
            kind: i32, status: *mut i32) -> *mut c_void;
        fn ucal_getAttribute_72(calendar: *const c_void, attribute: i32) -> i32;
        fn ucal_setAttribute_72(calendar: *mut c_void, attribute: i32, value: i32);
        fn ucal_setTimeZone_72(calendar: *mut c_void, zone: *const u16, length: i32,
            status: *mut i32);
        fn ucal_setMillis_72(calendar: *mut c_void, millis: f64, status: *mut i32);
        fn ucal_close_72(calendar: *mut c_void);
    }
    struct Resource(*mut c_void);
    impl Drop for Resource { fn drop(&mut self) {
        if !self.0.is_null() { unsafe { ures_close_72(self.0) }; }
    } }
    #[repr(C)]
    pub struct View { pub code: i32, pub detail: i32, pub query_code: i32,
        pub source: *const c_void, pub fields: [i32; 6] }
    struct Outcome { fields: [i32; 6], detail: i32, failure: MaybeUninit<guard::Failure>,
        has_failure: bool, transferred: bool }
    impl Outcome {
        fn new() -> Self { Self { fields: [0; 6], detail: 0, failure: MaybeUninit::uninit(),
            has_failure: false, transferred: false } }
        fn fail(&mut self, code: i32, name: &[u16]) {
            self.detail = code;
            if let Some(error) = DateLocaleError::icu(code, name).take_original_failure() {
                self.failure.write(error); self.has_failure = true;
            }
        }
        unsafe fn read(&mut self, region: &[u16]) {
            if let Some(fields) = WEEK_DATA_CACHE.lock().get(region).copied() {
                self.fields = fields; return;
            }
            let name = match CString::new(String::from_utf16_lossy(region)) {
                Ok(name) => name, Err(_) => { self.fail(1, region); return; }
            };
            let mut status = 0;
            let root = Resource(ures_openDirect_72(ptr::null(), b"supplementalData\0".as_ptr().cast(), &mut status));
            if status > 0 { self.fail(status, region); return; }
            let table = Resource(ures_getByKey_72(root.0, b"weekData\0".as_ptr().cast(), ptr::null_mut(), &mut status));
            if status > 0 { self.fail(status, region); return; }
            let mut selected = Resource(ures_getByKey_72(table.0, name.as_ptr(), ptr::null_mut(), &mut status));
            // Only the original first MissingResourceException is caught, not every ICU error.
            if status == 2 && region != [48, 48, 49] {
                status = 0;
                selected = Resource(ures_getByKey_72(table.0, b"001\0".as_ptr().cast(), ptr::null_mut(), &mut status));
            }
            if status > 0 { self.fail(status, region); return; }
            let mut length = 0;
            let values = ures_getIntVector_72(selected.0, &mut length, &mut status);
            if status > 0 { self.fail(status, region); return; }
            if length < 6 {
                self.detail = 8;
                self.failure.write(native_throwable_reference_sdk::array_index_out_of_bounds(length)
                    .map_or_else(|e| e.into_original(), |e| e.into_original()));
                self.has_failure = true; return;
            }
            self.fields.copy_from_slice(std::slice::from_raw_parts(values, 6));
            let mut cache = WEEK_DATA_CACHE.lock();
            if cache.try_reserve(1).is_err() { drop(cache); self.fail(7, region); return; }
            cache.insert(region.to_vec(), self.fields);
        }
    }
    impl Drop for Outcome { fn drop(&mut self) {
        if self.has_failure && !self.transferred {
            let error = unsafe { self.failure.assume_init_read() };
            if let Some(destroy) = error.destroy { unsafe { destroy(error.payload) }; }
        }
    } }
    // ABI-EXISTING: original six-field region WeekData, including 001 catch fallback.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_calendar_week_for_region(region: *const u16,
        length: usize) -> *mut c_void {
        let mut result = Box::new(Outcome::new());
        result.read(if region.is_null() { &[48, 48, 49] }
            else { std::slice::from_raw_parts(region, length) });
        Box::into_raw(result).cast()
    }
    // ABI-EXISTING: original inferred rg/country then fw, no global ICU default mutation.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_calendar_constructor_week(name: *const u16,
        length: usize) -> *mut c_void {
        let mut result = Box::new(Outcome::new());
        let region = locale::native_icu_ulocale_supplemental_region(name, length, true);
        let mut view = MaybeUninit::uninit(); locale::native_icu_ulocale_view(region, view.as_mut_ptr());
        let view = view.assume_init();
        if view.code == 100 {
            // ULocale already owns the real cause. Move it before releasing its
            // outcome; do not capture a second OOME from the status projection.
            result.detail = if view.detail == 0 { view.code } else { view.detail };
            let original = locale::native_icu_ulocale_take_data_error(region).cast::<guard::Failure>();
            if !original.is_null() {
                result.failure.write(ptr::read(original)); result.has_failure = true;
            }
        } else if view.code != 0 {
            result.detail = if view.detail == 0 { view.code } else { view.detail };
        }
        else {
            let region = if view.name.length == 0 { &[48,48,49][..] }
                else { std::slice::from_raw_parts(view.name.data, view.name.length) };
            result.read(region);
            if result.detail == 0 {
                let name = std::slice::from_raw_parts(name, length);
                if let Some(fw) = native_icu_locale_id::keyword_value(name, &[102,119]) {
                    for (index, word) in ["sun", "mon", "tue", "wed", "thu", "fri", "sat"].iter().enumerate() {
                        if fw.iter().copied().eq(word.encode_utf16()) { result.fields[0] = index as i32 + 1; break; }
                    }
                }
            }
        }
        locale::native_icu_ulocale_result_release(region);
        Box::into_raw(result).cast()
    }
    // ABI-EXISTING: Native code100 source is borrowed guard, never a Bundle cast.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_calendar_week_view(result: *const c_void, output: *mut View) {
        let result = &*result.cast::<Outcome>();
        *output = View { code: if result.has_failure { 100 } else if result.detail != 0 { 3 } else { 0 },
            detail: result.detail, query_code: 0, fields: result.fields,
            source: if result.has_failure && !result.transferred { result.failure.as_ptr().cast() }
                else { ptr::null() } };
    }
    // ABI-EXISTING: same Outcome slot; caller reads once before release.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_calendar_week_take_error(result: *mut c_void) -> *mut c_void {
        let result = &mut *result.cast::<Outcome>();
        if !result.has_failure || result.transferred { return ptr::null_mut(); }
        result.transferred = true; result.failure.as_mut_ptr().cast()
    }
    // ABI-EXISTING: ures_close has no error/JavaCleaner interface.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_calendar_week_cleanup_next(_result: *mut c_void,
        _failure: *mut locale::Failure) -> bool { false }
    // ABI-EXISTING: all shared resources closed at their original read scope.
    #[no_mangle]
    pub unsafe extern "C" fn native_icu_calendar_week_release(result: *mut c_void) -> bool {
        drop(Box::from_raw(result.cast::<Outcome>())); true
    }

    /// The original Calendar instance, with its concrete engine and captured zone references.
    /// It lives only in the shared I18n owner; libcore does not copy Calendar/default state.
    pub struct Calendar {
        calendar: *mut c_void,
        first_zone: *mut c_void,
        zone: *mut c_void,
        week: *mut c_void,
        locale: Arc<Vec<u16>>,
    }
    impl Calendar {
        fn new(locale: Arc<Vec<u16>>) -> Self {
            Self { calendar: ptr::null_mut(), first_zone: ptr::null_mut(),
                zone: ptr::null_mut(), week: ptr::null_mut(), locale }
        }
        /// Returns this constructed Calendar's first-day field, after type/ISO selection.
        pub fn first_day_of_week(&self) -> i32 {
            unsafe { ucal_getAttribute_72(self.calendar, 1) }
        }
        /// Returns this constructed Calendar's minimal-days field.
        pub fn minimal_days_in_first_week(&self) -> i32 {
            unsafe { ucal_getAttribute_72(self.calendar, 2) }
        }
        /// Borrow this same original Calendar's captured zone ID. No default
        /// lookup or replacement Calendar is performed by a date formatter.
        pub fn captured_time_zone_id(&self) -> Result<Vec<u16>, DateLocaleError> {
            unsafe {
                let mut view = MaybeUninit::uninit();
                zone::native_icu_timezone_result_view(self.zone, view.as_mut_ptr());
                let view = view.assume_init();
                copy_zone_id(view.zone).map_err(|()| DateLocaleError::icu(7, &self.locale))
            }
        }
        /// Same-platform ICU4C language borrow, limited to this retained
        /// original Calendar. The receiving formatter copies its engine state.
        pub fn with_icu_calendar<T>(&self, read: impl FnOnce(*const c_void) -> T) -> T {
            read(self.calendar)
        }
        fn fail(self, code: i32, original: Option<guard::Failure>) -> CalendarError {
            CalendarError { code, original, conversion: None, _calendar: Some(self) }
        }
        fn icu_error(self, status: i32) -> CalendarError {
            let original = DateLocaleError::icu(status, &self.locale).take_original_failure();
            self.fail(status, original)
        }
        unsafe fn acquire_zone(&mut self, first: bool) -> Result<zone::Reference, i32> {
            let result = zone::native_icu_timezone_for_ulocale(self.locale.as_ptr(), self.locale.len());
            if first { self.first_zone = result; } else { self.zone = result; }
            if result.is_null() { return Err(-1); }
            let mut view = MaybeUninit::uninit();
            zone::native_icu_timezone_result_view(result, view.as_mut_ptr());
            let view = view.assume_init();
            if view.code != 0 { return Err(view.code); }
            if view.zone.object.is_null() || view.zone.operations.is_null() { return Err(-1); }
            Ok(view.zone)
        }
        unsafe fn zone_error(self, code: i32, first: bool) -> CalendarError {
            let result = if first { self.first_zone } else { self.zone };
            let original = if code == 100 && !result.is_null() {
                let failure = zone::native_icu_timezone_result_take_data_error(result)
                    .cast::<guard::Failure>();
                if failure.is_null() { None } else { Some(ptr::read(failure)) }
            } else { None };
            self.fail(code, original)
        }
    }
    impl Drop for Calendar {
        fn drop(&mut self) { unsafe {
            if !self.calendar.is_null() { ucal_close_72(self.calendar); }
            if !self.week.is_null() { native_icu_calendar_week_release(self.week); }
            if !self.zone.is_null() { zone::native_icu_timezone_result_release(self.zone); }
            if !self.first_zone.is_null() { zone::native_icu_timezone_result_release(self.first_zone); }
        } }
    }

    /// A construction failure retaining the same producer-issued Throwable and phase leases.
    pub struct CalendarError {
        code: i32,
        original: Option<guard::Failure>,
        conversion: Option<DateLocaleError>,
        _calendar: Option<Calendar>,
    }
    impl CalendarError {
        fn conversion(error: DateLocaleError) -> Self {
            Self { code: error.code, original: None, conversion: Some(error), _calendar: None }
        }
        /// Returns the original diagnostic condition; it is not a Throwable-class classifier.
        pub fn code(&self) -> i32 { self.code }
        /// Borrows the producer's actual context/ops while this failure is owned.
        pub fn exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
            if let Some(original) = &self.original {
                unsafe { original.readout.cast::<native_throwable_print_abi::BorrowedException>()
                    .as_ref().copied() }
            } else { self.conversion.as_ref().and_then(DateLocaleError::exception_readout) }
        }
        /// Transfers the original guard once; subsequent destruction releases only the phase.
        pub fn take_original_failure(&mut self) -> Option<guard::Failure> {
            self.original.take().or_else(|| self.conversion.as_mut()
                .and_then(DateLocaleError::take_original_failure))
        }
    }
    impl std::fmt::Debug for CalendarError {
        fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(out, "ICU Calendar original construction failure {}", self.code)
        }
    }
    impl Drop for CalendarError {
        fn drop(&mut self) {
            if let Some(original) = self.original.take() {
                if let Some(destroy) = original.destroy { unsafe { destroy(original.payload) }; }
            }
        }
    }

    fn current_time_millis() -> i64 {
        let mut now = libc::timeval { tv_sec: 0, tv_usec: 0 };
        unsafe { libc::gettimeofday(&mut now, ptr::null_mut()); }
        #[allow(clippy::unnecessary_cast)]
        let millis = (now.tv_sec as i64).wrapping_mul(1000)
            .wrapping_add(now.tv_usec as i64 / 1000);
        millis
    }
    unsafe fn copy_zone_id(reference: zone::Reference) -> Result<Vec<u16>, ()> {
        // API: M:android.icu.util.TimeZone#getID()
        unsafe extern "C" fn copy_id(context: *mut c_void, units: *const u16, length: usize) {
            let out = &mut *context.cast::<(Vec<u16>, bool)>();
            out.1 = out.0.try_reserve(length).is_ok();
            if out.1 && length != 0 {
                out.0.extend_from_slice(std::slice::from_raw_parts(units, length));
            }
        }
        let mut id = (Vec::<u16>::new(), true);
        ((*reference.operations).id)(reference.object,
            (&mut id as *mut (Vec<u16>, bool)).cast(), copy_id);
        if id.1 { Ok(id.0) } else { Err(()) }
    }
    fn calendar_locale(name: &[u16]) -> Result<(CString, i32, bool), i32> {
        // CalType is the original closed Calendar type list. UNKNOWN falls back to
        // Gregorian even in a region whose normal default calendar is not Gregorian.
        const TYPES: [&str; 18] = ["gregorian", "iso8601", "buddhist", "chinese", "coptic",
            "dangi", "ethiopic", "ethiopic-amete-alem", "hebrew", "indian", "islamic",
            "islamic-civil", "islamic-rgsa", "islamic-tbla", "islamic-umalqura",
            "japanese", "persian", "roc"];
        let value = native_icu_locale_id::keyword_value(name, &[99,97,108,101,110,100,97,114]);
        let matches = |value: &[u16], kind: &str| value.iter().copied()
            .map(|c| if (65..=90).contains(&c) { c + 32 } else { c })
            .eq(kind.bytes().map(u16::from));
        let iso = value.as_ref().map_or(false, |value| matches(value, "iso8601"));
        let gregorian = value.as_ref().map_or(false, |value|
            matches(value, "gregorian") || !TYPES.iter().any(|kind| matches(value, kind)));
        let mut bytes = Vec::new();
        bytes.try_reserve(name.len().saturating_add(1)).map_err(|_| 7)?;
        for &unit in name {
            // The original ULocale name producer is ASCII. A violation is an
            // unknown producer/protocol failure, not a guessed allocation/IAE.
            if unit == 0 || unit > 0x7f { return Err(-1); }
            bytes.push(unit as u8);
        }
        if let Some(at) = bytes.iter().position(|b| *b == b'@') {
            for item in bytes[at + 1..].split_mut(|b| *b == b';') {
                if item.starts_with(b"calendar=") { item[9..].make_ascii_lowercase(); }
            }
        }
        let locale = CString::new(bytes).map_err(|_| -1)?;
        // ISO8601 in ICU4J is a GregorianCalendar with an explicit MON/4 override.
        Ok((locale, i32::from(gregorian || iso), iso))
    }

    /// Original Calendar.getInstance(Locale), through the shared I18n owner.
    /// The caller borrows a non-null Locale; each captured default-zone reference,
    /// concrete Calendar and original failure remains protected by its owner lease.
    pub fn get_instance_for_locale(locale: &LocaleValue) -> Result<Calendar, CalendarError> {
        let name = native_icu_ulocale_owner::date_locale_name(locale)
            .map_err(CalendarError::conversion)?;
        construct_for_name(name)
    }

    fn construct_for_name(name: Arc<Vec<u16>>) -> Result<Calendar, CalendarError> {
        let mut result = Calendar::new(name);
        unsafe {
            // getInstanceInternal captures its zone before createInstance resolves another.
            let first_zone = match result.acquire_zone(true) {
                Ok(zone) => zone, Err(code) => return Err(result.zone_error(code, true)),
            };
            let second_zone = match result.acquire_zone(false) {
                Ok(zone) => zone, Err(code) => return Err(result.zone_error(code, false)),
            };
            let (locale, kind, iso) = match calendar_locale(&result.locale) {
                Ok(locale) => locale, Err(code) => return Err(result.icu_error(code)),
            };
            result.week = native_icu_calendar_constructor_week(result.locale.as_ptr(), result.locale.len());
            let mut week = MaybeUninit::uninit();
            native_icu_calendar_week_view(result.week, week.as_mut_ptr());
            let week = week.assume_init();
            if week.code != 0 {
                let original = if week.code == 100 {
                    let failure = native_icu_calendar_week_take_error(result.week).cast::<guard::Failure>();
                    if failure.is_null() { None } else { Some(ptr::read(failure)) }
                } else { None };
                return Err(result.fail(week.code, original));
            }
            let id = match copy_zone_id(second_zone) {
                Ok(id) => id, Err(()) => return Err(result.icu_error(7)),
            };
            let mut status = 0;
            result.calendar = ucal_open_72(id.as_ptr(), id.len() as i32, locale.as_ptr(), kind, &mut status);
            if status > 0 { return Err(result.icu_error(status)); }
            if result.calendar.is_null() { return Err(result.fail(-1, None)); }
            // Calendar's constructor applies the original cached week data and fw before
            // the concrete constructor's current-time initialization.
            ucal_setAttribute_72(result.calendar, 1, week.fields[0]);
            ucal_setAttribute_72(result.calendar, 2, week.fields[1]);
            status = 0;
            ucal_setMillis_72(result.calendar, current_time_millis() as f64, &mut status);
            if status > 0 { return Err(result.icu_error(status)); }
            if iso {
                // createInstance's ISO override follows the Gregorian constructor clock.
                ucal_setAttribute_72(result.calendar, 1, 2);
                ucal_setAttribute_72(result.calendar, 2, 4);
            }
            let id = match copy_zone_id(first_zone) {
                Ok(id) => id, Err(()) => return Err(result.icu_error(7)),
            };
            status = 0;
            ucal_setTimeZone_72(result.calendar, id.as_ptr(), id.len() as i32, &mut status);
            if status > 0 { return Err(result.icu_error(status)); }
            // setTimeZone retains the first captured reference, not a third default lookup.
            zone::native_icu_timezone_result_release(result.zone);
            result.zone = result.first_zone;
            result.first_zone = ptr::null_mut();
            status = 0;
            ucal_setMillis_72(result.calendar, current_time_millis() as f64, &mut status);
            if status > 0 { return Err(result.icu_error(status)); }
            native_icu_calendar_week_release(result.week);
            result.week = ptr::null_mut();
            Ok(result)
        }
    }

    /// ExtendedCalendar's explicit Gregorian selection, before any pattern getter runs.
    pub fn gregorian_for_locale(locale: &LocaleValue) -> Result<Calendar, CalendarError> {
        extern "C" {
            fn uloc_setKeywordValue_72(key: *const c_char, value: *const c_char,
                name: *mut c_char, capacity: i32, status: *mut i32) -> i32;
        }
        let name = native_icu_ulocale_owner::date_locale_name(locale)
            .map_err(CalendarError::conversion)?;
        let mut bytes = Vec::new();
        bytes.try_reserve(name.len() + 32).map_err(|_|
            CalendarError::conversion(DateLocaleError::icu(7, &name)))?;
        for &unit in name.iter() {
            if unit > 127 || unit == 0 {
                return Err(CalendarError::conversion(DateLocaleError::icu(-1, &name)));
            }
            bytes.push(unit as u8);
        }
        bytes.resize(name.len() + 32, 0);
        let mut status = 0;
        let length = unsafe { uloc_setKeywordValue_72(b"calendar\0".as_ptr().cast(),
            b"gregorian\0".as_ptr().cast(), bytes.as_mut_ptr().cast(), bytes.len() as i32,
            &mut status) };
        if status > 0 { return Err(CalendarError::conversion(DateLocaleError::icu(status, &name))); }
        let mut selected = Vec::new();
        selected.try_reserve(length as usize).map_err(|_|
            CalendarError::conversion(DateLocaleError::icu(7, &name)))?;
        selected.extend(bytes[..length as usize].iter().map(|unit| u16::from(*unit)));
        construct_for_name(Arc::new(selected))
    }

    struct PatternData {
        patterns: Vec<Option<Vec<u16>>>,
        // PatternData reads these before publication even though LONG selects only patterns[1].
        _overrides: Vec<Option<Vec<u16>>>,
        _at_time: Vec<Option<Vec<u16>>>,
    }
    static PATTERN_CACHE: Lazy<Mutex<HashMap<Vec<u16>, Arc<PatternData>>>> =
        Lazy::new(|| Mutex::new(HashMap::new()));
    extern "C" {
        fn ures_openNoDefault_72(path: *const c_char, locale: *const c_char, status: *mut i32) -> *mut c_void;
        fn ures_getByKeyWithFallback_72(bundle: *const c_void, key: *const c_char,
            fill: *mut c_void, status: *mut i32) -> *mut c_void;
        fn ures_getByIndex_72(bundle: *const c_void, index: i32, fill: *mut c_void,
            status: *mut i32) -> *mut c_void;
        fn ures_getString_72(bundle: *const c_void, length: *mut i32, status: *mut i32) -> *const u16;
        fn ures_getSize_72(bundle: *const c_void) -> i32;
        fn ures_getType_72(bundle: *const c_void) -> i32;
        fn ures_getLocaleByType_72(bundle: *const c_void, kind: i32, status: *mut i32) -> *const c_char;
        fn uloc_addLikelySubtags_72(locale: *const c_char, output: *mut c_char,
            capacity: i32, status: *mut i32) -> i32;
    }
    fn resource_error(status: i32, name: &[u16], key: &str) -> DateLocaleError {
        if status != 2 { return DateLocaleError::icu(status, name); }
        if key.is_empty() {
            let message = format!("Could not find the bundle android/icu/impl/data/icudt72b/{}.res",
                String::from_utf16_lossy(&native_icu_locale_id::base_name(name)));
            return DateLocaleError::from_original(native_throwable_reference_sdk::missing_resource(
                Some(&message.to_utf16_vec()), Some(&[]), Some(&[]))
                .map_or_else(|error| error.into_original(), |value| value.into_original()));
        }
        if key != "calendar/gregorian/DateTimePatterns" {
            // Only this actual getWithFallback throw site is identified here. A native
            // status from a different getter does not declare its Java exception class.
            return DateLocaleError::icu(status, name);
        }
        // This selected getWithFallback is invoked on the root ResourceTable (type 2,
        // null key). Its message and className/key fields are the original Java throw site.
        let message = "Can't find resource for bundle android.icu.impl.ICUResourceBundleImpl$ResourceTable, key 2";
        let message: Vec<u16> = message.to_utf16_vec();
        let key: Vec<u16> = key.to_utf16_vec();
        DateLocaleError::from_original(native_throwable_reference_sdk::missing_resource(
            Some(&message), Some(&key), None)
            .map_or_else(|error| error.into_original(), |value| value.into_original()))
    }
    fn is_missing(error: &DateLocaleError) -> bool {
        let Some(readout) = error.exception_readout() else { return false; };
        let Some(root) = (unsafe { readout.root() }) else { return false; };
        unsafe { root.description.as_ref() }.and_then(|description| description.catch_membership())
            == Some(native_throwable_text_abi::CatchMembership::MissingResource)
    }
    unsafe fn resource_string(bundle: &Resource, name: &[u16], key: &str)
        -> Result<Vec<u16>, DateLocaleError> {
        let mut status = 0; let mut length = 0;
        let units = ures_getString_72(bundle.0, &mut length, &mut status);
        if status > 0 { return Err(resource_error(status, name, key)); }
        let mut value = Vec::new();
        value.try_reserve(length as usize).map_err(|_| DateLocaleError::icu(7, name))?;
        if length != 0 { value.extend_from_slice(std::slice::from_raw_parts(units, length as usize)); }
        Ok(value)
    }
    unsafe fn read_patterns(name: &[u16]) -> Result<PatternData, DateLocaleError> {
        let selected = native_icu_ulocale_owner::date_resource_locale(name)?;
        let name8 = CString::new(String::from_utf16_lossy(&selected))
            .map_err(|_| DateLocaleError::icu(-1, name))?;
        let mut status = 0;
        let root = Resource(ures_openNoDefault_72(ptr::null(), name8.as_ptr(), &mut status));
        if status > 0 { return Err(resource_error(status, name, "")); }
        let table = Resource(ures_getByKeyWithFallback_72(root.0,
            b"calendar/gregorian/DateTimePatterns\0".as_ptr().cast(), ptr::null_mut(), &mut status));
        if status > 0 { return Err(resource_error(status, name, "calendar/gregorian/DateTimePatterns")); }
        let count = ures_getSize_72(table.0) as usize;
        let mut patterns = Vec::new(); let mut overrides = Vec::new();
        patterns.try_reserve(count).map_err(|_| DateLocaleError::icu(7, name))?;
        overrides.try_reserve(count).map_err(|_| DateLocaleError::icu(7, name))?;
        patterns.resize_with(count, || None); overrides.resize_with(count, || None);
        // ICU4J synthesizes standard time patterns only when the requested base language
        // or explicit country differs from the likely ACTUAL resource locale. NoStdPat is
        // the original recursion-free generator mode, not the ordinary Alarm getBest call.
        let base = native_icu_locale_id::base_name(name);
        let mut synthesize = false;
        if !base.is_empty() && base != [117,110,100] {
            let actual_locale = ures_getLocaleByType_72(table.0, 0, &mut status);
            if status > 0 || actual_locale.is_null() { return Err(DateLocaleError::icu(status, name)); }
            let mut likely = vec![0u8; 256];
            let mut length = uloc_addLikelySubtags_72(actual_locale, likely.as_mut_ptr().cast(),
                likely.len() as i32, &mut status);
            if status == 15 {
                status = 0;
                likely.try_reserve(length as usize + 1 - likely.len())
                    .map_err(|_| DateLocaleError::icu(7, name))?;
                likely.resize(length as usize + 1, 0);
                length = uloc_addLikelySubtags_72(actual_locale, likely.as_mut_ptr().cast(),
                    likely.len() as i32, &mut status);
            }
            if status > 0 { return Err(DateLocaleError::icu(status, name)); }
            let actual: Vec<u16> = likely[..length as usize].iter().map(|c| u16::from(*c)).collect();
            let requested = native_icu_locale_id::parts(&base);
            let actual = native_icu_locale_id::parts(&actual);
            synthesize = (!requested.region.is_empty() && requested.region != actual.region)
                || requested.language != actual.language;
        }
        let first = if synthesize {
            for (index, skeleton) in ["jmmsszzzz", "jmmssz", "jmmss", "jmm"].iter().enumerate() {
                let Some(slot) = patterns.get_mut(index) else {
                    return Err(DateLocaleError::from_original(native_throwable_reference_sdk::array_index_out_of_bounds(
                        index as i32).map_or_else(|e| e.into_original(), |e| e.into_original())));
                };
                *slot = Some(native_icu_date_pattern_owner::best_pattern_for_name(name,
                    &skeleton.to_utf16_vec(), None, true)?);
            }
            4
        } else { 0 };
        for index in first..count {
            status = 0;
            let item = Resource(ures_getByIndex_72(table.0, index as i32, ptr::null_mut(), &mut status));
            if status > 0 { return Err(resource_error(status, name, "DateTimePatterns")); }
            match ures_getType_72(item.0) {
                0 => patterns[index] = Some(resource_string(&item, name, "DateTimePatterns")?),
                8 => {
                    let pattern = Resource(ures_getByIndex_72(item.0, 0, ptr::null_mut(), &mut status));
                    if status > 0 { return Err(resource_error(status, name, "DateTimePatterns/0")); }
                    patterns[index] = Some(resource_string(&pattern, name, "DateTimePatterns/0")?);
                    let value = Resource(ures_getByIndex_72(item.0, 1, ptr::null_mut(), &mut status));
                    if status > 0 { return Err(resource_error(status, name, "DateTimePatterns/1")); }
                    overrides[index] = Some(resource_string(&value, name, "DateTimePatterns/1")?);
                },
                _ => (), // Original switch leaves this entry null, not an empty pattern.
            }
        }
        status = 0;
        let at = Resource(ures_getByKeyWithFallback_72(root.0,
            b"calendar/gregorian/DateTimePatterns%atTime\0".as_ptr().cast(), ptr::null_mut(), &mut status));
        let mut at_time = Vec::new();
        if status != 2 {
            if status > 0 { return Err(resource_error(status, name, "DateTimePatterns%atTime")); }
            let count = ures_getSize_72(at.0) as usize;
            at_time.try_reserve(count).map_err(|_| DateLocaleError::icu(7, name))?;
            at_time.resize_with(count, || None);
            if count >= 4 { for (index, slot) in at_time.iter_mut().take(4).enumerate() {
                let item = Resource(ures_getByIndex_72(at.0, index as i32, ptr::null_mut(), &mut status));
                if status > 0 { return Err(resource_error(status, name, "DateTimePatterns%atTime")); }
                if ures_getType_72(item.0) == 0 {
                    *slot = Some(resource_string(&item, name, "DateTimePatterns%atTime")?);
                }
            } }
        }
        Ok(PatternData { patterns, _overrides: overrides, _at_time: at_time })
    }
    impl Calendar {
        /// Calendar.getDateTimeFormatString's selected Gregorian single-style getter.
        /// Its PatternData cache belongs to this ICU Calendar owner, not to Libcore's cache.
        pub fn date_time_pattern(&self, index: usize) -> Result<Option<Vec<u16>>, DateLocaleError> {
            let mut key = native_icu_locale_id::base_name(&self.locale);
            key.extend("+gregorian".encode_utf16());
            let cached = PATTERN_CACHE.lock().get(&key).cloned();
            let data = match cached {
                Some(value) => value,
                None => {
                    let data = match unsafe { read_patterns(&self.locale) } {
                        Ok(value) => value,
                        Err(error) if is_missing(&error) => PatternData {
                            patterns: ["HH:mm:ss z", "HH:mm:ss z", "HH:mm:ss", "HH:mm",
                                "y MMMM d, EEEE", "y MMMM d", "y MMM d", "y-MM-dd",
                                "{1} {0}", "{1} {0}", "{1} {0}", "{1} {0}", "{1} {0}"]
                                .iter().map(|value| Some(value.to_utf16_vec())).collect(),
                            _overrides: Vec::new(), _at_time: ["{1} {0}"; 4].iter()
                                .map(|value| Some(value.to_utf16_vec())).collect(),
                        },
                        Err(error) => return Err(error),
                    };
                    let data = Arc::new(data);
                    let mut cache = PATTERN_CACHE.lock();
                    cache.try_reserve(1).map_err(|_| DateLocaleError::icu(7, &self.locale))?;
                    cache.insert(key, data.clone()); data
                },
            };
            let value = data.patterns.get(index).ok_or_else(|| DateLocaleError::from_original(
                native_throwable_reference_sdk::array_index_out_of_bounds(index as i32)
                    .map_or_else(|e| e.into_original(), |e| e.into_original())))?;
            let Some(value) = value else { return Ok(None); };
            let mut copy = Vec::new();
            copy.try_reserve(value.len()).map_err(|_| DateLocaleError::icu(7, &self.locale))?;
            copy.extend_from_slice(value); Ok(Some(copy))
        }
    }
}

#[cfg(native_icu_date_core)]
pub use selected::{get_instance_for_locale, gregorian_for_locale, Calendar, CalendarError};

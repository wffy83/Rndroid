// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LocaleData.initializeDateFormatData: original ordered field initialization.
//! The legacy phase bridge remains for reference/diagnostic callers. Native's
//! shared fourteen-field/week-data cache below calls the original ICU Rust owner
//! directly. Other LocaleData fields and class initialization remain outside this facet.
#![allow(missing_docs)]
use native_icu_date_format_symbols_abi as symbols;
use std::{ffi::c_void, mem::MaybeUninit};

// Original field order: long/short/tiny months, weekdays, standalone months,
// standalone weekdays, AM/PM, eras. ICU widths are WIDE=1, ABBREVIATED=0, NARROW=2.
const GETTERS: [(i32, i32, i32); 14] = [
    (1,0,1), (1,0,0), (1,0,2), (2,0,1), (2,0,0), (2,0,2),
    (1,1,1), (1,1,0), (1,1,2), (2,1,1), (2,1,0), (2,1,2),
    (0,0,0), (3,0,0),
];
struct DateFormatData {
    symbols: *mut c_void,
    fields: Vec<Vec<Vec<u16>>>,
    error: i32,
    #[cfg(native_icu_date_core)]
    original: MaybeUninit<native_block_guard_abi::Failure>,
    #[cfg(native_icu_date_core)]
    has_original: bool,
    #[cfg(native_icu_date_core)]
    transferred: bool,
}
impl DateFormatData {
    unsafe fn initialize(locale: *const c_void) -> Self {
        let mut value = Self { symbols: symbols::native_icu_date_symbols_gregorian(locale),
            fields: Vec::new(), error: 0,
            #[cfg(native_icu_date_core)] original: MaybeUninit::uninit(),
            #[cfg(native_icu_date_core)] has_original: false,
            #[cfg(native_icu_date_core)] transferred: false,
        };
        let mut view = MaybeUninit::uninit();
        symbols::native_icu_date_symbols_view(value.symbols, view.as_mut_ptr());
        if view.assume_init().code != 0 { return value; }
        if value.fields.try_reserve(GETTERS.len()).is_err() {
            value.error = 7;
            #[cfg(native_icu_date_core)]
            value.fail(native_throwable_reference_sdk::out_of_memory()
                .map_or_else(|e| e.into_original(), |e| e.into_original()));
            return value;
        }
        for (kind, context, width) in GETTERS {
            let mut field = Vec::<Vec<u16>>::new();
            let status = symbols::native_icu_date_symbols_strings(value.symbols, kind, context,
                width, (&mut field as *mut Vec<Vec<u16>>).cast(), receive);
            if status > 0 { value.error = status; break; }
            value.fields.push(field);
        }
        value
    }
    #[cfg(native_icu_date_core)]
    fn fail(&mut self, original: native_block_guard_abi::Failure) {
        self.original.write(original); self.has_original = true;
    }
}
#[cfg(native_icu_date_core)]
impl Drop for DateFormatData {
    fn drop(&mut self) {
        unsafe {
            if !self.symbols.is_null() { symbols::native_icu_date_symbols_release(self.symbols); }
            if self.has_original && !self.transferred {
                let original = self.original.assume_init_read();
                if let Some(destroy) = original.destroy { destroy(original.payload); }
            }
        }
    }
}
unsafe extern "C" fn receive(context: *mut c_void, _index: i32, _count: i32,
    chars: *const u16, length: i32) -> bool {
    let fields = &mut *context.cast::<Vec<Vec<u16>>>();
    let mut text = Vec::new();
    if fields.try_reserve(1).is_err() || text.try_reserve(length as usize).is_err() { return false; }
    if length != 0 { text.extend_from_slice(std::slice::from_raw_parts(chars, length as usize)); }
    fields.push(text); true
}

/// Original private initialization phase; no compatibility mapping or cache publication here.
/// # Safety
/// Locale is a live non-null original Locale reference borrowed for this call.
#[no_mangle]
pub unsafe extern "C" fn native_locale_data_date_initialize(locale: *const c_void) -> *mut c_void {
    Box::into_raw(Box::new(DateFormatData::initialize(locale))).cast()
}
/// # Safety
/// Result is live, outputs writable; original source remains borrowed until release.
#[no_mangle]
pub unsafe extern "C" fn native_locale_data_date_view(result: *const c_void,
    source: *mut symbols::View, read_error: *mut i32, initialized_fields: *mut usize) {
    let r = &*result.cast::<DateFormatData>();
    symbols::native_icu_date_symbols_view(r.symbols, source);
    #[cfg(native_icu_date_core)]
    if r.has_original {
        *source = symbols::View { code: 100, detail: r.error, query_code: 0,
            source: if r.transferred { std::ptr::null() } else { r.original.as_ptr().cast() } };
    }
    *read_error = r.error;
    *initialized_fields = r.fields.len();
}
/// Copies one already initialized field. No getter is re-run and no shared cache is created.
/// # Safety
/// Result remains live; callback borrows text synchronously without reentrant release.
#[no_mangle]
pub unsafe extern "C" fn native_locale_data_date_field(result: *const c_void, field: usize,
    context: *mut c_void, emit: symbols::Strings) -> bool {
    let r = &*result.cast::<DateFormatData>();
    let Some(values) = r.fields.get(field) else { return false; };
    values.iter().enumerate().all(|(i, s)| emit(context, i as i32, values.len() as i32,
        s.as_ptr(), s.len() as i32))
}
/// # Safety
/// Exclusively borrow result; transfer a returned original ICUBinary error to its consumer.
#[no_mangle]
pub unsafe extern "C" fn native_locale_data_date_take_error(result: *mut c_void) -> *mut c_void {
    #[cfg(native_icu_date_core)]
    {
        let result = &mut *result.cast::<DateFormatData>();
        if result.has_original {
            if result.transferred { return std::ptr::null_mut(); }
            result.transferred = true;
            return result.original.as_mut_ptr().cast();
        }
    }
    symbols::native_icu_date_symbols_take_error((*result.cast::<DateFormatData>()).symbols)
}
/// # Safety
/// Exclusively borrow result; handle each original failure before taking the next step.
#[no_mangle]
pub unsafe extern "C" fn native_locale_data_date_cleanup_next(result: *mut c_void,
    failure: *mut symbols::Failure) -> bool {
    symbols::native_icu_date_symbols_cleanup_next((*result.cast::<DateFormatData>()).symbols, failure)
}
/// # Safety
/// Exclusively own result. False retains it for original error/cleanup handling; true consumes it.
#[no_mangle]
pub unsafe extern "C" fn native_locale_data_date_release(result: *mut c_void) -> bool {
    let p = result.cast::<DateFormatData>();
    #[cfg(native_icu_date_core)]
    { drop(Box::from_raw(p)); true }
    #[cfg(not(native_icu_date_core))]
    {
    if !symbols::native_icu_date_symbols_release((*p).symbols) { return false; }
    drop(Box::from_raw(p)); true
    }
}

#[cfg(native_icu_date_core)]
mod cache {
    use super::GETTERS;
    use native_core_icu4j::{native_icu_calendar_owner as calendar,
        native_icu_date_format_symbols_owner::DateSymbols,
        native_icu_ulocale_owner::DateLocaleError};
    use native_locale_client::{Extension, FieldsError, LocaleValue};
    use once_cell::sync::Lazy;
    use parking_lot::Mutex;
    use std::{collections::HashMap, sync::Arc};

    /// Original successful LocaleData fields used by date consumers.
    /// - fields / owned immutable arrays / one shared cache entry / process exit.
    struct LocaleData { fields: Arc<Vec<Vec<Vec<u16>>>>, week: [i32; 2] }
    // Original LocaleData.localeDataCache strongly owns successful entries;
    // it is distinct from DateFormatSymbols.cachedInstances' reference values.
    static CACHE: Lazy<Mutex<HashMap<String, Arc<LocaleData>>>> =
        Lazy::new(|| Mutex::new(HashMap::new()));

    /// In-flight original initializeDateFormatData, before cache publication.
    /// - symbols / owned same ICU object / ordered getters / initialization or error release.
    /// - fields / owned initialized prefix / original field order / publication or error release.
    struct Phase { _symbols: DateSymbols, fields: Vec<Vec<Vec<u16>>> }

    /// The original failed LocaleData construction, without recapture or a class guess.
    /// - phase / owned partial construction / preserve its fields and ICU loan / error release.
    /// - date / owned original ICU failure / exact readout / transfer or error release.
    /// - calendar / owned original Calendar failure / exact readout / transfer or error release.
    /// - original / owned original Throwable lease / allocation failure / transfer or error release.
    pub struct CalendarDataError {
        _phase: Option<Phase>, code: i32, date: Option<DateLocaleError>,
        calendar: Option<calendar::CalendarError>, original: Option<native_block_guard_abi::Failure>,
    }
    impl CalendarDataError {
        fn new(phase: Option<Phase>, code: i32) -> Self {
            Self { _phase: phase, code, date: None, calendar: None, original: None }
        }
        fn date(phase: Option<Phase>, failure: DateLocaleError) -> Self {
            let mut error=Self::new(phase,failure.code); error.date=Some(failure); error
        }
        fn allocation(phase: Option<Phase>) -> Self {
            let mut error=Self::new(phase,7); error.original=Some(oom()); error
        }
        /// Same initialized arrays from the one successful LocaleData cache entry.
        #[allow(clippy::result_large_err)]
        pub fn date_symbols(locale: &LocaleValue) -> Result<Arc<Vec<Vec<Vec<u16>>>>, Self> {
            get(locale).map(|data|data.fields.clone())
        }
        /// Adopt an actual caller-issued failure, preserving its original leaf/stack.
        pub fn from_original_failure(original: native_block_guard_abi::Failure) -> Self {
            let mut error=Self::new(None,100); error.original=Some(original); error
        }
        /// Borrow the same producer readout while this constructor remains owned.
        pub fn exception_readout(&self) -> Option<native_throwable_print_abi::BorrowedException> {
            if let Some(original)=&self.original {
                return unsafe{original.readout.cast::<native_throwable_print_abi::BorrowedException>()
                    .as_ref().copied()};
            }
            if let Some(date)=&self.date{return date.exception_readout();}
            self.calendar.as_ref().and_then(calendar::CalendarError::exception_readout)
        }
        /// Transfer exactly one original failure lease before retiring the phase.
        pub fn take_original_failure(&mut self) -> Option<native_block_guard_abi::Failure> {
            self.original.take()
                .or_else(||self.date.as_mut().and_then(DateLocaleError::take_original_failure))
                .or_else(||self.calendar.as_mut().and_then(calendar::CalendarError::take_original_failure))
        }
    }
    impl std::fmt::Debug for CalendarDataError {
        fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
            write!(out,"LocaleData original construction failure {}",self.code)
        }
    }
    impl Drop for CalendarDataError {
        fn drop(&mut self){
            if let Some(original)=self.original.take(){
                if let Some(destroy)=original.destroy{unsafe{destroy(original.payload);}}
            }
        }
    }
    fn oom()->native_block_guard_abi::Failure {
        native_throwable_reference_sdk::out_of_memory()
            .map_or_else(|error|error.into_original(),|value|value.into_original())
    }

    #[allow(clippy::result_large_err)]
    fn get(locale:&LocaleValue)->Result<Arc<LocaleData>,CalendarDataError>{
        let compatible=unsafe{LocaleValue::from_owned(
            super::super::native_locale_data_compatible(locale.as_raw()))};
        let key=compatible.language_tag().map_err(|_|CalendarDataError::new(None,-1))?;
        if let Some(data)=CACHE.lock().get(&key).cloned(){return Ok(data);}

        let symbols=DateSymbols::for_locale(&compatible)
            .map_err(|error|CalendarDataError::date(None,error))?;
        let mut phase=Phase{_symbols:symbols,fields:Vec::new()};
        if phase.fields.try_reserve_exact(GETTERS.len()).is_err(){
            return Err(CalendarDataError::allocation(Some(phase)));
        }
        for (kind,context,width) in GETTERS {
            match phase._symbols.strings(kind,context,width){
                Ok(field)=>phase.fields.push(field),
                Err(error)=>return Err(CalendarDataError::date(Some(phase),error)),
            }
        }
        // LocaleData.initializeCalendarData follows all fourteen date getters.
        let instance=match calendar::get_instance_for_locale(&compatible){
            Ok(value)=>value,
            Err(calendar)=>{
                let mut error=CalendarDataError::new(Some(phase),calendar.code());
                error.calendar=Some(calendar);return Err(error);
            }
        };
        let mut first=instance.first_day_of_week();
        let fields=match compatible.fields(){
            Ok(fields)=>fields,
            Err(FieldsError::Allocation)=>return Err(CalendarDataError::allocation(Some(phase))),
            Err(FieldsError::OwnerProtocol)=>return Err(CalendarDataError::new(Some(phase),-1)),
        };
        for extension in fields.extensions {
            if let Extension::Keyword{key,value}=extension{
                if key!="fw"{continue;}
                for (index,word) in ["sun","mon","tue","wed","thu","fri","sat"].iter().enumerate(){
                    if value.eq_ignore_ascii_case(word){first=index as i32+1;break;}
                }
                break;
            }
        }
        let minimal=instance.minimal_days_in_first_week();
        let data=Arc::new(LocaleData{fields:Arc::new(std::mem::take(&mut phase.fields)),
            week:[first,minimal]});
        let mut cache=CACHE.lock();
        if let Some(winner)=cache.get(&key){return Ok(winner.clone());}
        if cache.try_reserve(1).is_err(){
            drop(cache);return Err(CalendarDataError::allocation(Some(phase)));
        }
        cache.insert(key,data.clone());Ok(data)
    }
    /// Same original shared LocaleData entry; no Calendar-side duplicate cache.
    #[allow(clippy::result_large_err)]
    pub fn calendar_week_data(locale:&LocaleValue)->Result<[i32;2],CalendarDataError>{
        get(locale).map(|data|data.week)
    }
}
#[cfg(native_icu_date_core)]
pub use cache::{calendar_week_data, CalendarDataError};

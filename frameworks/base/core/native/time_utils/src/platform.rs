// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/TimeUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! TimeUtils date/default-state and timezone work in the original Framework product.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_handler_runtime::CallbackFailure;
use native_throwable_reference_sdk as reference;
use native_core_oj::native_throwable_sdk_owner as error_owner;
use native_core_oj::{native_calendar, native_simple_date_format_numeric::PatternFormat};
use native_core_icu4j::{native_icu_time_zone_owner::{LookupError,QueryTimeZone},
    native_zone_info_db::{self,country_time_zones}};
use std::{ffi::c_void, sync::{Arc,Mutex,Condvar}, thread::ThreadId};

use super::{MIN_USE_DATE_OF_TIMEZONE,print_duration_between};
/// - logging / original shared formatter / captured FORMAT/default zone / process end.
/// - dump / original publicly accessible formatter / dump and caller mutations / process end.
/// - failure / same owning initialization failure / original failure propagation / process end.
/// - initializing / current OS thread identity / no lock across constructors / publication.
struct Formats { logging:Option<Arc<Mutex<PatternFormat>>>,dump:Option<Arc<Mutex<PatternFormat>>>,
    failure:Option<CallbackFailure>,initializing:Option<ThreadId>,ready:bool }
static FORMATS:Mutex<Formats>=Mutex::new(Formats{logging:None,dump:None,failure:None,initializing:None,ready:false});
static FORMAT_CHANGED:Condvar=Condvar::new();
fn formats_lock()->std::sync::MutexGuard<'static,Formats>{FORMATS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
pub(super) fn initialize()->Result<(),CallbackFailure>{
    let thread=std::thread::current().id();
    let mut state=formats_lock();
    loop {
        if let Some(failure)=&state.failure{return Err(failure.clone());}
        if state.ready||state.initializing==Some(thread){return Ok(());}
        if state.initializing.is_some(){state=FORMAT_CHANGED.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner);}
        else{break;}
    }
    state.initializing=Some(thread);drop(state);
    let result:Result<(),CallbackFailure>=(||{
        let logging=PatternFormat::with_pattern(&"yyyy-MM-dd HH:mm:ss".encode_utf16().collect::<Vec<_>>())?;
        formats_lock().logging=Some(Arc::new(Mutex::new(logging)));
        let dump=PatternFormat::with_pattern(&"yyyy-MM-dd HH:mm:ss.SSS".encode_utf16().collect::<Vec<_>>())?;
        formats_lock().dump=Some(Arc::new(Mutex::new(dump)));
        Ok(())
    })();
    let mut state=formats_lock();state.initializing=None;
    match &result{Ok(())=>state.ready=true,Err(failure)=>state.failure=Some(failure.clone())}
    FORMAT_CHANGED.notify_all();result
}
/// Original empty constructor, after its real static formatter initialization.
pub fn new()->Result<(),CallbackFailure>{initialize()}
// Local Native initialization difference: original same-thread default/policy callbacks
// could reenter before the Java scratch-lock/Instant objects were assigned and observe
// a null-derived NPE. Per-call buffers and the literal minimum date have no such objects;
// these two retired private helper slots no longer manufacture that NPE. Actual formatter
// publication, default capture order and constructor failures retain their original owner.
pub(super) fn scratch_ready()->Result<(),CallbackFailure>{initialize()}
/// Borrow the same public final sDumpDateFormat; a caller may mutate that formatter,
/// including its time zone, while it remains owned by this original TimeUtils slot.
pub fn with_dump_date_format<T>(body:impl FnOnce(&mut PatternFormat)->Result<T,CallbackFailure>)
    ->Result<T,CallbackFailure>{
    initialize()?;
    let format=formats_lock().dump.clone().ok_or_else(null_failure)?;
    let mut format=format.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    body(&mut format)
}
fn constructor_failure(result:Result<reference::Throwable,reference::Failure>)->CallbackFailure{
    original_failure(match result{Ok(error)=>error.into_original(),Err(failure)=>failure.into_original()})
}
pub(super) fn allocation_failure()->CallbackFailure{constructor_failure(error_owner::source_out_of_memory())}
pub(super) fn array_failure()->CallbackFailure{constructor_failure(error_owner::source_array_bounds())}
pub(super) fn null_failure()->CallbackFailure{constructor_failure(error_owner::source_null_pointer(None))}
fn null_message_failure(message:&[u16])->CallbackFailure{constructor_failure(error_owner::source_null_pointer(Some(message)))}
/// - primary / same canonical failure / original failure precedence / final error drop.
/// - close / same canonical close failure / unavailable suppression diagnostics / final error drop.
#[derive(Debug)]
struct UnavailableSuppression{primary:CallbackFailure,close:CallbackFailure}
impl std::fmt::Display for UnavailableSuppression{fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{write!(out,"{}; close failure: {}",self.primary,self.close)}}
impl std::error::Error for UnavailableSuppression{fn source(&self)->Option<&(dyn std::error::Error+'static)>{Some(&self.primary)}}
fn suppress_close(primary:CallbackFailure,close:CallbackFailure)->CallbackFailure{
    if let Some(view)=native_throwable_sdk::borrowed_readout(&primary).filter(|view|unsafe{view.root()}.is_some()){
        if let Some(cause)=native_throwable_sdk::retained_cause(&close){
            return match unsafe{error_owner::source_add_suppressed(view,cause)}{Ok(())=>primary,Err(failure)=>original_failure(failure.into_original())};
        }
    }
    CallbackFailure::new(UnavailableSuppression{primary,close})
}
fn original_failure(error:native_block_guard_abi::Failure)->CallbackFailure{
    let readout=unsafe{error.readout.cast::<native_throwable_print_abi::BorrowedException>().as_ref().copied()};
    if let Some(readout)=readout.filter(|r|!r.context.is_null()){
        unsafe{CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure{
            error:native_thread_abi::Failure{payload:error.payload,destroy:error.destroy,describe:error.describe},
            thread_death:readout.operations.thread_death,print_stack:readout.operations.print_stack,readout})}
    }else{CallbackFailure::new(OriginalFailure(error))}
}
struct OriginalFailure(native_block_guard_abi::Failure);
unsafe impl Send for OriginalFailure{} unsafe impl Sync for OriginalFailure{}
impl Drop for OriginalFailure{fn drop(&mut self){if let Some(destroy)=self.0.destroy{unsafe{destroy(self.0.payload);}}}}
impl std::fmt::Debug for OriginalFailure{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{std::fmt::Display::fmt(self,f)}}
impl std::fmt::Display for OriginalFailure{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    // API: M:android.util.TimeUtils#getTimeZone(int,boolean,long,String)
    unsafe extern "C" fn receive(output:*mut c_void,text:*const u8,length:usize){
        if length!=0{(*output.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(text,length));}
    }
    let Some(describe)=self.0.describe else{return f.write_str("Original TimeUtils dependency failure");};
    let mut text=Vec::new();unsafe{describe(self.0.payload,(&mut text as *mut Vec<u8>).cast(),receive);}
    f.write_str(std::str::from_utf8(&text).map_err(|_|std::fmt::Error)?)
}}
impl std::error::Error for OriginalFailure{}
fn database_failure(original:Arc<native_zone_info_db::InitializationFailure>)->CallbackFailure{
    let message=original.message().to_owned();
    let initialization=unsafe{native_time_zone_client::InitializationFailure::from_raw(Arc::into_raw(original).cast())};
    native_time_zone_client::into_callback_failure(native_time_zone_client::Error{code:1,message,initialization})
}
fn icu_failure(mut error:LookupError)->CallbackFailure{
    if let Some(original)=error.take_original(){return original_failure(original);}
    let failure=error.take_zone_info_failure();
    if !failure.is_null(){
        let initialization=unsafe{native_time_zone_client::InitializationFailure::from_raw(failure)};
        let message=initialization.as_ref().map(|failure|failure.message()).unwrap_or_else(||error.to_string());
        return native_time_zone_client::into_callback_failure(native_time_zone_client::Error{code:1,message,initialization});
    }
    CallbackFailure::new(error)
}
fn country_failure(mut error:country_time_zones::Error)->CallbackFailure{
    if let Some((primary,close))=error.take_suppression(){return suppress_close(country_failure(primary),country_failure(close));}
    if let Some(original)=error.take_original(){return original_failure(original);}
    match &mut error{
        country_time_zones::Error::Initialization(original)=>return database_failure(original.clone()),
        country_time_zones::Error::Icu(error)=>{
            let failure=error.take_zone_info_failure();
            if !failure.is_null(){let initialization=unsafe{native_time_zone_client::InitializationFailure::from_raw(failure)};
                let message=initialization.as_ref().map(|failure|failure.message()).unwrap_or_else(||error.to_string());
        return native_time_zone_client::into_callback_failure(native_time_zone_client::Error{code:1,message,initialization});}
        },_=>{},
    }
    CallbackFailure::new(error)
}
/// Borrow the real owner function items for one synchronous I18n operation.
/// Each assignment is checked against the I18n signature by Rust metadata; no
/// hand-written ABI symbol or declaration bypasses the owner crate boundary.
fn lookup_sources()->country_time_zones::LookupSources{
    use native_core_libart::native_block_guard_os as reader;
    // SAFETY: actual items from these SAME shared owner crates, selected by Rust
    // metadata in this platform build. CoreLibart retains every canonical descriptor;
    // CoreOj constructs and retains every returned failure/readout. Neither capability
    // captures borrowed state or escapes into I18n's caches. These core providers remain
    // loaded with Framework for the process lifetime; no lookup registry or raw ABI exists.
    let reader=unsafe{country_time_zones::ReaderSource::from_core_libart(
        reader::source_access,reader::source_stat,reader::source_open,reader::source_read,reader::source_close)};
    let errors=unsafe{country_time_zones::ErrorSource::from_core_oj(
        error_owner::source_file_not_found,error_owner::source_io_message,error_owner::source_io_cause,
        native_core_oj::native_throwable_text::source_exception,error_owner::source_out_of_memory,
        error_owner::source_illegal_state,error_owner::source_add_suppressed,error_owner::stack_trace_or_summary)};
    country_time_zones::LookupSources::new(reader,errors)
}
/// Original private getIcuTimeZone result, retained until the java.util factory finishes.
fn get_icu_time_zone(offset:i32,dst:bool,when:i64,country:Option<&[u16]>)
    ->Result<Option<Vec<u16>>,CallbackFailure>{
    let Some(country)=country else{return Ok(None);};
    let bias=QueryTimeZone::default_value().map_err(icu_failure)?;
    let sources=lookup_sources();
    let Some(country)=country_time_zones::lookup_country_time_zones(country,&sources).map_err(country_failure)?else{return Ok(None);};
    country.lookup_by_offset_with_bias(when,&bias,offset,dst,sources.errors()).map_err(country_failure)
}
/// Original getTimeZone returns a java.util.TimeZone from the exact selected ICU ID.
pub fn get_time_zone(offset:i32,dst:bool,when:i64,country:Option<&[u16]>)
    ->Result<Option<native_core_oj::native_time_zone::TimeZone>,CallbackFailure>{
    initialize()?;
    get_icu_time_zone(offset,dst,when,country)?.map(|id|native_core_oj::native_time_zone::TimeZone::get(&id)
        .map_err(native_time_zone_client::into_callback_failure)).transpose()
}
/// The original unmodifiable country-ID list, with no mutable view of its strings.
/// - ids / owned immutable result / original ordered IDs / final result drop.
#[derive(Debug,PartialEq,Eq)]
pub struct TimeZoneIds{ids:Arc<[Vec<u16>]>}
impl std::ops::Deref for TimeZoneIds{type Target=[Vec<u16>];fn deref(&self)->&Self::Target{&self.ids}}
/// Original nullable country result; the returned owned slice has no mutation API.
pub fn time_zone_ids_for_country_code(country:Option<&[u16]>)->Result<Option<TimeZoneIds>,CallbackFailure>{
    initialize()?;
    let country=country.ok_or_else(||null_message_failure(&"countryCode == null".encode_utf16().collect::<Vec<_>>()))?;
    // This first lowercase uses the original general Locale default. Finder's subsequent
    // normalization uses US, so e.g. Turkish ID is deliberately not folded as plain ASCII.
    let lower=native_core_libart::native_string_case_sdk_owner::lowercase_default(country)?;
    let country=lower.as_deref().unwrap_or(country);
    let Some(country)=country_time_zones::lookup_country_time_zones(country,&lookup_sources()).map_err(country_failure)?else{return Ok(None);};
    Ok(Some(TimeZoneIds{ids:country.mappings().iter().filter(|m|m.is_shown_in_picker_at(MIN_USE_DATE_OF_TIMEZONE))
        .map(|m|m.id().to_vec()).collect::<Vec<_>>().into()}))
}
/// Same original I18n DATA, with no second version/database cache.
pub fn time_zone_database_version()->Result<String,CallbackFailure>{
    initialize()?;native_zone_info_db::database_version().map_err(database_failure)
}
/// # Safety
/// receive copies the synchronously borrowed UTF-8 result and does not unwind.
// API: M:android.util.TimeUtils#getTimeZoneDatabaseVersion()
#[no_mangle]
pub unsafe extern "C" fn native_time_utils_time_zone_database_version(output:*mut c_void,
    receive:unsafe extern "C" fn(*mut c_void,*const u8,usize))->*mut c_void{
    match time_zone_database_version(){Ok(value)=>{receive(output,value.as_ptr(),value.len());std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}
/// Original Calendar.getInstance first, then FORMAT-localized decimal timestamp fields.
pub fn log_time_of_day(millis:i64)->Result<Vec<u16>,CallbackFailure>{
    initialize()?;let mut calendar=native_calendar::get_instance_owned().map_err(|e|e.into_callback_failure())?;
    if millis<0{return Ok(millis.to_string().encode_utf16().collect());}
    calendar.set_time_in_millis(millis);
    let fields=[calendar.field(2)?.wrapping_add(1),calendar.field(5)?,calendar.field(11)?,calendar.field(12)?,calendar.field(13)?,calendar.field(14)?];
    native_core_oj::native_formatter_string_argument::format_default_integers(&"%02d-%02d %02d:%02d:%02d.%03d".encode_utf16().collect::<Vec<_>>(),&fields.map(Some))
}
/// Original nonpositive `unknown`; positive dates use the same captured logging formatter.
pub fn format_for_logging(millis:i64)->Result<Vec<u16>,CallbackFailure>{
    initialize()?;if millis<=0{return Ok("unknown".encode_utf16().collect());}
    let format=formats_lock().logging.clone().ok_or_else(null_failure)?;
    let result=format.lock().unwrap_or_else(std::sync::PoisonError::into_inner).format(millis);result
}
/// Original dumpTime's actual print(String).
pub fn dump_time(time:i64,print:&mut dyn FnMut(&[u16])->Result<(),CallbackFailure>)->Result<(),CallbackFailure>{
    print(&with_dump_date_format(|format|format.format(time))?)
}
/// Original print order and partial output when later formatting/receiver invocation fails.
pub fn dump_time_with_delta(time:i64,now:i64,print:&mut dyn FnMut(&[u16])->Result<(),CallbackFailure>)->Result<(),CallbackFailure>{
    dump_time(time,print)?;if time==now{return print(&" (now)".encode_utf16().collect::<Vec<_>>());}
    print(&[32,40])?;print_duration_between(time,now,print)?;print(&[41])
}

/// Android API result carrying one original java.util.TimeZone reference.
#[repr(C)]
pub struct TimeZoneResult {
    /// Null means the original no-match/null result.
    pub object:*const c_void,
    /// The original TimeZone owner releases a successful reference once.
    pub release:Option<unsafe extern "C" fn(*const c_void)>,
}
/// # Safety
/// country is null or a readable UTF-16 span. output is writable; success transfers
/// its one actual TimeZone reference. A non-null failure transfers the canonical CF.
// API: M:android.util.TimeUtils#getTimeZone(int,boolean,long,String)
#[no_mangle]
pub unsafe extern "C" fn native_time_utils_get_time_zone(offset:i32,dst:bool,when:i64,
    country:*const u16,length:usize,output:*mut TimeZoneResult)->*mut c_void{
    extern "C"{fn native_time_zone_release(object:*const c_void);}
    let country=if country.is_null(){None}else{Some(std::slice::from_raw_parts(country,length))};
    match get_time_zone(offset,dst,when,country){
        Ok(Some(zone))=>{output.write(TimeZoneResult{object:zone.into_raw(),release:Some(native_time_zone_release)});std::ptr::null_mut()},
        Ok(None)=>{output.write(TimeZoneResult{object:std::ptr::null(),release:None});std::ptr::null_mut()},
        Err(failure)=>failure.into_owned_handle(),
    }
}
/// # Safety
/// country is null or a readable UTF-16 span. found is writable. receive copies each
/// read-only list entry synchronously; false means transport allocation failure. No
/// mutable view of the original unmodifiable list or underlying country data escapes.
// API: M:android.util.TimeUtils#getTimeZoneIdsForCountryCode(String)
#[no_mangle]
pub unsafe extern "C" fn native_time_utils_time_zone_ids_for_country(country:*const u16,length:usize,
    found:*mut bool,context:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const u16,usize)->bool)->*mut c_void{
    let country=if country.is_null(){None}else{Some(std::slice::from_raw_parts(country,length))};
    match time_zone_ids_for_country_code(country){
        Ok(Some(values))=>{
            found.write(true);
            for value in values.iter(){if !receive(context,value.as_ptr(),value.len()){return allocation_failure().into_owned_handle();}}
            std::ptr::null_mut()
        },
        Ok(None)=>{found.write(false);std::ptr::null_mut()},Err(failure)=>failure.into_owned_handle(),
    }
}
/// # Safety
/// Each time is null or a readable original LocalTime nano-of-day scalar. output is
/// writable only on success. Null/empty values remain distinct at this binary boundary.
// API: M:android.util.TimeUtils#isTimeBetween(java.time.LocalTime,java.time.LocalTime,java.time.LocalTime)
#[no_mangle]
pub unsafe extern "C" fn native_time_utils_is_time_between(reference:*const u64,start:*const u64,end:*const u64,output:*mut bool)->*mut c_void{
    match super::is_time_between(reference.as_ref().copied(),start.as_ref().copied(),end.as_ref().copied()){
        Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(failure)=>failure.into_owned_handle(),
    }
}

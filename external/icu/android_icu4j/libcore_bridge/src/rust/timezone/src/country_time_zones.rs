// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TimeZoneFinder.lookupCountryTimeZones and CountryTimeZones' TimeUtils consumer path.
//! Authority: libcore_bridge/src/java/com/android/i18n/timezone/{TimeZoneFinder,CountryTimeZones,XmlUtils}.
//! The one I18n owner retains the original last-country cache and mapping memoization.
//! XML tokenization reuses AOSP's shared Expat; zone algorithms/data reuse shared ICU4C.
use crate::{initialization, InitializationFailure};
use native_icu_time_zone_owner::{LookupError, QueryTimeZone};
use native_block_guard_abi::Failure;
use native_throwable_reference_sdk as throwable;
use native_throwable_print_abi::{BorrowedException,Cause};
use std::{ffi::{c_char, c_void, CStr}, ptr, cell::RefCell, sync::{Arc, Mutex}};

/// Original CoreLibart reader operations. Each field is a real Rust function item,
/// type checked where Framework wires its original shared Core providers.
/// No descriptor, policy, default or file authority is implemented by this table.
pub struct ReaderSource {
    /// CoreLibart / borrowed code reference / existence and readability / lookup call.
    access:fn(&[u16],i32)->Result<(),native_os_sdk::Error>,
    /// CoreLibart / borrowed code reference / followed-link metadata / lookup call.
    stat:fn(&[u16])->Result<native_os_sdk::Stat,native_os_sdk::Error>,
    /// CoreLibart / borrowed code reference / original owned descriptor / lookup open.
    open:fn(&[u16])->Result<native_os_sdk::Descriptor,native_os_sdk::Error>,
    /// CoreLibart / borrowed code reference / real read and catch membership / read call.
    read:fn(&native_os_sdk::Descriptor,&mut [u8])->Result<usize,(bool,native_os_sdk::Error)>,
    /// CoreLibart / borrowed code reference / explicit once-only close / reader finally.
    close:fn(&native_os_sdk::Descriptor)->Result<(),native_os_sdk::Error>,
}
/// Original CoreOj errors/diagnostics. Returned values retain their real producer;
/// these code references do not create another constructor or error owner.
pub struct ErrorSource {
    /// CoreOj / borrowed code / original FileNotFoundException / constructor call.
    file_not_found:fn(Option<&[u16]>)->Result<throwable::Throwable,throwable::Failure>,
    /// CoreOj / borrowed code / original IOException / constructor call.
    io_message:fn(Option<&[u16]>)->Result<throwable::Throwable,throwable::Failure>,
    /// CoreOj / borrowed code / original cause-owning IOException / constructor call.
    io_cause:unsafe fn(Option<&[u16]>,Cause)->Result<throwable::Throwable,throwable::Failure>,
    /// CoreOj / borrowed code / source-declared checked exception / constructor call.
    exception:fn(Option<&[u16]>,&str)->Result<throwable::Throwable,throwable::Failure>,
    /// CoreOj / borrowed code / original OOM completion / constructor call.
    oom:fn()->Result<throwable::Throwable,throwable::Failure>,
    /// CoreOj / borrowed code / original invalid-zone failure / constructor call.
    illegal_state:fn(Option<&[u16]>)->Result<throwable::Throwable,throwable::Failure>,
    /// CoreOj / borrowed code / same primary/cause suppression / original finally.
    suppress:unsafe fn(BorrowedException,Cause)->Result<(),throwable::Failure>,
    /// CoreOj / borrowed code / same Throwable printer and JNIHelp summary / Log boundary.
    stack:unsafe fn(BorrowedException)->Result<Vec<u16>,native_throwable_print_abi::CallResult>,
}
/// Synchronous dependency loan from the actual platform caller. Finder, country
/// objects, mapping caches and returned errors never retain this table or its borrow.
pub struct LookupSources {
    /// CoreLibart / borrowed original reader methods / file authority / complete lookup/finally.
    reader:ReaderSource,
    /// CoreOj / borrowed original error methods / error construction and Log / complete lookup.
    errors:ErrorSource,
}
impl ReaderSource {
    /// Establishes the original CoreLibart source capability without global registration.
    /// # Safety
    /// These are the actual same-platform CoreLibart methods, operating on that owner's
    /// canonical descriptors and policy/error objects. read never reports more bytes than
    /// its destination; methods do not retain path/buffer borrows. close runs the same
    /// original close once. Code remains resident through the synchronous lookup.
    pub unsafe fn from_core_libart(
        access:fn(&[u16],i32)->Result<(),native_os_sdk::Error>,
        stat:fn(&[u16])->Result<native_os_sdk::Stat,native_os_sdk::Error>,
        open:fn(&[u16])->Result<native_os_sdk::Descriptor,native_os_sdk::Error>,
        read:fn(&native_os_sdk::Descriptor,&mut [u8])->Result<usize,(bool,native_os_sdk::Error)>,
        close:fn(&native_os_sdk::Descriptor)->Result<(),native_os_sdk::Error>,
    )->Self{Self{access,stat,open,read,close}}
}
impl ErrorSource {
    /// Establishes this same platform's original CoreOj constructor/printing capability.
    /// # Safety
    /// All items are the actual CoreOj producers/printer with their original canonical
    /// Throwable/Failure/Cause contracts. They accept the retained producer readouts and
    /// transfer/release each cause exactly once. No item retains a borrowed message or
    /// print target. Their code remains resident through errors' original final release.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn from_core_oj(
        file_not_found:fn(Option<&[u16]>)->Result<throwable::Throwable,throwable::Failure>,
        io_message:fn(Option<&[u16]>)->Result<throwable::Throwable,throwable::Failure>,
        io_cause:unsafe fn(Option<&[u16]>,Cause)->Result<throwable::Throwable,throwable::Failure>,
        exception:fn(Option<&[u16]>,&str)->Result<throwable::Throwable,throwable::Failure>,
        oom:fn()->Result<throwable::Throwable,throwable::Failure>,
        illegal_state:fn(Option<&[u16]>)->Result<throwable::Throwable,throwable::Failure>,
        suppress:unsafe fn(BorrowedException,Cause)->Result<(),throwable::Failure>,
        stack:unsafe fn(BorrowedException)->Result<Vec<u16>,native_throwable_print_abi::CallResult>,
    )->Self{Self{file_not_found,io_message,io_cause,exception,oom,illegal_state,suppress,stack}}
}
impl LookupSources {
    /// Borrows only previously established original owner capabilities during a lookup.
    pub fn new(reader:ReaderSource,errors:ErrorSource)->Self{Self{reader,errors}}
    /// The same source's established CoreOj capability for the later offset query.
    pub fn errors(&self)->&ErrorSource{&self.errors}
}
/// Actual uncaught failures; parse/IO failures are caught at the original finder boundary.
pub enum Error { /// Original ZoneInfoDb initialization.
    Initialization(Arc<InitializationFailure>), /// Same ICU factory/query failure.
    Icu(LookupError), /// Same uncaught Os/ThreadPolicy/Error producer.
    Original(Failure),
    /// Original uncaught primary and close failure, retained until canonical suppression.
    Suppressed(Box<Error>,Box<Error>),
    /// Source protocol violation; never passed as a length to the C parser.
    ReadCount{count:usize,capacity:usize} }
unsafe impl Send for Error {}
unsafe impl Sync for Error {}
impl Drop for Error { fn drop(&mut self) { if let Self::Original(error) = self {
    if let Some(destroy) = error.destroy.take() { unsafe { destroy(error.payload); } }
} } }
impl Error {
    /// Transfers both original errors to the caller's canonical suppression operation.
    pub fn take_suppression(&mut self)->Option<(Error,Error)>{
        if let Self::Suppressed(primary,close)=self{
            Some((*std::mem::replace(primary,Box::new(Self::Original(Failure::success()))),
                *std::mem::replace(close,Box::new(Self::Original(Failure::success())))))
        }else{None}
    }
    /// Transfers the same uncaught producer, leaving this wrapper empty.
    pub fn take_original(&mut self) -> Option<Failure> { match self {
        Self::Original(error) => Some(std::mem::replace(error, Failure::success())),
        Self::Icu(error) => error.take_original(), _ => None,
    } }
}
impl std::fmt::Debug for Error { fn fmt(&self, out:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
    match self { Self::Initialization(error)=>out.write_str(error.message()),
        Self::Icu(error)=>std::fmt::Debug::fmt(error,out), Self::Original(_)=>out.write_str("Original time-zone source failure"), Self::Suppressed(primary,close)=>write!(out,"{primary}; suppressed: {close}"), Self::ReadCount{count,capacity}=>write!(out,"Time-zone reader returned {count} bytes for {capacity} byte buffer") }
} }
impl std::fmt::Display for Error { fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result { std::fmt::Debug::fmt(self,out) } }
impl std::error::Error for Error {}
fn allocation(errors:&ErrorSource) -> Error { Error::Original((errors.oom)()
    .map_or_else(|e|e.into_original(),|e|e.into_original())) }

/// - id / owned original mapping text / exact returned alias / mapping drop.
/// - zone / original frozen ICU lease / offsets, lazy memoization / mapping drop.
pub struct Mapping { id: Vec<u16>, picker: bool, not_after: Option<i64>, zone: Mutex<Option<Arc<QueryTimeZone>>> }
impl Mapping {
    /// Original getTimeZoneId; callers receive a read-only borrow.
    pub fn id(&self) -> &[u16] { &self.id }
    /// Original inclusive notUsedAfter boundary.
    pub fn is_shown_in_picker_at(&self, millis:i64)->bool { self.picker && self.effective_at(millis) }
    fn effective_at(&self,millis:i64)->bool { self.not_after.map_or(true,|limit|millis<=limit) }
    fn time_zone(&self,errors:&ErrorSource)->Result<Arc<QueryTimeZone>,Error> {
        let mut zone=self.zone.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(zone)=zone.as_ref(){return Ok(zone.clone());}
        let value=Arc::new(QueryTimeZone::frozen(&self.id).map_err(Error::Icu)?);
        // Validation used the SAME ZoneInfoDb available-ID set. An ICU unknown-zone
        // result is the original illegal-state failure, not an absent/no-match result.
        let unknown=value.id()=="Etc/Unknown".encode_utf16().collect::<Vec<_>>();
        *zone=Some(value.clone());
        if unknown {
            let text:Vec<u16>=format!("Invalid zone in TimeZoneMapping: {}",String::from_utf16_lossy(&self.id)).encode_utf16().collect();
            return Err(Error::Original((errors.illegal_state)(Some(&text))
                .map_or_else(|e|e.into_original(),|e|e.into_original())));
        }
        Ok(value)
    }
}
/// - country / owned normalized code / last-country lookup / object drop.
/// - mappings / owned ordered entries / original picker/offset data / object drop.
pub struct CountryTimeZones { country: Vec<u16>, mappings: Vec<Mapping> }
impl CountryTimeZones {
    /// Same original immutable mapping order, without an APP-side copy of the database.
    pub fn mappings(&self)->&[Mapping]{&self.mappings}
    /// CountryTimeZones.lookupByOffsetWithBias: first match, exact-ID bias, effective metadata.
    pub fn lookup_by_offset_with_bias(&self, when:i64, bias:&QueryTimeZone, total:i32, dst:bool,errors:&ErrorSource)
        ->Result<Option<Vec<u16>>,Error>{
        let mut first=None;
        let mut one_match=true;
        let mut bias_matched=false;
        let bias_id=bias.id();
        for mapping in self.mappings.iter().filter(|m|m.effective_at(when)) {
            let zone=mapping.time_zone(errors)?;
            if zone.id()=="Etc/Unknown".encode_utf16().collect::<Vec<_>>(){continue;}
            let offsets=zone.offsets(when).map_err(Error::Icu)?;
            if offsets[0].wrapping_add(offsets[1])!=total || (offsets[1]!=0)!=dst {continue;}
            let id=zone.id();
            if first.is_none(){first=Some(id.clone());}else{one_match=false;}
            if id==bias_id{bias_matched=true;}
            if !one_match && bias_matched {break;}
        }
        Ok(if bias_matched {Some(bias_id)} else {first})
    }
}
/// - path / original ReaderSupplier path, or absent fallback / repeat reads / process end.
/// - last / original strong last-country cache / hit identity and frozen mappings / replacement.
struct Finder { path:Option<Vec<u16>>, last:Mutex<Option<Arc<CountryTimeZones>>> }
static FINDER:parking_lot::ReentrantMutex<RefCell<Option<Arc<Finder>>>>=parking_lot::ReentrantMutex::new(RefCell::new(None));
fn log_utf16(priority:i32,message:&[u16]){
    extern "C" {
        fn __android_log_write(priority:i32,tag:*const c_char,text:*const c_char)->i32;
        fn native_platform_string_encoded_length(units:*const u16,length:usize)->usize;
        fn native_platform_string_encode(units:*const u16,length:usize,output:*mut c_char)->usize;
    }
    let length=unsafe{native_platform_string_encoded_length(message.as_ptr(),message.len())};
    let mut bytes=vec![0u8;length+1];
    unsafe{native_platform_string_encode(message.as_ptr(),message.len(),bytes.as_mut_ptr().cast());
        __android_log_write(priority,b"Log\0".as_ptr().cast(),bytes.as_ptr().cast());}
}
fn log(priority:i32,message:&str){log_utf16(priority,&message.encode_utf16().collect::<Vec<_>>());}
fn readout(error:&Error)->Option<BorrowedException>{
    if let Error::Original(error)=error {unsafe{error.readout.cast::<BorrowedException>().as_ref().copied()}.filter(|r|!r.context.is_null())}else{None}
}
// Companion lifetime operations for the SAME original error cause/suppression payload.
// API: M:java.lang.Throwable#addSuppressed(Throwable), C:java.io.IOException#<init>(String,Throwable)
unsafe extern "C" fn release_cause(context:*mut c_void){
    let original=Box::from_raw(context.cast::<Failure>());if let Some(destroy)=original.destroy{destroy(original.payload);}
}
// API: M:java.lang.Throwable#addSuppressed(Throwable), C:java.io.IOException#<init>(String,Throwable)
unsafe extern "C" fn describe_cause(context:*const c_void,output:*mut c_void,text:native_block_guard_abi::Text){
    let original=&*context.cast::<Failure>();if let Some(describe)=original.describe{describe(original.payload,output,text);}
}
fn into_cause(mut error:Error)->Result<Cause,Error>{
    let Some(readout)=readout(&error)else{return Err(error);};
    let Some(original)=error.take_original()else{return Err(error);};
    Ok(Cause{context:Box::into_raw(Box::new(original)).cast(),release:Some(release_cause),describe:Some(describe_cause),print_stack:None,readout})
}
fn suppress(primary:Error,close:Error,errors:&ErrorSource)->Result<Error,Error>{
    let Some(view)=readout(&primary)else{return Err(Error::Suppressed(Box::new(primary),Box::new(close)));};
    let cause=match into_cause(close){Ok(cause)=>cause,Err(close)=>return Err(Error::Suppressed(Box::new(primary),Box::new(close)))};
    match unsafe{(errors.suppress)(view,cause)}{Ok(())=>Ok(primary),Err(failure)=>Err(Error::Original(failure.into_original()))}
}
fn log_caught(priority:i32,message:&str,primary:Error,errors:&ErrorSource)->Result<(),Error>{
    log(priority,message);
    let Some(view)=readout(&primary)else{return Err(primary);};
    match unsafe{(errors.stack)(view)}{
        Ok(stack)=>{log_utf16(priority,&stack);Ok(())},
        // Unsupported native readout is not permission to discard an unknown original
        // failure. Known caught IO/XML errors carry the real constructor-issued printer.
        Err(_)=>Err(primary),
    }
}
fn constructed(result:Result<throwable::Throwable,throwable::Failure>)->Result<Error,Error>{
    match result{Ok(error)=>Ok(Error::Original(error.into_original())),Err(failure)=>Err(Error::Original(failure.into_original()))}
}
fn io_error(error:native_os_sdk::Error,errors:&ErrorSource)->Result<Error,Error>{
    if !error.is_errno(){return Ok(Error::Original(error.into_original()));}
    let message:Vec<u16>=error.to_string().encode_utf16().collect();
    let original=Error::Original(error.into_original());
    let cause=into_cause(original)?;
    constructed(unsafe{(errors.io_cause)(Some(&message),cause)})
}
fn parse_error(message:&str,errors:&ErrorSource)->Result<Error,Error>{
    let message:Vec<u16>=message.encode_utf16().collect();
    constructed((errors.exception)(Some(&message),"org.xmlpull.v1.XmlPullParserException"))
}
fn fallback(path:&[u16],primary:Error,errors:&ErrorSource)->Result<Option<Vec<u16>>,Error>{
    log_caught(6,&format!("No valid file found in set: [{}] Printing exceptions and falling back to empty map.",String::from_utf16_lossy(path)),primary,errors)?;
    Ok(None)
}
fn source_path(sources:&LookupSources)->Result<Option<Vec<u16>>,Error>{
    let root=std::env::var("ANDROID_TZDATA_ROOT").unwrap_or_else(|_|"null".to_owned());
    let path:Vec<u16>=format!("{root}/etc/tz/tzlookup.xml").encode_utf16().collect();
    // ReaderSupplier.forFile checks existence, then (!regular && readable).
    // Only IO failures select the original empty-source fallback; policy/Error propagate.
    match (sources.reader.access)(&path,0){
        Ok(())=>{},Err(error) if error.is_io()=>{
            let message:Vec<u16>=format!("{} does not exist",String::from_utf16_lossy(&path)).encode_utf16().collect();
            let primary=constructed((sources.errors.file_not_found)(Some(&message)))?;
            return fallback(&path,primary,&sources.errors);
        },
        Err(error)=>return Err(Error::Original(error.into_original())),
    }
    let regular=match (sources.reader.stat)(&path){
        Ok(stat)=>(stat.mode&0o170000)==0o100000,
        Err(error) if error.is_io()=>false,Err(error)=>return Err(Error::Original(error.into_original())),
    };
    if !regular {
        match (sources.reader.access)(&path,4){
            Ok(())=>{
                let message:Vec<u16>=format!("{} must be a regular readable file.",String::from_utf16_lossy(&path)).encode_utf16().collect();
                let primary=constructed((sources.errors.io_message)(Some(&message)))?;
                return fallback(&path,primary,&sources.errors);
            },
            Err(error) if error.is_io()=>{},Err(error)=>return Err(Error::Original(error.into_original())),
        }
    }
    Ok(Some(path))
}
fn normalized(country:&[u16],errors:&ErrorSource)->Result<Vec<u16>,Error>{
    extern "C" {fn u_strToLower_72(output:*mut u16,capacity:i32,input:*const u16,length:i32,locale:*const c_char,status:*mut i32)->i32;}
    let length=i32::try_from(country.len()).map_err(|_|allocation(errors))?;
    let mut status=0;
    let needed=unsafe{u_strToLower_72(ptr::null_mut(),0,country.as_ptr(),length,b"en_US\0".as_ptr().cast(),&mut status)};
    if status>0 && status!=15{return Err(Error::Icu(LookupError::status(status)));}
    let mut out=Vec::new();out.try_reserve_exact(needed as usize+1).map_err(|_|allocation(errors))?;
    out.resize(needed as usize+1,0);status=0;
    let written=unsafe{u_strToLower_72(out.as_mut_ptr(),out.len() as i32,country.as_ptr(),length,b"en_US\0".as_ptr().cast(),&mut status)};
    if status>0{return Err(Error::Icu(LookupError::status(status)));}out.truncate(written as usize);Ok(out)
}
/// TimeZoneFinder's real singleton. No country map or data cache is installed in Framework.
pub fn lookup_country_time_zones(country:&[u16],sources:&LookupSources)->Result<Option<Arc<CountryTimeZones>>,Error>{
    let country=normalized(country,&sources.errors)?;
    // Same original getInstance exclusion; no RefCell/data borrow spans policy callbacks.
    let finder={
        let monitor=FINDER.lock();
        let cached=monitor.borrow().clone();
        if let Some(cached)=cached{cached}else{
            let path=source_path(sources)?;
            let value=Arc::new(Finder{path,last:Mutex::new(None)});
            *monitor.borrow_mut()=Some(value.clone());value
        }
    };
    if let Some(last)=finder.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref(){
        if last.country==country{return Ok(Some(last.clone()));}
    }
    let Some(path)=&finder.path else{return Ok(None);};
    let Some(value)=read_country(path,&country,sources)? else{return Ok(None);};
    *finder.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner)=Some(value.clone());
    Ok(Some(value))
}

type Parser=*mut c_void;
extern "C" {
    fn XML_ParserCreate(encoding:*const c_char)->Parser;
    fn XML_SetUserData(parser:Parser,data:*mut c_void);
    fn XML_SetElementHandler(parser:Parser,start:Option<unsafe extern "C" fn(*mut c_void,*const c_char,*const *const c_char)>,end:Option<unsafe extern "C" fn(*mut c_void,*const c_char)>);
    fn XML_SetCharacterDataHandler(parser:Parser,text:Option<unsafe extern "C" fn(*mut c_void,*const c_char,i32)>);
    fn XML_Parse(parser:Parser,data:*const c_char,length:i32,last:i32)->i32;
    fn XML_StopParser(parser:Parser,resumable:u8)->i32;
    fn XML_ParserFree(parser:Parser);
}
struct Xml(Parser);
impl Drop for Xml{fn drop(&mut self){unsafe{XML_ParserFree(self.0);}}}
/// - parser / borrowed Expat peer / stop after matching country / read operation.
/// - wanted/text/mappings / owned operation buffers / selective extraction / return/drop.
struct Extractor {parser:Parser,wanted:Vec<u16>,depth:usize,zones:bool,seen_zones:bool,country:bool,selected:bool,id:bool,
    picker:bool,not_after:Option<i64>,text:String,default_id:Vec<u16>,mappings:Vec<Mapping>,done:bool,invalid:bool,allocation:bool}
impl Extractor{fn fail(&mut self){self.invalid=true;unsafe{XML_StopParser(self.parser,0);}}}
unsafe fn attribute<'a>(attributes:*const *const c_char,name:&[u8])->Option<&'a str>{
    let mut at=0;while !(*attributes.add(at)).is_null(){
        if CStr::from_ptr(*attributes.add(at)).to_bytes()==name{return CStr::from_ptr(*attributes.add(at+1)).to_str().ok();}at+=2;
    }None
}
fn boolean(value:Option<&str>,default:Option<bool>)->Option<bool>{match value{None=>default,Some("y")=>Some(true),Some("n")=>Some(false),_=>None}}
// ABI-INTEROP: XML_SetElementHandler
unsafe extern "C" fn start(data:*mut c_void,name:*const c_char,attributes:*const *const c_char){
    let e=&mut *data.cast::<Extractor>();e.depth+=1;
    let name=CStr::from_ptr(name).to_bytes();
    if e.id {e.fail();return;}
    match e.depth{
        1=>if name!=b"timezones"{e.fail();},
        2=>if name==b"countryzones" && !e.seen_zones{e.zones=true;e.seen_zones=true;},
        3 if e.zones && name==b"country"=>{
            let code=attribute(attributes,b"code");let default=attribute(attributes,b"default");
            if code.map_or(true,str::is_empty)||default.map_or(true,str::is_empty)
                ||boolean(attribute(attributes,b"defaultBoost"),Some(false)).is_none()
                ||boolean(attribute(attributes,b"everutc"),None).is_none(){e.fail();return;}
            e.country=true;e.selected=code.unwrap().to_lowercase().encode_utf16().eq(e.wanted.iter().copied());
            if e.selected{e.default_id=default.unwrap().encode_utf16().collect();}
        },
        4 if e.country && name==b"id"=>{
            let Some(picker)=boolean(attribute(attributes,b"picker"),Some(true))else{e.fail();return;};
            let not_after=match attribute(attributes,b"notafter"){None=>None,Some(value)=>match value.parse::<i64>(){Ok(v)=>Some(v),Err(_)=>{e.fail();return;}}};
            e.id=true;e.picker=picker;e.not_after=not_after;e.text.clear();
        },_=>{},
    }
}
// ABI-INTEROP: XML_SetElementHandler
unsafe extern "C" fn end(data:*mut c_void,name:*const c_char){
    let e=&mut *data.cast::<Extractor>();let name=CStr::from_ptr(name).to_bytes();
    if e.depth==4 && e.id && name==b"id"{
        if e.text.is_empty(){e.fail();return;}
        if e.selected {
            if e.mappings.try_reserve(1).is_err(){e.allocation=true;e.fail();return;}
            e.mappings.push(Mapping{id:e.text.encode_utf16().collect(),picker:e.picker,not_after:e.not_after,zone:Mutex::new(None)});
        }e.id=false;
    }
    if e.depth==3 && e.country && name==b"country"{e.country=false;if e.selected{e.done=true;XML_StopParser(e.parser,0);}}
    if e.depth==2 && name==b"countryzones"{e.zones=false;}
    e.depth-=1;
}
// ABI-INTEROP: XML_SetCharacterDataHandler
unsafe extern "C" fn text(data:*mut c_void,text:*const c_char,length:i32){
    let e=&mut *data.cast::<Extractor>();if !e.id{return;}
    if e.text.try_reserve(length as usize).is_err(){e.allocation=true;e.fail();return;}
    e.text.push_str(std::str::from_utf8_unchecked(std::slice::from_raw_parts(text.cast(),length as usize)));
}
// A read/parse primary remains pending until close. The original lookup catch is
// outside the try-with-resources scope; a close Error is suppressed on a caught
// IO/XML primary, while an uncaught primary retains its same original failure.
enum ProcessingFailure { Caught(Error), Uncaught(Error) }
fn validate(country:Vec<u16>,mut mappings:Vec<Mapping>,default:&[u16])->Result<Arc<CountryTimeZones>,Error>{
    let database=initialization::get().map_err(Error::Initialization)?;
    mappings.retain(|mapping|{
        let id=String::from_utf16(&mapping.id).expect("Expat emitted UTF-8");
        if database.has_time_zone(&id){true}else{log(5,&format!("Skipping invalid zone: {id}"));false}
    });
    let default=String::from_utf16(default).expect("Expat emitted UTF-8");
    if !database.has_time_zone(&default){log(5,&format!("Invalid default time zone ID: {default}"));}
    Ok(Arc::new(CountryTimeZones{country,mappings}))
}
fn read_country(path:&[u16],wanted:&[u16],sources:&LookupSources)->Result<Option<Arc<CountryTimeZones>>,Error>{
    let fd=match (sources.reader.open)(path){
        Ok(fd)=>fd,Err(error) if error.is_io()=>{
            let primary=io_error(error,&sources.errors)?;log_caught(5,"Error reading country zones ",primary,&sources.errors)?;return Ok(None);
        },
        Err(error)=>return Err(Error::Original(error.into_original())),
    };
    let body=(||{
        let xml=Xml(unsafe{XML_ParserCreate(b"UTF-8\0".as_ptr().cast())});
        if xml.0.is_null(){return Err(ProcessingFailure::Uncaught(allocation(&sources.errors)));}
        let mut e=Extractor{parser:xml.0,wanted:wanted.to_vec(),depth:0,zones:false,seen_zones:false,country:false,selected:false,id:false,
            picker:true,not_after:None,text:String::new(),default_id:Vec::new(),mappings:Vec::new(),done:false,invalid:false,allocation:false};
        unsafe{XML_SetUserData(xml.0,(&mut e as *mut Extractor).cast());XML_SetElementHandler(xml.0,Some(start),Some(end));XML_SetCharacterDataHandler(xml.0,Some(text));}
        let mut buffer=[0u8;8192];
        loop{
            let count=match (sources.reader.read)(&fd,&mut buffer){
                Ok(count)=>count,Err((true,error))=>return Err(match io_error(error,&sources.errors){Ok(primary)=>ProcessingFailure::Caught(primary),Err(failure)=>ProcessingFailure::Uncaught(failure)}),
                Err((false,error))=>return Err(ProcessingFailure::Uncaught(Error::Original(error.into_original()))),
            };
            if count>buffer.len(){return Err(ProcessingFailure::Uncaught(Error::ReadCount{count,capacity:buffer.len()}));}
            let status=unsafe{XML_Parse(xml.0,buffer.as_ptr().cast(),count as i32,i32::from(count==0))};
            if e.allocation{return Err(ProcessingFailure::Uncaught(allocation(&sources.errors)));}
            if e.done{return validate(wanted.to_vec(),e.mappings,&e.default_id).map(Some).map_err(ProcessingFailure::Uncaught);}
            if status==0||e.invalid{return Err(match parse_error("Invalid tzlookup XML at the original country lookup",&sources.errors){
                Ok(primary)=>ProcessingFailure::Caught(primary),Err(failure)=>ProcessingFailure::Uncaught(failure)});}
            if count==0{
                if !e.seen_zones{return Err(match parse_error("Missing countryzones element in tzlookup XML",&sources.errors){
                    Ok(primary)=>ProcessingFailure::Caught(primary),Err(failure)=>ProcessingFailure::Uncaught(failure)});}
                return Ok(None);
            }
        }
    })();
    if let Err(close)=(sources.reader.close)(&fd){
        // A failed IOException construction is itself the close failure. A pending
        // primary still wins and owns that exact failure as suppressed.
        let (close,caught)=if close.is_io(){match io_error(close,&sources.errors){
            Ok(close)=>(close,true),Err(failure)=>(failure,false),
        }}else{(Error::Original(close.into_original()),false)};
        return match body{
            Err(ProcessingFailure::Uncaught(primary))=>Err(Error::Suppressed(Box::new(primary),Box::new(close))),
            Err(ProcessingFailure::Caught(primary))=>{
                let primary=suppress(primary,close,&sources.errors)?;
                log_caught(5,"Error reading country zones ",primary,&sources.errors)?;Ok(None)
            },
            Ok(_) if caught=>{log_caught(5,"Error reading country zones ",close,&sources.errors)?;Ok(None)},
            Ok(_)=>Err(close),
        };
    }
    match body{Ok(value)=>Ok(value),Err(ProcessingFailure::Caught(error))=>{log_caught(5,"Error reading country zones ",error,&sources.errors)?;Ok(None)},Err(ProcessingFailure::Uncaught(error))=>Err(error)}
}

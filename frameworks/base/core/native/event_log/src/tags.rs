// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! EventLog's sole tag-file cache. Native HashMaps hold shared immutable UTF16 names;
//! only this Framework owner reads/publishes them. The entire original initialization
//! is serialized/reentrant, with no field loan across IO, codec or Log callbacks.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use crate::native_event_log::Error;
use native_core_oj::{native_buffered_input_stream::{self as input,InputStream},
    native_file_input_stream as file,native_input_stream_reader::InputStreamReader};
use native_core_libart::native_streams::Reader;
use file::FileInputStream;
use native_handler_runtime::CallbackFailure;
use parking_lot::ReentrantMutex;
use std::{collections::HashMap,sync::{Arc,Mutex,OnceLock}};
struct Maps{codes:HashMap<Arc<[u16]>,i32>,names:HashMap<i32,Arc<[u16]>>}
struct Cache{gate:ReentrantMutex<()>,fields:Mutex<Option<Maps>>}
fn cache()->&'static Cache{static CACHE:OnceLock<Cache>=OnceLock::new();CACHE.get_or_init(||Cache{
    gate:ReentrantMutex::new(()),fields:Mutex::new(None)})}
fn io(error:&CallbackFailure)->bool{native_throwable_sdk::has_catch_membership(error,
    native_throwable_sdk::CatchMembership::IOException)}
fn wtf(message:&str,error:&CallbackFailure)->Result<(),Error>{
    let cause=native_throwable_sdk::retained_cause(error).ok_or_else(||Error::Core(error.clone()))?;
    unsafe{crate::native_log_wtf::wtf_exception(crate::native_log_wtf::MAIN,"EventLog",message,cause)}
        .map(|_|()).map_err(Error::Printing)
}
// The same Core stream owner supplies Rust RAII, replacing this reader's private bridge.
struct File(FileInputStream);
impl InputStream for File {
    unsafe fn read(&self, bytes: *mut u8, length: usize, offset: i32, count: i32)
        -> Result<i32, CallbackFailure> {
        self.0.read_region(bytes, length, offset, count).map_err(input::stream_error)
    }
    unsafe fn read_one(&self) -> Result<i32, CallbackFailure> {
        file::read_single_byte_with(|bytes| self.read_array(Some(bytes), 0, 1))
    }
    unsafe fn read_array(&self, bytes: Option<&crate::native_byte_array_storage::ByteArray>, offset: i32, count: i32)
        -> Result<i32, CallbackFailure> {
        file::read_array(self.0.as_raw(), bytes, offset, count)
    }
    fn available(&self) -> Result<i32, CallbackFailure> {
        self.0.available().map_err(input::stream_error)
    }
    fn close(&self) -> Result<(), CallbackFailure> {
        self.0.close().map_err(input::stream_error)
    }
}
// Native local BufferedReader state, with the original 256 UTF16-unit buffer.
// Only this private reader owns/mutates it. CR/LF/skipLF and partial line/error/EOF
// behavior are preserved; no whole-file snapshot or Java Reader hierarchy exists.
struct Lines<'a>{reader:InputStreamReader<'a>,chars:[u16;256],next:usize,end:usize,skip_lf:bool}
impl Lines<'_>{
    fn line(&mut self)->Result<Option<Vec<u16>>,Error>{
        let mut line=Vec::new();
        loop{
            if self.next==self.end{
                let count=self.reader.read(&mut self.chars).map_err(Error::Core)?;
                if count<0{return Ok((!line.is_empty()).then_some(line));}
                if count==0{continue;}
                self.next=0;self.end=count as usize;
            }
            if self.skip_lf{self.skip_lf=false;if self.chars[self.next]==10{self.next+=1;continue;}}
            let start=self.next;
            while self.next<self.end&&!matches!(self.chars[self.next],10|13){self.next+=1;}
            line.try_reserve(self.next-start).map_err(|_|Error::Allocation)?;
            line.extend_from_slice(&self.chars[start..self.next]);
            if self.next<self.end{self.skip_lf=self.chars[self.next]==13;self.next+=1;return Ok(Some(line));}
        }
    }
}
fn space(unit:u16)->bool{matches!(unit,9..=13|32)}
fn word(unit:u16)->bool{matches!(unit,48..=57|65..=90|95|97..=122)}
fn dot(unit:u16)->bool{!matches!(unit,10|13|0x85|0x2028|0x2029)}
fn trim_start(mut value:&[u16])->&[u16]{while value.first().copied().is_some_and(space){value=&value[1..];}value}
fn comment(line:&[u16])->bool{let line=trim_start(line);line.is_empty()||line[0]==35&&line[1..].iter().copied().all(dot)}
fn parse(line:&[u16])->Option<(&[u16],&[u16])>{
    let line=trim_start(line);let digits=line.iter().take_while(|u|matches!(**u,48..=57)).count();
    if digits==0||!line.get(digits).copied().is_some_and(space){return None;}
    let number=&line[..digits];let rest=trim_start(&line[digits..]);
    let words=rest.iter().take_while(|u|word(**u)).count();if words==0{return None;}
    let name=&rest[..words];let mut rest=trim_start(&rest[words..]);
    while rest.last().copied().is_some_and(space){rest=&rest[..rest.len()-1];}
    if !rest.is_empty()&&!(rest.len()>=2&&rest[0]==40&&rest[rest.len()-1]==41&&rest[1..rest.len()-1].iter().copied().all(dot)){return None;}
    Some((number,name))
}
fn initialize()->Result<(),Error>{
    let cache=cache();let _gate=cache.gate.lock();
    {let mut maps=cache.fields.lock().unwrap_or_else(|e|e.into_inner());
        if maps.is_some(){return Ok(());}
        // Publish both original empty maps before any IO/policy/log callback. Reentry
        // sees this actual partial state, not a second read or invented readiness flag.
        *maps=Some(Maps{codes:HashMap::new(),names:HashMap::new()});}
    let path: Vec<u16> = "/system/etc/event-log-tags".encode_utf16().collect();
    let file=match FileInputStream::open(&path).map(File).map_err(input::stream_error){Ok(file)=>file,Err(error) if io(&error)=>{
        return wtf("Error reading /system/etc/event-log-tags",&error);
    },Err(error)=>return Err(Error::Core(error))};
    // Private owned disk input: there is no mapping/unmap or shared-array alias dependency
    // on another IO operation. Its local decoder buffer never escapes to policy callbacks.
    let reader=unsafe{InputStreamReader::new(&file)}.map_err(Error::Core)?;
    let mut lines=Lines{reader,chars:[0;256],next:0,end:0,skip_lf:false};
    let result=(||{
        while let Some(line)=lines.line()?{
            if comment(&line){continue;}
            let Some((number,name))=parse(&line)else{
                let mut message:Vec<u16>="Bad entry in /system/etc/event-log-tags: ".encode_utf16().collect();message.extend_from_slice(&line);
                unsafe{crate::native_log_wtf::wtf_exception_units(crate::native_log_wtf::MAIN,"EventLog",Some(&message),
                    crate::native_log_wtf::Cause{context:std::ptr::null_mut(),release:None,describe:None,print_stack:None,
                        readout:native_throwable_print_abi::BorrowedException::UNAVAILABLE})}.map_err(Error::Printing)?;continue;
            };
            let number=match native_core_oj::native_integer_sdk_owner::parse_int(Some(number)){
                Ok(number)=>number,Err(error) if native_throwable_sdk::has_catch_membership(&error,native_throwable_sdk::CatchMembership::NumberFormat)=>{
                    let cause=native_throwable_sdk::retained_cause(&error).ok_or_else(||Error::Core(error.clone()))?;
                    let mut message:Vec<u16>="Error in /system/etc/event-log-tags: ".encode_utf16().collect();message.extend_from_slice(&line);
                    unsafe{crate::native_log_wtf::wtf_exception_units(crate::native_log_wtf::MAIN,"EventLog",Some(&message),cause)}.map_err(Error::Printing)?;continue;
                },Err(error)=>return Err(Error::Core(error)),
            };
            let name:Arc<[u16]>=Arc::from(name);
            let retired={let mut maps=cache.fields.lock().unwrap_or_else(|e|e.into_inner());let maps=maps.as_mut().expect("published original maps");
                if !maps.codes.contains_key(name.as_ref()){
                    maps.codes.try_reserve(1).map_err(|_|Error::Allocation)?;
                }
                maps.codes.insert(name.clone(),number);
                // The first original put remains committed if the second
                // Native map growth fails; there is no cache rollback.
                if !maps.names.contains_key(&number){maps.names.try_reserve(1).map_err(|_|Error::Allocation)?;}
                maps.names.insert(number,name)};
            drop(retired);
        }Ok(())
    })();
    let result=match result{Err(Error::Core(error)) if io(&error)=>wtf("Error reading /system/etc/event-log-tags",&error),other=>other};
    match lines.reader.close(){Ok(())=>result,Err(error) if io(&error)=>result,Err(error)=>Err(Error::Core(error))}
}
/// Original nullable name lookup after the single shared tag-file initialization.
pub fn tag_name(tag:i32)->Result<Option<Arc<[u16]>>,Error>{
    initialize()?;Ok(cache().fields.lock().unwrap_or_else(|e|e.into_inner()).as_ref().expect("initialized maps").names.get(&tag).cloned())
}
/// Original nullable name query; an unknown or null name returns -1 after initialization.
pub fn tag_code(name:Option<&[u16]>)->Result<i32,Error>{
    initialize()?;let maps=cache().fields.lock().unwrap_or_else(|e|e.into_inner());
    Ok(name.and_then(|name|maps.as_ref().expect("initialized maps").codes.get(name)).copied().unwrap_or(-1))
}

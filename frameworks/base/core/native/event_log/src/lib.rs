// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Complete EventLog value/record/tag owner. The original liblog and Core codec/IO
//! owners remain shared. No Java Object/Class, provider or extra logging service.
#![deny(missing_docs)]
mod error;
mod event;
mod tags;
pub use error::{Error, Fault};
pub use event::Event;
#[cfg(not(native_framework_libcore))]
pub use error::Failure;
#[cfg(not(native_framework_libcore))]
pub use event::Value;
#[cfg(not(native_framework_libcore))]
pub use tags::{tag_code, tag_name};
#[cfg(not(native_framework_libcore))]
pub use native_event_log_client::{EventItem, write_event_int32, write_event_int64,
    write_event_float32, write_event_string, write_event_array};
use crate::native_byte_array_storage::ByteArray;
use std::ffi::c_void;

#[repr(C)]
struct ReadResult {kind:i32,error:i32}
extern "C" {
    fn native_event_log_read(tags:*const i32,count:usize,timestamp:i64,wrapping:bool,
        context:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const u8,usize)->i32)->ReadResult;
}
struct Read<'a>{output:&'a mut dyn FnMut(Event)->Result<(),Error>,failure:Option<Error>}
// API: M:android.util.EventLog#readEvents(int[],java.util.Collection<android.util.EventLog.Event>), M:android.util.EventLog#readEventsOnWrapping(int[],long,java.util.Collection<android.util.EventLog.Event>)
unsafe extern "C" fn receive(context:*mut c_void,bytes:*const u8,length:usize)->i32{
    let read=&mut *context.cast::<Read<'_>>();
    let result=(||{
        let mut data=Vec::new();data.try_reserve_exact(length).map_err(|_|Error::Allocation)?;
        if length!=0{data.extend_from_slice(std::slice::from_raw_parts(bytes,length));}
        let event=Event::from_bytes(Some(ByteArray::from_vec(data).map_err(Error::array)?))?;
        (read.output)(event)
    })();
    match result{Ok(())=>0,Err(error)=>{read.failure=Some(error);1}}
}
fn read(tags:Option<&[i32]>,timestamp:i64,wrapping:bool,
    output:Option<&mut dyn FnMut(Event)->Result<(),Error>>)->Result<(),Error>{
    // The original JNI entry checks both nullable arguments before liblog allocation.
    let tags=tags.ok_or_else(||Error::fault(Fault::Null))?;
    let output=output.ok_or_else(||Error::fault(Fault::Null))?;
    let mut read=Read{output,failure:None};
    let result=unsafe{native_event_log_read(tags.as_ptr(),tags.len(),timestamp,wrapping,
        (&mut read as *mut Read<'_>).cast(),receive)};
    // C++'s logger-list RAII has completed before the original collection error returns.
    if let Some(error)=read.failure{return Err(error);}
    match result.kind{0=>Ok(()),1=>Err(Error::Io(std::io::Error::from_raw_os_error(result.error))),
        2=>Err(Error::EventTooShort),_=>Err(Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "liblog stopped without its receiving-collection failure")))}
}
/// Original nonblocking read, adding real matching Events in their original order.
/// The callback replaces Collection.add; previously added events survive any failure.
pub fn read_events(tags:Option<&[i32]>,output:Option<&mut dyn FnMut(Event)->Result<(),Error>>)->Result<(),Error>{
    read(tags,0,false,output)
}
/// Same original liblog wrapping read and nanosecond timestamp, with no new waiter/thread.
pub fn read_events_on_wrapping(tags:Option<&[i32]>,timestamp:i64,
    output:Option<&mut dyn FnMut(Event)->Result<(),Error>>)->Result<(),Error>{read(tags,timestamp,true,output)}

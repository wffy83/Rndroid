// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/EventLog.java
//   Copyright (C) 2007 The Android Open Source Project
// frameworks/base/core/jni/android_util_EventLog.cpp
//   Copyright (C) 2007-2014 The Android Open Source Project

//! Stateless Framework android.util.EventLog client of the original liblog event-list owner.

/// Item types supported by the original `EventLog.writeEvent(int, Object[])` JNI path.
pub enum EventItem<'a> {
    /// A Java null element, emitted as the string `NULL` by eventlog_helper.h.
    Null,
    /// Signed int payload.
    Int32(i32),
    /// Signed long payload.
    Int64(i64),
    /// IEEE-754 float payload.
    Float32(f32),
    /// Immutable Unicode text value.
    String(&'a str),
    /// Original UTF-16 text value, including isolated surrogates.
    StringUtf16(&'a [u16]),
}

#[repr(C)]
struct WireItem {
    kind: i32,
    number: i64,
    fractional: f32,
    text: *const u8,
    text_length: usize,
}

extern "C" {
    fn native_event_log_write_int32(tag: i32, value: i32) -> i32;
    fn native_event_log_write_int64(tag: i32, value: i64) -> i32;
    fn native_event_log_write_float32(tag:i32,value:f32)->i32;
    fn native_event_log_write_string(tag:i32,bytes:*const u8,length:usize,present:bool)->i32;
    fn native_event_log_write_array(tag:i32,count:usize,null_array:bool,context:*mut std::ffi::c_void,
        next:unsafe extern "C" fn(*mut std::ffi::c_void,usize,*mut WireItem)) -> i32;
}

/// Original `EventLog.writeEvent(int, int)` overload. This writes one scalar
/// event-list item, preserving liblog's signed return value and JNI wire form.
pub fn write_event_int32(tag: i32, value: i32) -> i32 {
    unsafe { native_event_log_write_int32(tag, value) }
}

/// Original `EventLog.writeEvent(int, long)` overload, retaining the complete uptime value.
pub fn write_event_int64(tag: i32, value: i64) -> i32 {
    unsafe { native_event_log_write_int64(tag, value) }
}

/// Original float overload, retaining the raw IEEE-754 value.
pub fn write_event_float32(tag:i32,value:f32)->i32{unsafe{native_event_log_write_float32(tag,value)}}
/// Original nullable String overload, using the same Android14 JNI byte encoding.
pub fn write_event_string(tag:i32,value:Option<&[u16]>)->i32{
    let bytes=value.map(|value|event_utf16_bytes(value.iter().copied()));
    unsafe{native_event_log_write_string(tag,bytes.as_ref().map_or(std::ptr::null(),|v|v.as_ptr()),
        bytes.as_ref().map_or(0,Vec::len),bytes.is_some())}
}

fn event_string_bytes(value: &str) -> Vec<u8> {
    // ScopedUtfChars follows this Android 14 ART's GetStringUTFChars: NUL is C0 80,
    // valid surrogate pairs use four bytes and isolated surrogates retain three bytes.
    event_utf16_bytes(value.encode_utf16())
}

fn event_utf16_bytes(units: impl Iterator<Item = u16>) -> Vec<u8> {
    let mut bytes = Vec::new();
    for decoded in char::decode_utf16(units) {
        match decoded {
            Ok('\0') => bytes.extend_from_slice(&[0xc0, 0x80]),
            Ok(value) => {
                let mut buffer = [0; 4];
                bytes.extend_from_slice(value.encode_utf8(&mut buffer).as_bytes());
            }
            Err(error) => {
                let unit = error.unpaired_surrogate();
                bytes.push(0xe0 | (unit >> 12) as u8);
                bytes.push(0x80 | ((unit >> 6) & 0x3f) as u8);
                bytes.push(0x80 | (unit & 0x3f) as u8);
            }
        }
    }
    bytes
}

/// Original EventLog.writeEvent array overload. The signed liblog return status is returned
/// unchanged; Java callers such as MetricsLogger may intentionally ignore it.
pub fn write_event_array(tag: i32, values: Option<&[EventItem<'_>]>) -> i32 {
    struct Items<'a,'b>{values:&'a [EventItem<'b>],text:Option<Vec<u8>>}
    // API: M:android.util.EventLog#writeEvent(int,java.lang.Object...)
    unsafe extern "C" fn next(context:*mut std::ffi::c_void,index:usize,output:*mut WireItem){
        let items=&mut *context.cast::<Items<'_, '_>>();
        // Called only after liblog's original status check, for at most 255 items.
        // Its text loan ends after operator<< and before this next callback.
        let mut item=WireItem{kind:0,number:0,fractional:0.0,text:std::ptr::null(),text_length:0};
        items.text=None;
        match &items.values[index]{
            EventItem::Null=>{},
            EventItem::Int32(value)=>{item.kind=1;item.number=i64::from(*value);},
            EventItem::Int64(value)=>{item.kind=2;item.number= *value;},
            EventItem::Float32(value)=>{item.kind=3;item.fractional= *value;},
            EventItem::String(value)=>{item.kind=4;items.text=Some(event_string_bytes(value));},
            EventItem::StringUtf16(value)=>{item.kind=4;items.text=Some(event_utf16_bytes(value.iter().copied()));},
        }
        if let Some(bytes)=&items.text{item.text=bytes.as_ptr();item.text_length=bytes.len();}
        output.write(item);
    }
    let mut items=Items{values:values.unwrap_or(&[]),text:None};
    unsafe{native_event_log_write_array(tag,items.values.len(),values.is_none(),
        (&mut items as *mut Items<'_, '_>).cast(),next)}
}

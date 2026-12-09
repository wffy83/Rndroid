// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/TimeUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! Android 14 core/java/android/util/TimeUtils.java, complete original utility owner.
//! Duration scratch arrays become per-call buffers; a native lock preserves exclusion.
//! Date formatter state remains
//! shared in this same original Framework owner, never statically copied into APPs.

#[cfg(not(native_framework_libcore))]
extern crate self as native_time_utils;

#[cfg(target_os="android")]
use native_handler_runtime::CallbackFailure;
#[cfg(not(target_os="android"))]
type CallbackFailure=std::io::Error;
fn allocation_failure()->CallbackFailure{
    #[cfg(target_os="android")] {platform::allocation_failure()}
    #[cfg(not(target_os="android"))] {std::io::Error::new(std::io::ErrorKind::Other,"TimeUtils output allocation")}
}
fn array_failure()->CallbackFailure{
    #[cfg(target_os="android")] {platform::array_failure()}
    #[cfg(not(target_os="android"))] {std::io::Error::new(std::io::ErrorKind::InvalidInput,"TimeUtils width overflow")}
}
fn null_failure()->CallbackFailure{
    #[cfg(target_os="android")] {platform::null_failure()}
    #[cfg(not(target_os="android"))] {std::io::Error::new(std::io::ErrorKind::InvalidInput,"null time")}
}
#[cfg(target_os="android")]
mod platform;
#[cfg(target_os="android")]
pub use platform::*;
#[cfg(target_os="android")]
use platform::{initialize,scratch_ready};
// The pre-existing host formatter has no Android default-data source or retained date objects.
#[cfg(not(target_os="android"))]
fn initialize()->Result<(),CallbackFailure>{Ok(())}
#[cfg(not(target_os="android"))]
fn scratch_ready()->Result<(),CallbackFailure>{Ok(())}
// The original lock also serialized virtual PrintWriter.print with every duration
// overload. Keep that observable exclusion/reentry with a native lock; the Java lock
// object, its allocation/null slot and shared scratch buffers remain retired.
static FORMAT_SERIAL:parking_lot::ReentrantMutex<()>=parking_lot::ReentrantMutex::new(());
/// Original field length for 999 days.
pub const HUNDRED_DAY_FIELD_LEN:i32=19;
/// Original conversion constant.
pub const NANOS_PER_MS:i64=1_000_000;
/// Original fixed Instant, represented by its exact epoch milliseconds.
pub const MIN_USE_DATE_OF_TIMEZONE:i64=1_546_300_800_000;
const SECONDS_PER_MINUTE:i32=60;
const SECONDS_PER_HOUR:i32=3600;
const SECONDS_PER_DAY:i32=86400;

fn accum_field(mut amount:i32,suffix:i32,always:bool,zero_pad:i32)->i32{
    if amount>999 {let mut length=0;while amount!=0{length+=1;amount/=10;}return length+suffix;}
    if amount>99||(always&&zero_pad>=3){3+suffix}
    else if amount>9||(always&&zero_pad>=2){2+suffix}
    else if always||amount>0{1+suffix}else{0}
}
fn print_field(out:&mut Vec<u16>,mut amount:i32,suffix:u16,always:bool,zero_pad:i32){
    if !always&&amount<=0{return;}
    if amount>999{out.extend(amount.to_string().encode_utf16());}
    else{
        let start=out.len();
        if (always&&zero_pad>=3)||amount>99{let digit=amount/100;out.push((digit+48) as u16);amount-=digit*100;}
        if (always&&zero_pad>=2)||amount>9||start!=out.len(){let digit=amount/10;out.push((digit+48) as u16);amount-=digit*10;}
        out.push(amount.wrapping_add(48) as u16);
    }out.push(suffix);
}
fn format_duration_locked(duration:i64,field_len:i32)->Result<Vec<u16>,CallbackFailure>{
    let mut out=Vec::new();
    out.try_reserve_exact(field_len.max(HUNDRED_DAY_FIELD_LEN+10) as usize).map_err(|_|allocation_failure())?;
    if duration==0&&field_len==i32::MIN{return Err(array_failure());}
    if duration==0{out.resize(field_len.saturating_sub(1).max(0) as usize,32);out.push(48);return Ok(out);}
    let prefix=if duration>0{43}else{45};
    let duration=if duration<0{duration.wrapping_neg()}else{duration};
    let millis=(duration%1000) as i32;
    // Java divides as long BEFORE Math.floor converts to double and saturating int narrowing.
    let mut seconds=((duration/1000) as f64).floor() as i32;
    let days=if seconds>=SECONDS_PER_DAY{seconds/SECONDS_PER_DAY}else{0};seconds-=days*SECONDS_PER_DAY;
    let hours=if seconds>=SECONDS_PER_HOUR{seconds/SECONDS_PER_HOUR}else{0};seconds-=hours*SECONDS_PER_HOUR;
    let minutes=if seconds>=SECONDS_PER_MINUTE{seconds/SECONDS_PER_MINUTE}else{0};seconds-=minutes*SECONDS_PER_MINUTE;
    if field_len!=0{
        let mut len=accum_field(days,1,false,0);
        len+=accum_field(hours,1,len>0,2);len+=accum_field(minutes,1,len>0,2);len+=accum_field(seconds,1,len>0,2);
        len+=accum_field(millis,2,true,if len>0{3}else{0})+1;
        if field_len>len{out.resize((field_len-len) as usize,32);}
    }
    out.push(prefix);let start=out.len();let pad=field_len!=0;
    print_field(&mut out,days,100,false,0);
    let always=out.len()!=start;print_field(&mut out,hours,104,always,if pad{2}else{0});
    let always=out.len()!=start;print_field(&mut out,minutes,109,always,if pad{2}else{0});
    let always=out.len()!=start;print_field(&mut out,seconds,115,always,if pad{2}else{0});
    let always=out.len()!=start;print_field(&mut out,millis,109,true,if pad&&always{3}else{0});out.push(115);Ok(out)
}
/// All original duration overloads share this body, including nonzero/negative fieldLen.
pub fn format_duration_padded(duration:i64,field_len:i32)->Result<Vec<u16>,CallbackFailure>{scratch_ready()?;let _serial=FORMAT_SERIAL.lock();format_duration_locked(duration,field_len)}
/// Original formatDuration(long) String result.
pub fn format_duration(duration:i64)->Result<Vec<u16>,CallbackFailure>{format_duration_padded(duration,0)}
/// Both original final StringBuilder append overloads.
pub fn append_duration_padded(duration:i64,out:&mut Vec<u16>,field_len:i32)->Result<(),CallbackFailure>{
    scratch_ready()?;let _serial=FORMAT_SERIAL.lock();
    let text=format_duration_locked(duration,field_len)?;out.try_reserve(text.len()).map_err(|_|allocation_failure())?;out.extend(text);Ok(())
}
/// Original zero-width StringBuilder overload.
pub fn append_duration(duration:i64,out:&mut Vec<u16>)->Result<(),CallbackFailure>{append_duration_padded(duration,out,0)}
/// Both original PrintWriter overloads; the receiver closure invokes its actual print(String).
pub fn print_duration(duration:i64,field_len:i32,print:&mut dyn FnMut(&[u16])->Result<(),CallbackFailure>)->Result<(),CallbackFailure>{
    scratch_ready()?;let _serial=FORMAT_SERIAL.lock();
    print(&format_duration_locked(duration,field_len)?)
}
/// Original (time,now,StringBuilder), including zero's independent `--` path.
pub fn append_duration_between(time:i64,now:i64,out:&mut Vec<u16>)->Result<(),CallbackFailure>{
    initialize()?;if time==0{out.extend([45,45]);Ok(())}else{append_duration(time.wrapping_sub(now),out)}
}
/// Original (time,now,PrintWriter), including zero before duration formatting.
pub fn print_duration_between(time:i64,now:i64,print:&mut dyn FnMut(&[u16])->Result<(),CallbackFailure>)->Result<(),CallbackFailure>{
    initialize()?;if time==0{print(&[45,45])}else{print_duration(time.wrapping_sub(now),0,print)}
}
/// Original formatTime(long,long), preserving signed long subtraction/negation.
pub fn format_time(time:i64,reference:i64)->Result<Vec<u16>,CallbackFailure>{
    initialize()?;let diff=time.wrapping_sub(reference);
    Ok((if diff>0{format!("{time} (in {diff} ms)")}else if diff<0{format!("{time} ({} ms ago)",diff.wrapping_neg())}else{format!("{time} (now)")}).encode_utf16().collect())
}
// Existing SystemClock Rust/C++ language seams, supplied once by Frame's original
// libutils-backed clock owner. Formatting needs these scalar reads, not the
// SystemClock network query / TimeDetector / BinderProxy / Parcel dependency graph.
#[cfg(target_os="android")]
extern "C" {
    fn native_system_clock_uptime_nanos()->i64;
    fn native_system_clock_elapsed_realtime_millis()->i64;
}
/// Original uptimeMillis reference: same uptimeNanos / 1,000,000 as SystemClock.
#[cfg(target_os="android")]
pub fn format_uptime(time:i64)->Result<Vec<u16>,CallbackFailure>{initialize()?;format_time(time,unsafe{native_system_clock_uptime_nanos()}/1_000_000)}
/// Original elapsedRealtime reference.
#[cfg(target_os="android")]
pub fn format_realtime(time:i64)->Result<Vec<u16>,CallbackFailure>{initialize()?;format_time(time,unsafe{native_system_clock_elapsed_realtime_millis()})}
/// Inclusive LocalTime comparison, with valid times represented by their original nano-of-day.
pub fn is_time_between(reference:Option<u64>,start:Option<u64>,end:Option<u64>)->Result<bool,CallbackFailure>{
    initialize()?;let reference=reference.ok_or_else(null_failure)?;
    let start=start.ok_or_else(null_failure)?;let end=end.ok_or_else(null_failure)?;
    Ok(!((reference<start&&reference>end)||((reference<end&&reference<start&&start<end)||(reference>end&&reference>start)&&start<end)))
}

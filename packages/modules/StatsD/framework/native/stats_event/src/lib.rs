// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Consumed android.util.StatsEvent builder operations, using the shared libstatssocket encoder.
//! Pulled snapshots and pushed delivery use that same engine; no Java byte-buffer implementation
//! or second encoding engine is introduced.
use std::{ffi::c_void, ptr::NonNull};
pub mod sdk;

extern "C" {
    fn AStatsEvent_obtain() -> *mut c_void;
    fn AStatsEvent_setAtomId(event: *mut c_void, atom: u32);
    fn AStatsEvent_writeInt64(event: *mut c_void, value: i64);
    fn AStatsEvent_writeInt32(event: *mut c_void, value: i32);
    fn AStatsEvent_writeInt32Array(event: *mut c_void, values: *const i32, length: usize);
    fn AStatsEvent_writeFloat(event: *mut c_void, value: f32);
    fn AStatsEvent_writeBool(event: *mut c_void, value: bool);
    fn AStatsEvent_writeByteArray(event: *mut c_void, value: *const u8, length: usize);
    fn AStatsEvent_addBoolAnnotation(event: *mut c_void, id: u8, value: bool);
    fn AStatsEvent_writeAttributionChain(event: *mut c_void, uids: *const u32,
        tags: *const *const std::ffi::c_char, count: u8);
    fn AStatsEvent_write(event: *mut c_void) -> i32;
    fn AStatsEvent_release(event: *mut c_void);
    fn native_stats_event_write_string_bridge(event: *mut c_void, bytes: *const u8, length: usize);
    fn native_stats_event_write_attribution_chain_bridge(event: *mut c_void, uids: *const i32,
        uid_count: i32, tags: *const *const u8, tag_lengths: *const usize, tag_count: i32);
    fn native_stats_event_build_bridge(event: *mut c_void, length: *mut usize, pooled: bool) -> *const u8;
}

/// Non-pooled StatsEvent.getBytes snapshot. The builder's engine allocation has been released.
#[derive(Debug)]
pub struct StatsEvent(Vec<u8>);
impl StatsEvent {
    /// Borrowed encoded event for the original StatsEventParcel buffer field.
    pub fn bytes(&self) -> &[u8] { &self.0 }
    /// Moves the original snapshot into an in-image result owner, without another engine/cache.
    pub fn into_bytes(self) -> Vec<u8> { self.0 }
}

/// One non-shared mutable builder; only completed snapshots cross the callback boundary.
pub struct Builder(NonNull<c_void>);
impl Builder {
    /// Original allocation, before the separate setAtomId call.
    pub fn new_builder() -> Self {
        Self(NonNull::new(unsafe { AStatsEvent_obtain() }).expect("original stats encoder allocation"))
    }
    /// Original newBuilder then setAtomId. The C encoder allocates before sampling BOOTTIME,
    /// as StatsEvent.Builder does after Buffer.obtain. Signed atom bits are preserved.
    pub fn new(atom: i32) -> Self {
        let mut builder = Self::new_builder();
        builder.set_atom_id(atom);
        builder
    }
    /// Sets the signed atom ID on the original builder's shared encoder allocation.
    pub fn set_atom_id(&mut self, atom: i32) -> &mut Self {
        unsafe { AStatsEvent_setAtomId(self.0.as_ptr(), atom as u32); }
        self
    }
    /// Current Native AIDL consumers supply UTF-8 strings. Null becomes empty, embedded NUL
    /// remains an encoded byte, and supplementary characters retain their standard UTF-8.
    /// This is not a Java String/Charset compatibility surface for arbitrary UTF-16 carriers.
    pub fn write_string(&mut self, value: Option<&str>) -> &mut Self {
        let value = value.unwrap_or("").as_bytes();
        unsafe { native_stats_event_write_string_bridge(self.0.as_ptr(), value.as_ptr(), value.len()); }
        self
    }
    /// The single UID/null-tag attribution used by the reached write_non_chained caller.
    pub fn write_uid_attribution(&mut self, uid: i32) -> &mut Self {
        // FrameworkStatsLog.write_non_chained(uid, null, ...) delegates with one UID and
        // one null tag. The original encoder turns that null tag into an empty UTF-8 string.
        let uid = uid as u32;
        let tag = std::ptr::null();
        unsafe { AStatsEvent_writeAttributionChain(self.0.as_ptr(), &uid, &tag, 1); }
        self
    }

    /// Original writeAttributionChain on this same encoder. Null tags become empty; arbitrary
    /// UTF-8 spans retain embedded NUL. The original method narrows both lengths to signed
    /// bytes before comparing them, rather than truncating the active WorkChain arrays here.
    pub fn write_attribution_chain(&mut self, uids: &[i32], tags: &[Option<&str>]) -> &mut Self {
        let pointers: Vec<_> = tags.iter().map(|tag| tag.map_or(std::ptr::null(), str::as_ptr)).collect();
        let lengths: Vec<_> = tags.iter().map(|tag| tag.map_or(0, str::len)).collect();
        unsafe { native_stats_event_write_attribution_chain_bridge(self.0.as_ptr(), uids.as_ptr(),
            i32::from(uids.len() as i8), pointers.as_ptr(), lengths.as_ptr(),
            i32::from(tags.len() as i8)); }
        self
    }

    /// Original signed 64-bit field, including zero and negative values.
    pub fn write_long(&mut self, value: i64) -> &mut Self {
        unsafe { AStatsEvent_writeInt64(self.0.as_ptr(), value); }
        self
    }
    /// Original signed int field on the same shared stats encoder.
    pub fn write_int(&mut self, value: i32) -> &mut Self {
        unsafe { AStatsEvent_writeInt32(self.0.as_ptr(), value); }
        self
    }
    /// The generated repeated int field uses the same shared libstatssocket encoder.
    pub fn write_int_array(&mut self, values: &[i32]) -> &mut Self {
        unsafe { AStatsEvent_writeInt32Array(self.0.as_ptr(), values.as_ptr(), values.len()); }
        self
    }
    /// Original float field, including StatsEvent.Buffer's Float.floatToIntBits NaN rule.
    pub fn write_float(&mut self, value: f32) -> &mut Self {
        // The mature C encoder copies float bits; Java canonicalizes every NaN first.
        // Preserve all non-NaN bits, including negative zero and both infinities.
        let value = if value.is_nan() { f32::from_bits(0x7fc0_0000) } else { value };
        unsafe { AStatsEvent_writeFloat(self.0.as_ptr(), value); }
        self
    }
    /// Original boolean field type, encoded by the same shared stats encoder.
    pub fn write_boolean(&mut self, value: bool) -> &mut Self {
        unsafe { AStatsEvent_writeBool(self.0.as_ptr(), value); }
        self
    }
    /// Writes the original byte-array field with the same shared encoder.
    pub fn write_byte_array(&mut self, value: &[u8]) -> &mut Self {
        unsafe { AStatsEvent_writeByteArray(self.0.as_ptr(), value.as_ptr(), value.len()); }
        self
    }
    /// Annotates the preceding field (or atom), without another serialization buffer.
    pub fn add_bool_annotation(&mut self, id: u8, value: bool) -> &mut Self {
        unsafe { AStatsEvent_addBoolAnnotation(self.0.as_ptr(), id, value); }
        self
    }
    /// Finalizes and delivers a pushed event through the original shared stats socket encoder.
    pub fn write(self) {
        // Use the same Java-behavior timestamp validation as build(). AStatsEvent_write is
        // allowed after build and adds the original push payload limit before socket output.
        // StatsLog.write/FrameworkStatsLog's void callers do not receive socket failures.
        let mut length = 0;
        unsafe {
            native_stats_event_build_bridge(self.0.as_ptr(), &mut length, true);
            AStatsEvent_write(self.0.as_ptr());
        }
        // Drop releases the one shared encoder allocation, including after a failed write.
    }

    /// Copies the complete non-pooled payload, including an encoded error event on overflow.
    /// Original C allocation is released on return; this does not publish/write to statsd.
    pub fn build(self) -> StatsEvent {
        let mut length = 0;
        let data = unsafe { native_stats_event_build_bridge(self.0.as_ptr(), &mut length, false) };
        StatsEvent(unsafe { std::slice::from_raw_parts(data, length) }.to_vec())
    }
}
impl Drop for Builder {
    fn drop(&mut self) { unsafe { AStatsEvent_release(self.0.as_ptr()); } }
}

// The finite pushed path retains the same encoder until StatsLog.write. Buffer pooling/copy
// is a Java allocation mechanism, not another authority. AStatsEvent_write applies the push
// payload limit before delivery; the existing bridge first finalizes timestamp/field errors.
struct SdkBuilder { builder: Builder, pooled: bool }
struct SdkEvent { builder: Builder, _pooled: bool }
// Resident lifetime operation of newBuilder's owned return, not an independent release API.
// API: M:android.util.StatsEvent#newBuilder()
unsafe extern "C" fn release_sdk_builder(owner: *mut c_void) { drop(Box::from_raw(owner.cast::<SdkBuilder>())); }
// API: M:android.util.StatsEvent.Builder#setAtomId(int)
unsafe extern "C" fn set_sdk_atom(owner: *mut c_void, atom: i32) {
    (*owner.cast::<SdkBuilder>()).builder.set_atom_id(atom);
}
// API: M:android.util.StatsEvent.Builder#writeAttributionChain(int[],String[])
unsafe extern "C" fn write_sdk_attribution(owner: *mut c_void, uid: i32) {
    // This generated consumer supplies exactly new int[]{uid}, new String[]{null}.
    (*owner.cast::<SdkBuilder>()).builder.write_uid_attribution(uid);
}
// API: M:android.util.StatsEvent.Builder#writeString(String)
unsafe extern "C" fn write_sdk_string(owner: *mut c_void, data: *const u8, length: usize) {
    let text = if data.is_null() { None } else {
        Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(data, length)))
    };
    (*owner.cast::<SdkBuilder>()).builder.write_string(text);
}
// API: M:android.util.StatsEvent.Builder#writeInt(int)
unsafe extern "C" fn write_sdk_int(owner: *mut c_void, value: i32) {
    (*owner.cast::<SdkBuilder>()).builder.write_int(value);
}
// API: M:android.util.StatsEvent.Builder#writeIntArray(int[])
unsafe extern "C" fn write_sdk_int_array(owner: *mut c_void, values: *const i32, length: usize) {
    let values = if length == 0 { &[] } else { std::slice::from_raw_parts(values, length) };
    (*owner.cast::<SdkBuilder>()).builder.write_int_array(values);
}
// API: M:android.util.StatsEvent.Builder#writeLong(long)
unsafe extern "C" fn write_sdk_long(owner: *mut c_void, value: i64) {
    (*owner.cast::<SdkBuilder>()).builder.write_long(value);
}
// API: M:android.util.StatsEvent.Builder#writeBoolean(boolean)
unsafe extern "C" fn write_sdk_boolean(owner: *mut c_void, value: bool) {
    (*owner.cast::<SdkBuilder>()).builder.write_boolean(value);
}
// API: M:android.util.StatsEvent.Builder#writeByteArray(byte[])
unsafe extern "C" fn write_sdk_byte_array(owner: *mut c_void, data: *const u8, length: usize) {
    (*owner.cast::<SdkBuilder>()).builder.write_byte_array(std::slice::from_raw_parts(data, length));
}
// API: M:android.util.StatsEvent.Builder#writeFloat(float)
unsafe extern "C" fn write_sdk_float(owner: *mut c_void, value: f32) {
    (*owner.cast::<SdkBuilder>()).builder.write_float(value);
}
// API: M:android.util.StatsEvent.Builder#addBooleanAnnotation(byte,boolean)
unsafe extern "C" fn annotate_sdk_boolean(owner: *mut c_void, id: u8, value: bool) {
    (*owner.cast::<SdkBuilder>()).builder.add_bool_annotation(id, value);
}
// API: M:android.util.StatsEvent.Builder#usePooledBuffer()
unsafe extern "C" fn pool_sdk_builder(owner: *mut c_void) { (*owner.cast::<SdkBuilder>()).pooled = true; }
// Resident lifetime operation of build's owned return, not an independent release API.
// API: M:android.util.StatsEvent.Builder#build()
unsafe extern "C" fn release_sdk_event(owner: *mut c_void) { drop(Box::from_raw(owner.cast::<SdkEvent>())); }
// API: M:android.util.StatsEvent.Builder#build()
unsafe extern "C" fn build_sdk_event(owner: *mut c_void) -> sdk::EventReference {
    let SdkBuilder { builder, pooled } = *Box::from_raw(owner.cast::<SdkBuilder>());
    let mut length = 0;
    let data = native_stats_event_build_bridge(builder.0.as_ptr(), &mut length, pooled);
    sdk::EventReference { owner: Box::into_raw(Box::new(SdkEvent { builder, _pooled: pooled })).cast(),
        release: release_sdk_event, bytes: data, length }
}
static SDK_BUILDER_OPERATIONS: sdk::BuilderOperations = sdk::BuilderOperations {
    release: release_sdk_builder,
    // API: M:android.util.StatsEvent.Builder#setAtomId(int)
    set_atom_id: set_sdk_atom,
    // API: M:android.util.StatsEvent.Builder#writeAttributionChain(int[],String[])
    write_attribution_chain: write_sdk_attribution,
    // API: M:android.util.StatsEvent.Builder#writeString(String)
    write_string: write_sdk_string,
    // API: M:android.util.StatsEvent.Builder#writeInt(int)
    write_int: write_sdk_int,
    // API: M:android.util.StatsEvent.Builder#writeLong(long)
    write_long: write_sdk_long,
    // API: M:android.util.StatsEvent.Builder#writeBoolean(boolean)
    write_boolean: write_sdk_boolean,
    // API: M:android.util.StatsEvent.Builder#writeFloat(float)
    write_float: write_sdk_float,
    // API: M:android.util.StatsEvent.Builder#addBooleanAnnotation(byte,boolean)
    add_bool_annotation: annotate_sdk_boolean,
    // API: M:android.util.StatsEvent.Builder#usePooledBuffer()
    use_pooled_buffer: pool_sdk_builder,
    // API: M:android.util.StatsEvent.Builder#build()
    build: build_sdk_event,
    // API: M:android.util.StatsEvent.Builder#writeByteArray(byte[])
    write_byte_array: write_sdk_byte_array,
    // API: M:android.util.StatsEvent.Builder#writeIntArray(int[])
    write_int_array: write_sdk_int_array,
};
/// # Safety
/// Paired SDK consumes/releases this opaque owner exactly once; table and code remain resident.
// API: M:android.util.StatsEvent#newBuilder()
#[no_mangle]
pub unsafe extern "C" fn native_stats_event_new_builder() -> sdk::BuilderReference {
    sdk::BuilderReference { owner: Box::into_raw(Box::new(SdkBuilder {
        builder: Builder::new_builder(), pooled: false })).cast(), operations: &SDK_BUILDER_OPERATIONS }
}
/// # Safety
/// Consumes the original built event. Socket failures retain the void StatsLog result, and
/// failed delivery still releases the one encoder allocation.
// API: M:android.util.StatsLog#write(android.util.StatsEvent)
#[no_mangle]
pub unsafe extern "C" fn native_stats_log_write(event: sdk::EventReference) {
    let SdkEvent { builder, .. } = *Box::from_raw(event.owner.cast::<SdkEvent>());
    builder.write();
}

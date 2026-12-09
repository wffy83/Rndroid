// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Typeface.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Typeface shared-memory wire format and process-static backing.
//! Minikin owns serialization and lazy font loading; no font engine/data copy.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_core_oj::native_direct_buffer::MappedByteBuffer;
use crate::native_shared_memory::{MemoryError, SharedMemory};
use std::collections::VecDeque;

type Result<T> = std::result::Result<T, MemoryError>;
static SHARED_MEMORY: Mutex<Option<Arc<SharedMemory>>> = Mutex::new(None);
// Minikin retains readers into this mapping. Original sSystemFontMapBuffer is
// process-static and assigned BEFORE decoding, including decoding failures.
static BUFFER: Mutex<Option<Arc<MappedByteBuffer>>> = Mutex::new(None);
extern "C" {
    // ABI-INTEROP: Typeface_writeTypefaces
    fn native_hwui_typeface_write(buffer: *mut c_void, position: u32,
        faces: *const *const c_void, count: usize) -> usize;
    // ABI-INTEROP: Typeface_readTypefaces
    fn native_hwui_typeface_read(buffer: *const c_void, position: u32, context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, NativeTypefaceResult) -> bool) -> bool;
    // ABI-INTEROP: Typeface_addFontCollection
    fn native_hwui_typeface_add_font_collection(face: *const c_void);
}
fn io(message: &str) -> MemoryError {
    native_throwable_sdk::io_message(Some(&message.to_utf16_vec())).into()
}
fn buffer_failure(code: i32) -> CallbackFailure {
    match code {
        5 => native_throwable_sdk::buffer_underflow_failure(),
        _ => native_throwable_sdk::illegal_argument_message(Some(
            &format!("Invalid font-map buffer access ({code})").to_utf16_vec())),
    }
}
fn read_int(buffer: &MappedByteBuffer) -> Result<i32> {
    let mut bytes = [0; 4];
    unsafe { buffer.get_bytes(&mut bytes) }.map_err(buffer_failure)?;
    Ok(i32::from_be_bytes(bytes))
}

/// Serializes the original SystemServer map, without changing its defaults or caches.
pub fn serialize_system_font_map() -> Result<Arc<SharedMemory>> {
    let map = SYSTEM_FONT_MAP.lock().borrow().map.clone();
    serialize_font_map(&map)
}

/// Original Typeface.serializeFontMap: absolute Minikin size, big-endian name
/// table, unmap in finally, then read-only protection on the same shared region.
pub fn serialize_font_map(map: &[(Option<Vec<u16>>, Arc<Typeface>)]) -> Result<Arc<SharedMemory>> {
    let mut names = Vec::new();
    let mut faces = Vec::new();
    for (name, face) in map {
        let name = name.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let name = String::from_utf16(name).map_err(|_| native_boundary(
            "System font family name contains unpaired UTF-16 outside the parsed XML path"))?;
        let length = i32::try_from(name.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        names.extend_from_slice(&length.to_be_bytes()); names.extend_from_slice(name.as_bytes());
        faces.push(face.native_instance());
    }
    let count = unsafe { native_hwui_typeface_write(std::ptr::null_mut(), 4, faces.as_ptr(), faces.len()) };
    let size = count.checked_add(4).and_then(|n| n.checked_add(names.len()))
        .and_then(|n| i32::try_from(n).ok()).ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    let memory = SharedMemory::create(Some(&[102,111,110,116,77,97,112]), size)?;
    let writable = memory.map_read_write()?;
    let written = (|| -> Result<()> {
        unsafe { writable.put_bytes(&(count as i32).to_be_bytes()) }.map_err(buffer_failure)?;
        let (address, _) = unsafe { writable.native_writable_memory() }.map_err(buffer_failure)?;
        let actual = unsafe { native_hwui_typeface_write(address, 4, faces.as_ptr(), faces.len()) };
        if actual != count { return Err(io(&format!("Unexpected bytes written: {actual}, expected: {count}"))); }
        // Minikin's returned size includes its starting position. Preserve the
        // original Java position advance (and its alignment gap) exactly.
        writable.position(4 + count as i32).map_err(buffer_failure)?;
        unsafe { writable.put_bytes(&names) }.map_err(buffer_failure)?;
        Ok(())
    })();
    unsafe { SharedMemory::unmap(Some((&writable).into())) }?;
    written?;
    let _ = memory.set_protect(1)?;
    Ok(memory)
}

#[derive(Default)]
struct Faces { values: VecDeque<NativeTypefaceResult>, failure: Option<CallbackFailure> }
impl Drop for Faces {
    fn drop(&mut self) {
        for face in self.values.drain(..) { unsafe { native_hwui_typeface_destroy(face.native); } }
    }
}
// ABI-INTEROP: Typeface_readTypefaces
unsafe extern "C" fn receive(context: *mut c_void, face: NativeTypefaceResult) -> bool {
    let faces = &mut *context.cast::<Faces>();
    if faces.values.try_reserve(1).is_err() {
        faces.failure = Some(native_throwable_sdk::out_of_memory_failure()); return false;
    }
    faces.values.push_back(face); true
}
fn deserialize(buffer: &MappedByteBuffer) -> Result<Vec<(Option<Vec<u16>>, Arc<Typeface>)>> {
    let byte_count = read_int(buffer)?;
    let mut faces = Faces::default();
    let valid = unsafe { native_hwui_typeface_read(buffer.native_memory().0, 4,
        (&mut faces as *mut Faces).cast(), receive) };
    if let Some(failure) = faces.failure.take() { return Err(failure.into()); }
    if !valid { return Err(io("Could not read typefaces")); }
    buffer.position(4i32.wrapping_add(byte_count)).map_err(buffer_failure)?;
    let mut map = Vec::new();
    while !faces.values.is_empty() {
        let length = read_int(buffer)?;
        if length < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
            &length.to_string().to_utf16_vec())).into()); }
        let mut name = Vec::new();
        name.try_reserve_exact(length as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        name.resize(length as usize, 0);
        unsafe { buffer.get_bytes(&mut name) }.map_err(buffer_failure)?;
        let name = String::from_utf8_lossy(&name).to_utf16_vec();
        let face = unsafe { Typeface::from_native(faces.values.pop_front().unwrap(), Some(name.clone())) }?;
        put(&mut map, Some(name), face);
    }
    Ok(map)
}

/// Original bind-time setSystemFontMap, called on the application MAIN thread.
/// Rebinding the same object/null is allowed after mapping; another object is not.
pub fn set_system_font_map_from_bind_memory(memory: Option<Arc<SharedMemory>>) -> Result<()> {
    if BUFFER.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some() {
        let same = memory.as_ref().map_or(true, |memory|
            SHARED_MEMORY.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().map_or(false, |old| Arc::ptr_eq(old, memory)));
        return if same { Ok(()) } else { Err(native_throwable_sdk::unsupported_operation_message(Some(
            &"Once set, buffer-based system font map cannot be updated".to_utf16_vec())).into()) };
    }
    let retired = std::mem::replace(&mut *SHARED_MEMORY.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner), memory.clone());
    drop(retired);
    native_trace_client::trace_begin(1 << 1, Some("setSystemFontMap"));
    let result = (|| -> Result<()> {
        let Some(memory) = memory else {
            return load_preinstalled_system_font_map(crate::native_system_fonts::FontPageAdvice::Default)
                .map_err(Into::into);
        };
        let buffer = Arc::new(memory.map_read_only()?);
        *BUFFER.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(buffer.clone());
        let map = deserialize(&buffer)?;
        for (_, face) in &map { unsafe { native_hwui_typeface_add_font_collection(face.native_instance()); } }
        set_system_font_map(map).map_err(Into::into)
    })();
    native_trace_client::trace_end(1 << 1);
    result
}

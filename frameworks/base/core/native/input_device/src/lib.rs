// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InputDevice.java
// Copyright (C) 2010 The Android Open Source Project

//! Android 14 InputDevice's complete immutable Parcelable value in its Rust owner.
//! Only the original KeyCharacterMap resource/Parcel operations remain in C++.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::BorrowedParcel;
use binder::unstable_api::AsNative;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, ptr::NonNull, sync::Arc};
mod dead_key;
mod identifier;
pub use dead_key::dead_character;
pub use identifier::InputDeviceIdentifier;

extern "C" {
    fn native_framework_input_key_character_map_read(parcel: *mut c_void) -> *mut c_void;
    fn native_framework_input_key_character_map_release(map: *mut c_void);
    fn native_framework_input_key_character_map_get_character(map: *const c_void,
        key_code: i32, meta_state: i32) -> u16;
    // ABI-INTEROP: nativeGetDisplayLabel, nativeGetNumber, nativeGetCharacter
    fn native_framework_input_key_character_map_get_key_data(map: *const c_void,
        key_code: i32, output: *mut u16) -> bool;
    // ABI-INTEROP: nativeGetKeyboardType
    fn native_framework_input_key_character_map_keyboard_type(map: *const c_void) -> i32;
    // ABI-INTEROP: nativeGetFallbackAction
    fn native_framework_input_key_character_map_fallback(map: *const c_void,
        key_code: i32, meta_state: i32, out_key_code: *mut i32, out_meta_state: *mut i32) -> bool;
}

struct KeyCharacterMapPeer(NonNull<c_void>);

/// The original KeyCharacterMap.KeyData values returned by getKeyData.
pub struct KeyCharacterData {
    /// The display label of the original physical key.
    pub display_label: u16,
    /// The numeric legend of the same key, or zero.
    pub number: u16,
    /// Characters with no modifiers, Shift, Alt, and Alt+Shift, in that order.
    pub meta: [u16; 4],
}
// Same immutable libinput map as the original native KeyCharacterMap wrapper.
unsafe impl Send for KeyCharacterMapPeer {}
unsafe impl Sync for KeyCharacterMapPeer {}
impl Drop for KeyCharacterMapPeer {
    fn drop(&mut self) { unsafe { native_framework_input_key_character_map_release(self.0.as_ptr()); } }
}

#[allow(dead_code)] // Retained original ranges, including not-yet-exposed query fields.
struct MotionRange { axis: i32, source: i32, min: f32, max: f32, flat: f32, fuzz: f32, resolution: f32 }

/// The original InputDevice allocation. All original fields and the final
/// identifier remain here; no second device cache or C++ value mirror exists.
#[allow(dead_code)] // Other original API queries consume these same immutable fields.
pub struct InputDevice {
    _key_character_map: KeyCharacterMapPeer,
    id: i32,
    generation: i32,
    controller_number: i32,
    name: Option<Vec<u16>>,
    identifier: Arc<InputDeviceIdentifier>,
    external: bool,
    sources: i32,
    keyboard_type: i32,
    keyboard_language_tag: Option<Vec<u16>>,
    keyboard_layout_type: Option<Vec<u16>>,
    vibrator: bool,
    microphone: bool,
    button_under_pad: bool,
    sensor: bool,
    battery: bool,
    usi_major: i32,
    usi_minor: i32,
    associated_display_id: i32,
    ranges: Vec<MotionRange>,
}

impl InputDevice {
    /// Transfers the same complete Rust Parcelable through the existing local
    /// interface. The receiving endpoint adopts it exactly once.
    pub fn into_owned_handle(self) -> *mut c_void { Box::into_raw(Box::new(self)).cast() }

    /// Adopts the exact Rust value transferred by into_owned_handle, retaining
    /// its final identifier and native resource rather than reconstructing them.
    /// # Safety
    /// Handle is null or one live, uniquely transferred handle from that method.
    pub unsafe fn from_owned_handle(handle: *mut c_void) -> Option<Self> {
        NonNull::new(handle.cast::<Self>()).map(|value| *Box::from_raw(value.as_ptr()))
    }

    /// Original CREATOR order after AIDL's nullable presence integer. String
    /// copies preserve UTF-16 and actual allocation failures; primitive reads
    /// retain Parcel's original cursor/short-read behavior.
    pub fn read_from_parcel(parcel: &mut BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let peer = unsafe { native_framework_input_key_character_map_read(parcel.as_native().cast_mut().cast()) };
        let key_character_map = KeyCharacterMapPeer(NonNull::new(peer).ok_or_else(||
            native_throwable_sdk::runtime_exception_message(Some(
                &"Could not read KeyCharacterMap from parcel.".to_utf16_vec())))?);
        let id = proxy::read_int(parcel);
        let generation = proxy::read_int(parcel);
        let controller_number = proxy::read_int(parcel);
        let name = proxy::read_string16_original(parcel)?;
        let vendor = proxy::read_int(parcel);
        let product = proxy::read_int(parcel);
        let descriptor = proxy::read_string16_original(parcel)?;
        let external = proxy::read_int(parcel) != 0;
        let sources = proxy::read_int(parcel);
        let keyboard_type = proxy::read_int(parcel);
        let keyboard_language_tag = proxy::read_string8_original(parcel)?;
        let keyboard_layout_type = proxy::read_string8_original(parcel)?;
        let vibrator = proxy::read_int(parcel) != 0;
        let microphone = proxy::read_int(parcel) != 0;
        let button_under_pad = proxy::read_int(parcel) != 0;
        let sensor = proxy::read_int(parcel) != 0;
        let battery = proxy::read_int(parcel) != 0;
        let usi_major = proxy::read_int(parcel);
        let usi_minor = proxy::read_int(parcel);
        let associated_display_id = proxy::read_int(parcel);
        // Original final mIdentifier construction precedes the range count.
        let identifier = Arc::new(InputDeviceIdentifier::new(descriptor, vendor, product));
        let count = proxy::read_int(parcel).clamp(0, 1000);
        let mut ranges = Vec::new();
        ranges.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for _ in 0..count {
            ranges.push(MotionRange { axis: proxy::read_int(parcel), source: proxy::read_int(parcel),
                min: proxy::read_float(parcel), max: proxy::read_float(parcel), flat: proxy::read_float(parcel),
                fuzz: proxy::read_float(parcel), resolution: proxy::read_float(parcel) });
        }
        Ok(Self { _key_character_map: key_character_map, id, generation, controller_number, name,
            identifier, external, sources, keyboard_type, keyboard_language_tag, keyboard_layout_type,
            vibrator, microphone, button_under_pad, sensor, battery, usi_major, usi_minor,
            associated_display_id, ranges })
    }

    /// Original stable final identifier object.
    pub fn identifier(&self) -> Arc<InputDeviceIdentifier> { self.identifier.clone() }
    /// Original InputDevice.getId.
    pub fn id(&self) -> i32 { self.id }
    /// Original getKeyCharacterMap().getFallbackAction on this device's map.
    pub fn fallback_key(&self, key_code: i32, meta_state: i32) -> Option<(i32, i32)> {
        let mut code = 0;
        let mut meta = 0;
        let found = unsafe { native_framework_input_key_character_map_fallback(
            self._key_character_map.0.as_ptr(), key_code, meta_state, &mut code, &mut meta) };
        found.then_some((code, meta))
    }

    /// Original getKeyCharacterMap().getKeyboardType() on this device's map.
    pub fn key_character_map_keyboard_type(&self) -> i32 {
        unsafe { native_framework_input_key_character_map_keyboard_type(self._key_character_map.0.as_ptr()) }
    }

    /// Original KeyCharacterMap.get on this same native map, with normalized KeyEvent meta state.
    pub fn mapped_unicode_character(&self, key_code: i32, normalized_meta_state: i32) -> i32 {
        let character = unsafe { native_framework_input_key_character_map_get_character(
            self._key_character_map.0.as_ptr(), key_code, normalized_meta_state) };
        dead_key::mapped_character(character)
    }
    /// Original KeyCharacterMap.getKeyData on this same native device map.
    pub fn key_character_data(&self, code: i32) -> Option<KeyCharacterData> {
        let mut values = [0; 6];
        let found = unsafe { native_framework_input_key_character_map_get_key_data(
            self._key_character_map.0.as_ptr(), code, values.as_mut_ptr()) };
        let [display_label, number, normal, shift, alt, alt_shift] = values;
        found.then_some(KeyCharacterData { display_label, number, meta: [normal, shift, alt, alt_shift] })
    }
    /// Original InputDevice.getGeneration.
    pub fn generation(&self) -> i32 { self.generation }
    /// Original vendor ID shared with the final identifier.
    pub fn vendor_id(&self) -> i32 { self.identifier.vendor_id() }
    /// Original product ID shared with the final identifier.
    pub fn product_id(&self) -> i32 { self.identifier.product_id() }
    /// Original nullable device name.
    pub fn name(&self) -> Option<Vec<u16>> { self.name.clone() }
    /// Original nullable descriptor, shared with the final identifier.
    pub fn descriptor(&self) -> Option<Vec<u16>> { self.identifier.descriptor().map(<[u16]>::to_vec) }
    /// Original nullable hardware keyboard language tag.
    pub fn keyboard_language_tag(&self) -> Option<Vec<u16>> { self.keyboard_language_tag.clone() }
    /// Original nullable hardware keyboard layout type.
    pub fn keyboard_layout_type(&self) -> Option<Vec<u16>> { self.keyboard_layout_type.clone() }
    /// Original sources bit set.
    pub fn sources(&self) -> i32 { self.sources }
    /// Original keyboard type.
    pub fn keyboard_type(&self) -> i32 { self.keyboard_type }
    /// Original external-device flag.
    pub fn is_external(&self) -> bool { self.external }
    /// Original negative-device-ID virtual condition.
    pub fn is_virtual(&self) -> bool { self.id < 0 }
    /// Original full-keyboard sources/type predicate.
    pub fn is_full_keyboard(&self) -> bool { self.sources & 0x101 == 0x101 && self.keyboard_type == 2 }
    /// Original battery flag.
    pub fn has_battery(&self) -> bool { self.battery }
    /// Original nullable HostUsiVersion validity.
    pub fn has_host_usi_version(&self) -> bool { self.usi_major >= 0 && self.usi_minor >= 0 }
}

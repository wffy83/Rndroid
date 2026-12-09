// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/BatterySaverPolicyConfig.java
//   Copyright (C) 2019 The Android Open Source Project

//! Complete core/java/android/os/BatterySaverPolicyConfig.java.
//! Holding table: device_specific_settings / member ArrayMap / immutable snapshot
//! independent of Builder / config end; Builder.state / member working fields/map /
//! setters and build copies / Builder end; CREATOR / immutable class-static /
//! process lifetime. Parcel / synchronous external loan / same instance/helper /
//! call end. Settings are the existing typed UTF-16 value channel, not String
//! Object identities. The read-only map getter is a Rust lifetime-bounded loan:
//! consumers retain this Config for that loan, rather than an escaping Java Map
//! wrapper. There are no current Native Config consumers outside these samples.
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_sdk;
#[cfg(native_framework_libcore)]
use crate::native_array_map;

use native_array_map::ArrayMap;
use native_handler_runtime::CallbackFailure;
use crate::native_parcel_owner::parcel::Parcel;

/// Original immutable flags/configuration, without BatterySaverPolicy service state.
#[derive(Debug)]
pub struct BatterySaverPolicyConfig {
    adjust_brightness_factor: f32,
    advertise_is_enabled: bool,
    defer_full_backup: bool,
    defer_key_value_backup: bool,
    device_specific_settings: ArrayMap<Vec<u16>, Vec<u16>>,
    disable_animation: bool,
    disable_aod: bool,
    disable_launch_boost: bool,
    disable_optional_sensors: bool,
    disable_vibration: bool,
    enable_adjust_brightness: bool,
    enable_data_saver: bool,
    enable_firewall: bool,
    enable_night_mode: bool,
    enable_quick_doze: bool,
    force_all_apps_standby: bool,
    force_background_check: bool,
    location_mode: i32,
    sound_trigger_mode: i32,
}
// These are PowerManager's original compile-time limits (0..4 / 0..2), not
// authority state or a request to the PowerManager service.
fn factor(value: f32) -> f32 {
    // Math.max(+0.0f, Math.min(value, 1f)): propagate NaN; choose positive zero.
    if value.is_nan() {
        value
    } else if value <= 0.0 {
        0.0
    } else if value >= 1.0 {
        1.0
    } else {
        value
    }
}
fn copied(units: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(units.len())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    result.extend_from_slice(units);
    Ok(result)
}
fn copy_map(
    source: &ArrayMap<Vec<u16>, Vec<u16>>,
) -> Result<ArrayMap<Vec<u16>, Vec<u16>>, CallbackFailure> {
    let mut target = ArrayMap::try_with_capacity(source.len())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for (key, value) in source.iter() {
        target
            .try_insert(copied(key)?, copied(value)?)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    }
    Ok(target)
}
fn trimmed(value: &[u16]) -> &[u16] {
    let start = value
        .iter()
        .position(|unit| *unit > 0x20)
        .unwrap_or(value.len());
    let end = value
        .iter()
        .rposition(|unit| *unit > 0x20)
        .map_or(start, |index| index + 1);
    &value[start..end]
}
macro_rules! getters {
    ($($name:ident: $kind:ty),* $(,)?) => {$ (
        #[doc = concat!("Original get", stringify!($name), " field value.")]
        pub fn $name(&self) -> $kind { self.$name }
    )*};
}
impl BatterySaverPolicyConfig {
    fn working_defaults() -> Self {
        Self {
            adjust_brightness_factor: 1.0,
            advertise_is_enabled: false,
            defer_full_backup: false,
            defer_key_value_backup: false,
            device_specific_settings: ArrayMap::new(),
            disable_animation: false,
            disable_aod: false,
            disable_launch_boost: false,
            disable_optional_sensors: false,
            disable_vibration: false,
            enable_adjust_brightness: false,
            enable_data_saver: false,
            enable_firewall: false,
            enable_night_mode: false,
            enable_quick_doze: false,
            force_all_apps_standby: false,
            force_background_check: false,
            location_mode: 0,
            sound_trigger_mode: 0,
        }
    }
    fn snapshot(&self) -> Result<Self, CallbackFailure> {
        Ok(Self {
            adjust_brightness_factor: factor(self.adjust_brightness_factor),
            advertise_is_enabled: self.advertise_is_enabled,
            defer_full_backup: self.defer_full_backup,
            defer_key_value_backup: self.defer_key_value_backup,
            device_specific_settings: copy_map(&self.device_specific_settings)?,
            disable_animation: self.disable_animation,
            disable_aod: self.disable_aod,
            disable_launch_boost: self.disable_launch_boost,
            disable_optional_sensors: self.disable_optional_sensors,
            disable_vibration: self.disable_vibration,
            enable_adjust_brightness: self.enable_adjust_brightness,
            enable_data_saver: self.enable_data_saver,
            enable_firewall: self.enable_firewall,
            enable_night_mode: self.enable_night_mode,
            enable_quick_doze: self.enable_quick_doze,
            force_all_apps_standby: self.force_all_apps_standby,
            force_background_check: self.force_background_check,
            location_mode: self.location_mode.clamp(0, 4),
            sound_trigger_mode: self.sound_trigger_mode.clamp(0, 2),
        })
    }
    // Original private Parcel constructor. Unlike Temperature, each field is
    // read and normalized in place; no final all-fields validation is inserted.
    fn from_parcel(parcel: &mut Parcel<'_>) -> Result<Self, CallbackFailure> {
        let adjust_brightness_factor = factor(parcel.read_float());
        let advertise_is_enabled = parcel.read_boolean();
        let defer_full_backup = parcel.read_boolean();
        let defer_key_value_backup = parcel.read_boolean();
        let size = parcel.read_int();
        // ArrayMap(size < 0) is its immutable empty sentinel, not a negative array
        // allocation. The loop is then empty and this config never mutates the map.
        let mut device_specific_settings = ArrayMap::try_with_capacity(size.max(0) as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for _ in 0..size {
            let key = parcel.read_string()?.unwrap_or_default();
            let value = parcel.read_string()?.unwrap_or_default();
            if trimmed(&key).is_empty() {
                continue;
            }
            // The wire path checks trim but retains the UNTRIMMED original key.
            device_specific_settings
                .try_insert(key, value)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        }
        Ok(Self {
            adjust_brightness_factor,
            advertise_is_enabled,
            defer_full_backup,
            defer_key_value_backup,
            device_specific_settings,
            disable_animation: parcel.read_boolean(),
            disable_aod: parcel.read_boolean(),
            disable_launch_boost: parcel.read_boolean(),
            disable_optional_sensors: parcel.read_boolean(),
            disable_vibration: parcel.read_boolean(),
            enable_adjust_brightness: parcel.read_boolean(),
            enable_data_saver: parcel.read_boolean(),
            enable_firewall: parcel.read_boolean(),
            enable_night_mode: parcel.read_boolean(),
            enable_quick_doze: parcel.read_boolean(),
            force_all_apps_standby: parcel.read_boolean(),
            force_background_check: parcel.read_boolean(),
            location_mode: parcel.read_int().clamp(0, 4),
            sound_trigger_mode: parcel.read_int().clamp(0, 2),
        })
    }
    getters! {
        adjust_brightness_factor: f32, advertise_is_enabled: bool, defer_full_backup: bool,
        defer_key_value_backup: bool, disable_animation: bool, disable_aod: bool,
        disable_launch_boost: bool, disable_optional_sensors: bool, disable_vibration: bool,
        enable_adjust_brightness: bool, enable_data_saver: bool, enable_firewall: bool,
        enable_night_mode: bool, enable_quick_doze: bool, force_all_apps_standby: bool,
        force_background_check: bool, location_mode: i32, sound_trigger_mode: i32,
    }
    /// Original Collections.unmodifiableMap view: read-only borrow of the same
    /// final ArrayMap in original signed-hash/collision order, never Builder's map.
    pub fn device_specific_settings(&self) -> &ArrayMap<Vec<u16>, Vec<u16>> {
        &self.device_specific_settings
    }
    /// Original deprecated getter compares the sound mode to ALL_DISABLED (2).
    pub fn disable_sound_trigger(&self) -> bool {
        self.sound_trigger_mode == 2
    }
    /// Original describeContents, with no descriptors in these values.
    pub fn describe_contents(&self) -> i32 {
        0
    }
    /// Original complete body and map entry order. Flags are ignored, helper
    /// failures retain the same original CF and exact committed prefix.
    pub fn write_to_parcel(
        &self,
        parcel: &mut Parcel<'_>,
        _flags: i32,
    ) -> Result<(), CallbackFailure> {
        parcel.write_float(self.adjust_brightness_factor)?;
        parcel.write_boolean(self.advertise_is_enabled)?;
        parcel.write_boolean(self.defer_full_backup)?;
        parcel.write_boolean(self.defer_key_value_backup)?;
        parcel.write_int(self.device_specific_settings.len() as i32)?;
        for (key, value) in self.device_specific_settings.iter() {
            parcel.write_string(Some(key))?;
            parcel.write_string(Some(value))?;
        }
        parcel.write_boolean(self.disable_animation)?;
        parcel.write_boolean(self.disable_aod)?;
        parcel.write_boolean(self.disable_launch_boost)?;
        parcel.write_boolean(self.disable_optional_sensors)?;
        parcel.write_boolean(self.disable_vibration)?;
        parcel.write_boolean(self.enable_adjust_brightness)?;
        parcel.write_boolean(self.enable_data_saver)?;
        parcel.write_boolean(self.enable_firewall)?;
        parcel.write_boolean(self.enable_night_mode)?;
        parcel.write_boolean(self.enable_quick_doze)?;
        parcel.write_boolean(self.force_all_apps_standby)?;
        parcel.write_boolean(self.force_background_check)?;
        parcel.write_int(self.location_mode)?;
        parcel.write_int(self.sound_trigger_mode)
    }
    /// Original text, with settings built first, Java Float text and original
    /// UTF-16 map entries. The existing Float formatter/Rust format! allocate
    /// infallibly; final UTF-16/settings growth is fallible, not injected-OOM proof.
    pub fn to_string_native(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mut settings = Vec::new();
        for (key, value) in self.device_specific_settings.iter() {
            settings
                .try_reserve(key.len().saturating_add(value.len()).saturating_add(2))
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            settings.extend_from_slice(key);
            settings.push(61);
            settings.extend_from_slice(value);
            settings.push(44);
        }
        let prefix = format!(concat!("adjust_brightness_disabled={},adjust_brightness_factor={},",
            "advertise_is_enabled={},animation_disabled={},aod_disabled={},datasaver_disabled={},",
            "enable_night_mode={},firewall_disabled={},force_all_apps_standby={},force_background_check={},",
            "fullbackup_deferred={},gps_mode={},keyvaluebackup_deferred={},launch_boost_disabled={},",
            "optional_sensors_disabled={},quick_doze_enabled={},soundtrigger_mode={},vibration_disabled={},"),
            !self.enable_adjust_brightness, native_float_sdk::to_string(self.adjust_brightness_factor),
            self.advertise_is_enabled, self.disable_animation, self.disable_aod, !self.enable_data_saver,
            self.enable_night_mode, !self.enable_firewall, self.force_all_apps_standby,
            self.force_background_check, self.defer_full_backup, self.location_mode,
            self.defer_key_value_backup, self.disable_launch_boost, self.disable_optional_sensors,
            self.enable_quick_doze, self.sound_trigger_mode, self.disable_vibration);
        let mut result = Vec::new();
        result
            .try_reserve_exact(prefix.len().saturating_add(settings.len()))
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        result.extend(prefix.encode_utf16());
        result.extend_from_slice(&settings);
        Ok(result)
    }
}
macro_rules! setters {
    ($($method:ident => $field:ident: $kind:ty),* $(,)?) => {$ (
        #[doc = concat!("Original ", stringify!($method), ": stores its operand and returns this same Builder.")]
        pub fn $method(&mut self, value: $kind) -> &mut Self { self.state.$field = value; self }
    )*};
}
/// Original Builder. Its independent working map/scalars are never borrowed by
/// a built config; setters do not prematurely clamp float or mode operands.
pub struct Builder {
    state: BatterySaverPolicyConfig,
}
impl Builder {
    /// Original defaults: factor 1, false booleans, empty map and zero modes.
    pub fn new() -> Self {
        Self {
            state: BatterySaverPolicyConfig::working_defaults(),
        }
    }
    /// Original copy constructor, copying the config's final map into this Builder.
    pub fn from_config(config: Option<&BatterySaverPolicyConfig>) -> Result<Self, CallbackFailure> {
        Ok(Self {
            state: config
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .snapshot()?,
        })
    }
    setters! {
        set_adjust_brightness_factor => adjust_brightness_factor: f32,
        set_advertise_is_enabled => advertise_is_enabled: bool,
        set_defer_full_backup => defer_full_backup: bool,
        set_defer_key_value_backup => defer_key_value_backup: bool,
        set_disable_animation => disable_animation: bool, set_disable_aod => disable_aod: bool,
        set_disable_launch_boost => disable_launch_boost: bool,
        set_disable_optional_sensors => disable_optional_sensors: bool,
        set_disable_vibration => disable_vibration: bool,
        set_enable_adjust_brightness => enable_adjust_brightness: bool,
        set_enable_data_saver => enable_data_saver: bool, set_enable_firewall => enable_firewall: bool,
        set_enable_night_mode => enable_night_mode: bool, set_enable_quick_doze => enable_quick_doze: bool,
        set_force_all_apps_standby => force_all_apps_standby: bool,
        set_force_background_check => force_background_check: bool,
        set_location_mode => location_mode: i32, set_sound_trigger_mode => sound_trigger_mode: i32,
    }
    /// Original deprecated setter maps true/false to ALL_DISABLED/ALL_ENABLED.
    pub fn set_disable_sound_trigger(&mut self, disabled: bool) -> &mut Self {
        self.state.sound_trigger_mode = if disabled { 2 } else { 0 };
        self
    }
    /// Original null-key check, Java trim, empty-key check, then put with null
    /// value becoming empty. Failed allocation preserves the old map membership.
    pub fn add_device_specific_setting(
        &mut self,
        key: Option<&[u16]>,
        value: Option<&[u16]>,
    ) -> Result<&mut Self, CallbackFailure> {
        let key = key.ok_or_else(|| {
            native_throwable_sdk::illegal_argument_message(Some(
                &"Key cannot be null".encode_utf16().collect::<Vec<_>>(),
            ))
        })?;
        let key = trimmed(key);
        if key.is_empty() {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Key cannot be empty".encode_utf16().collect::<Vec<_>>(),
            )));
        }
        self.state
            .device_specific_settings
            .try_insert(copied(key)?, copied(value.unwrap_or_default())?)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        Ok(self)
    }
    /// Original new BatterySaverPolicyConfig(this), returning an independent final snapshot.
    pub fn build(&self) -> Result<BatterySaverPolicyConfig, CallbackFailure> {
        self.state.snapshot()
    }
}
impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}
/// Original Parcelable.Creator<BatterySaverPolicyConfig>.
pub struct Creator {
    _identity: u8,
}
/// Original process-lifetime CREATOR.
pub static CREATOR: Creator = Creator { _identity: 0 };
impl Creator {
    /// Original private Parcel constructor and original CF on the same source.
    pub fn create_from_parcel(
        &self,
        parcel: &mut Parcel<'_>,
    ) -> Result<BatterySaverPolicyConfig, CallbackFailure> {
        BatterySaverPolicyConfig::from_parcel(parcel)
    }
    /// Original new array with all elements null and its negative-size CF.
    pub fn new_array(
        &self,
        size: i32,
    ) -> Result<Vec<Option<BatterySaverPolicyConfig>>, CallbackFailure> {
        if size < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &size.to_string().encode_utf16().collect::<Vec<_>>(),
            )));
        }
        let mut result = Vec::new();
        result
            .try_reserve_exact(size as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        result.resize_with(size as usize, || None);
        Ok(result)
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Complete android.os.PowerSaveState.java, including Builder and CREATOR.
//! Holding table: five final scalar fields / value / no external resources;
//! Builder / private working scalars / snapshot at build; CREATOR / class-static /
//! process lifetime. Parcel is the caller's actual storage, borrowed only for a call.
use native_handler_runtime::CallbackFailure;
use crate::native_parcel_owner::parcel::Parcel;

/// Original immutable state for one battery-saver service.
#[derive(Clone, Debug, PartialEq)]
pub struct PowerSaveState {
    battery_saver_enabled: bool,
    global_battery_saver_enabled: bool,
    location_mode: i32,
    sound_trigger_mode: i32,
    brightness_factor: f32,
}
impl PowerSaveState {
    /// Original public Builder constructor. Null fails before reading any field.
    pub fn new(builder: Option<&Builder>) -> Result<Self, CallbackFailure> {
        Ok(builder
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .build())
    }
    /// Original public Parcel constructor, in byte/byte/int/int/float order.
    /// The two boolean fields use readByte's low-eight-bit narrowing, not readBoolean.
    pub fn from_parcel(parcel: &mut Parcel<'_>) -> Self {
        Self {
            battery_saver_enabled: parcel.read_byte() != 0,
            global_battery_saver_enabled: parcel.read_byte() != 0,
            location_mode: parcel.read_int(),
            sound_trigger_mode: parcel.read_int(),
            brightness_factor: parcel.read_float(),
        }
    }
    /// Original final batterySaverEnabled field.
    pub fn battery_saver_enabled(&self) -> bool {
        self.battery_saver_enabled
    }
    /// Original final globalBatterySaverEnabled field.
    pub fn global_battery_saver_enabled(&self) -> bool {
        self.global_battery_saver_enabled
    }
    /// Original final locationMode field, without a new mode validator.
    pub fn location_mode(&self) -> i32 {
        self.location_mode
    }
    /// Original final soundTriggerMode field, without a new mode validator.
    pub fn sound_trigger_mode(&self) -> i32 {
        self.sound_trigger_mode
    }
    /// Original final brightnessFactor field; all float bit patterns are retained.
    pub fn brightness_factor(&self) -> f32 {
        self.brightness_factor
    }
    /// Original describeContents: these scalars contain no descriptors.
    pub fn describe_contents(&self) -> i32 {
        0
    }
    /// Original writeToParcel. Flags are ignored and failures retain the committed prefix.
    pub fn write_to_parcel(
        &self,
        parcel: &mut Parcel<'_>,
        _flags: i32,
    ) -> Result<(), CallbackFailure> {
        parcel.write_byte(if self.battery_saver_enabled { 1 } else { 0 })?;
        parcel.write_byte(if self.global_battery_saver_enabled {
            1
        } else {
            0
        })?;
        parcel.write_int(self.location_mode)?;
        parcel.write_int(self.sound_trigger_mode)?;
        parcel.write_float(self.brightness_factor)
    }
}

/// Original mutable Builder. build() copies its scalars into an independent final value.
pub struct Builder {
    state: PowerSaveState,
}
impl Builder {
    /// Original defaults: false/false/0/ALL_ENABLED/0.5f. ALL_ENABLED is the
    /// original PowerManager compile-time constant zero, requiring no service query.
    pub fn new() -> Self {
        Self {
            state: PowerSaveState {
                battery_saver_enabled: false,
                global_battery_saver_enabled: false,
                location_mode: 0,
                sound_trigger_mode: 0,
                brightness_factor: 0.5,
            },
        }
    }
    /// Original setter returning the same Builder.
    pub fn set_battery_saver_enabled(&mut self, enabled: bool) -> &mut Self {
        self.state.battery_saver_enabled = enabled;
        self
    }
    /// Original setter returning the same Builder.
    pub fn set_global_battery_saver_enabled(&mut self, enabled: bool) -> &mut Self {
        self.state.global_battery_saver_enabled = enabled;
        self
    }
    /// Original setter accepts the mode without validation.
    pub fn set_sound_trigger_mode(&mut self, mode: i32) -> &mut Self {
        self.state.sound_trigger_mode = mode;
        self
    }
    /// Original setter accepts the mode without validation.
    pub fn set_location_mode(&mut self, mode: i32) -> &mut Self {
        self.state.location_mode = mode;
        self
    }
    /// Original setter accepts the float without range/finiteness validation.
    pub fn set_brightness_factor(&mut self, factor: f32) -> &mut Self {
        self.state.brightness_factor = factor;
        self
    }
    /// Original new PowerSaveState(this), never a retained reference to this Builder.
    pub fn build(&self) -> PowerSaveState {
        self.state.clone()
    }
}
impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}

/// Original Parcelable.Creator<PowerSaveState>.
pub struct Creator {
    _identity: u8,
}
/// Original process-lifetime CREATOR.
pub static CREATOR: Creator = Creator { _identity: 0 };
impl Creator {
    /// Original public Parcel constructor on the same source buffer.
    pub fn create_from_parcel(&self, parcel: &mut Parcel<'_>) -> PowerSaveState {
        PowerSaveState::from_parcel(parcel)
    }
    /// Original array allocation leaves every element null.
    pub fn new_array(&self, size: i32) -> Result<Vec<Option<PowerSaveState>>, CallbackFailure> {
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

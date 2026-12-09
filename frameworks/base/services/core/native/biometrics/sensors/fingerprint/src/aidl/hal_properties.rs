// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Frozen V3 Java HAL Parcelable field readers, not another HAL interface.
//! Rust's generated nonnull Vec/String fields cannot carry Java's observable
//! null/UTF-16 values. These immutable wire values preserve those exact fields
//! until Provider's original first consumption; enums/defaults remain frozen.
use binder::binder_impl::BorrowedParcel;
use native_framework::{native_binder_death::proxy, native_handler_runtime::CallbackFailure,
    native_parcel_owner::{typed, parcelable::Creator, value::read_sized_parcelable as sized}};
use android_hardware_biometrics_common::aidl::android::hardware::biometrics::common::
    SensorStrength::SensorStrength;
use android_hardware_biometrics_fingerprint::aidl::android::hardware::biometrics::fingerprint::
    FingerprintSensorType::FingerprintSensorType;

/// Same declaring SensorProps value returned by IFingerprint.getSensorProps.
pub struct SensorProps {
    /// Original readTypedObject(CommonProps.CREATOR), including null.
    pub common: Option<CommonProps>,
    /// Frozen signed byte SensorType, not normalized by a Native validator.
    pub sensor_type: i8,
    /// Original nullable array with nullable SensorLocation entries.
    pub locations: Option<Vec<Option<SensorLocation>>>,
    /// Original later scalar, after all preceding booleans have been read.
    pub hal_controls_illumination: bool,
}
/// Same declaring CommonProps fields required by Provider.
pub struct CommonProps {
    /// Original sensorId.
    pub sensor_id: i32,
    /// Original signed SensorStrength byte.
    pub strength: i8,
    /// Original maxEnrollmentsPerUser.
    pub max_enrollments: i32,
    /// Null skips Provider's component loop; null entries throw in that loop.
    pub components: Option<Vec<Option<ComponentInfo>>>,
}
/// Original ComponentInfo's five nullable UTF-16 String fields, in wire order.
pub struct ComponentInfo {
    /// componentId.
    pub id: Option<Vec<u16>>,
    /// hardwareVersion.
    pub hardware: Option<Vec<u16>>,
    /// firmwareVersion.
    pub firmware: Option<Vec<u16>>,
    /// serialNumber.
    pub serial: Option<Vec<u16>>,
    /// softwareVersion.
    pub software: Option<Vec<u16>>,
}
/// Same declaring SensorLocation, before Framework SensorLocationInternal.
pub struct SensorLocation {
    /// Original nullable display String; no UTF-8 reconstruction.
    pub display: Option<Vec<u16>>,
    /// sensorLocationX.
    pub x: i32,
    /// sensorLocationY.
    pub y: i32,
    /// sensorRadius.
    pub radius: i32,
}

/// Original fixed CREATOR body. Each next field checks the declared size;
/// finally seeking/exception precedence belongs to the shared Parcel owner.
pub fn sensor_props(parcel: &BorrowedParcel<'_>) -> Result<SensorProps, CallbackFailure> {
    sized(parcel, |scope| {
        let mut value = SensorProps { common: None,
            sensor_type: FingerprintSensorType::UNKNOWN.0, locations: None, hal_controls_illumination: false };
        if !scope.has_more(parcel) { return Ok(value); }
        value.common = typed::read_typed_object(&mut &*parcel, Some(&CommonPropsCreator))?;
        if !scope.has_more(parcel) { return Ok(value); }
        value.sensor_type = proxy::read_int(parcel) as i8;
        if !scope.has_more(parcel) { return Ok(value); }
        value.locations = typed::create_typed_array(&mut &*parcel, Some(&SensorLocationCreator), &store)?;
        if !scope.has_more(parcel) { return Ok(value); }
        let _supports_navigation_gestures = proxy::read_int(parcel) != 0;
        if !scope.has_more(parcel) { return Ok(value); }
        let _supports_detect_interaction = proxy::read_int(parcel) != 0;
        if !scope.has_more(parcel) { return Ok(value); }
        let _hal_handles_display_touches = proxy::read_int(parcel) != 0;
        if !scope.has_more(parcel) { return Ok(value); }
        value.hal_controls_illumination = proxy::read_int(parcel) != 0;
        if !scope.has_more(parcel) { return Ok(value); }
        // TouchDetectionParameters is read even though Provider does not use it.
        // Its two floats and normal/throwing finally still consume the same wire.
        let _touch = typed::read_typed_object(&mut &*parcel, Some(&TouchParametersCreator))?;
        Ok(value)
    })
}
fn common_props(parcel: &BorrowedParcel<'_>) -> Result<CommonProps, CallbackFailure> {
    sized(parcel, |scope| {
        let mut value = CommonProps { sensor_id: 0, strength: SensorStrength::CONVENIENCE.0,
            max_enrollments: 0, components: None };
        if !scope.has_more(parcel) { return Ok(value); }
        value.sensor_id = proxy::read_int(parcel);
        if !scope.has_more(parcel) { return Ok(value); }
        value.strength = proxy::read_int(parcel) as i8;
        if !scope.has_more(parcel) { return Ok(value); }
        value.max_enrollments = proxy::read_int(parcel);
        if !scope.has_more(parcel) { return Ok(value); }
        value.components = typed::create_typed_array(&mut &*parcel, Some(&ComponentInfoCreator), &store)?;
        Ok(value)
    })
}
fn component_info(parcel: &BorrowedParcel<'_>) -> Result<ComponentInfo, CallbackFailure> {
    sized(parcel, |scope| {
        let mut value = ComponentInfo { id: None, hardware: None, firmware: None, serial: None, software: None };
        if !scope.has_more(parcel) { return Ok(value); }
        value.id = proxy::read_string16(parcel);
        if !scope.has_more(parcel) { return Ok(value); }
        value.hardware = proxy::read_string16(parcel);
        if !scope.has_more(parcel) { return Ok(value); }
        value.firmware = proxy::read_string16(parcel);
        if !scope.has_more(parcel) { return Ok(value); }
        value.serial = proxy::read_string16(parcel);
        if !scope.has_more(parcel) { return Ok(value); }
        value.software = proxy::read_string16(parcel);
        Ok(value)
    })
}
fn sensor_location(parcel: &BorrowedParcel<'_>) -> Result<SensorLocation, CallbackFailure> {
    sized(parcel, |scope| {
        let mut value = SensorLocation { display: None, x: 0, y: 0, radius: 0 };
        if !scope.has_more(parcel) { return Ok(value); }
        value.display = proxy::read_string16(parcel);
        if !scope.has_more(parcel) { return Ok(value); }
        value.x = proxy::read_int(parcel);
        if !scope.has_more(parcel) { return Ok(value); }
        value.y = proxy::read_int(parcel);
        if !scope.has_more(parcel) { return Ok(value); }
        value.radius = proxy::read_int(parcel);
        Ok(value)
    })
}
fn touch_parameters(parcel: &BorrowedParcel<'_>) -> Result<(f32, f32), CallbackFailure> {
    sized(parcel, |scope| {
        let mut value = (1.0, 0.0);
        if !scope.has_more(parcel) { return Ok(value); }
        value.0 = proxy::read_float(parcel);
        if !scope.has_more(parcel) { return Ok(value); }
        value.1 = proxy::read_float(parcel);
        Ok(value)
    })
}

// These are the actual frozen AIDL declarations' stateless CREATORs. The same
// sized field readers above remain their only constructors. Java's reference
// array is Native-owned nullable slots; allocating it precedes all element reads.
macro_rules! creator {
    ($name:ident, $value:ty, $read:path) => {
        pub(super) struct $name;
        impl<'p, 'r> Creator<&'r BorrowedParcel<'p>> for $name {
            type Value = $value;
            type Array = Vec<Option<$value>>;
            type Error = CallbackFailure;
            fn create_from_parcel(
                &self,
                source: &mut &'r BorrowedParcel<'p>,
            ) -> Result<Self::Value, Self::Error> {
                $read(source)
            }
            fn new_array(&self, size: i32) -> Result<Self::Array, Self::Error> {
                if size < 0 {
                    return Err(
                        native_framework::native_throwable_sdk::negative_array_size_message(Some(
                            &size.to_string().encode_utf16().collect::<Vec<_>>(),
                        )),
                    );
                }
                let mut values = Vec::new();
                values
                    .try_reserve_exact(size as usize)
                    .map_err(|_| native_framework::native_throwable_sdk::out_of_memory_failure())?;
                values.resize_with(size as usize, || None);
                Ok(values)
            }
        }
    };
}
creator!(SensorPropsCreator, SensorProps, sensor_props);
creator!(CommonPropsCreator, CommonProps, common_props);
creator!(ComponentInfoCreator, ComponentInfo, component_info);
creator!(SensorLocationCreator, SensorLocation, sensor_location);
creator!(TouchParametersCreator, (f32, f32), touch_parameters);

// Only an exclusive freshly-created Native array reaches this store. No data
// guard crosses a declaring creator; a store failure follows that element read.
pub(super) fn store<T>(
    array: &mut Vec<Option<T>>,
    index: i32,
    value: Option<T>,
) -> Result<(), CallbackFailure> {
    let length = array.len();
    let slot = array.get_mut(index as usize).ok_or_else(|| {
        native_framework::native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("length={length}; index={index}")
                .encode_utf16()
                .collect::<Vec<_>>(),
        ))
    })?;
    *slot = value;
    Ok(())
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SensorPropertiesInternal and FingerprintSensorPropertiesInternal immutable value fields.
//! The HAL property projection happens in FingerprintProvider, not in these Parcelables.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::BorrowedParcel;
use native_handler_runtime::CallbackFailure;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;

/// Same original SensorPropertiesInternal base value's selected field projection.
/// Service registries remain generic over the original sensor-specific value owner.
pub trait SensorProperties: Send + Sync + 'static {
    /// Original sensorId, not an index in a registry maintained by this value owner.
    fn sensor_id(&self) -> i32;
}

/// ComponentInfoInternal fields in their original Parcelable order.
#[derive(Clone, Debug)]
pub struct ComponentInfo {
    /// Original nullable componentId, preserving UTF-16.
    pub component_id: Option<Vec<u16>>,
    /// Original nullable hardwareVersion.
    pub hardware_version: Option<Vec<u16>>,
    /// Original nullable firmwareVersion.
    pub firmware_version: Option<Vec<u16>>,
    /// Original nullable serialNumber.
    pub serial_number: Option<Vec<u16>>,
    /// Original nullable softwareVersion.
    pub software_version: Option<Vec<u16>>,
}
/// SensorLocationInternal owns the same display identifier and physical coordinates.
#[derive(Clone, Debug)]
pub struct SensorLocation {
    /// Original nullable parcel field; the public constructor replaces only null by empty.
    pub display_id: Option<Vec<u16>>,
    /// Original sensorLocationX.
    pub x: i32,
    /// Original sensorLocationY.
    pub y: i32,
    /// Original sensorRadius.
    pub radius: i32,
}
/// Original FingerprintSensorPropertiesInternal, not a bool capability DTO.
#[derive(Clone, Debug)]
pub struct FingerprintSensorProperties {
    /// Original sensorId.
    pub sensor_id: i32,
    /// Original SensorProperties.STRENGTH_* value, not an Authenticator mask.
    pub sensor_strength: i32,
    /// Original maxEnrollmentsPerUser.
    pub max_enrollments_per_user: i32,
    /// Original componentInfo list, including nullable elements.
    pub component_info: Vec<Option<ComponentInfo>>,
    /// Original resetLockoutRequiresHardwareAuthToken.
    pub reset_lockout_requires_hardware_auth_token: bool,
    /// Original resetLockoutRequiresChallenge.
    pub reset_lockout_requires_challenge: bool,
    /// Original fingerprint TYPE_* value.
    pub sensor_type: i32,
    /// Original halControlsIllumination.
    pub hal_controls_illumination: bool,
    /// Original mSensorLocations list, including nullable parcel elements.
    pub sensor_locations: Option<Vec<Option<SensorLocation>>>,
}
impl FingerprintSensorProperties {
    /// FingerprintSensorPropertiesInternal.isAnySidefpsType, not a product/property guess.
    pub fn is_any_side_fps_type(&self) -> bool { self.sensor_type == 4 }
}

impl SensorProperties for FingerprintSensorProperties {
    fn sensor_id(&self) -> i32 { self.sensor_id }
}

impl ComponentInfo {
    fn java_string(&self) -> Vec<u16> {
        let mut output = Vec::new();
        for (prefix, value) in [("ComponentId: ", &self.component_id),
            (", HardwareVersion: ", &self.hardware_version),
            (", FirmwareVersion: ", &self.firmware_version),
            (", SerialNumber ", &self.serial_number), (", SoftwareVersion: ", &self.software_version)] {
            output.extend(prefix.encode_utf16());
            output.extend_from_slice(value.as_deref().unwrap_or(&[110, 117, 108, 108]));
        }
        output
    }
    fn read(parcel: &BorrowedParcel<'_>) -> Self {
        Self { component_id: proxy::read_string16(parcel),
            hardware_version: proxy::read_string16(parcel),
            firmware_version: proxy::read_string16(parcel),
            serial_number: proxy::read_string16(parcel),
            software_version: proxy::read_string16(parcel) }
    }
    fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        for value in [&self.component_id, &self.hardware_version, &self.firmware_version,
            &self.serial_number, &self.software_version] {
            proxy::write_string16(parcel, value.as_deref()).map_err(status_to_callback_failure)?;
        }
        Ok(())
    }
}

const COMPONENT_CLASS: &str = "android.hardware.biometrics.ComponentInfoInternal";

fn component_creator(name: &[u16])
    -> crate::native_parcel_owner::value::ParcelableCreatorMatch<ComponentInfo> {
    use crate::native_parcel_owner::value::ParcelableCreatorMatch;
    if name == COMPONENT_CLASS.to_utf16_vec() {
        return ParcelableCreatorMatch::Creator(|parcel| Ok(ComponentInfo::read(parcel)));
    }
    // These actual declaring classes are known Parcelables, not subclasses of
    // ComponentInfoInternal. Unknown class loading remains unpaired, not guessed.
    if ["android.hardware.biometrics.SensorPropertiesInternal",
        "android.hardware.fingerprint.FingerprintSensorPropertiesInternal",
        "android.hardware.biometrics.SensorLocationInternal"].iter()
        .any(|class| name == class.to_utf16_vec()) {
        ParcelableCreatorMatch::NotSubclass
    } else {
        ParcelableCreatorMatch::Unimplemented
    }
}

const COMPONENT_CREATOR: crate::native_parcel_owner::value::TypedParcelableCreator<ComponentInfo> =
    crate::native_parcel_owner::value::TypedParcelableCreator {
        required_class: COMPONENT_CLASS,
        lookup: component_creator,
        object_to_string: |value| Ok(value.java_string()),
    };

fn read_component(parcel: &BorrowedParcel<'_>) -> Result<Option<ComponentInfo>, CallbackFailure> {
    crate::native_parcel_owner::value::read_typed_parcelable_value(parcel, &COMPONENT_CREATOR)
}

impl SensorLocation {
    fn read(parcel: &BorrowedParcel<'_>) -> Self {
        Self { display_id: proxy::read_string16(parcel), x: proxy::read_int(parcel),
            y: proxy::read_int(parcel), radius: proxy::read_int(parcel) }
    }
    fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        proxy::write_string16(parcel, self.display_id.as_deref()).map_err(status_to_callback_failure)?;
        for value in [self.x, self.y, self.radius] {
            proxy::write_int(parcel, value).map_err(status_to_callback_failure)?;
        }
        Ok(())
    }
}

impl FingerprintSensorProperties {
    pub(in crate::native_biometric_interfaces) fn read(parcel: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let sensor_id = proxy::read_int(parcel);
        let sensor_strength = proxy::read_int(parcel);
        let max_enrollments_per_user = proxy::read_int(parcel);
        let count = proxy::read_int(parcel);
        let mut component_info = Vec::new();
        // SensorPropertiesInternal's constructor starts with an empty ArrayList, then
        // readList. A negative count keeps that list empty rather than replacing it by null.
        for _ in 0..count {
            component_info.push(read_component(parcel)?);
        }
        let reset_lockout_requires_hardware_auth_token = proxy::read_int(parcel) != 0;
        let reset_lockout_requires_challenge = proxy::read_int(parcel) != 0;
        let sensor_type = proxy::read_int(parcel);
        let hal_controls_illumination = proxy::read_int(parcel) != 0;
        let count = proxy::read_int(parcel);
        let sensor_locations = if count < 0 { None } else {
            let mut locations = Vec::new();
            for _ in 0..count {
                locations.push(if proxy::read_int(parcel) == 0 { None }
                    else { Some(SensorLocation::read(parcel)) });
            }
            Some(locations)
        };
        Ok(Self { sensor_id, sensor_strength, max_enrollments_per_user, component_info,
            reset_lockout_requires_hardware_auth_token, reset_lockout_requires_challenge,
            sensor_type, hal_controls_illumination, sensor_locations })
    }

    pub(in crate::native_biometric_interfaces) fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        for value in [self.sensor_id, self.sensor_strength, self.max_enrollments_per_user,
            self.component_info.len() as i32] {
            proxy::write_int(parcel, value).map_err(status_to_callback_failure)?;
        }
        for component in &self.component_info {
            crate::native_parcel_owner::value::write_typed_parcelable_value(parcel, component.as_ref(),
                COMPONENT_CLASS, ComponentInfo::write)?;
        }
        for value in [i32::from(self.reset_lockout_requires_hardware_auth_token),
            i32::from(self.reset_lockout_requires_challenge), self.sensor_type,
            i32::from(self.hal_controls_illumination)] {
            proxy::write_int(parcel, value).map_err(status_to_callback_failure)?;
        }
        proxy::write_int(parcel, self.sensor_locations.as_ref().map_or(-1,
            |values| values.len() as i32)).map_err(status_to_callback_failure)?;
        if let Some(locations) = &self.sensor_locations {
            for location in locations {
                proxy::write_int(parcel, i32::from(location.is_some()))
                    .map_err(status_to_callback_failure)?;
                if let Some(location) = location { location.write(parcel)?; }
            }
        }
        Ok(())
    }
}

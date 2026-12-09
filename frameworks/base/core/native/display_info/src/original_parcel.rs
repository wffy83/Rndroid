// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/DisplayInfo.java
// Copyright (C) 2012 The Android Open Source Project

//! DisplayInfo's original Android Parcelable. The older Native query/cache codec is separate.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure as failure;
use crate::native_display_geometry_value_client::DefaultCutoutWrapper;
use native_handler_runtime::CallbackFailure;
use crate::native_parcel_owner::value::{ParcelableCreatorMatch, TypedParcelableCreator};

fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
fn count(parcel: &BorrowedParcel<'_>) -> Result<usize, CallbackFailure> {
    let count = proxy::read_int(parcel);
    if count < 0 {
        return Err(native_throwable_sdk::negative_array_size_message(Some(
            &count.to_string().to_utf16_vec())));
    }
    Ok(count as usize)
}
fn array<T>(parcel: &BorrowedParcel<'_>, mut read: impl FnMut(&BorrowedParcel<'_>) -> Result<T, CallbackFailure>)
    -> Result<Vec<T>, CallbackFailure> {
    let count = count(parcel)?;
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..count { values.push(read(parcel)?); }
    Ok(values)
}
fn string8(parcel: &BorrowedParcel<'_>) -> Result<Option<String>, CallbackFailure> {
    proxy::read_string8_original(parcel)?.map(|units| String::from_utf16(&units)
        .map_err(|_| boundary("DisplayInfo's existing String field cannot represent this unpaired UTF16 value"))).transpose()
}
fn write_string8(parcel: &mut BorrowedParcel<'_>, value: Option<&str>) -> Result<(), CallbackFailure> {
    let value = value.map(|text| text.to_utf16_vec());
    proxy::write_string8_utf16(parcel, value.as_deref()).map_err(failure)
}
fn class(parcel: &BorrowedParcel<'_>, expected: &str) -> Result<bool, CallbackFailure> {
    let Some(name) = proxy::read_string16_original(parcel)? else { return Ok(false); };
    if name.iter().copied().eq(expected.encode_utf16()) { Ok(true) }
    else { Err(boundary("DisplayInfo Parcelable creator for this original class is not implemented")) }
}
fn write_class(parcel: &mut BorrowedParcel<'_>, present: bool, name: &str) -> Result<(), CallbackFailure> {
    let units = present.then(|| name.to_utf16_vec());
    proxy::write_string16(parcel, units.as_deref()).map_err(failure)
}
fn read_range(parcel: &BorrowedParcel<'_>) -> Result<Arc<RefreshRateRange>, CallbackFailure> {
    Ok(Arc::new(RefreshRateRange::new(proxy::read_float(parcel), proxy::read_float(parcel))))
}
fn write_range(range: &Arc<RefreshRateRange>, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
    proxy::write_float(parcel, range.min).map_err(failure)?;
    proxy::write_float(parcel, range.max).map_err(failure)
}
fn range_creator(name: &[u16]) -> ParcelableCreatorMatch<Arc<RefreshRateRange>> {
    if name.iter().copied().eq("android.view.SurfaceControl$RefreshRateRange".encode_utf16()) {
        ParcelableCreatorMatch::Creator(read_range)
    } else { ParcelableCreatorMatch::Unimplemented }
}
fn range_text(range: &Arc<RefreshRateRange>) -> Result<Vec<u16>, CallbackFailure> {
    Ok(range.to_string().to_utf16_vec())
}

impl DisplayInfo {
    /// Same immutable resident allocation, used by original collection owners without copying fields.
    pub fn resident_reference(self: &Arc<Self>) -> native_application_abi::Reference {
        unsafe { native_application_abi::Reference::from_class_parts( Arc::into_raw(self.clone()).cast(),
            retain_info, release_info, INFO_REFERENCE_CLASS.identity()) }
    }
    /// Retains only the original immutable allocation from the matching issuer.
    /// # Safety
    /// reference is live for validation/retain; it is not a mutable DisplayInfoObject reference.
    pub unsafe fn from_borrowed_resident_reference(reference: &native_application_abi::Reference)
        -> Result<Arc<Self>, CallbackFailure> {
        if !reference.has_class(INFO_REFERENCE_CLASS.identity()) {
            return Err(boundary("DisplayInfo resident reference has a different constructor issuer"));
        }
        Arc::increment_strong_count(reference.as_ptr().cast::<Self>());
        Ok(Arc::from_raw(reference.as_ptr().cast::<Self>()))
    }
    /// Original CREATOR body, without typed-list presence or a creator class-name envelope.
    pub fn read_original_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        // Original constructor/default allocations precede the first Parcel read.
        // Field initializers below retain that same read order, not a late Default.
        let defaults = Self::default();
        let mut info = Self { layer_stack: proxy::read_int(parcel), flags: proxy::read_int(parcel),
            kind: proxy::read_int(parcel), display_id: proxy::read_int(parcel),
            display_group_id: proxy::read_int(parcel), ..defaults };
        info.physical_address = if class(parcel, "android.view.DisplayAddress$Physical")? {
            Some(proxy::read_long(parcel))
        } else { None };
        info.product_info = if class(parcel, "android.hardware.display.DeviceProductInfo")? {
            Some(DeviceProductInfo::read_original_from_parcel(parcel)?)
        } else { None };
        info.name = string8(parcel)?;
        info.app_width = proxy::read_int(parcel); info.app_height = proxy::read_int(parcel);
        info.smallest_nominal_app_width = proxy::read_int(parcel);
        info.smallest_nominal_app_height = proxy::read_int(parcel);
        info.largest_nominal_app_width = proxy::read_int(parcel);
        info.largest_nominal_app_height = proxy::read_int(parcel);
        info.logical_width = proxy::read_int(parcel); info.logical_height = proxy::read_int(parcel);
        let mut wrapper = DefaultCutoutWrapper::new(); wrapper.read_from_parcel(parcel)?;
        info.cutout = wrapper.get().cloned().map(Cutout);
        info.rotation = proxy::read_int(parcel); info.mode_id = proxy::read_int(parcel);
        info.render_frame_rate = proxy::read_float(parcel); info.default_mode_id = proxy::read_int(parcel);
        info.supported_modes = array(parcel, Mode::read_original_from_parcel)?;
        info.color_mode = proxy::read_int(parcel);
        info.supported_color_modes = array(parcel, |p| Ok(proxy::read_int(p)))?;
        info.hdr = if class(parcel, "android.view.Display$HdrCapabilities")? {
            Some(HdrCapabilities::read_original_from_parcel(parcel)?)
        } else { None };
        info.minimal_post_processing_supported = proxy::read_int(parcel) != 0;
        info.logical_density_dpi = proxy::read_int(parcel);
        info.physical_xdpi = proxy::read_float(parcel); info.physical_ydpi = proxy::read_float(parcel);
        info.app_vsync_offset = proxy::read_long(parcel); info.presentation_deadline = proxy::read_long(parcel);
        info.state = proxy::read_int(parcel); info.committed_state = proxy::read_int(parcel);
        info.owner_uid = proxy::read_int(parcel); info.owner_package = string8(parcel)?;
        info.unique_id = string8(parcel)?; info.remove_mode = proxy::read_int(parcel);
        info.refresh_rate_override = proxy::read_float(parcel);
        info.brightness_minimum = proxy::read_float(parcel); info.brightness_maximum = proxy::read_float(parcel);
        info.brightness_default = proxy::read_float(parcel);
        info.rounded_corners = if proxy::read_int(parcel) == 0 { None }
            else { Some(Geometry::read_original_from_parcel(parcel, 1)?) };
        info.user_disabled_hdr_types = Arc::new(array(parcel, |p| Ok(proxy::read_int(p)))?);
        info.install_orientation = proxy::read_int(parcel);
        info.shape = if proxy::read_int(parcel) == 0 { None }
            else { Some(Geometry::read_original_from_parcel(parcel, 0)?) };
        info.layout_limited_refresh_rate = if proxy::read_int(parcel) == 0 { None }
            else { Some(read_range(parcel)?) };
        info.hdr_sdr_ratio = proxy::read_float(parcel);
        let ranges = proxy::read_int(parcel);
        if ranges < 0 { return Err(boundary("DisplayInfo's existing thermal SparseArray field cannot represent null")); }
        let creator = TypedParcelableCreator { required_class: "android.view.SurfaceControl$RefreshRateRange",
            lookup: range_creator, object_to_string: range_text };
        let mut thermal = BTreeMap::new();
        for _ in 0..ranges {
            let key = proxy::read_int(parcel);
            let range = crate::native_parcel_owner::value::read_typed_parcelable_value(parcel, &creator)?
                .ok_or_else(|| boundary("DisplayInfo's existing thermal range map cannot represent a null value"))?;
            thermal.insert(key, range);
        }
        info.thermal_refresh_rates = Arc::new(thermal);
        info.thermal_brightness_id = proxy::read_string8_original(parcel)?;
        Ok(Arc::new(info))
    }

    /// Original writeToParcel body; this does not alter the older DMS cache/query codec.
    pub fn write_original_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        for value in [self.layer_stack, self.flags, self.kind, self.display_id, self.display_group_id] {
            proxy::write_int(parcel, value).map_err(failure)?;
        }
        write_class(parcel, self.physical_address.is_some(), "android.view.DisplayAddress$Physical")?;
        if let Some(value) = self.physical_address { proxy::write_long(parcel, value).map_err(failure)?; }
        write_class(parcel, self.product_info.is_some(), "android.hardware.display.DeviceProductInfo")?;
        if let Some(value) = &self.product_info { value.write_original_to_parcel(parcel, flags)?; }
        write_string8(parcel, self.name.as_deref())?;
        for value in [self.app_width, self.app_height, self.smallest_nominal_app_width,
            self.smallest_nominal_app_height, self.largest_nominal_app_width,
            self.largest_nominal_app_height, self.logical_width, self.logical_height] {
            proxy::write_int(parcel, value).map_err(failure)?;
        }
        let mut wrapper = DefaultCutoutWrapper::new();
        if let Some(cutout) = &self.cutout { wrapper.set_inner(cutout.0.clone()); }
        else { wrapper.set_nullable(None); }
        wrapper.write_to_parcel(parcel, flags)?;
        proxy::write_int(parcel, self.rotation).map_err(failure)?;
        proxy::write_int(parcel, self.mode_id).map_err(failure)?;
        proxy::write_float(parcel, self.render_frame_rate).map_err(failure)?;
        proxy::write_int(parcel, self.default_mode_id).map_err(failure)?;
        proxy::write_int(parcel, self.supported_modes.len() as i32).map_err(failure)?;
        for mode in &self.supported_modes { mode.write_original_to_parcel(parcel, flags)?; }
        proxy::write_int(parcel, self.color_mode).map_err(failure)?;
        proxy::write_int(parcel, self.supported_color_modes.len() as i32).map_err(failure)?;
        for color in &self.supported_color_modes { proxy::write_int(parcel, *color).map_err(failure)?; }
        write_class(parcel, self.hdr.is_some(), "android.view.Display$HdrCapabilities")?;
        if let Some(hdr) = &self.hdr { hdr.write_original_to_parcel(parcel, flags)?; }
        proxy::write_int(parcel, i32::from(self.minimal_post_processing_supported)).map_err(failure)?;
        proxy::write_int(parcel, self.logical_density_dpi).map_err(failure)?;
        proxy::write_float(parcel, self.physical_xdpi).map_err(failure)?;
        proxy::write_float(parcel, self.physical_ydpi).map_err(failure)?;
        proxy::write_long(parcel, self.app_vsync_offset).map_err(failure)?;
        proxy::write_long(parcel, self.presentation_deadline).map_err(failure)?;
        for value in [self.state, self.committed_state, self.owner_uid] { proxy::write_int(parcel, value).map_err(failure)?; }
        write_string8(parcel, self.owner_package.as_deref())?; write_string8(parcel, self.unique_id.as_deref())?;
        proxy::write_int(parcel, self.remove_mode).map_err(failure)?;
        for value in [self.refresh_rate_override, self.brightness_minimum, self.brightness_maximum, self.brightness_default] {
            proxy::write_float(parcel, value).map_err(failure)?;
        }
        proxy::write_int(parcel, i32::from(self.rounded_corners.is_some())).map_err(failure)?;
        if let Some(corners) = &self.rounded_corners { corners.write_original_to_parcel(parcel, flags)?; }
        proxy::write_int(parcel, self.user_disabled_hdr_types.len() as i32).map_err(failure)?;
        for value in self.user_disabled_hdr_types.iter() { proxy::write_int(parcel, *value).map_err(failure)?; }
        proxy::write_int(parcel, self.install_orientation).map_err(failure)?;
        proxy::write_int(parcel, i32::from(self.shape.is_some())).map_err(failure)?;
        if let Some(shape) = &self.shape { shape.write_original_to_parcel(parcel, flags)?; }
        proxy::write_int(parcel, i32::from(self.layout_limited_refresh_rate.is_some())).map_err(failure)?;
        if let Some(range) = &self.layout_limited_refresh_rate { write_range(range, parcel)?; }
        proxy::write_float(parcel, self.hdr_sdr_ratio).map_err(failure)?;
        proxy::write_int(parcel, self.thermal_refresh_rates.len() as i32).map_err(failure)?;
        for (key, value) in self.thermal_refresh_rates.iter() {
            proxy::write_int(parcel, *key).map_err(failure)?;
            crate::native_parcel_owner::value::write_typed_parcelable_value(parcel, Some(value),
                "android.view.SurfaceControl$RefreshRateRange", write_range)?;
        }
        proxy::write_string8_utf16(parcel, self.thermal_brightness_id.as_deref()).map_err(failure)
    }
}
// API: C:android.view.DisplayInfo#<init>()
unsafe extern "C" fn retain_info(value: *const std::ffi::c_void) { Arc::increment_strong_count(value.cast::<DisplayInfo>()); }
// API: C:android.view.DisplayInfo#<init>()
unsafe extern "C" fn release_info(value: *const std::ffi::c_void) { drop(Arc::from_raw(value.cast::<DisplayInfo>())); }

/// Original DisplayInfo.CREATOR, borrowing the same default-helper Binder source.
pub struct Creator;
/// The original declaring creator; no lookup/cache or second value issuer is added.
pub const CREATOR: Creator = Creator;
impl<'p, 'r> crate::native_parcel_owner::parcelable::Creator<&'r BorrowedParcel<'p>> for Creator {
    type Value = Arc<DisplayInfo>;
    type Array = Vec<Option<Arc<DisplayInfo>>>;
    type Error = CallbackFailure;
    fn create_from_parcel(
        &self,
        source: &mut &'r BorrowedParcel<'p>,
    ) -> Result<Self::Value, Self::Error> {
        DisplayInfo::read_original_from_parcel(source)
    }
    fn new_array(&self, size: i32) -> Result<Self::Array, Self::Error> {
        if size < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &size.to_string().to_utf16_vec(),
            )));
        }
        let mut array = Vec::new();
        array
            .try_reserve_exact(size as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        array.resize_with(size as usize, || None);
        Ok(array)
    }
}

static INFO_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

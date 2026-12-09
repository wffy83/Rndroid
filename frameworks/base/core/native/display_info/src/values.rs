// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/DisplayInfo.java
// Copyright (C) 2012 The Android Open Source Project

//! Original DisplayInfo value references and their internal Native transport. C callbacks
//! borrow only fixed-layout fields/slices; no Rust Vec, Arc or Option layout crosses images.
use super::*;
use crate::native_device_product_info::ManufactureDate;
use crate::native_display_geometry_value_client::{DefaultCutout, DefaultCutoutWrapper, GeometryReference};

#[repr(C)]
struct Slice<T> { data: *const T, len: usize }
impl<T: Clone> Slice<T> {
    fn borrow(value: &[T]) -> Self { Self { data: value.as_ptr(), len: value.len() } }
    unsafe fn copy(&self) -> Vec<T> {
        if self.len == 0 { Vec::new() } else { std::slice::from_raw_parts(self.data, self.len).to_vec() }
    }
}
#[repr(C)]
struct Text<T> { present: bool, value: Slice<T> }
impl<T: Clone> Text<T> {
    fn borrow(value: Option<&[T]>) -> Self {
        Self { present: value.is_some(), value: Slice::borrow(value.unwrap_or(&[])) }
    }
    unsafe fn copy(&self) -> Option<Vec<T>> { if self.present { Some(self.value.copy()) } else { None } }
}
#[repr(C)]
struct Number<T> { present: bool, value: T }
impl<T: Copy + Default> Number<T> {
    fn borrow(value: Option<T>) -> Self { Self { present: value.is_some(), value: value.unwrap_or_default() } }
    fn copy(&self) -> Option<T> { if self.present { Some(self.value) } else { None } }
}
#[repr(C)]
struct ModeWire {
    id: i32, width: i32, height: i32, rate: f32,
    alternatives: Slice<f32>, hdr_types: Slice<i32>,
}
impl ModeWire {
    fn borrow(mode: &Mode) -> Self {
        Self { id: mode.id(), width: mode.width(), height: mode.height(), rate: mode.refresh_rate(),
            alternatives: Slice::borrow(mode.alternatives()), hdr_types: Slice::borrow(mode.hdr_types()) }
    }
    unsafe fn copy(&self) -> Arc<Mode> {
        Arc::new(Mode::new(self.id, self.width, self.height, self.rate,
            &self.alternatives.copy(), &self.hdr_types.copy()))
    }
}
#[repr(C)]
struct HdrWire { present: bool, types: Slice<i32>, max: f32, average: f32, min: f32 }
impl HdrWire {
    fn borrow(value: Option<&HdrCapabilities>) -> Self {
        Self { present: value.is_some(), types: Slice::borrow(value.map_or(&[], |v| v.types.as_slice())),
            max: value.map_or(0.0, |v| v.max_luminance), average: value.map_or(0.0, |v| v.max_average_luminance),
            min: value.map_or(0.0, |v| v.min_luminance) }
    }
    unsafe fn copy(&self) -> Option<Arc<HdrCapabilities>> {
        if self.present { Some(Arc::new(HdrCapabilities { types: self.types.copy(),
            max_luminance: self.max, max_average_luminance: self.average, min_luminance: self.min })) }
        else { None }
    }
}
#[repr(C)]
struct ProductWire {
    present: bool, name: Text<u16>, pnp: Text<u16>, product: Text<u16>,
    model_year: Number<i32>, date_present: bool, week: Number<i32>, year: Number<i32>, connection: i32,
}
impl ProductWire {
    fn borrow(value: Option<&DeviceProductInfo>) -> Self {
        let date = value.and_then(|v| v.manufacture_date.as_ref());
        Self { present: value.is_some(), name: Text::borrow(value.and_then(|v| v.name.as_deref())),
            pnp: Text::borrow(value.and_then(|v| v.manufacturer_pnp_id.as_deref())),
            product: Text::borrow(value.and_then(|v| v.product_id.as_deref())),
            model_year: Number::borrow(value.and_then(|v| v.model_year)), date_present: date.is_some(),
            week: Number::borrow(date.and_then(|v| v.week)), year: Number::borrow(date.and_then(|v| v.year)),
            connection: value.map_or(0, |v| v.connection_to_sink_type) }
    }
    unsafe fn copy(&self) -> Option<Arc<DeviceProductInfo>> {
        if !self.present { return None; }
        Some(Arc::new(DeviceProductInfo { name: self.name.copy(), manufacturer_pnp_id: self.pnp.copy(),
            product_id: self.product.copy(), model_year: self.model_year.copy(),
            manufacture_date: if self.date_present { Some(ManufactureDate {
                week: self.week.copy(), year: self.year.copy() }) } else { None },
            connection_to_sink_type: self.connection }))
    }
}
#[repr(C)]
struct ThermalWire { key: i32, range: RefreshRateRange }
#[repr(C)]
pub(super) struct MetadataWire {
    address: Number<i64>, name: Text<u8>, unique_id: Text<u8>, modes: *const ModeWire, count: usize,
    colors: Slice<i32>, hdr: HdrWire, product: ProductWire, disabled_hdr: Slice<i32>, thermal_id: Text<u16>,
    corners: GeometryReference, shape: GeometryReference, cutout: *const std::ffi::c_void,
    layout_range: *const RefreshRateRange, thermal_ranges: *const ThermalWire, thermal_count: usize,
}
pub(super) struct MetadataBorrow<'a> {
    info: &'a DisplayInfo, modes: Vec<ModeWire>,
    thermal_ranges: Vec<ThermalWire>,
}
impl<'a> MetadataBorrow<'a> {
    pub(super) fn new(info: &'a DisplayInfo) -> Self {
        Self { info, modes: info.supported_modes.iter().map(|m| ModeWire::borrow(m)).collect(),
            thermal_ranges: info.thermal_refresh_rates.iter().map(|(key, range)| ThermalWire { key: *key, range: **range }).collect() }
    }
    pub(super) fn wire(&self) -> MetadataWire {
        let info = self.info;
        MetadataWire { address: Number::borrow(info.physical_address),
            name: Text::borrow(info.name.as_deref().map(str::as_bytes)),
            unique_id: Text::borrow(info.unique_id.as_deref().map(str::as_bytes)),
            modes: self.modes.as_ptr(), count: self.modes.len(), colors: Slice::borrow(&info.supported_color_modes),
            hdr: HdrWire::borrow(info.hdr.as_deref()), product: ProductWire::borrow(info.product_info.as_deref()),
            disabled_hdr: Slice::borrow(&info.user_disabled_hdr_types),
            thermal_id: Text::borrow(info.thermal_brightness_id.as_deref()),
            corners: GeometryReference::borrow(info.rounded_corners.as_ref()), shape: GeometryReference::borrow(info.shape.as_ref()),
            cutout: info.cutout.as_ref().map_or(std::ptr::null(), |value| value.0.as_owner_handle()),
            layout_range: info.layout_limited_refresh_rate.as_deref().map_or(std::ptr::null(), |range| range),
            thermal_ranges: self.thermal_ranges.as_ptr(), thermal_count: self.thermal_ranges.len() }
    }
}
impl MetadataWire {
    pub(super) unsafe fn copy_value(&self) -> DisplayInfo {
        let modes = if self.count == 0 { &[] } else { std::slice::from_raw_parts(self.modes, self.count) };
        let ranges = if self.thermal_count == 0 { &[] } else { std::slice::from_raw_parts(self.thermal_ranges, self.thermal_count) };
        DisplayInfo { physical_address: self.address.copy(),
            name: self.name.copy().map(|v| String::from_utf8(v).expect("paired display name")),
            unique_id: self.unique_id.copy().map(|v| String::from_utf8(v).expect("paired display unique ID")),
            supported_modes: modes.iter().map(|v| v.copy()).collect(), supported_color_modes: self.colors.copy(),
            hdr: self.hdr.copy(), product_info: self.product.copy(), user_disabled_hdr_types: Arc::new(self.disabled_hdr.copy()),
            thermal_brightness_id: self.thermal_id.copy(),
            rounded_corners: self.corners.retain(), shape: self.shape.retain(),
            cutout: DefaultCutout::retain_nullable(self.cutout).map(Cutout),
            layout_limited_refresh_rate: self.layout_range.as_ref().map(|range| Arc::new(*range)),
            thermal_refresh_rates: Arc::new(ranges.iter().map(|v| (v.key, Arc::new(v.range))).collect()),
            ..DisplayInfo::default() }
    }
}
fn write_optional_i32(parcel: &mut BorrowedParcel<'_>, value: Option<i32>) -> Result<(), StatusCode> {
    parcel.write(&value.is_some())?;
    if let Some(value) = value { parcel.write(&value)?; }
    Ok(())
}
fn read_optional_i32(parcel: &BorrowedParcel<'_>) -> Result<Option<i32>, StatusCode> {
    if parcel.read::<bool>()? { Ok(Some(parcel.read()?)) } else { Ok(None) }
}
pub(super) fn write(info: &DisplayInfo, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    parcel.write(&info.physical_address.is_some())?;
    if let Some(address) = info.physical_address { parcel.write(&address)?; }
    parcel.write(&info.name)?; parcel.write(&info.unique_id)?;
    parcel.write(&i32::try_from(info.supported_modes.len()).map_err(|_| StatusCode::BAD_VALUE)?)?;
    for mode in &info.supported_modes {
        parcel.write(&mode.id())?; parcel.write(&mode.width())?; parcel.write(&mode.height())?;
        parcel.write(&mode.refresh_rate())?; parcel.write(mode.alternatives())?; parcel.write(mode.hdr_types())?;
    }
    parcel.write(&info.supported_color_modes)?;
    parcel.write(&info.hdr.is_some())?;
    if let Some(hdr) = &info.hdr {
        parcel.write(&hdr.types)?; parcel.write(&hdr.max_luminance)?;
        parcel.write(&hdr.max_average_luminance)?; parcel.write(&hdr.min_luminance)?;
    }
    parcel.write(&info.product_info.is_some())?;
    if let Some(product) = &info.product_info {
        parcel.write(&product.name)?; parcel.write(&product.manufacturer_pnp_id)?; parcel.write(&product.product_id)?;
        write_optional_i32(parcel, product.model_year)?;
        parcel.write(&product.manufacture_date.is_some())?;
        if let Some(date) = &product.manufacture_date {
            write_optional_i32(parcel, date.week)?; write_optional_i32(parcel, date.year)?;
        }
        parcel.write(&product.connection_to_sink_type)?;
    }
    parcel.write(info.user_disabled_hdr_types.as_ref())?;
    parcel.write(&info.thermal_brightness_id)?;
    parcel.write(&info.cutout.is_some())?;
    if let Some(value) = &info.cutout {
        let mut wrapper = DefaultCutoutWrapper::new();
        wrapper.set_inner(value.0.clone());
        wrapper.write_to_parcel(parcel, 0).map_err(|_| StatusCode::BAD_VALUE)?;
    }
    for geometry in [&info.rounded_corners, &info.shape] {
        parcel.write(&geometry.is_some())?;
        if let Some(value) = geometry { value.write_to_parcel(parcel)?; }
    }
    parcel.write(&info.layout_limited_refresh_rate.is_some())?;
    if let Some(value) = &info.layout_limited_refresh_rate { parcel.write(&value.min)?; parcel.write(&value.max)?; }
    parcel.write(&i32::try_from(info.thermal_refresh_rates.len()).map_err(|_| StatusCode::BAD_VALUE)?)?;
    for (key, range) in info.thermal_refresh_rates.iter() {
        parcel.write(key)?; parcel.write(&range.min)?; parcel.write(&range.max)?;
    }
    Ok(())
}
pub(super) fn read(parcel: &BorrowedParcel<'_>) -> Result<DisplayInfo, StatusCode> {
    let physical_address = if parcel.read::<bool>()? { Some(parcel.read()?) } else { None };
    let name = parcel.read()?; let unique_id = parcel.read()?;
    let count = parcel.read::<i32>()?;
    if count < 0 { return Err(StatusCode::BAD_VALUE); }
    let mut supported_modes = Vec::new();
    for _ in 0..count {
        let id = parcel.read()?; let width = parcel.read()?; let height = parcel.read()?;
        let rate = parcel.read()?; let alternatives: Vec<f32> = parcel.read()?;
        let hdr_types: Vec<i32> = parcel.read()?;
        // AOSP Mode(Parcel) delegates to the same constructor, including defensive sort.
        supported_modes.push(Arc::new(Mode::new(id, width, height, rate, &alternatives, &hdr_types)));
    }
    let supported_color_modes = parcel.read()?;
    let hdr = if parcel.read::<bool>()? { Some(Arc::new(HdrCapabilities { types: parcel.read()?,
        max_luminance: parcel.read()?, max_average_luminance: parcel.read()?, min_luminance: parcel.read()? })) } else { None };
    let product_info = if parcel.read::<bool>()? {
        Some(Arc::new(DeviceProductInfo { name: parcel.read()?, manufacturer_pnp_id: parcel.read()?,
            product_id: parcel.read()?, model_year: read_optional_i32(parcel)?,
            manufacture_date: if parcel.read::<bool>()? { Some(ManufactureDate {
                week: read_optional_i32(parcel)?, year: read_optional_i32(parcel)? }) } else { None },
            connection_to_sink_type: parcel.read()? }))
    } else { None };
    let user_disabled_hdr_types = Arc::new(parcel.read()?); let thermal_brightness_id = parcel.read()?;
    let cutout = if parcel.read::<bool>()? {
        let mut wrapper = DefaultCutoutWrapper::new();
        wrapper.read_from_parcel(parcel).map_err(|_| StatusCode::BAD_VALUE)?;
        Some(Cutout(wrapper.get().cloned().ok_or(StatusCode::BAD_VALUE)?))
    } else {
        None
    };
    let rounded_corners = if parcel.read::<bool>()? { Some(Geometry::read_from_parcel(parcel, 1)?) } else { None };
    let shape = if parcel.read::<bool>()? { Some(Geometry::read_from_parcel(parcel, 0)?) } else { None };
    let layout_limited_refresh_rate = if parcel.read::<bool>()? { Some(Arc::new(RefreshRateRange::new(parcel.read()?, parcel.read()?))) } else { None };
    let count = parcel.read::<i32>()?;
    if count < 0 { return Err(StatusCode::BAD_VALUE); }
    let mut thermal_refresh_rates = BTreeMap::new();
    for _ in 0..count { thermal_refresh_rates.insert(parcel.read()?, Arc::new(RefreshRateRange::new(parcel.read()?, parcel.read()?))); }
    Ok(DisplayInfo { physical_address, name, unique_id, supported_modes, supported_color_modes, hdr, product_info,
        user_disabled_hdr_types, thermal_brightness_id, cutout, rounded_corners, shape, layout_limited_refresh_rate,
        thermal_refresh_rates: Arc::new(thermal_refresh_rates), ..DisplayInfo::default() })
}

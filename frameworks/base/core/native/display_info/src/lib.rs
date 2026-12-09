// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/DisplayInfo.java
// Copyright (C) 2012 The Android Open Source Project

//! DisplayInfo's application metrics and Display-constructor metadata on the real query path.
//! This value is not a DisplayManager authority or a substitute for its Binder query.

#[cfg(not(native_framework_libcore))]
extern crate self as native_display_info;
#[cfg(not(native_framework_libcore))]
extern crate native_configuration;
#[cfg(not(native_framework_libcore))]
extern crate native_default_compatibility_info_client;
#[cfg(not(native_framework_libcore))]
extern crate native_device_product_info;
#[cfg(not(native_framework_libcore))]
extern crate native_display_geometry_value_client;
#[cfg(not(native_framework_libcore))]
extern crate native_display_mode;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_surface_control_range;

use crate::native_configuration::Configuration;
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
use native_display_metrics_value::DisplayMetrics;
use binder::binder_impl::BorrowedParcel;
use binder::StatusCode;
use std::sync::Arc;
use crate::native_display_mode::{Mode, hdr::HdrCapabilities};
use crate::native_device_product_info::DeviceProductInfo;
pub use crate::native_display_geometry_value_client::Cutout;
use crate::native_display_geometry_value_client::Geometry;
pub use crate::native_surface_control_range::RefreshRateRange;
use std::collections::BTreeMap;
/// Same original SparseArray reference shared by LogicalDisplay and its immutable info values.
pub type ThermalRefreshRates = Arc<BTreeMap<i32, Arc<RefreshRateRange>>>;
mod values;
mod original_parcel;
/// Original stateless DisplayInfo creator and its same declaring body.
pub use original_parcel::{Creator, CREATOR};
mod equality;
mod format;
mod sdk_owner;
pub use sdk_owner::{cutout_reference, DisplayInfoObject};
pub use equality::thermal_rates_equal;
use values::{MetadataWire, MetadataBorrow};

/// DisplayInfo metrics and device metadata consumed along the Framework query path.
/// Resource-path cutout parsing is separate; original Parcelables retain their real owner.
#[derive(Clone, Debug)]
pub struct DisplayInfo {
    /// App width, not the logical display width.
    pub app_width: i32,
    /// App height, not the logical display height.
    pub app_height: i32,
    /// Logical display density in DPI.
    pub logical_density_dpi: i32,
    /// Physical horizontal DPI.
    pub physical_xdpi: f32,
    /// Physical vertical DPI.
    pub physical_ydpi: f32,
    /// Flags copied by the original Display constructor.
    pub flags: i32,
    /// Display type, copied at construction.
    pub kind: i32,
    /// Owning UID, copied at construction.
    pub owner_uid: i32,
    /// Nullable owning package, copied at construction.
    pub owner_package: Option<String>,
    /// Logical display state returned by DMS, including unknown/unrecognized values.
    pub state: i32,
    /// Logical layer stack selected by DMS.
    pub layer_stack: i32,
    /// Logical display ID, not the physical display address.
    pub display_id: i32,
    /// Published logical display group; changes take effect on LogicalDisplay.updateLocked.
    pub display_group_id: i32,
    /// Original DisplayInfo.logicalWidth value.
    pub logical_width: i32,
    /// Original DisplayInfo.logicalHeight value.
    pub logical_height: i32,
    /// Original DisplayInfo.smallestNominalAppWidth value.
    pub smallest_nominal_app_width: i32,
    /// Original DisplayInfo.smallestNominalAppHeight value.
    pub smallest_nominal_app_height: i32,
    /// Original DisplayInfo.largestNominalAppWidth value.
    pub largest_nominal_app_width: i32,
    /// Original DisplayInfo.largestNominalAppHeight value.
    pub largest_nominal_app_height: i32,
    /// Original DisplayInfo.rotation value.
    pub rotation: i32,
    /// Original DisplayInfo.modeId value.
    pub mode_id: i32,
    /// Original DisplayInfo.renderFrameRate value.
    pub render_frame_rate: f32,
    /// Original DisplayInfo.defaultModeId value.
    pub default_mode_id: i32,
    /// Original DisplayInfo.colorMode value.
    pub color_mode: i32,
    /// Original DisplayInfo.minimalPostProcessingSupported value.
    pub minimal_post_processing_supported: bool,
    /// Original DisplayInfo.appVsyncOffset value.
    pub app_vsync_offset: i64,
    /// Original DisplayInfo.presentationDeadline value.
    pub presentation_deadline: i64,
    /// Original DisplayInfo.committedState value.
    pub committed_state: i32,
    /// Original DisplayInfo.removeMode value.
    pub remove_mode: i32,
    /// Original DisplayInfo.refreshRateOverride value.
    pub refresh_rate_override: f32,
    /// Original DisplayInfo.brightnessMinimum value.
    pub brightness_minimum: f32,
    /// Original DisplayInfo.brightnessMaximum value.
    pub brightness_maximum: f32,
    /// Original DisplayInfo.brightnessDefault value.
    pub brightness_default: f32,
    /// Original DisplayInfo.hdrSdrRatio value.
    pub hdr_sdr_ratio: f32,
    /// Original DisplayInfo.installOrientation value.
    pub install_orientation: i32,
    /// Nullable physical address of the actual device.
    pub physical_address: Option<i64>,
    /// Display name, deliberately not a member of AOSP DisplayInfo.equals.
    pub name: Option<String>,
    /// Primary device unique ID used by Mapper to distinguish a device swap.
    pub unique_id: Option<String>,
    /// Array copy retaining immutable Mode references, as in original copyFrom.
    pub supported_modes: Vec<Arc<Mode>>,
    /// Separate array copy, as in original copyFrom.
    pub supported_color_modes: Vec<i32>,
    /// Original immutable capability reference.
    pub hdr: Option<Arc<HdrCapabilities>>,
    /// Original immutable product reference.
    pub product_info: Option<Arc<DeviceProductInfo>>,
    /// Original shared user-disabled HDR array.
    pub user_disabled_hdr_types: Arc<Vec<i32>>,
    /// Original nullable thermal policy ID, not an ICU/default-display global.
    pub thermal_brightness_id: Option<Vec<u16>>,
    /// Actual nullable cutout, never synthetic zero insets for an unimplemented producer.
    pub cutout: Option<Cutout>,
    /// Same original shared geometry instance within this process.
    pub rounded_corners: Option<Geometry>,
    /// Same original shared DisplayShape instance within this process.
    pub shape: Option<Geometry>,
    /// Layout's nullable immutable range reference.
    pub layout_limited_refresh_rate: Option<Arc<RefreshRateRange>>,
    /// Original thermal SparseArray contents in ascending thermal-status order.
    pub thermal_refresh_rates: ThermalRefreshRates,
}
impl Default for DisplayInfo {
    fn default() -> Self {
        Self { app_width: 0, app_height: 0, logical_density_dpi: 0, physical_xdpi: 0.0,
            physical_ydpi: 0.0, flags: 0, kind: 0, owner_uid: 0, owner_package: None,
            state: 0, layer_stack: 0, display_id: 0, display_group_id: 0,
            logical_width: 0,
            logical_height: 0,
            smallest_nominal_app_width: 0,
            smallest_nominal_app_height: 0,
            largest_nominal_app_width: 0,
            largest_nominal_app_height: 0,
            rotation: 0,
            mode_id: 0,
            render_frame_rate: 0.0,
            default_mode_id: 0,
            color_mode: 0,
            minimal_post_processing_supported: false,
            app_vsync_offset: 0,
            presentation_deadline: 0,
            committed_state: 0,
            remove_mode: 0,
            refresh_rate_override: 0.0,
            brightness_minimum: 0.0,
            brightness_maximum: 0.0,
            brightness_default: 0.0,
            hdr_sdr_ratio: f32::NAN,
            install_orientation: 0,
            physical_address: None, name: None, unique_id: None, supported_modes: Vec::new(),
            supported_color_modes: vec![0], hdr: None, product_info: None,
            user_disabled_hdr_types: Arc::new(Vec::new()), thermal_brightness_id: None,
            cutout: None, rounded_corners: None, shape: None, layout_limited_refresh_rate: None,
            thermal_refresh_rates: Arc::new(BTreeMap::new()),
        }
    }
}

impl DisplayInfo {
    /// Original getRefreshRate order, including no-mode zero and the missing-mode exception.
    pub fn refresh_rate(&self) -> binder::Result<f32> {
        if self.refresh_rate_override > 0.0 { return Ok(self.refresh_rate_override); }
        if self.supported_modes.is_empty() { return Ok(0.0); }
        Ok(self.mode()?.refresh_rate())
    }
    /// Original getMode/findMode, including failure for an empty array or absent mode ID.
    pub fn mode(&self) -> binder::Result<Arc<Mode>> {
        self.find_mode(self.mode_id)
    }
    /// Original getDefaultMode uses the same findMode and its original failure,
    /// not the active mode, array's first entry or an SF physical config ID.
    pub fn default_mode(&self) -> binder::Result<Arc<Mode>> {
        self.find_mode(self.default_mode_id)
    }
    fn find_mode(&self, id: i32) -> binder::Result<Arc<Mode>> {
        self.supported_modes.iter().find(|mode| mode.id() == id)
            .cloned().ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE, Some(&format!(
                    "Unable to locate mode id={},supportedModes=[{}]", id,
                    self.supported_modes.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")))))
    }
    /// Original DisplayInfo.hasAccess delegates to Display, including its shared Global query.
    pub fn has_access(&self, uid: i32) -> Result<bool, native_display_client::AccessError> {
        native_display_client::has_access(uid, self.flags, self.owner_uid, self.display_id)
    }
    /// Writes the Native query/cache value, without an enclosing nullable marker.
    /// This is not the full Java DisplayInfo Parcelable encoding.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        parcel.write(&self.app_width)?;
        parcel.write(&self.app_height)?;
        parcel.write(&self.logical_density_dpi)?;
        parcel.write(&self.physical_xdpi)?;
        parcel.write(&self.physical_ydpi)?;
        parcel.write(&self.flags)?;
        parcel.write(&self.kind)?;
        parcel.write(&self.owner_uid)?;
        parcel.write(&self.owner_package)?;
        parcel.write(&self.state)?;
        parcel.write(&self.layer_stack)?;
        parcel.write(&self.display_id)?;
        parcel.write(&self.display_group_id)?;
        parcel.write(&self.logical_width)?;
        parcel.write(&self.logical_height)?;
        parcel.write(&self.smallest_nominal_app_width)?;
        parcel.write(&self.smallest_nominal_app_height)?;
        parcel.write(&self.largest_nominal_app_width)?;
        parcel.write(&self.largest_nominal_app_height)?;
        parcel.write(&self.rotation)?;
        parcel.write(&self.mode_id)?;
        parcel.write(&self.render_frame_rate)?;
        parcel.write(&self.default_mode_id)?;
        parcel.write(&self.color_mode)?;
        parcel.write(&self.minimal_post_processing_supported)?;
        parcel.write(&self.app_vsync_offset)?;
        parcel.write(&self.presentation_deadline)?;
        parcel.write(&self.committed_state)?;
        parcel.write(&self.remove_mode)?;
        parcel.write(&self.refresh_rate_override)?;
        parcel.write(&self.brightness_minimum)?;
        parcel.write(&self.brightness_maximum)?;
        parcel.write(&self.brightness_default)?;
        parcel.write(&self.hdr_sdr_ratio)?;
        parcel.write(&self.install_orientation)?;
        values::write(self, parcel)
    }

    /// Reads the same Native query/cache value, preserving metrics and constructor metadata.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        Ok(Self { app_width: parcel.read()?, app_height: parcel.read()?,
            logical_density_dpi: parcel.read()?, physical_xdpi: parcel.read()?,
            physical_ydpi: parcel.read()?, flags: parcel.read()?, kind: parcel.read()?,
            owner_uid: parcel.read()?, owner_package: parcel.read()?, state: parcel.read()?,
            layer_stack: parcel.read()?, display_id: parcel.read()?, display_group_id: parcel.read()?,
            logical_width: parcel.read()?,
            logical_height: parcel.read()?,
            smallest_nominal_app_width: parcel.read()?,
            smallest_nominal_app_height: parcel.read()?,
            largest_nominal_app_width: parcel.read()?,
            largest_nominal_app_height: parcel.read()?,
            rotation: parcel.read()?,
            mode_id: parcel.read()?,
            render_frame_rate: parcel.read()?,
            default_mode_id: parcel.read()?,
            color_mode: parcel.read()?,
            minimal_post_processing_supported: parcel.read()?,
            app_vsync_offset: parcel.read()?,
            presentation_deadline: parcel.read()?,
            committed_state: parcel.read()?,
            remove_mode: parcel.read()?,
            refresh_rate_override: parcel.read()?,
            brightness_minimum: parcel.read()?,
            brightness_maximum: parcel.read()?,
            brightness_default: parcel.read()?,
            hdr_sdr_ratio: parcel.read()?,
            install_orientation: parcel.read()?,
            ..values::read(parcel)? })
    }

    /// Produces fresh app metrics with DEFAULT_COMPATIBILITY_INFO, preserving nullable config
    /// versus non-null EMPTY config and a present (even empty) appBounds rectangle.
    pub fn app_metrics_with_default_compatibility(
        &self, configuration: Option<&Configuration>,
    ) -> DisplayMetrics {
        self.app_metrics_with_compatibility(configuration, None)
    }

    /// DisplayInfo.getAppMetrics uses the requesting ResourcesImpl's DisplayAdjustments.
    /// None denotes the same resident DEFAULT_COMPATIBILITY_INFO, not a new default snapshot.
    pub fn app_metrics_with_compatibility(&self, configuration: Option<&Configuration>,
        compatibility: Option<&crate::native_default_compatibility_info_client::CompatibilityInfo>,
    ) -> DisplayMetrics {
        self.metrics_with_compatibility(
            self.app_width, self.app_height, configuration, compatibility)
    }

    /// DisplayInfo.getLogicalMetrics with DEFAULT_COMPATIBILITY_INFO and null Configuration.
    /// The original uses logical dimensions, not the app frame or current WindowConfiguration.
    pub fn logical_metrics_with_default_compatibility(&self) -> DisplayMetrics {
        self.metrics_with_compatibility(
            self.logical_width, self.logical_height, None, None)
    }

    /// Original getMaxBoundsMetrics passes null Configuration to prevent appBounds
    /// from replacing these dimensions; default compatibility still applies.
    pub fn max_bounds_metrics_with_default_compatibility(&self, configuration: &Configuration)
        -> DisplayMetrics {
        let bounds = configuration.window.max_bounds;
        self.metrics_with_compatibility(bounds.width(), bounds.height(), None, None)
    }

    /// DisplayInfo.isHdr reads the retained nullable HdrCapabilities types array.
    pub fn is_hdr(&self) -> bool {
        self.hdr.as_ref().map_or(false, |capabilities| !capabilities.types.is_empty())
    }

    /// DisplayInfo.isWideColorGamut scans the retained supported color-mode array.
    pub fn is_wide_color_gamut(&self) -> bool {
        self.supported_color_modes.iter().any(|mode| *mode == 6 || *mode > 7)
    }

    fn metrics_with_compatibility(&self, width: i32, height: i32,
        configuration: Option<&Configuration>,
        compatibility: Option<&crate::native_default_compatibility_info_client::CompatibilityInfo>,
    ) -> DisplayMetrics {
        let bounds = configuration.and_then(|config| config.window.app_bounds.as_ref());
        let width = bounds.map_or(width, |bounds| bounds.width());
        let height = bounds.map_or(height, |bounds| bounds.height());
        let dpi = self.logical_density_dpi;
        let density = dpi as f32 * (1.0_f32 / 160.0_f32);
        let mut metrics = DisplayMetrics {
            width_pixels: width, height_pixels: height, density_dpi: dpi, density,
            scaled_density: density, font_scale_converter: None, xdpi: self.physical_xdpi, ydpi: self.physical_ydpi,
            noncompat: (width, height, dpi, density, density, self.physical_xdpi, self.physical_ydpi),
        };
        let apply_to_size = configuration.is_some() && bounds.is_none();
        if let Some(compatibility) = compatibility {
            compatibility.apply_display_metrics_if_needed(&mut metrics, apply_to_size);
        } else {
            crate::native_default_compatibility_info_client::apply_display_metrics_if_needed(
                &mut metrics, apply_to_size);
        }
        metrics
    }
}

/// Borrowed C fields; no Rust String/Option layout crosses between shared owners.
#[repr(C)]
pub struct DisplayInfoWire {
    app_width: i32, app_height: i32, density: i32, xdpi: f32, ydpi: f32,
    flags: i32, kind: i32, owner_uid: i32,
    owner_present: bool, owner: *const u8, owner_len: usize,
    state: i32,
    layer_stack: i32, display_id: i32, display_group_id: i32,
    logical_width: i32,
    logical_height: i32,
    smallest_nominal_app_width: i32,
    smallest_nominal_app_height: i32,
    largest_nominal_app_width: i32,
    largest_nominal_app_height: i32,
    rotation: i32,
    mode_id: i32,
    render_frame_rate: f32,
    default_mode_id: i32,
    color_mode: i32,
    minimal_post_processing_supported: bool,
    app_vsync_offset: i64,
    presentation_deadline: i64,
    committed_state: i32,
    remove_mode: i32,
    refresh_rate_override: f32,
    brightness_minimum: f32,
    brightness_maximum: f32,
    brightness_default: f32,
    hdr_sdr_ratio: f32,
    install_orientation: i32,
    metadata: MetadataWire,
}
/// Keeps all C-only borrowed metadata storage and the source alive during the callback.
pub struct DisplayInfoBorrow<'a> {
    /// C ABI fields; consumers must not retain their pointers.
    pub wire: DisplayInfoWire,
    _metadata: MetadataBorrow<'a>,
}
impl DisplayInfoWire {
    /// Borrows the original query result for a synchronous consumer callback.
    pub fn borrow(info: &DisplayInfo) -> DisplayInfoBorrow<'_> {
        let metadata = MetadataBorrow::new(info);
        let package = info.owner_package.as_deref();
        let wire = Self { app_width: info.app_width, app_height: info.app_height,
            density: info.logical_density_dpi, xdpi: info.physical_xdpi, ydpi: info.physical_ydpi,
            flags: info.flags, kind: info.kind, owner_uid: info.owner_uid,
            owner_present: package.is_some(), owner: package.map_or(std::ptr::null(), str::as_ptr),
            owner_len: package.map_or(0, str::len), state: info.state, layer_stack: info.layer_stack,
            display_id: info.display_id, display_group_id: info.display_group_id,
            logical_width: info.logical_width,
            logical_height: info.logical_height,
            smallest_nominal_app_width: info.smallest_nominal_app_width,
            smallest_nominal_app_height: info.smallest_nominal_app_height,
            largest_nominal_app_width: info.largest_nominal_app_width,
            largest_nominal_app_height: info.largest_nominal_app_height,
            rotation: info.rotation,
            mode_id: info.mode_id,
            render_frame_rate: info.render_frame_rate,
            default_mode_id: info.default_mode_id,
            color_mode: info.color_mode,
            minimal_post_processing_supported: info.minimal_post_processing_supported,
            app_vsync_offset: info.app_vsync_offset,
            presentation_deadline: info.presentation_deadline,
            committed_state: info.committed_state,
            remove_mode: info.remove_mode,
            refresh_rate_override: info.refresh_rate_override,
            brightness_minimum: info.brightness_minimum,
            brightness_maximum: info.brightness_maximum,
            brightness_default: info.brightness_default,
            hdr_sdr_ratio: info.hdr_sdr_ratio,
            install_orientation: info.install_orientation,
            metadata: metadata.wire(),
        };
        DisplayInfoBorrow { wire, _metadata: metadata }
    }
    /// # Safety
    /// The source and its DisplayInfoBorrow scratch storage must remain live for this
    /// synchronous copy. Neither the wire nor any borrowed slice may outlive that callback.
    pub unsafe fn copy_value(&self) -> DisplayInfo {
        let owner_package = if self.owner_present {
            let bytes = if self.owner_len == 0 { &[] }
                else { std::slice::from_raw_parts(self.owner, self.owner_len) };
            Some(std::str::from_utf8(bytes).expect("owner package Rust string").to_owned())
        } else { None };
        DisplayInfo { app_width: self.app_width, app_height: self.app_height,
            logical_density_dpi: self.density, physical_xdpi: self.xdpi, physical_ydpi: self.ydpi,
            flags: self.flags, kind: self.kind, owner_uid: self.owner_uid, owner_package,
            state: self.state, layer_stack: self.layer_stack, display_id: self.display_id,
            display_group_id: self.display_group_id,
            logical_width: self.logical_width,
            logical_height: self.logical_height,
            smallest_nominal_app_width: self.smallest_nominal_app_width,
            smallest_nominal_app_height: self.smallest_nominal_app_height,
            largest_nominal_app_width: self.largest_nominal_app_width,
            largest_nominal_app_height: self.largest_nominal_app_height,
            rotation: self.rotation,
            mode_id: self.mode_id,
            render_frame_rate: self.render_frame_rate,
            default_mode_id: self.default_mode_id,
            color_mode: self.color_mode,
            minimal_post_processing_supported: self.minimal_post_processing_supported,
            app_vsync_offset: self.app_vsync_offset,
            presentation_deadline: self.presentation_deadline,
            committed_state: self.committed_state,
            remove_mode: self.remove_mode,
            refresh_rate_override: self.refresh_rate_override,
            brightness_minimum: self.brightness_minimum,
            brightness_maximum: self.brightness_maximum,
            brightness_default: self.brightness_default,
            hdr_sdr_ratio: self.hdr_sdr_ratio,
            install_orientation: self.install_orientation,
            ..self.metadata.copy_value() }
    }
}

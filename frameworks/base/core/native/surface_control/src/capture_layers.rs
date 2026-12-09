// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ScreenCapture.captureLayersExcluding over the retained libgui layers.
use super::{CallbackFailure, NamedColorSpace, Rect, SurfaceControl, Transaction};
use crate::native_hardware_buffer::HardwareBuffer;
use std::{ffi::c_void, ptr};

extern "C" {
    // ABI-INTEROP: nativeCaptureLayers
    fn native_surface_control_capture_layers(control: *mut c_void, crop: *const i32, scale: f32,
        format: i32, excluded: *const *mut c_void, excluded_count: usize, transition_capture: bool,
        seamless_transition: bool, buffer: *mut *mut c_void, dataspace: *mut i32,
        secure: *mut bool, hdr: *mut bool) -> i32;
    // ABI-INTEROP: nativeSetBuffer, nativeSetDataSpace, nativeSetDimmingEnabled
    fn native_surface_control_configure_screenshot_layer(transaction: *mut c_void,
        surface: *mut c_void, buffer: *mut c_void, dataspace: i32, hdr: bool);
    // ABI-INTEROP: nativeSetBuffer
    fn native_surface_control_transaction_set_hardware_buffer(transaction: *mut c_void,
        surface: *mut c_void, buffer: *mut c_void);
    // ABI-INTEROP: nativeSetDataSpace
    fn native_surface_control_transaction_set_dataspace(transaction: *mut c_void,
        surface: *mut c_void, dataspace: i32);
    fn AHardwareBuffer_release(buffer: *mut c_void);
    // ABI-INTEROP: AHardwareBuffer_describe, AHardwareBuffer_lock, AHardwareBuffer_unlock
    fn native_surface_control_screenshot_border_luma(buffer: *mut c_void) -> f32;
}

pub struct CapturedLayers {
    pub buffer: HardwareBuffer,
    pub color_space: NamedColorSpace,
    dataspace: i32,
    contained_secure_layers: bool,
    contained_hdr_layers: bool,
}

pub fn capture_layers_excluding(layer: &SurfaceControl, crop: Rect, scale: f32, format: i32,
    excluded: &[&SurfaceControl]) -> Result<Option<CapturedLayers>, CallbackFailure> {
    capture_layers(layer, crop, scale, format, excluded, [false, false])
}

/// Original WindowManager transition snapshot. SurfaceFlinger enforces the
/// actual capture permissions. Protected buffers stay on protected surfaces.
pub fn capture_transition_snapshot(layer: &SurfaceControl, crop: Rect, seamless_hint: bool)
    -> Result<Option<CapturedLayers>, CallbackFailure> {
    capture_layers(layer, crop, 1.0, 1 /* RGBA_8888 */, &[], [true, seamless_hint])
}

impl CapturedLayers {
    pub fn contains_secure_layers(&self) -> bool { self.contained_secure_layers }

    pub(in crate::native_surface_control_client) fn border_luma(&self) -> Result<f32, CallbackFailure> {
        unsafe { self.buffer.with_ahardware_buffer(|buffer|
            native_surface_control_screenshot_border_luma(buffer)) }
    }

    /// Original TransitionAnimation.configureScreenshotLayer buffer/data-space
    /// operations. The Transaction retains the actual buffer beyond this call.
    pub fn configure_screenshot_layer(&self, transaction: &mut Transaction, layer: &SurfaceControl)
        -> Result<(), CallbackFailure> {
        let native = layer.checked_native_lease()?;
        unsafe {
            self.buffer.with_ahardware_buffer(|buffer| {
                native_surface_control_configure_screenshot_layer(transaction.0,
                    native.borrowed_native_handle(), buffer, self.dataspace, self.contained_hdr_layers);
            })
        }
    }
}

impl Transaction {
    /// The transaction retains the GraphicBuffer until it is applied or discarded.
    pub fn set_hardware_buffer(&mut self, surface: &SurfaceControl, buffer: &HardwareBuffer)
        -> Result<(), CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe {
            buffer.with_ahardware_buffer(|buffer| {
                native_surface_control_transaction_set_hardware_buffer(self.0,
                    native.borrowed_native_handle(), buffer);
            })
        }
    }

    /// Sets the libgui dataspace for the same SurfaceControl.
    pub fn set_dataspace(&mut self, surface: &SurfaceControl, dataspace: i32)
        -> Result<(), CallbackFailure> {
        let native = surface.checked_native_lease()?;
        unsafe { native_surface_control_transaction_set_dataspace(self.0,
            native.borrowed_native_handle(), dataspace); }
        Ok(())
    }
}

fn capture_layers(layer: &SurfaceControl, crop: Rect, scale: f32, format: i32,
    excluded: &[&SurfaceControl], [transition_capture, seamless_hint]: [bool; 2])
    -> Result<Option<CapturedLayers>, CallbackFailure> {
    let Some(layer) = layer.native_lease() else { return Ok(None); };
    let leases: Vec<_> = excluded.iter().filter_map(|layer| layer.native_lease()).collect();
    let handles: Vec<_> = leases.iter().map(|lease| lease.borrowed_native_handle()).collect();
    let crop = [crop.left, crop.top, crop.right, crop.bottom];
    let mut buffer = ptr::null_mut();
    let mut dataspace = 0;
    let mut secure = false;
    let mut hdr = false;
    let status = unsafe {
        native_surface_control_capture_layers(layer.borrowed_native_handle(), crop.as_ptr(), scale,
            format, handles.as_ptr(), handles.len(), transition_capture, seamless_hint, &mut buffer, &mut dataspace,
            &mut secure, &mut hdr)
    };
    if status != 0 {
        crate::native_log_output::warning(crate::native_log_output::SYSTEM, "ScreenCapture",
            &format!("Layer capture failed: {status}"));
        return Ok(None);
    }
    let wrapped = unsafe {
        let result = HardwareBuffer::from_ahardware_buffer(buffer);
        AHardwareBuffer_release(buffer);
        result
    };
    let color_space = NamedColorSpace::from_dataspace(dataspace)
        .map_err(|error| error.into_callback_failure())?;
    let (color_space, dataspace) = match color_space {
        Some(color_space) => (color_space, dataspace),
        None => (NamedColorSpace::from_ordinal(0).map_err(|error| error.into_callback_failure())?,
            0x0881_0000 /* SRGB */),
    };
    Ok(Some(CapturedLayers { buffer: wrapped?, color_space, dataspace,
        contained_secure_layers: secure, contained_hdr_layers: hdr }))
}

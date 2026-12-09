// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;
use binder::{binder_impl::BorrowedParcel, StatusCode};
pub use native_context_abi::StatusRef;
pub const DESCRIPTOR: &str = "android.hardware.lights.ILightsManager";
/// Synchronously borrowed original Light parcel fields; null name differs from empty.
#[repr(C)]
pub struct LightView {
    pub present: bool, pub id: i32, pub name: *const u16, pub name_len: usize,
    pub ordinal: i32, pub kind: i32, pub capabilities: i32,
}
pub type LightsResult = unsafe extern "C" fn(*mut c_void, StatusRef, bool, *const LightView, usize);
#[repr(C)]
pub struct LocalLights {
    pub get_lights: unsafe extern "C" fn(*mut c_void, LightsResult, *mut c_void),
}
/// Original immutable Light value, not a cached HAL snapshot or service authority.
#[derive(Clone)]
pub struct Light {
    pub id: i32, pub name: Option<Vec<u16>>, pub ordinal: i32, pub kind: i32, pub capabilities: i32,
}
impl Light {
    /// Original Light.writeToParcel body, after the typed-object presence integer.
    /// The Input consumer uses this shared client value; the Lights owner DSO also compiles it.
    #[allow(dead_code)]
    pub fn write_contents(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        parcel.write(&self.id)?;
        let name = self.name.as_ref().map(|units| String::from_utf16(units))
            .transpose().map_err(|_| StatusCode::BAD_VALUE)?;
        parcel.write(&name)?;
        parcel.write(&self.ordinal)?;
        parcel.write(&self.kind)?;
        parcel.write(&self.capabilities)
    }

    /// Original Light.CREATOR body, after the typed-object presence integer.
    /// The Input consumer uses this shared client value; the Lights owner DSO also compiles it.
    #[allow(dead_code)]
    pub fn read_contents(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        let id = parcel.read()?;
        let name: Option<String> = parcel.read()?;
        let ordinal = parcel.read()?;
        let kind = parcel.read()?;
        let capabilities = parcel.read()?;
        Ok(Self { id, name: name.map(|value| value.to_utf16_vec()),
            ordinal, kind, capabilities })
    }
    /// Copies non-null InputReader Light views into the same shared Framework value. The
    /// callback's borrowed names are not retained across the C ABI return.
    /// # Safety
    /// `values` points to `length` live views for the duration of this synchronous call.
    /// The Input consumer uses this shared client value; the Lights owner DSO also compiles it.
    #[allow(dead_code)]
    pub unsafe fn copy_present_views(values: *const LightView, length: usize) -> Vec<Self> {
        if length == 0 { return Vec::new(); }
        std::slice::from_raw_parts(values, length).iter().map(|value| {
            assert!(value.present, "InputReader.getLights never returns a null Light");
            Self { id: value.id,
                name: (!value.name.is_null()).then(||
                    std::slice::from_raw_parts(value.name, value.name_len).to_vec()),
                ordinal: value.ordinal, kind: value.kind, capabilities: value.capabilities }
        }).collect()
    }
    pub fn view(value: Option<&Self>) -> LightView {
        match value {
            Some(light) => LightView { present: true, id: light.id,
                name: light.name.as_ref().map_or(std::ptr::null(), |name| name.as_ptr()),
                name_len: light.name.as_ref().map_or(0, Vec::len), ordinal: light.ordinal,
                kind: light.kind, capabilities: light.capabilities },
            None => LightView { present: false, id: 0, name: std::ptr::null(), name_len: 0,
                ordinal: 0, kind: 0, capabilities: 0 },
        }
    }
}
pub type Lights = Option<Vec<Option<Light>>>;
/// Copy a synchronous result while its original producer still owns all borrowed data.
///
/// # Safety
/// When `present` is true, `values` must point to `length` live `LightView` entries for this
/// synchronous call; each non-null name pointer must likewise contain `name_len` UTF-16 units.
pub unsafe fn copy_lights(present: bool, values: *const LightView, length: usize) -> Lights {
    present.then(|| if length == 0 { Vec::new() } else {
        std::slice::from_raw_parts(values, length).iter().map(|value| {
        value.present.then(|| Light { id: value.id,
            name: (!value.name.is_null()).then(|| std::slice::from_raw_parts(value.name, value.name_len).to_vec()),
            ordinal: value.ordinal, kind: value.kind, capabilities: value.capabilities })
        }).collect()
    })
}

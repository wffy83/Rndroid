// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/ColorSpace.java
// Copyright (C) 2016 The Android Open Source Project

//! ColorSpace.java's shared named construction and the selected sRGB/Lab connectors.
//! Other arbitrary RGB/Connector paths are not claimed by these selected consumers.

#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[cfg(not(native_framework_libcore))]
extern crate self as native_color_space;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub mod error;
mod color;
pub use color::{components_for_long, components_to_extended_srgb, packed_color_to_extended_srgb, parse_color};
#[cfg(not(native_framework_libcore))]
pub use color::color_to_hsv;
use error::{ErrorWire, Kind};
use once_cell::sync::OnceCell;
use std::ffi::c_void;

extern "C" {
    fn native_color_space_rgb_create(parameters: *const f32, transform: *const f32) -> *mut c_void;
    fn native_color_space_rgb_destroy(value: *mut c_void);
    fn native_stack_trace_capture() -> *mut c_void;
}

struct NativeRgb(*mut c_void);
// SkColorSpace is immutable and refcounted; this owner holds the creation reference.
unsafe impl Send for NativeRgb {}
unsafe impl Sync for NativeRgb {}
impl Drop for NativeRgb {
    fn drop(&mut self) {
        unsafe { native_color_space_rgb_destroy(self.0) }
    }
}

struct NamedValue {
    _id: i32,
    _rgb: Option<NativeRgb>,
}
/// Same original GraphicsJNI header ColorSpace: a process-palette object or
/// its distinct unmatched Rgb("Unknown",transform,parameters) allocation.
pub struct HeaderColor {
    named: Option<&'static NamedValue>, custom: Option<NativeRgb>,
    // The original unmatched Rgb constructor's fields, retained on that SAME
    // object so a Color conversion does not reconstruct a different profile.
    profile: Option<RgbProfile>,
}
struct RgbProfile { transform: [f32; 9], white: [f32; 2], transfer: [f64; 7] }
impl HeaderColor {
    /// Same original Rgb.getNativeInstance. XYZ/LAB must fail, not fall back
    /// to sRGB or a null SkColorSpace. Caller keeps this object through use.
    pub fn native_instance(&self) -> Result<*mut c_void, native_handler_runtime::CallbackFailure> {
        self.custom.as_ref().or_else(|| self.named.and_then(|named| named._rgb.as_ref()))
            .map(|value| value.0).ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
                &"colorSpace must be an RGB color space".to_utf16_vec())))
    }
    /// Original ColorSpace.getId for the header's same object.
    pub fn id(&self) -> i32 { self.named.map_or(-1, |value| value._id) }
    /// Original ColorSpace.toString used by Wallpaper's unsupported-color warning.
    pub fn text(&self) -> String {
        let names = ["sRGB IEC61966-2.1", "sRGB IEC61966-2.1 (Linear)", "scRGB-nl IEC 61966-2-2:2003",
            "scRGB IEC 61966-2-2:2003", "Rec. ITU-R BT.709-5", "Rec. ITU-R BT.2020-1",
            "SMPTE RP 431-2-2007 DCI (P3)", "Display P3", "NTSC (1953)", "SMPTE-C RGB",
            "Adobe RGB (1998)", "ROMM RGB ISO 22028-2:2013", "SMPTE ST 2065-1:2012 ACES",
            "Academy S-2014-004 ACEScg", "Generic XYZ", "Generic L*a*b*", "Hybrid Log Gamma encoding",
            "Perceptual Quantizer encoding"];
        let _custom = &self.custom;
        let name = self.named.map_or("Unknown", |value| names[value._id as usize]);
        format!("{name} (id={}, model=RGB)", self.id())
    }
}

/// Original ColorSpace.get(int), distinct from Named.values()[ordinal]. Invalid
/// packed Color IDs are IllegalArgumentException, not array-ordinal errors.
pub fn color_space_for_id(id: i32) -> Result<HeaderColor, native_handler_runtime::CallbackFailure> {
    if !(0..18).contains(&id) {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Invalid ID, must be in the range [0..18)".to_utf16_vec())));
    }
    let values = NAMED.get_or_try_init(construct).map_err(|wire| unsafe {
        wire.into_result().expect_err("original palette construction failure").into_callback_failure()
    })?;
    Ok(HeaderColor { named: Some(&values[id as usize]), custom: None, profile: None })
}

/// Original GraphicsJNI common cases followed by ColorSpace.match's sequential
/// adapt/compare and distinct Unknown Rgb construction. Reuses this same named
/// palette and native RGB factory; no decoder-owned palette/cache is created.
pub fn header_color(kind:i32, matrix:[f32;9], parameters:[f64;7])
    -> Result<Option<HeaderColor>, error::Error> {
    if kind == -2 { return Ok(None); }
    if kind == -1 { validate_header_transfer(parameters)?; }
    let values = NAMED.get_or_try_init(construct)
        .map_err(|wire| unsafe { wire.into_result().expect_err("ColorSpace construction failure") })?;
    if kind >= 0 {
        return Ok(Some(HeaderColor { named: Some(&values[kind as usize]), custom: None, profile: None }));
    }
    for value in values {
        let Some((primaries, white, transfer)) = definition(value._id) else { continue; };
        // match() uses the explicit D50 XYZ triple, unlike nativeCreate's xy
        // adaptation. Its temporary Rgb uses the converted xy white point.
        let transform = adapt_xyz(white,xyz_matrix(primaries,white),D50_XYZ);
        // ColorSpace.adapt returns the same object only when its white point
        // already equals D50; otherwise its actual temporary Rgb allocates.
        let adapted = if white.iter().zip(D50_XYZ).all(|(a,b)| (a-b).abs() <= 1e-3) { None } else {
            let sum=D50_XYZ.iter().sum::<f32>();
            let native_transform=adapt_d50([D50_XYZ[0]/sum,D50_XYZ[1]/sum],transform);
            let pointer = unsafe { native_color_space_rgb_create(
                transfer.map(|v|v as f32).as_ptr(), native_transform.as_ptr()) };
            if pointer.is_null() {
                return Err(unsafe { failure(Kind::NativeAllocation,"nativePtr is null")
                    .into_result().expect_err("null native allocation") });
            }
            Some(NativeRgb(pointer))
        };
        let same_matrix = matrix.iter().zip(transform).all(|(a,b)| {
            (a.to_bits()==b.to_bits() || (a.is_nan()&&b.is_nan()))
                || (a-b).abs().partial_cmp(&1e-3) != Some(std::cmp::Ordering::Greater)
        });
        let same_transfer = parameters.iter().zip(transfer).enumerate()
            .all(|(i,(a,b))| (a-b).abs() < if i==3 {2e-3} else {1e-3});
        drop(adapted);
        if same_matrix && same_transfer {
            return Ok(Some(HeaderColor { named: Some(value), custom: None, profile: None }));
        }
    }
    // Rgb("Unknown",toXYZ,parameters) computes primaries and white point, then
    // recomputes its matrix except for the original isGray diagonal case.
    let white_xyz=std::array::from_fn::<_,3,_>(|row|matrix[row]+matrix[3+row]+matrix[6+row]);
    let sum=white_xyz.iter().sum::<f32>();
    let white=[white_xyz[0]/sum,white_xyz[1]/sum];
    let gray=[1,2,3,5,6,7].iter().all(|index|matrix[*index]==0.0);
    let transform=if gray { matrix } else {
        let mut primaries=[0.0;6];
        for column in 0..3 {
            let offset=column*3;
            let sum=matrix[offset]+matrix[offset+1]+matrix[offset+2];
            primaries[column*2]=matrix[offset]/sum;
            primaries[column*2+1]=matrix[offset+1]/sum;
        }
        xyz_matrix(primaries,white)
    };
    let profile = RgbProfile { transform, white, transfer: parameters };
    let transform=adapt_d50(white,transform);
    let pointer = unsafe { native_color_space_rgb_create(
        parameters.map(|v|v as f32).as_ptr(), transform.as_ptr()) };
    if pointer.is_null() {
        return Err(unsafe { failure(Kind::NativeAllocation,"nativePtr is null")
            .into_result().expect_err("null native allocation") });
    }
    Ok(Some(HeaderColor { named: None, custom: Some(NativeRgb(pointer)), profile: Some(profile) }))
}

fn validate_header_transfer(parameters:[f64;7])->Result<(),error::Error> {
    let [a,b,c,d,e,f,g]=parameters;
    let message=if [a,b,c,d,e,f,g].iter().any(|value|value.is_nan()) {
        Some("Parameters cannot be NaN".to_owned())
    } else if g == -2.0 || g == -3.0 { None }
    else if !(0.0..=1.0+f64::from(f32::EPSILON)).contains(&d) {
        Some(format!("Parameter d must be in the range [0..1], was {}",
            native_float_client::to_string_double(d)))
    } else if d==0.0 && (a==0.0 || g==0.0) {
        Some("Parameter a or g is zero, the transfer function is constant".to_owned())
    } else if d>=1.0 && c==0.0 {
        Some("Parameter c is zero, the transfer function is constant".to_owned())
    } else if (a==0.0 || g==0.0) && c==0.0 {
        Some("Parameter a or g is zero, and c is zero, the transfer function is constant".to_owned())
    } else if c<0.0 { Some("The transfer function must be increasing".to_owned()) }
    else if a<0.0 || g<0.0 { Some("The transfer function must be positive or increasing".to_owned()) }
    else { None };
    if let Some(message)=message {
        Err(unsafe { failure(Kind::InvalidTransfer,&message).into_result().expect_err("invalid original transfer parameters") })
    } else { Ok(()) }
}

// Keep the one shared Android palette, not Java's erroneous-class initialization state.
// Failed construction releases partial native allocations and does not publish a palette.
static NAMED: OnceCell<Vec<NamedValue>> = OnceCell::new();
const D50_XYZ: [f32; 3] = [0.964212, 1.0, 0.825188];
const SRGB: [f32; 6] = [0.640, 0.330, 0.300, 0.600, 0.150, 0.060];
const BT2020: [f32; 6] = [0.708, 0.292, 0.170, 0.797, 0.131, 0.046];
const P3: [f32; 6] = [0.680, 0.320, 0.265, 0.690, 0.150, 0.060];
const D65: [f32; 2] = [0.31271, 0.32902];
const D50: [f32; 2] = [0.34567, 0.35850];
const D60: [f32; 2] = [0.32168, 0.33767];
const BRADFORD: [f32; 9] = [
    0.8951, -0.7502, 0.0389, 0.2664, 1.7135, -0.0685, -0.1614, 0.0367, 1.0296,
];
// Java computes transfer constants as doubles, then casts at nativeCreate.
const SRGB_TRANSFER: [f64; 7] = [
    1.0 / 1.055,
    0.055 / 1.055,
    1.0 / 12.92,
    0.04045,
    0.0,
    0.0,
    2.4,
];
const BT709_TRANSFER: [f64; 7] = [
    1.0 / 1.099,
    0.099 / 1.099,
    1.0 / 4.5,
    0.081,
    0.0,
    0.0,
    1.0 / 0.45,
];
const fn gamma(g: f64) -> [f64; 7] {
    [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, g]
}

fn definition(id: i32) -> Option<([f32; 6], [f32; 2], [f64; 7])> {
    Some(match id {
        0 | 2 => (SRGB, D65, SRGB_TRANSFER),
        1 | 3 => (SRGB, D65, gamma(1.0)),
        4 => (SRGB, D65, BT709_TRANSFER),
        5 => (
            BT2020,
            D65,
            [
                1.0 / 1.0993,
                0.0993 / 1.0993,
                1.0 / 4.5,
                0.08145,
                0.0,
                0.0,
                1.0 / 0.45,
            ],
        ),
        6 => (P3, [0.314, 0.351], gamma(2.6)),
        7 => (P3, D65, SRGB_TRANSFER),
        8 => (
            [0.67, 0.33, 0.21, 0.71, 0.14, 0.08],
            [0.31006, 0.31616],
            BT709_TRANSFER,
        ),
        9 => (
            [0.630, 0.340, 0.310, 0.595, 0.155, 0.070],
            D65,
            BT709_TRANSFER,
        ),
        10 => ([0.64, 0.33, 0.21, 0.71, 0.15, 0.06], D65, gamma(2.2)),
        11 => (
            [0.7347, 0.2653, 0.1596, 0.8404, 0.0366, 0.0001],
            D50,
            [1.0, 0.0, 1.0 / 16.0, 0.031248, 0.0, 0.0, 1.8],
        ),
        12 => (
            [0.73470, 0.26530, 0.0, 1.0, 0.00010, -0.0770],
            D60,
            gamma(1.0),
        ),
        13 => ([0.713, 0.293, 0.165, 0.830, 0.128, 0.044], D60, gamma(1.0)),
        14 | 15 => return None, // XYZ and Lab have no Rgb native allocation.
        16 => (
            BT2020,
            D65,
            [
                2.0,
                2.0,
                1.0 / 0.17883277,
                0.28466892,
                0.55991073,
                -0.685490157,
                -3.0,
            ],
        ),
        17 => (
            BT2020,
            D65,
            [
                -1.555223,
                1.860454,
                32.0 / 2523.0,
                2413.0 / 128.0,
                -2392.0 / 128.0,
                8192.0 / 1305.0,
                -2.0,
            ],
        ),
        _ => unreachable!("internal named ordinal"),
    })
}

fn xyz_matrix(p: [f32; 6], w: [f32; 2]) -> [f32; 9] {
    let [rx, ry, gx, gy, bx, by] = p;
    let [wx, wy] = w;
    let r = (1.0 - rx) / ry;
    let g = (1.0 - gx) / gy;
    let b = (1.0 - bx) / by;
    let white = (1.0 - wx) / wy;
    let rr = rx / ry;
    let gg = gx / gy;
    let bb = bx / by;
    let ww = wx / wy;
    let blue = ((white - r) * (gg - rr) - (ww - rr) * (g - r))
        / ((b - r) * (gg - rr) - (bb - rr) * (g - r));
    let green = (ww - rr - blue * (bb - rr)) / (gg - rr);
    let red = 1.0 - green - blue;
    let rs = red / ry;
    let gs = green / gy;
    let bs = blue / by;
    [
        rs * rx,
        red,
        rs * (1.0 - rx - ry),
        gs * gx,
        green,
        gs * (1.0 - gx - gy),
        bs * bx,
        blue,
        bs * (1.0 - bx - by),
    ]
}

fn inverse(m: [f32; 9]) -> [f32; 9] {
    let [a, d, g, b, e, h, c, f, i] = m;
    let aa = e * i - f * h;
    let bb = f * g - d * i;
    let cc = d * h - e * g;
    let det = a * aa + b * bb + c * cc;
    [
        aa / det,
        bb / det,
        cc / det,
        (c * h - b * i) / det,
        (a * i - c * g) / det,
        (b * g - a * h) / det,
        (b * f - c * e) / det,
        (c * d - a * f) / det,
        (a * e - b * d) / det,
    ]
}

fn multiply(lhs: [f32; 9], rhs: [f32; 9]) -> [f32; 9] {
    let mut out = [0.0; 9];
    for column in 0..3 {
        for row in 0..3 {
            out[column * 3 + row] = lhs[row] * rhs[column * 3]
                + lhs[3 + row] * rhs[column * 3 + 1]
                + lhs[6 + row] * rhs[column * 3 + 2];
        }
    }
    out
}

fn white_lms([x, y]: [f32; 2]) -> [f32; 3] {
    let xyz = [x / y, 1.0, (1.0 - x - y) / y];
    std::array::from_fn(|row| {
        BRADFORD[row] * xyz[0] + BRADFORD[3 + row] * xyz[1] + BRADFORD[6 + row] * xyz[2]
    })
}

fn adapt_d50(white: [f32; 2], transform: [f32; 9]) -> [f32; 9] {
    // Only the finite, fixed named white points enter this private function.
    if white.iter().zip(D50).all(|(a, b)| (a - b).abs() <= 1e-3) {
        return transform;
    }
    let desired=[D50[0]/D50[1],1.0,(1.0-D50[0]-D50[1])/D50[1]];
    adapt_xyz(white,transform,desired)
}
fn adapt_xyz(white:[f32;2],transform:[f32;9],desired:[f32;3])->[f32;9] {
    let src=white_lms(white);
    let dst=std::array::from_fn::<_,3,_>(|row|
        BRADFORD[row]*desired[0]+BRADFORD[3+row]*desired[1]+BRADFORD[6+row]*desired[2]);
    let scale: [f32; 3] = std::array::from_fn(|i| dst[i] / src[i]);
    let diagonal = std::array::from_fn(|i| scale[i % 3] * BRADFORD[i]);
    multiply(multiply(inverse(BRADFORD), diagonal), transform)
}

/// The original PERCEPTUAL connector selected by LABPointProvider. Source and
/// destination refer to the same named palette. Its adapted Rgb native allocation
/// has the connector's own lifetime, as in ColorSpace.adapt; no palette is copied.
pub struct LabConnector {
    _source: &'static NamedValue,
    _destination: &'static NamedValue,
    _adapted: NativeRgb,
    transform: [f32; 9],
    inverse_transform: [f32; 9],
    rgb_to_lab: bool,
}
impl LabConnector {
    /// ColorSpace.connect(SRGB, CIE_LAB) or connect(CIE_LAB, SRGB), preserving
    /// named initialization before adaptation and the adaptation allocation failure.
    pub fn new(rgb_to_lab: bool) -> Result<Self, error::Error> {
        let values = NAMED.get_or_try_init(construct)
            .map_err(|wire| unsafe { wire.into_result().expect_err("ColorSpace construction failure") })?;
        let source_xyz = [D65[0] / D65[1], 1.0, (1.0 - D65[0] - D65[1]) / D65[1]];
        let src = vector(BRADFORD, source_xyz);
        // Connector uses the explicit D50 XYZ triple, not the named Rgb native
        // adaptation's separately specified xy white point.
        let dst = vector(BRADFORD, D50_XYZ);
        let scale: [f32; 3] = std::array::from_fn(|i| dst[i] / src[i]);
        let diagonal = std::array::from_fn(|i| scale[i % 3] * BRADFORD[i]);
        let transform = multiply(multiply(inverse(BRADFORD), diagonal), xyz_matrix(SRGB, D65));
        let parameters = SRGB_TRANSFER.map(|v| v as f32);
        // Rgb(adapted) computes its xy white point from the supplied XYZ triple,
        // then its native allocation uses that actual transform/white point.
        let sum = D50_XYZ[0] + D50_XYZ[1] + D50_XYZ[2];
        let white = [D50_XYZ[0] / sum, D50_XYZ[1] / sum];
        let native_transform = adapt_d50(white, transform);
        let ptr = unsafe { native_color_space_rgb_create(parameters.as_ptr(), native_transform.as_ptr()) };
        if ptr.is_null() {
            return Err(unsafe { failure(Kind::NativeAllocation, "nativePtr is null")
                .into_result().expect_err("null native allocation") });
        }
        let (source, destination) = if rgb_to_lab { (&values[0], &values[15]) }
            else { (&values[15], &values[0]) };
        Ok(Self { _source: source, _destination: destination, _adapted: NativeRgb(ptr),
            transform, inverse_transform: inverse(transform), rgb_to_lab })
    }
    /// Original connector transform; the PERCEPTUAL extra XYZ scale is null.
    /// Lab and Rgb clamp at their respective original positions, including NaN.
    pub fn transform(&self, values: [f32; 3]) -> [f32; 3] {
        if self.rgb_to_lab {
            let linear = values.map(|v| {
                let v = clamp64(f64::from(v), 0.0, 1.0);
                (if v >= SRGB_TRANSFER[3] {
                    (SRGB_TRANSFER[0] * v + SRGB_TRANSFER[1]).powf(SRGB_TRANSFER[6])
                } else { SRGB_TRANSFER[2] * v }) as f32
            });
            let xyz = vector(self.transform, linear);
            let f: [f32; 3] = std::array::from_fn(|i| {
                let v = xyz[i] / D50_XYZ[i];
                if v > 216.0_f32 / 24389.0 { f64::from(v).powf(1.0 / 3.0) as f32 }
                else { (841.0_f32 / 108.0) * v + 4.0_f32 / 29.0 }
            });
            [clamp32(116.0 * f[1] - 16.0, 0.0, 100.0),
                clamp32(500.0 * (f[0] - f[1]), -128.0, 128.0),
                clamp32(200.0 * (f[1] - f[2]), -128.0, 128.0)]
        } else {
            let l = clamp32(values[0], 0.0, 100.0);
            let a = clamp32(values[1], -128.0, 128.0);
            let b = clamp32(values[2], -128.0, 128.0);
            let fy = (l + 16.0) / 116.0;
            let f = [fy + a * 0.002, fy, fy - b * 0.005];
            let xyz = std::array::from_fn(|i| {
                let v = f[i];
                (if v > 6.0_f32 / 29.0 { v * v * v }
                    else { (1.0_f32 / (841.0_f32 / 108.0)) * (v - 4.0_f32 / 29.0) }) * D50_XYZ[i]
            });
            vector(self.inverse_transform, xyz).map(|v| {
                let v = f64::from(v);
                clamp64(if v >= SRGB_TRANSFER[3] * SRGB_TRANSFER[2] {
                    (v.powf(1.0 / SRGB_TRANSFER[6]) - SRGB_TRANSFER[1]) / SRGB_TRANSFER[0]
                } else { v / SRGB_TRANSFER[2] }, 0.0, 1.0) as f32
            })
        }
    }
}
fn vector(matrix: [f32; 9], value: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|row| matrix[row] * value[0]
        + matrix[3 + row] * value[1] + matrix[6 + row] * value[2])
}
fn clamp32(value: f32, min: f32, max: f32) -> f32 {
    if value < min { min } else if value > max { max } else { value }
}
fn clamp64(value: f64, min: f64, max: f64) -> f64 {
    if value < min { min } else if value > max { max } else { value }
}

fn failure(kind: Kind, message: &str) -> ErrorWire {
    use native_throwable_print_abi::leaf;
    use native_throwable_text_abi::Description;
    let class = match kind {
        Kind::InvalidOrdinal => "java.lang.ArrayIndexOutOfBoundsException",
        Kind::NativeAllocation | Kind::InvalidTransfer => "java.lang.IllegalArgumentException",
    };
    // Capture at the original failed lookup/allocation check, not a later Binder adapter.
    let trace = unsafe { native_stack_trace_capture() };
    let description = Description::utf8(class, Some(message));
    ErrorWire { exception: unsafe { leaf::native_throwable_leaf_create(description, trace) },
        kind: kind as u8 }
}

fn construct() -> Result<Vec<NamedValue>, ErrorWire> {
    let mut values = Vec::with_capacity(18);
    for id in 0..18 {
        let rgb = if let Some((primaries, white, parameters)) = definition(id) {
            let transform = adapt_d50(white, xyz_matrix(primaries, white));
            let parameters = parameters.map(|v| v as f32);
            let ptr =
                unsafe { native_color_space_rgb_create(parameters.as_ptr(), transform.as_ptr()) };
            // Original NativeAllocationRegistry rejects a null native allocation.
            if ptr.is_null() {
                return Err(failure(Kind::NativeAllocation, "nativePtr is null"));
            }
            Some(NativeRgb(ptr))
        } else {
            None
        };
        values.push(NamedValue { _id: id, _rgb: rgb });
    }
    Ok(values)
}

/// Get a process-lifetime, opaque named ColorSpace value. No Rust ABI crosses this edge.
/// Transfers the original exception on failed lookup/allocation; no VM class poisoning.
/// # Safety
/// `out` must point to writable pointer storage; the result must never be freed by the caller.
#[no_mangle]
pub unsafe extern "C" fn native_color_space_get_named(id: i32, out: *mut *const c_void) -> ErrorWire {
    *out = std::ptr::null();
    // Named.values()[id] is evaluated before ColorSpace.get in the current consumer.
    if !(0..18).contains(&id) {
        return failure(Kind::InvalidOrdinal, &format!("length=18; index={id}"));
    }
    match NAMED.get_or_try_init(construct) {
        Ok(values) => {
            *out = &values[id as usize] as *const NamedValue as *const c_void;
            ErrorWire::OK
        }
        Err(error) => error,
    }
}

/// ColorSpace.getFromDataSpace: the Android 14 named mapping, in the shared palette owner.
/// Unknown dataspaces return null, not SRGB. The SurfaceControl caller owns its SRGB fallback.
/// # Safety
/// `out` is writable pointer storage; a returned named value has process lifetime.
#[no_mangle]
pub unsafe extern "C" fn native_color_space_from_dataspace(data: i32, out: *mut *const c_void) -> ErrorWire {
    *out = std::ptr::null();
    // Preserve palette construction before lookup, including an unknown dataspace key.
    let values = match NAMED.get_or_try_init(construct) { Ok(v) => v, Err(error) => return error };
    // DataSpace.java values and ColorSpace.sDataToColorSpaces, API 34.
    let id = match data {
        142671872 => 0, 138477568 => 1, 411107328 => 2, 406913024 => 3,
        281083904 => 4, 147193856 => 5, 155844608 => 6, 143261696 => 7,
        151715840 => 10, 168165376 => 16, 163971072 => 17,
        _ => return ErrorWire::OK,
    };
    *out = &values[id] as *const NamedValue as *const c_void;
    ErrorWire::OK
}

/// # Safety
/// `value` is a non-null named value returned by this shared owner.
#[no_mangle]
pub unsafe extern "C" fn native_color_space_named_id(value: *const c_void) -> i32 {
    (*value.cast::<NamedValue>())._id
}

/// ColorSpace.getDataSpace on the original shared named value. The Android 14
/// SparseIntArray maps each listed named id once; absent ids return UNKNOWN.
///
/// # Safety
/// `value` is borrowed from this process's live named palette.
pub unsafe fn named_data_space(value: *const c_void) -> i32 {
    match (*value.cast::<NamedValue>())._id {
        0 => 142671872, 1 => 138477568, 2 => 411107328, 3 => 406913024,
        4 => 281083904, 5 => 147193856, 6 => 155844608, 7 => 143261696,
        10 => 151715840, 16 => 168165376, 17 => 163971072,
        _ => 0,
    }
}

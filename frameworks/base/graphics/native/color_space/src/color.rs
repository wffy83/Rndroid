// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Color's packed components and the original PERCEPTUAL -> EXTENDED_SRGB
//! connector used by Canvas/Mesh. State and palette stay in ColorSpace.

#[cfg(native_framework_libcore)]
use crate::native_long as native_long_client;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_handler_runtime::CallbackFailure;

/// Original Color.colorToHSV -> RGBToHSV. The output is the same caller array,
/// not a returned replacement; its tail beyond the first three is unchanged.
pub fn color_to_hsv(color:i32,hsv:Option<&mut[f32]>)->Result<(),CallbackFailure>{
    let hsv=hsv.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if hsv.len()<3{return Err(native_throwable_sdk::runtime_exception_message(Some(
        &"3 components required for hsv".to_utf16_vec())));}
    extern "C"{
        // ABI-INTEROP: Color_RGBToHSV
        fn native_color_rgb_to_hsv(red:i32,green:i32,blue:i32,hsv:*mut f32);
    }
    unsafe{native_color_rgb_to_hsv((color>>16)&255,(color>>8)&255,color&255,hsv.as_mut_ptr());}Ok(())
}
/// # Safety
/// hsv borrows the original exclusive float[] until return; only non-null
/// storage of length elements is readable/writable. No pointer is retained.
// API: M:android.graphics.Color#colorToHSV(int,float[])
#[no_mangle]
pub unsafe extern "C" fn native_color_sdk_color_to_hsv(color:i32,hsv:*mut f32,length:usize,
    present:bool)->*mut c_void{
    let hsv=if !present{None}else if length==0{Some(&mut[][..])}
        else{Some(std::slice::from_raw_parts_mut(hsv,length))};
    color_to_hsv(color,hsv).err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Original Color.luminance(int) using sRGB EOTF in double precision, narrowed to float.
// API: M:android.graphics.Color#luminance(int)
#[no_mangle]
pub extern "C" fn native_color_sdk_luminance(color: i32) -> f32 {
    let eotf = |channel: i32| -> f64 {
        let v = f64::from(channel) / 255.0;
        let [a, b, c, d, _, _, g] = SRGB_TRANSFER;
        if v >= d { (a * v + b).powf(g) } else { c * v }
    };
    let r = eotf((color >> 16) & 0xff);
    let g = eotf((color >> 8) & 0xff);
    let b = eotf(color & 0xff);
    ((0.2126 * r) + (0.7152 * g) + (0.0722 * b)) as f32
}

/// Original Color.parseColor, not a resource markup parser. Hex Long parsing
/// precedes length checks; names use the same original Locale.ROOT lowercase
/// owner, including non-ASCII case mappings and its original CF.
pub fn parse_color(color: Option<&[u16]>) -> Result<u32, CallbackFailure> {
    let color = color.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let first = color.first().copied().ok_or_else(|| {
        native_throwable_sdk::string_index_out_of_bounds_message(Some(
            &"length=0; index=0".to_utf16_vec()))
    })?;
    if first == 35 {
        let parsed = native_long_client::parse_radix(Some(&color[1..]), 16).map_err(|error| match error {
            native_long_client::ParseLongError::NumberFormat(message) =>
                native_throwable_sdk::number_format_message(Some(&message)),
            native_long_client::ParseLongError::Allocation => native_throwable_sdk::out_of_memory_failure(),
        })?;
        return match color.len() {
            7 => Ok(parsed as u32 | 0xff00_0000),
            9 => Ok(parsed as u32),
            _ => Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Unknown color".to_utf16_vec()))),
        };
    }
    let root = native_locale_client::LocaleValue::root();
    #[cfg(target_os = "android")]
    let lower = native_core_libart::native_string_case_sdk_owner::lowercase(color, &root)?;
    #[cfg(not(target_os = "android"))]
    let lower = native_string_case_client::lowercase_locale(color, Some(&root))?;
    let name = lower.as_deref().unwrap_or(color);
    let colors = [
        ("black", 0xff00_0000), ("darkgray", 0xff44_4444), ("gray", 0xff88_8888),
        ("lightgray", 0xffcc_cccc), ("white", 0xffff_ffff), ("red", 0xffff_0000),
        ("green", 0xff00_ff00), ("blue", 0xff00_00ff), ("yellow", 0xffff_ff00),
        ("cyan", 0xff00_ffff), ("magenta", 0xffff_00ff), ("aqua", 0xff00_ffff),
        ("fuchsia", 0xffff_00ff), ("darkgrey", 0xff44_4444), ("grey", 0xff88_8888),
        ("lightgrey", 0xffcc_cccc), ("lime", 0xff00_ff00), ("maroon", 0xff80_0000),
        ("navy", 0xff00_0080), ("olive", 0xff80_8000), ("purple", 0xff80_0080),
        ("silver", 0xffc0_c0c0), ("teal", 0xff00_8080),
    ];
    colors.iter().find(|(known, _)| name.iter().copied().eq(known.encode_utf16()))
        .map(|(_, color)| *color).ok_or_else(|| native_throwable_sdk::illegal_argument_message(Some(
            &"Unknown color".to_utf16_vec())))
}

/// Original Color.red/green/blue/alpha extraction. Invalid packed IDs are
/// rejected by the caller's later ColorSpace.get at its original call position.
pub fn components_for_long(color: u64) -> [f32; 4] {
    if color & 0x3f == 0 {
        return [((color >> 48) & 255) as f32 / 255.0,
            ((color >> 40) & 255) as f32 / 255.0,
            ((color >> 32) & 255) as f32 / 255.0,
            ((color >> 56) & 255) as f32 / 255.0];
    }
    let half = native_core_libart::native_fp16::to_float;
    [half((color >> 48) as u16), half((color >> 32) as u16),
        half((color >> 16) as u16), ((color >> 6) & 1023) as f32 / 1023.0]
}

/// Original Color.valueOf(long).convert(EXTENDED_SRGB).getComponents.
pub fn packed_color_to_extended_srgb(color: u64) -> Result<[f32; 4], CallbackFailure> {
    let components = components_for_long(color);
    let source = color_space_for_id((color & 0x3f) as i32)?;
    components_to_extended_srgb(components, &source)
}

/// Same original Color components and actual ColorSpace object; alpha is
/// copied unchanged. This is a synchronous object borrow, not a color registry.
pub fn components_to_extended_srgb(values: [f32; 4], source: &HeaderColor)
    -> Result<[f32; 4], CallbackFailure> {
    // Original get(Named.EXTENDED_SRGB) precedes connect and array copying.
    let _target = color_space_for_id(2)?;
    if source.id() == 2 { return Ok(values); }
    let input = [values[0], values[1], values[2]];
    let target_matrix = xyz_matrix(SRGB, D65);
    let linear = if matches!(source.id(), 14 | 15) {
        // Generic Connector adapts the actual destination Rgb to D50; retain
        // and release that native allocation even though transform is Rust.
        let transform = adapt_xyz(D65, target_matrix, D50_XYZ);
        let sum = D50_XYZ.iter().sum::<f32>();
        let white = [D50_XYZ[0] / sum, D50_XYZ[1] / sum];
        let native = unsafe { native_color_space_rgb_create(
            SRGB_TRANSFER.map(|v| v as f32).as_ptr(), adapt_d50(white, transform).as_ptr()) };
        if native.is_null() {
            return Err(unsafe { failure(Kind::NativeAllocation, "nativePtr is null")
                .into_result().expect_err("original adaptation failure").into_callback_failure() });
        }
        let _adapted = NativeRgb(native);
        let xyz = if source.id() == 14 { input.map(|v| clamp32(v, -2.0, 2.0)) }
            else { lab_to_xyz(input) };
        vector(inverse(transform), xyz)
    } else {
        let (matrix, white, transfer) = if let Some(profile) = &source.profile {
            (profile.transform, profile.white, profile.transfer)
        } else {
            let (primaries, white, transfer) = definition(source.id())
                .expect("actual original RGB palette member");
            (xyz_matrix(primaries, white), white, transfer)
        };
        let (minimum, maximum) = match source.id() {
            2 => (-0.799_f32, 2.399_f32), 3 => (-0.5, 7.499),
            12 | 13 => (-65504.0, 65504.0), _ => (0.0, 1.0),
        };
        let decoded = input.map(|v| {
            let v = clamp32(v, minimum, maximum);
            // Original gamma==1.0 constructor uses identity, including the
            // negative ranges of linear scRGB/ACES (not piecewise c=0).
            if matches!(source.id(), 1 | 3 | 12 | 13) { v }
            else { eotf(f64::from(v), transfer, source.id() == 2) as f32 }
        });
        let same_white = white.iter().zip(D65).all(|(a, b)| (a - b).abs() <= 1e-3);
        let transform = if same_white { multiply(inverse(target_matrix), matrix) }
            else {
                let source_matrix = if white.iter().zip(D50).all(|(a,b)| (a-b).abs() <= 1e-3) {
                    matrix
                } else { adapt_xyz(white, matrix, D50_XYZ) };
                multiply(inverse(adapt_xyz(D65, target_matrix, D50_XYZ)), source_matrix)
            };
        vector(transform, decoded)
    };
    let converted = linear.map(|v| {
        let value = f64::from(v);
        let absolute = if value < 0.0 { -value } else { value };
        let [a,b,c,d,_,_,g] = SRGB_TRANSFER;
        let encoded = if absolute >= d*c { (absolute.powf(1.0/g)-b)/a } else { absolute/c };
        // Original Math.copySign, including negative zero/NaN.
        clamp64(encoded.copysign(value), f64::from(-0.799_f32), f64::from(2.399_f32)) as f32
    });
    Ok([converted[0], converted[1], converted[2], values[3]])
}

fn eotf(value: f64, p: [f64; 7], signed: bool) -> f64 {
    let [a,b,c,d,e,f,g] = p;
    if g == -3.0 {
        let sign = if value < 0.0 { -1.0 } else { 1.0 };
        let v = value * sign;
        return (f+1.0)*sign*if v*a <= 1.0 { (v*a).powf(b) } else { ((v-e)*c).exp()+d };
    }
    if g == -2.0 {
        let sign = if value < 0.0 { -1.0 } else { 1.0 };
        let v = value * sign;
        let power = v.powf(c);
        let raw = a + b * power;
        let tmp = if raw.is_nan() { raw } else if raw < 0.0 { 0.0 } else { raw };
        return sign * (tmp / (d + e * power)).powf(f);
    }
    let v = if signed && value < 0.0 { -value } else { value };
    let result = if v >= d { (a*v+b).powf(g)+e } else { c*v+f };
    if signed { result.copysign(value) } else { result }
}
fn lab_to_xyz(values: [f32; 3]) -> [f32; 3] {
    let l = clamp32(values[0], 0.0, 100.0);
    let a = clamp32(values[1], -128.0, 128.0);
    let b = clamp32(values[2], -128.0, 128.0);
    let y = (l+16.0)/116.0;
    let f = [y+a*0.002, y, y-b*0.005];
    std::array::from_fn(|i| {
        let v = f[i];
        (if v > 6.0_f32/29.0 { v*v*v }
            else { (1.0_f32/(841.0_f32/108.0))*(v-4.0_f32/29.0) }) * D50_XYZ[i]
    })
}

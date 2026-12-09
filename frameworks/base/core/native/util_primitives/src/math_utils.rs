// Copyright (C) 2009 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/MathUtils.java.
//! Stateless methods; no references, GC dependencies, or cached numeric state.
//! Float expressions keep Java f32 intermediate rounding; Math calls use f64.
use native_handler_runtime::CallbackFailure;
use crate::native_rect::Rect;
#[allow(clippy::approx_constant)] // The original constants deliberately use 3.1415926f.
const DEG_TO_RAD:f32=3.1415926f32/180.0f32;
#[allow(clippy::approx_constant)]
const RAD_TO_DEG:f32=180.0f32/3.1415926f32;
/// Original conditional, including its signed-zero and NaN behavior.
pub fn abs(value:f32)->f32{if value>0.0{value}else{-value}}
/// Original int constrain; reversed limits are not normalized.
pub fn constrain_int(amount:i32,low:i32,high:i32)->i32{if amount<low{low}else if amount>high{high}else{amount}}
/// Original long constrain.
pub fn constrain_long(amount:i64,low:i64,high:i64)->i64{if amount<low{low}else if amount>high{high}else{amount}}
/// Original float constrain, propagating NaN amount.
pub fn constrain(amount:f32,low:f32,high:f32)->f32{if amount<low{low}else if amount>high{high}else{amount}}
/// Original (float)Math.log(a).
pub fn log(a:f32)->f32{f64::from(a).ln() as f32}
/// Original (float)Math.exp(a).
pub fn exp(a:f32)->f32{f64::from(a).exp() as f32}
/// Original (float)Math.pow(a,b).
pub fn pow(a:f32,b:f32)->f32{
    // Android Math.c and the ART x86_64 intrinsic both call this Bionic function.
    // In particular 1**NaN and (-1)**infinity return 1 in this actual baseline.
    extern "C" {#[link_name="pow"] fn platform_pow(a:f64,b:f64)->f64;}
    unsafe{platform_pow(f64::from(a),f64::from(b))as f32}
}
/// Original (float)Math.sqrt(a).
pub fn sqrt(a:f32)->f32{f64::from(a).sqrt() as f32}
/// Conditional max, preserving the original operand choice for NaN and zero.
pub fn max(a:f32,b:f32)->f32{if a>b{a}else{b}}
/// Original int-operand overload returns a float, not an int.
pub fn max_int(a:i32,b:i32)->f32{(if a>b{a}else{b})as f32}
/// Original three-float max, retaining nested comparisons.
pub fn max3(a:f32,b:f32,c:f32)->f32{if a>b{if a>c{a}else{c}}else if b>c{b}else{c}}
/// Original three-int overload, returning a float.
pub fn max_int3(a:i32,b:i32,c:i32)->f32{(if a>b{if a>c{a}else{c}}else if b>c{b}else{c})as f32}
/// Original conditional min.
pub fn min(a:f32,b:f32)->f32{if a<b{a}else{b}}
/// Original int-operand min returns float.
pub fn min_int(a:i32,b:i32)->f32{(if a<b{a}else{b})as f32}
/// Original three-float min.
pub fn min3(a:f32,b:f32,c:f32)->f32{if a<b{if a<c{a}else{c}}else if b<c{b}else{c}}
/// Original three-int min returns float.
pub fn min_int3(a:i32,b:i32,c:i32)->f32{(if a<b{if a<c{a}else{c}}else if b<c{b}else{c})as f32}
/// Original 2D distance: subtract in float, then hypot in double.
pub fn dist(x1:f32,y1:f32,x2:f32,y2:f32)->f32{f64::from(x2-x1).hypot(f64::from(y2-y1))as f32}
/// Original 3D distance, with float products before the double square root.
pub fn dist3(x1:f32,y1:f32,z1:f32,x2:f32,y2:f32,z2:f32)->f32{let x=x2-x1;let y=y2-y1;let z=z2-z1;sqrt(x*x+y*y+z*z)}
/// Original 2D magnitude.
pub fn mag(a:f32,b:f32)->f32{f64::from(a).hypot(f64::from(b))as f32}
/// Original 3D magnitude.
pub fn mag3(a:f32,b:f32,c:f32)->f32{sqrt(a*a+b*b+c*c)}
/// Original float square.
pub fn sq(value:f32)->f32{value*value}
/// Original 2D dot product; no fused multiply-add is introduced.
pub fn dot(v1x:f32,v1y:f32,v2x:f32,v2y:f32)->f32{v1x*v2x+v1y*v2y}
/// Original 2D cross product.
pub fn cross(v1x:f32,v1y:f32,v2x:f32,v2y:f32)->f32{v1x*v2y-v1y*v2x}
/// Uses the exact original float conversion constant.
pub fn radians(value:f32)->f32{value*DEG_TO_RAD}
/// Uses the exact original float conversion constant.
pub fn degrees(value:f32)->f32{value*RAD_TO_DEG}
/// Original (float)Math.acos(value).
pub fn acos(value:f32)->f32{f64::from(value).acos()as f32}
/// Original (float)Math.asin(value).
pub fn asin(value:f32)->f32{f64::from(value).asin()as f32}
/// Original (float)Math.atan(value).
pub fn atan(value:f32)->f32{f64::from(value).atan()as f32}
/// Original (float)Math.atan2(a,b).
pub fn atan2(a:f32,b:f32)->f32{f64::from(a).atan2(f64::from(b))as f32}
/// Original (float)Math.tan(angle).
pub fn tan(angle:f32)->f32{f64::from(angle).tan()as f32}
/// Original float interpolation, without fusing or constraining amount.
pub fn lerp(start:f32,stop:f32,amount:f32)->f32{start+(stop-start)*amount}
/// Original int overload converts each endpoint to float before subtraction.
pub fn lerp_int(start:i32,stop:i32,amount:f32)->f32{lerp(start as f32,stop as f32,amount)}
/// Original inverse; equal endpoints return positive zero.
pub fn lerp_inv(a:f32,b:f32,value:f32)->f32{if a!=b{(value-a)/(b-a)}else{0.0}}
/// Original constrain(value,0,1).
pub fn saturate(value:f32)->f32{constrain(value,0.0,1.0)}
/// Original inverse followed by saturation.
pub fn lerp_inv_sat(a:f32,b:f32,value:f32)->f32{saturate(lerp_inv(a,b,value))}
/// Original signed remainder (not Euclidean) shortest-angle expression.
pub fn lerp_deg(start:f32,end:f32,amount:f32)->f32{(((end-start)+180.0)%360.0-180.0)*amount+start}
/// Original unguarded normalization.
pub fn norm(start:f32,stop:f32,value:f32)->f32{(value-start)/(stop-start)}
/// Original mapping and expression evaluation order.
pub fn map(min_start:f32,min_stop:f32,max_start:f32,max_stop:f32,value:f32)->f32{max_start+(max_stop-max_start)*((value-min_start)/(min_stop-min_start))}
/// Original constrained mapping through inverse interpolation.
pub fn constrained_map(range_min:f32,range_max:f32,value_min:f32,value_max:f32,value:f32)->f32{lerp(range_min,range_max,lerp_inv_sat(value_min,value_max,value))}
/// Original implementation is linear constrained interpolation, despite its name.
pub fn smooth_step(start:f32,end:f32,x:f32)->f32{constrain((x-start)/(end-start),0.0,1.0)}
/// Original checked signed addition, with its original exception and message.
pub fn add_or_throw(a:i32,b:i32)->Result<i32,CallbackFailure>{
    a.checked_add(b).ok_or_else(||{
        let text:Vec<u16>=format!("Addition overflow: {a} + {b}").encode_utf16().collect();
        native_throwable_sdk::illegal_argument_message(Some(&text))
    })
}
/// Mutates the same original Rect; an empty Rect is untouched.
pub fn fit_rect(rect:Option<&mut Rect>,largest_side:i32)->Result<(),CallbackFailure>{
    let rect=rect.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if rect.is_empty(){return Ok(())}
    let max_size=rect.width().max(rect.height()) as f32;
    rect.scale(largest_side as f32/max_size);Ok(())
}

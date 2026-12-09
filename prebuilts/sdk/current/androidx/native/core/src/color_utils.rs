// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AndroidX ColorUtils selected pure packed-color operations. Color's
//! component/argb primitive expressions have no peer, mutable state or engine.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
pub fn blend_argb(first:u32,second:u32,ratio:f32)->u32{
    let inverse=1.0-ratio;
    let a=(((first>>24)&255)as f32*inverse+((second>>24)&255)as f32*ratio)as i32;
    let r=(((first>>16)&255)as f32*inverse+((second>>16)&255)as f32*ratio)as i32;
    let g=(((first>>8)&255)as f32*inverse+((second>>8)&255)as f32*ratio)as i32;
    let b=((first&255)as f32*inverse+(second&255)as f32*ratio)as i32;
    ((a as u32)<<24)|((r as u32)<<16)|((g as u32)<<8)|(b as u32)
}
pub fn set_alpha_component(color:u32,alpha:i32)->Result<u32,CallbackFailure>{
    if alpha<0||alpha>255{return Err(native_throwable_sdk::illegal_argument_message(Some(&"alpha must be between 0 and 255.".to_utf16_vec())));}
    Ok((color&0x00ff_ffff)|((alpha as u32)<<24))
}

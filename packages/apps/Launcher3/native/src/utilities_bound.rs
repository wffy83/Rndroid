// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Utilities float boundToRange; Java's NaN/signed-zero policy remains
//! in the one shared Core Math implementation used by the actual callers.
use crate::utilities::Utilities;
use native_handler_runtime::CallbackFailure;
impl Utilities{
    pub fn bound_to_range(value:f32,lower:f32,upper:f32)->Result<f32,CallbackFailure>{
        Self::get()?;Ok(native_java_math_sdk::max_float(lower,native_java_math_sdk::min_float(value,upper)))
    }
}

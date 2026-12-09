// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.view.Display.HdrCapabilities constructor/default/equality used by physical displays.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
#[derive(Clone, Debug, PartialEq)]
pub struct HdrCapabilities {
    pub types: Vec<i32>,
    pub max_luminance: f32,
    pub max_average_luminance: f32,
    pub min_luminance: f32,
}
impl Default for HdrCapabilities {
    fn default() -> Self {
        Self { types: Vec::new(), max_luminance: -1.0, max_average_luminance: -1.0, min_luminance: -1.0 }
    }
}
impl HdrCapabilities {
    /// Original CREATOR uses readFromParcel, NOT the sorting ordinary constructor.
    pub fn read_original_from_parcel(parcel:&BorrowedParcel<'_>)->Result<Arc<Self>,CallbackFailure>{
        let count=proxy::read_int(parcel);
        if count<0{return Err(native_throwable_sdk::negative_array_size_message(Some(
            &count.to_string().to_utf16_vec())));}
        let mut types=Vec::new();types.try_reserve_exact(count as usize)
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        for _ in 0..count{types.push(proxy::read_int(parcel));}
        let max_luminance=proxy::read_float(parcel);
        let max_average_luminance=proxy::read_float(parcel);
        let min_luminance=proxy::read_float(parcel);
        Ok(Arc::new(Self{types,max_luminance,max_average_luminance,min_luminance}))
    }
    /// Original Parcelable body, leaving the wire order of supported types unchanged.
    pub fn write_original_to_parcel(&self,parcel:&mut BorrowedParcel<'_>,_flags:i32)
        ->Result<(),CallbackFailure>{
        proxy::write_int(parcel,self.types.len() as i32).map_err(status_to_callback_failure)?;
        for kind in &self.types{proxy::write_int(parcel,*kind).map_err(status_to_callback_failure)?;}
        proxy::write_float(parcel,self.max_luminance).map_err(status_to_callback_failure)?;
        proxy::write_float(parcel,self.max_average_luminance).map_err(status_to_callback_failure)?;
        proxy::write_float(parcel,self.min_luminance).map_err(status_to_callback_failure)
    }
    pub fn new(mut types: Vec<i32>, max_luminance: f32, max_average_luminance: f32, min_luminance: f32) -> Self {
        types.sort();
        Self { types, max_luminance, max_average_luminance, min_luminance }
    }
}
impl std::fmt::Display for HdrCapabilities {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HdrCapabilities{{mSupportedHdrTypes={:?}, mMaxLuminance={}, mMaxAverageLuminance={}, mMinLuminance={}}}",
            self.types, native_float_client::to_string(self.max_luminance),
            native_float_client::to_string(self.max_average_luminance), native_float_client::to_string(self.min_luminance))
    }
}

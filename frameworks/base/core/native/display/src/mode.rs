// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.view.Display.Mode value. Mode IDs are allocated by DisplayAdapter, not this value.

#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[cfg(not(native_framework_libcore))]
extern crate self as native_display_mode;
#[cfg(not(native_framework_libcore))]
extern crate native_parcel_owner;

use std::cmp::Ordering;
use binder::binder_impl::BorrowedParcel;
use native_handler_runtime::CallbackFailure;
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use crate::native_parcel_owner::value;
use std::sync::Arc;
/// Original Display.HdrCapabilities value, shared with SurfaceControl and its consumers.
pub mod hdr;

/// Java Float.floatToIntBits canonicalizes NaNs but distinguishes signed zero.
pub fn float_bits(value: f32) -> u32 { if value.is_nan() { 0x7fc00000 } else { value.to_bits() } }
/// Ordering used by Arrays.sort(float[]) and Float.compare (all NaNs follow positive infinity).
pub fn compare_float(a: &f32, b: &f32) -> Ordering {
    if a < b { Ordering::Less } else if a > b { Ordering::Greater }
    else { (float_bits(*a) as i32).cmp(&(float_bits(*b) as i32)) }
}
/// Arrays.equals(float[]) comparison, not arithmetic f32 equality.
pub fn equal_rates(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| float_bits(*a) == float_bits(*b))
}

/// Immutable original Mode fields; both arrays are defensively copied and sorted at construction.
#[derive(Clone, Debug)]
pub struct Mode {
    id: i32, width: i32, height: i32, refresh_rate: f32,
    alternatives: Vec<f32>, hdr_types: Vec<i32>,
}
impl Mode {
    /// Reached Mode.Builder resolution/refresh setters and build. Invalid inputs leave the
    /// original -1/-1/0 defaults; this is not a validating replacement for Mode's constructor.
    pub fn preference(width: i32, height: i32, refresh_rate: f32) -> Self {
        let (width, height) = if width > 0 && height > 0 { (width, height) } else { (-1, -1) };
        Self::new(-1, width, height, if refresh_rate > 0.0 { refresh_rate } else { 0.0 }, &[], &[])
    }
    /// Original constructor does not validate dimensions, rate, or mode ID.
    pub fn new(id: i32, width: i32, height: i32, refresh_rate: f32, alternatives: &[f32], hdr_types: &[i32]) -> Self {
        Self::with_copies(id,width,height,refresh_rate,
            ||Ok::<_,std::convert::Infallible>(alternatives.to_vec()),||Ok(hdr_types.to_vec()))
            .unwrap_or_else(|never|match never{})
    }
    fn with_copies<E>(id:i32,width:i32,height:i32,refresh_rate:f32,
        alternatives:impl FnOnce()->Result<Vec<f32>,E>,hdr_types:impl FnOnce()->Result<Vec<i32>,E>)
        ->Result<Self,E>{
        let mut alternatives=alternatives()?;alternatives.sort_by(compare_float);
        let mut hdr_types=hdr_types()?;hdr_types.sort();
        Ok(Self{id,width,height,refresh_rate,alternatives,hdr_types})
    }
    /// Original Mode(Parcel) body. Both input arrays are read before the
    /// delegated constructor clones/sorts either; null remains a constructor NPE.
    pub fn read_original_from_parcel(parcel:&BorrowedParcel<'_>)->Result<Arc<Self>,CallbackFailure>{
        let id=proxy::read_int(parcel);let width=proxy::read_int(parcel);
        let height=proxy::read_int(parcel);let refresh_rate=proxy::read_float(parcel);
        let alternatives=value::create_float_array_original(parcel)?;
        let hdr_types=value::create_int_array_original(parcel)?;
        Ok(Arc::new(Self::with_copies(id,width,height,refresh_rate,
            ||original_copy(alternatives.as_deref()),||original_copy(hdr_types.as_deref()))?))
    }
    /// Original Parcelable body only: no classname, presence or outer array count.
    pub fn write_original_to_parcel(&self,parcel:&mut BorrowedParcel<'_>,_flags:i32)
        ->Result<(),CallbackFailure>{
        proxy::write_int(parcel,self.id).map_err(status_to_callback_failure)?;
        proxy::write_int(parcel,self.width).map_err(status_to_callback_failure)?;
        proxy::write_int(parcel,self.height).map_err(status_to_callback_failure)?;
        proxy::write_float(parcel,self.refresh_rate).map_err(status_to_callback_failure)?;
        value::write_float_array_original(parcel,Some(&self.alternatives))?;
        proxy::write_int_array(parcel,Some(&self.hdr_types))
    }
    /// Original mode ID, including INVALID_MODE_ID=-1 for user requests.
    pub fn id(&self) -> i32 { self.id }
    /// Physical width.
    pub fn width(&self) -> i32 { self.width }
    /// Physical height.
    pub fn height(&self) -> i32 { self.height }
    /// Refresh rate without a FrameRateOverride.
    pub fn refresh_rate(&self) -> f32 { self.refresh_rate }
    /// A borrowed view of the immutable sorted array; consumers cannot mutate the retained value.
    pub fn alternatives(&self) -> &[f32] { &self.alternatives }
    /// A borrowed view of the immutable sorted HDR types.
    pub fn hdr_types(&self) -> &[i32] { &self.hdr_types }
    /// Display.Mode.matches uses bit equality for refresh rate.
    pub fn matches(&self, width: i32, height: i32, rate: f32) -> bool {
        self.width == width && self.height == height && float_bits(self.refresh_rate) == float_bits(rate)
    }
    /// Original partially specified user preference matching.
    pub fn matches_if_valid(&self, width: i32, height: i32, rate: f32) -> bool {
        let width_valid = width > 0;
        let height_valid = height > 0;
        let rate_valid = rate > 0.0;
        if (!width_valid && !height_valid && !rate_valid) || (width_valid != height_valid) { return false; }
        (!width_valid || self.width == width) && (!height_valid || self.height == height)
            && (!rate_valid || float_bits(self.refresh_rate) == float_bits(rate))
    }
}
fn original_copy<T:Copy>(array:Option<&[T]>)->Result<Vec<T>,CallbackFailure>{
    let array=array.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut copied=Vec::new();copied.try_reserve_exact(array.len())
        .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    copied.extend_from_slice(array);Ok(copied)
}
impl PartialEq for Mode {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.matches(other.width, other.height, other.refresh_rate)
            && equal_rates(&self.alternatives, &other.alternatives) && self.hdr_types == other.hdr_types
    }
}
impl Eq for Mode {}
impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let alternatives = self.alternatives.iter().map(|v| native_float_client::to_string(*v)).collect::<Vec<_>>().join(", ");
        write!(f, "{{id={}, width={}, height={}, fps={}, alternativeRefreshRates=[{}], supportedHdrTypes={:?}}}",
            self.id, self.width, self.height, native_float_client::to_string(self.refresh_rate), alternatives, self.hdr_types)
    }
}

// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Complete android.util.SizeF.java, resident in the original Framework owner.
//! Holding table: SizeF has only two immutable floats, no outgoing references,
//! callbacks or GC edges. CREATOR is immutable shared stateless data. Returned
//! String/array allocations transfer to the caller; no per-consumer class cache.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;

/// The original two primitive Parcel methods used by SizeF's Parcelable members.
/// Parcel implements this directly, avoiding a reverse crate edge or a new codec.
pub trait FloatParcel {
    /// Original Parcel.writeFloat and its unchanged failure object.
    fn write_float(&mut self, value: f32) -> Result<(), CallbackFailure>;
    /// Original value-returning Parcel.readFloat (zero on a native short read).
    fn read_float(&mut self) -> f32;
}

/// Original finite immutable width/height. Equality follows the Java body (`==`),
/// so signed zeros compare equal although their original hash codes differ.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SizeF {
    width: f32,
    height: f32,
}

fn finite(value: f32, name: &str) -> Result<f32, CallbackFailure> {
    // Original Preconditions.checkArgumentFinite, in its NaN-before-infinite order.
    let reason = if value.is_nan() {
        " must not be NaN"
    } else if value.is_infinite() {
        " must not be infinite"
    } else {
        return Ok(value);
    };
    let mut message = Vec::new();
    message
        .try_reserve_exact(name.len() + reason.len())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    message.extend(name.encode_utf16());
    message.extend(reason.encode_utf16());
    Err(native_throwable_sdk::illegal_argument_message(Some(
        &message,
    )))
}
fn invalid(input: &[u16]) -> CallbackFailure {
    let mut message = Vec::new();
    if message
        .try_reserve_exact(input.len().saturating_add(17))
        .is_err()
    {
        return native_throwable_sdk::out_of_memory_failure();
    }
    message.extend("Invalid SizeF: \"".encode_utf16());
    message.extend_from_slice(input);
    message.push(34);
    native_throwable_sdk::number_format_message(Some(&message))
}

impl SizeF {
    /// Original constructor validates width before height, preserving signed zero.
    pub fn new(width: f32, height: f32) -> Result<Self, CallbackFailure> {
        let width = finite(width, "width")?;
        let height = finite(height, "height")?;
        Ok(Self { width, height })
    }
    /// Original getWidth.
    pub fn width(&self) -> f32 {
        self.width
    }
    /// Original getHeight.
    pub fn height(&self) -> f32 {
        self.height
    }
    /// Original equals, with null/non-SizeF resolved by the caller's type dispatch.
    pub fn equals(&self, other: Option<&Self>) -> bool {
        other.is_some_and(|other| self == other)
    }
    /// Original Float.floatToIntBits(width) XOR Float.floatToIntBits(height).
    /// The constructor already excludes all NaNs, so raw bits are canonical here.
    pub fn hash_code(&self) -> i32 {
        (self.width.to_bits() ^ self.height.to_bits()) as i32
    }
    /// Original Float-to-String + 'x' + Float-to-String, using the same shared CoreOj
    /// FloatingDecimal formatter. That existing formatter returns an infallibly
    /// allocated String; only this method's final UTF-16 result allocation is fallible.
    /// No injected formatter OOM is claimed by this owner.
    pub fn to_string_native(&self) -> Result<Vec<u16>, CallbackFailure> {
        let width = native_core_oj::native_floating_decimal::float_to_string(self.width.to_bits());
        let height =
            native_core_oj::native_floating_decimal::float_to_string(self.height.to_bits());
        let mut result = Vec::new();
        result
            .try_reserve_exact(width.len() + 1 + height.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        result.extend(width.encode_utf16());
        result.push(120);
        result.extend(height.encode_utf16());
        Ok(result)
    }
    /// Original parseSizeF: '*' wins over 'x'; only NumberFormatException and
    /// IllegalArgumentException are replaced by invalidSizeF(original input).
    pub fn parse(input: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let input = input.ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(
                &"string must not be null".to_utf16_vec(),
            ))
        })?;
        let separator = input
            .iter()
            .position(|value| *value == 42)
            .or_else(|| input.iter().position(|value| *value == 120))
            .ok_or_else(|| invalid(input))?;
        let result = (|| {
            // Float's existing typed API is the current original nullable-string
            // constructor/catch path; no UTF-8 surrogate loss or local parser.
            #[cfg(native_framework_libcore)]
            use crate::native_core_oj::native_float_parse_sdk_owner::parse_float;
            #[cfg(not(native_framework_libcore))]
            use crate::native_float_parse_client::parse_float;
            let width = parse_float(Some(&input[..separator]))?;
            let height = parse_float(Some(&input[separator + 1..]))?;
            Self::new(width, height)
        })();
        match result {
            Err(original)
                if native_throwable_sdk::has_catch_membership(
                    &original,
                    native_throwable_sdk::CatchMembership::NumberFormat,
                ) || native_throwable_sdk::has_catch_membership(
                    &original,
                    native_throwable_sdk::CatchMembership::IllegalArgument,
                ) =>
            {
                Err(invalid(input))
            }
            result => result,
        }
    }
    /// Original Parcelable.describeContents.
    pub const fn describe_contents(&self) -> i32 {
        0
    }
    /// Original Parcelable.writeToParcel, ignoring flags and preserving a failure
    /// after width without writing height. The actual Parcel owns bytes/cursor.
    pub fn write_to_parcel<P: FloatParcel + ?Sized>(
        &self,
        parcel: &mut P,
        _flags: i32,
    ) -> Result<(), CallbackFailure> {
        parcel.write_float(self.width)?;
        parcel.write_float(self.height)
    }
}

/// Original stateless Parcelable.Creator<SizeF>.
pub struct SizeFCreator;
/// Original static final SizeF.CREATOR.
pub const CREATOR: SizeFCreator = SizeFCreator;
impl SizeFCreator {
    /// Original creator reads BOTH floats before entering SizeF's finite checks.
    pub fn create_from_parcel<P: FloatParcel + ?Sized>(
        &self,
        parcel: &mut P,
    ) -> Result<SizeF, CallbackFailure> {
        let width = parcel.read_float();
        let height = parcel.read_float();
        SizeF::new(width, height)
    }
    /// Original nullable-reference SizeF[] allocation, including negative sizes.
    pub fn new_array(&self, length: i32) -> Result<Vec<Option<SizeF>>, CallbackFailure> {
        if length < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &length.to_string().to_utf16_vec(),
            )));
        }
        let mut array = Vec::new();
        array
            .try_reserve_exact(length as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        array.resize(length as usize, None);
        Ok(array)
    }
}

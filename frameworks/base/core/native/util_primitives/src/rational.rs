// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/Rational.java
//   Copyright (C) 2013 The Android Open Source Project

//! android.util.Rational.java. The two original final primitive fields are
//! owned here; Arc<Rational> is the same immutable object, never a value copy.
//! Holding table: class constants / four class-member Arcs / original shared
//! Rational objects / framework image end. Returned Arcs independently retain
//! the same object. Java ObjectStream metadata, private readObject, and reflective
//! mutation are removed with the Java-only serialization mechanism; no Native
//! serialization format or future reader protocol is created here.
//! literal text / three same-owner image holds / each source literal String /
//! framework image end. Repeated local returns clone the same Core object.
//! Cross-class Java literal interning is not recreated; this owner has no
//! intern table and does not share another class's literal slot.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use super::builder_failure;
use native_core_oj::native_java_lang_string::value::SharedUtf16;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::sync::Arc;
/// Actual original failures, preserving the shared Integer parser identity.
pub type Result<T> = std::result::Result<T, CallbackFailure>;
/// Original immutable Number/Comparable object; no Java type registry is stored.
#[derive(Debug)]
pub struct Rational {
    numerator: i32,
    denominator: i32,
}
struct Constants {
    nan: Arc<Rational>,
    positive_infinity: Arc<Rational>,
    negative_infinity: Arc<Rational>,
    zero: Arc<Rational>,
}
static CONSTANTS: OnceCell<Constants> = OnceCell::new();
static NAN_TEXT: OnceCell<SharedUtf16> = OnceCell::new();
static POSITIVE_INFINITY_TEXT: OnceCell<SharedUtf16> = OnceCell::new();
static NEGATIVE_INFINITY_TEXT: OnceCell<SharedUtf16> = OnceCell::new();
fn constants() -> &'static Constants {
    CONSTANTS.get_or_init(|| Constants {
        nan: Rational::construct(0, 0),
        positive_infinity: Rational::construct(1, 0),
        negative_infinity: Rational::construct(-1, 0),
        zero: Rational::construct(0, 1),
    })
}
/// Original public NaN field: one object shared with parseRational("NaN").
pub fn nan() -> Arc<Rational> {
    constants().nan.clone()
}
/// Original public POSITIVE_INFINITY field, not a per-read reconstruction.
pub fn positive_infinity() -> Arc<Rational> {
    constants().positive_infinity.clone()
}
/// Original public NEGATIVE_INFINITY field.
pub fn negative_infinity() -> Arc<Rational> {
    constants().negative_infinity.clone()
}
/// Original public ZERO field.
pub fn zero() -> Arc<Rational> {
    constants().zero.clone()
}
fn euclidean(numerator: i32, denominator: i32) -> i32 {
    let mut a = numerator;
    let mut b = denominator;
    while b != 0 {
        let old_b = b;
        b = a.wrapping_rem(b);
        a = old_b;
    }
    a.wrapping_abs()
}
fn literal(
    cell: &'static OnceCell<SharedUtf16>,
    units: &'static [u16],
) -> Result<SharedUtf16> {
    cell.get_or_try_init(|| {
        let mut values = Vec::new();
        values
            .try_reserve_exact(units.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.extend_from_slice(units);
        Ok(Arc::new(values))
    })
    .cloned()
}
fn null(message: &str) -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}
fn invalid_rational(input: &[u16]) -> CallbackFailure {
    let result = (|| {
        let builder =
            native_core_oj::native_string_builder::StringBuilder::new().map_err(builder_failure)?;
        builder
            .append_utf16(Some(
                &"Invalid Rational: \"".encode_utf16().collect::<Vec<_>>(),
            ))
            .map_err(builder_failure)?;
        builder.append_utf16(Some(input)).map_err(builder_failure)?;
        builder.append_char(34).map_err(builder_failure)?;
        builder.string_value().map_err(builder_failure)
    })();
    match result {
        Ok(message) => native_throwable_sdk::number_format_message(Some(&message)),
        Err(original) => original,
    }
}
impl Rational {
    /// Original normalization, including signed MIN_VALUE negation/gcd overflow.
    /// Every constructor invocation creates a fresh object, including 0/0 and 0/1.
    pub fn new(numerator: i32, denominator: i32) -> Arc<Self> {
        let _ = constants();
        Self::construct(numerator, denominator)
    }
    fn construct(mut numerator: i32, mut denominator: i32) -> Arc<Self> {
        if denominator < 0 {
            numerator = numerator.wrapping_neg();
            denominator = denominator.wrapping_neg();
        }
        let (numerator, denominator) = if denominator == 0 && numerator > 0 {
            (1, 0)
        } else if denominator == 0 && numerator < 0 {
            (-1, 0)
        } else if denominator == 0 && numerator == 0 {
            (0, 0)
        } else if numerator == 0 {
            (0, 1)
        } else {
            let divisor = euclidean(numerator, denominator);
            (
                numerator.wrapping_div(divisor),
                denominator.wrapping_div(divisor),
            )
        };
        Arc::new(Self {
            numerator,
            denominator,
        })
    }
    /// Original Euclidean loop. Java MIN_VALUE % -1 is zero and abs(MIN) is MIN.
    pub fn gcd(numerator: i32, denominator: i32) -> i32 {
        let _ = constants();
        euclidean(numerator, denominator)
    }
    /// Original mNumerator field.
    pub fn get_numerator(&self) -> i32 {
        self.numerator
    }
    /// Original mDenominator field.
    pub fn get_denominator(&self) -> i32 {
        self.denominator
    }
    /// Original zero-over-zero predicate.
    pub fn is_nan(&self) -> bool {
        self.denominator == 0 && self.numerator == 0
    }
    /// Original nonzero-over-zero predicate.
    pub fn is_infinite(&self) -> bool {
        self.numerator != 0 && self.denominator == 0
    }
    /// Original nonzero denominator predicate, including deserialized signs.
    pub fn is_finite(&self) -> bool {
        self.denominator != 0
    }
    /// Original finite zero predicate.
    pub fn is_zero(&self) -> bool {
        self.is_finite() && self.numerator == 0
    }
    fn is_pos_inf(&self) -> bool {
        self.denominator == 0 && self.numerator > 0
    }
    fn is_neg_inf(&self) -> bool {
        self.denominator == 0 && self.numerator < 0
    }
    /// Original equals(Object); None includes null and an actual non-Rational
    /// following caller type dispatch. Only these final normalized fields compare.
    pub fn equals(&self, other: Option<&Self>) -> bool {
        other.is_some_and(|other| {
            self.numerator == other.numerator && self.denominator == other.denominator
        })
    }
    /// Original hashCode, including unsigned rotation of the numerator.
    pub fn hash_code(&self) -> i32 {
        self.denominator ^ self.numerator.rotate_left(16)
    }
    /// Original IEEE double division, not an integer divide or f32 intermediate.
    pub fn double_value(&self) -> f64 {
        f64::from(self.numerator) / f64::from(self.denominator)
    }
    /// Original IEEE float division after BOTH individual i32-to-float conversions.
    pub fn float_value(&self) -> f32 {
        self.numerator as f32 / self.denominator as f32
    }
    /// Original deprecated toFloat delegates directly to floatValue.
    pub fn to_float(&self) -> f32 {
        self.float_value()
    }
    /// Original integer saturation for special values, otherwise Java int division.
    pub fn int_value(&self) -> i32 {
        if self.is_pos_inf() {
            i32::MAX
        } else if self.is_neg_inf() {
            i32::MIN
        } else if self.is_nan() {
            0
        } else {
            self.numerator.wrapping_div(self.denominator)
        }
    }
    /// Original finite division is performed as INT before widening to long.
    pub fn long_value(&self) -> i64 {
        if self.is_pos_inf() {
            i64::MAX
        } else if self.is_neg_inf() {
            i64::MIN
        } else if self.is_nan() {
            0
        } else {
            i64::from(self.numerator.wrapping_div(self.denominator))
        }
    }
    /// Original shortValue truncates the same intValue result.
    pub fn short_value(&self) -> i16 {
        self.int_value() as i16
    }
    /// Original Comparable receiver/argument semantics, NaN and infinity order,
    /// then full i64 cross products; it never sorts f64 approximations.
    pub fn compare_to(&self, another: Option<&Self>) -> Result<i32> {
        let another = another.ok_or_else(|| null("another must not be null"))?;
        if self.equals(Some(another)) {
            Ok(0)
        } else if self.is_nan() {
            Ok(1)
        } else if another.is_nan() {
            Ok(-1)
        } else if self.is_pos_inf() || another.is_neg_inf() {
            Ok(1)
        } else if self.is_neg_inf() || another.is_pos_inf() {
            Ok(-1)
        } else {
            let first = i64::from(self.numerator) * i64::from(another.denominator);
            let second = i64::from(another.numerator) * i64::from(self.denominator);
            Ok(if first < second {
                -1
            } else if first > second {
                1
            } else {
                0
            })
        }
    }
    /// Original String result. Each same-owner literal is retained once;
    /// normal concatenation returns the SAME fresh Core Builder output object.
    pub fn to_string(&self) -> Result<SharedUtf16> {
        if self.is_nan() {
            return literal(&NAN_TEXT, &[78, 97, 78]);
        }
        if self.is_pos_inf() {
            return literal(
                &POSITIVE_INFINITY_TEXT,
                &[73, 110, 102, 105, 110, 105, 116, 121],
            );
        }
        if self.is_neg_inf() {
            return literal(
                &NEGATIVE_INFINITY_TEXT,
                &[45, 73, 110, 102, 105, 110, 105, 116, 121],
            );
        }
        let builder =
            native_core_oj::native_string_builder::StringBuilder::new().map_err(builder_failure)?;
        let numerator = native_core_oj::native_integer_sdk_owner::decimal_string(self.numerator)?;
        builder
            .append_utf16(Some(&numerator))
            .map_err(builder_failure)?;
        builder.append_char(47).map_err(builder_failure)?;
        let denominator =
            native_core_oj::native_integer_sdk_owner::decimal_string(self.denominator)?;
        builder
            .append_utf16(Some(&denominator))
            .map_err(builder_failure)?;
        builder
            .string_value()
            .map_err(builder_failure)
    }
    /// Original parseRational: literal constants, ':' before '/', two original
    /// Integer parses, then construction. Only NumberFormat is replaced with
    /// the actual new invalidRational failure; all other failures are unchanged.
    pub fn parse_rational(input: Option<&[u16]>) -> Result<Arc<Self>> {
        let _ = constants();
        let input = input.ok_or_else(|| null("string must not be null"))?;
        if input == [78, 97, 78] {
            return Ok(nan());
        }
        if input == [73, 110, 102, 105, 110, 105, 116, 121] {
            return Ok(positive_infinity());
        }
        if input == [45, 73, 110, 102, 105, 110, 105, 116, 121] {
            return Ok(negative_infinity());
        }
        let separator = input
            .iter()
            .position(|&v| v == 58)
            .or_else(|| input.iter().position(|&v| v == 47));
        let separator = separator.ok_or_else(|| invalid_rational(input))?;
        let parsed = (|| {
            let numerator =
                native_core_oj::native_integer_sdk_owner::parse_int(Some(&input[..separator]))?;
            let denominator =
                native_core_oj::native_integer_sdk_owner::parse_int(Some(&input[separator + 1..]))?;
            Ok(Self::new(numerator, denominator))
        })();
        match parsed {
            Err(original)
                if native_throwable_sdk::has_catch_membership(
                    &original,
                    native_throwable_sdk::CatchMembership::NumberFormat,
                ) =>
            {
                Err(invalid_rational(input))
            }
            other => other,
        }
    }
}

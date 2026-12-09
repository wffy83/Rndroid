// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed Float object operations required by the original Range endpoints.
//! Source: ojluni/src/main/java/java/lang/Float.java. This is not whole-class
//! Float coverage; parsing, other Number conversions and foreign Object admission
//! remain with their actual API owners.
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original immutable boxed Float. value / inline scalar / original final field /
/// object end. The constructor creates one allocation; Arc clones retain that same
/// object. There is no Float cache and no borrowed external or Native peer state.
pub struct Float {
    value: f32,
}

impl Float {
    /// Original Float(float), with a fresh object even for NaN or signed zero.
    pub fn new(value: f32) -> Arc<Self> {
        Arc::new(Self { value })
    }

    /// Original valueOf(float) delegates directly to new Float(f).
    pub fn value_of(value: f32) -> Arc<Self> {
        Self::new(value)
    }

    /// Original Number.floatValue.
    pub fn float_value(&self) -> f32 {
        self.value
    }

    /// Original equals after the caller has admitted a nullable Float. Canonical
    /// NaNs compare equal; positive and negative zero remain distinct.
    pub fn equals(&self, other: Option<&Self>) -> bool {
        other.is_some_and(|other| {
            super::float_to_int_bits(self.value) == super::float_to_int_bits(other.value)
        })
    }

    /// Original instance hashCode uses the same canonical primitive bits.
    pub fn hash_code(&self) -> i32 {
        super::float_to_int_bits(self.value)
    }

    /// Original compareTo reads anotherFloat.value before entering static compare.
    /// The other receiver is already a typed Float, never an inferred foreign layout.
    pub fn compare_to(&self, other: Option<&Self>) -> Result<i32, CallbackFailure> {
        let other = other.ok_or_else(|| {
            let message: Vec<u16> = "Attempt to read from field 'float java.lang.Float.value' on a null object reference in method 'int java.lang.Float.compareTo(java.lang.Float)'"
                .encode_utf16().collect();
            native_throwable_sdk::null_pointer_message(Some(&message))
        })?;
        Ok(super::compare(self.value, other.value))
    }

    /// Returns FloatingDecimal's immutable UTF-16 value. Exceptional images
    /// share that owner's three static values; finite results are fresh.
    /// Only this API throw point turns a buffer allocation fact
    /// into the original OOME. Existing Arc/formatter allocator contracts are unchanged.
    pub fn to_string(&self) -> Result<Arc<Vec<u16>>, CallbackFailure> {
        string_value(self.value)
    }
}

/// Original static Float.toString(float), shared with the instance method.
pub fn string_value(value: f32) -> Result<Arc<Vec<u16>>, CallbackFailure> {
    crate::native_floating_decimal::string_result::for_float(value.to_bits())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())
}

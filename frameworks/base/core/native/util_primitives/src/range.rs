// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/Range.java
//   Copyright (C) 2014 The Android Open Source Project

//! Original android.util.Range.java, on the same actual endpoint objects.
//!
//! compare,equals,hash / synchronous external call declarations / the
//! concrete original endpoint and shared Formatter owners / callback RETURN.
//! Formatter arguments / same-endpoint capabilities / actual Object or
//! Formattable dispatch, never precomputed text / original Formatter completion.
//! Arc clones retain an object; they never copy mutable endpoint fields. There
//! is no data lock or default Rust ordering across the original virtual calls.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_core_oj::{
    native_formatter_string_argument::{self as formatter, Argument},
    native_java_lang_string::value::SharedUtf16,
};
use native_handler_runtime::CallbackFailure;
use crate::native_map_collections::{ObjectArray, TypedArray};
use std::sync::Arc;
/// The original owned failure from a concrete endpoint or framework operation.
pub type Result<T> = std::result::Result<T, CallbackFailure>;
/// lower / member / same original endpoint / final Range alias drop.
/// upper / member / same original endpoint / final Range alias drop.
struct Fields<T: ?Sized> {
    lower: Arc<T>,
    upper: Arc<T>,
}
/// Original immutable two-reference container. Endpoints may themselves mutate.
/// Its concrete endpoint owner supplies each original Comparable/Object call;
/// unrelated Native values are never assigned a default numerical ordering.
/// fields / same-object alias / immutable two-member state, including original
/// containment-return aliases / final Range alias drop.
pub struct Range<T: ?Sized> {
    fields: Arc<Fields<T>>,
}
impl<T: ?Sized> Clone for Range<T> {
    fn clone(&self) -> Self {
        Self {
            fields: self.fields.clone(),
        }
    }
}
fn null(message: &str) -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}
fn require<'a, T: ?Sized>(value: Option<&'a T>, message: &str) -> Result<&'a T> {
    value.ok_or_else(|| null(message))
}
impl<T: ?Sized> Range<T> {
    /// Original constructor: lower null, upper null, then LOWER.compareTo(upper).
    /// Both Arc inputs represent existing objects, never reboxed value copies.
    pub fn new(
        lower: Option<Arc<T>>,
        upper: Option<Arc<T>>,
        mut compare: impl FnMut(&T, &T) -> Result<i32>,
    ) -> Result<Self> {
        let lower = lower.ok_or_else(|| null("lower must not be null"))?;
        let upper = upper.ok_or_else(|| null("upper must not be null"))?;
        if compare(&lower, &upper)? > 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"lower must be less than or equal to upper"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            )));
        }
        Ok(Self {
            fields: Arc::new(Fields { lower, upper }),
        })
    }
    /// Original create is exactly a call to the same constructor.
    pub fn create(
        lower: Option<Arc<T>>,
        upper: Option<Arc<T>>,
        compare: impl FnMut(&T, &T) -> Result<i32>,
    ) -> Result<Self> {
        Self::new(lower, upper, compare)
    }
    /// Retains the same original lower endpoint, including its mutable state.
    pub fn get_lower(&self) -> Arc<T> {
        self.fields.lower.clone()
    }
    /// Retains the same original upper endpoint, including its mutable state.
    pub fn get_upper(&self) -> Arc<T> {
        self.fields.upper.clone()
    }
    /// Compares Range object identity, independently of endpoint/value equality.
    pub fn same_object<U: ?Sized>(&self, other: &Range<U>) -> bool {
        std::ptr::eq(
            Arc::as_ptr(&self.fields).cast::<()>(),
            Arc::as_ptr(&other.fields).cast::<()>(),
        )
    }
    /// Original contains(T) evaluates BOTH comparisons even when the first fails.
    pub fn contains(
        &self,
        value: Option<&T>,
        mut compare: impl FnMut(&T, &T) -> Result<i32>,
    ) -> Result<bool> {
        let value = require(value, "value must not be null")?;
        let lower = compare(value, &self.fields.lower)? >= 0;
        let upper = compare(value, &self.fields.upper)? <= 0;
        Ok(lower && upper)
    }
    /// Original contains(Range), with the argument's lower/upper as receivers.
    pub fn contains_range(
        &self,
        range: Option<&Self>,
        mut compare: impl FnMut(&T, &T) -> Result<i32>,
    ) -> Result<bool> {
        let range = require(range, "value must not be null")?;
        let lower = compare(&range.fields.lower, &self.fields.lower)? >= 0;
        let upper = compare(&range.fields.upper, &self.fields.upper)? <= 0;
        Ok(lower && upper)
    }
    /// Original Object equality. None also represents an actual non-Range after
    /// caller type dispatch. U permits a raw Range with a different endpoint
    /// class; the real receiver's equals performs its original class handling.
    /// Endpoint identity does NOT skip either original endpoint equals call.
    pub fn equals<U: ?Sized>(
        &self,
        other: Option<&Range<U>>,
        mut equals: impl FnMut(&T, &U) -> Result<bool>,
    ) -> Result<bool> {
        let Some(other) = other else { return Ok(false) };
        if self.same_object(other) {
            return Ok(true);
        }
        if !equals(&self.fields.lower, &other.fields.lower)? {
            return Ok(false);
        }
        equals(&self.fields.upper, &other.fields.upper)
    }
    /// Original clamp retains the chosen endpoint or the same input object.
    pub fn clamp(
        &self,
        value: Option<&Arc<T>>,
        mut compare: impl FnMut(&T, &T) -> Result<i32>,
    ) -> Result<Arc<T>> {
        let value = require(value, "value must not be null")?;
        if compare(value, &self.fields.lower)? < 0 {
            Ok(self.fields.lower.clone())
        } else if compare(value, &self.fields.upper)? > 0 {
            Ok(self.fields.upper.clone())
        } else {
            Ok(value.clone())
        }
    }
    /// Original intersect(Range), retaining this/other object on its exact branches.
    pub fn intersect_range(
        &self,
        range: Option<&Self>,
        mut compare: impl FnMut(&T, &T) -> Result<i32>,
    ) -> Result<Self> {
        let range = require(range, "range must not be null")?;
        let lower = compare(&range.fields.lower, &self.fields.lower)?;
        let upper = compare(&range.fields.upper, &self.fields.upper)?;
        if lower <= 0 && upper >= 0 {
            Ok(self.clone())
        } else if lower >= 0 && upper <= 0 {
            Ok(range.clone())
        } else {
            Self::create(
                Some(if lower <= 0 {
                    self.fields.lower.clone()
                } else {
                    range.fields.lower.clone()
                }),
                Some(if upper >= 0 {
                    self.fields.upper.clone()
                } else {
                    range.fields.upper.clone()
                }),
                compare,
            )
        }
    }
    /// Original intersect(T,T). No lower-versus-upper validation is added before
    /// its own comparison/return branches; only an actual create revalidates.
    pub fn intersect(
        &self,
        lower: Option<&Arc<T>>,
        upper: Option<&Arc<T>>,
        mut compare: impl FnMut(&T, &T) -> Result<i32>,
    ) -> Result<Self> {
        let lower = require(lower, "lower must not be null")?;
        let upper = require(upper, "upper must not be null")?;
        let cmp_lower = compare(lower, &self.fields.lower)?;
        let cmp_upper = compare(upper, &self.fields.upper)?;
        if cmp_lower <= 0 && cmp_upper >= 0 {
            Ok(self.clone())
        } else {
            Self::create(
                Some(if cmp_lower <= 0 {
                    self.fields.lower.clone()
                } else {
                    lower.clone()
                }),
                Some(if cmp_upper >= 0 {
                    self.fields.upper.clone()
                } else {
                    upper.clone()
                }),
                compare,
            )
        }
    }
    /// Original extend(Range), preserving this/range alias choice on equal bounds.
    pub fn extend_range(
        &self,
        range: Option<&Self>,
        mut compare: impl FnMut(&T, &T) -> Result<i32>,
    ) -> Result<Self> {
        let range = require(range, "range must not be null")?;
        let lower = compare(&range.fields.lower, &self.fields.lower)?;
        let upper = compare(&range.fields.upper, &self.fields.upper)?;
        if lower <= 0 && upper >= 0 {
            Ok(range.clone())
        } else if lower >= 0 && upper <= 0 {
            Ok(self.clone())
        } else {
            Self::create(
                Some(if lower >= 0 {
                    self.fields.lower.clone()
                } else {
                    range.fields.lower.clone()
                }),
                Some(if upper <= 0 {
                    self.fields.upper.clone()
                } else {
                    range.fields.upper.clone()
                }),
                compare,
            )
        }
    }
    /// Original extend(T,T), including its same-object contained-range return.
    pub fn extend(
        &self,
        lower: Option<&Arc<T>>,
        upper: Option<&Arc<T>>,
        mut compare: impl FnMut(&T, &T) -> Result<i32>,
    ) -> Result<Self> {
        let lower = require(lower, "lower must not be null")?;
        let upper = require(upper, "upper must not be null")?;
        let cmp_lower = compare(lower, &self.fields.lower)?;
        let cmp_upper = compare(upper, &self.fields.upper)?;
        if cmp_lower >= 0 && cmp_upper <= 0 {
            Ok(self.clone())
        } else {
            Self::create(
                Some(if cmp_lower >= 0 {
                    self.fields.lower.clone()
                } else {
                    lower.clone()
                }),
                Some(if cmp_upper <= 0 {
                    self.fields.upper.clone()
                } else {
                    upper.clone()
                }),
                compare,
            )
        }
    }
    /// Original extend(T): null value first, then extend(value,value). It does
    /// not construct a temporary Range or add a value.compareTo(value) call.
    pub fn extend_value(
        &self,
        value: Option<&Arc<T>>,
        compare: impl FnMut(&T, &T) -> Result<i32>,
    ) -> Result<Self> {
        let value = require(value, "value must not be null")?;
        self.extend(Some(value), Some(value), compare)
    }
    /// The original fixed two-argument HashCodeHelpers.hashCodeGeneric loop.
    /// Argument slots are nonnull and refer to the same captured final fields.
    pub fn hash_code(&self, hash: impl FnMut(&T) -> Result<i32>) -> Result<i32> {
        let arguments = ObjectArray::new(2)?;
        arguments.store(0, Some(self.fields.lower.clone()))?;
        arguments.store(1, Some(self.fields.upper.clone()))?;
        super::hash_code_helpers::hash_code_generic(Some(&arguments), hash)
    }
    /// Original String.format call, passing live original objects rather than
    /// eagerly evaluated text. `argument` is only a representation projection
    /// of the SAME endpoint, supplied by its concrete owner. It must positively
    /// declare Object/Formattable and must not evaluate the endpoint's text.
    /// The shared Core owner performs locale construction, parsing and virtual
    /// dispatch; its original failures (including a Formattable's) are retained.
    pub fn to_string<'a>(
        &'a self,
        mut argument: impl FnMut(&'a Arc<T>) -> Argument<'a>,
    ) -> std::result::Result<SharedUtf16, formatter::Error> {
        const PATTERN: &[u16] = &[91, 37, 115, 44, 32, 37, 115, 93];
        let mut arguments = Vec::new();
        arguments.try_reserve_exact(2).map_err(|_| {
            formatter::Error::Original(native_throwable_sdk::out_of_memory_failure())
        })?;
        arguments.push(argument(&self.fields.lower));
        arguments.push(argument(&self.fields.upper));
        formatter::format_default_objects(Some(PATTERN), Some(&arguments))
    }
}

// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Complete android.util.AttributeSet.java contract. Overloads use Lookup;
//! nullable strings are arbitrary UTF-16, integers retain their signed API bits.
//! This interface owns no parser, state, locks, threads or Java type metadata.

#[cfg(not(native_framework_libcore))]
extern crate self as native_attribute_set;

use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Immutable original text data, independently retainable across parser advancement.
pub type Text = Arc<Vec<u16>>;
/// The two original indexed/named overloads, including nullable namespace/name.
#[derive(Clone, Copy)]
pub enum Lookup<'a> {
    /// Original signed attribute index, without a wrapper bounds check.
    Index(i32),
    /// Original namespace/name overload, forwarded without normalization.
    Name {
        /// Null is distinct from a present empty namespace.
        namespace: Option<&'a [u16]>,
        /// Original nullable local name.
        name: Option<&'a [u16]>,
    },
}
/// Nullable original String[] and nullable entries. No string normalization.
pub type Options<'a> = Option<&'a [Option<&'a [u16]>]>;
/// Actual owner failure, retaining its original Android error classification.
pub type Result<T> = std::result::Result<T, CallbackFailure>;

/// All original members. The namespace method alone has an interface default;
/// implementations must supply every other operation rather than inherit fake values.
pub trait AttributeSet {
    /// Current count, including a parser's original negative non-tag result.
    fn attribute_count(&self) -> Result<i32>;
    /// Indexed namespace; the original interface default returns null.
    fn attribute_namespace(&self, _index: i32) -> Result<Option<Text>> { Ok(None) }
    /// Indexed name, preserving the producer's nullable result and index error.
    fn attribute_name(&self, index: i32) -> Result<Option<Text>>;
    /// Both original indexed/named String-value overloads.
    fn attribute_value(&self, lookup: Lookup<'_>) -> Result<Option<Text>>;
    /// Current parser position at the time of this call.
    fn position_description(&self) -> Result<Option<Text>>;
    /// Resource ID belonging to the indexed attribute's name.
    fn attribute_name_resource(&self, index: i32) -> Result<i32>;
    /// Both list-value overloads, with the original options/default behavior.
    fn attribute_list_value(&self, lookup: Lookup<'_>, options: Options<'_>, default: i32) -> Result<i32>;
    /// Both boolean-value overloads.
    fn attribute_boolean_value(&self, lookup: Lookup<'_>, default: bool) -> Result<bool>;
    /// Both resource-value overloads; resource and integer coercion are distinct.
    fn attribute_resource_value(&self, lookup: Lookup<'_>, default: i32) -> Result<i32>;
    /// Both signed integer-value overloads.
    fn attribute_int_value(&self, lookup: Lookup<'_>, default: i32) -> Result<i32>;
    /// Both unsigned integer-value overloads, returning their original int bits.
    fn attribute_unsigned_int_value(&self, lookup: Lookup<'_>, default: i32) -> Result<i32>;
    /// Both float-value overloads, including their actual throwing conversions.
    fn attribute_float_value(&self, lookup: Lookup<'_>, default: f32) -> Result<f32>;
    /// Original id String attribute query.
    fn id_attribute(&self) -> Result<Option<Text>>;
    /// Original class String attribute query.
    fn class_attribute(&self) -> Result<Option<Text>>;
    /// Original id resource query with its supplied default.
    fn id_attribute_resource_value(&self, default: i32) -> Result<i32>;
    /// Original style resource query.
    fn style_attribute(&self) -> Result<i32>;
}

/// Actual parser operations used by XmlPullAttributes; no Class/instanceof model.
/// A facet is the original same-instance AttributeSet, and remains available for
/// this concrete parser's entire lifetime, including after explicit close.
pub trait PullAttributeSource {
    /// Delegates XmlPullParser.getAttributeCount on this same parser.
    fn attribute_count(&self) -> Result<i32>;
    /// Delegates the indexed namespace operation.
    fn attribute_namespace(&self, index: i32) -> Result<Option<Text>>;
    /// Delegates the indexed name operation.
    fn attribute_name(&self, index: i32) -> Result<Option<Text>>;
    /// Delegates either original value overload exactly once.
    fn attribute_value(&self, lookup: Lookup<'_>) -> Result<Option<Text>>;
    /// Delegates this parser's live position operation.
    fn position_description(&self) -> Result<Option<Text>>;
    /// The original same-instance facet, if this concrete parser supplies it.
    fn attribute_set(&self) -> Option<&dyn AttributeSet> { None }
}

impl<P: PullAttributeSource + ?Sized> PullAttributeSource for std::rc::Rc<P> {
    fn attribute_count(&self) -> Result<i32> { (**self).attribute_count() }
    fn attribute_namespace(&self, index: i32) -> Result<Option<Text>> { (**self).attribute_namespace(index) }
    fn attribute_name(&self, index: i32) -> Result<Option<Text>> { (**self).attribute_name(index) }
    fn attribute_value(&self, lookup: Lookup<'_>) -> Result<Option<Text>> { (**self).attribute_value(lookup) }
    fn position_description(&self) -> Result<Option<Text>> { (**self).position_description() }
    fn attribute_set(&self) -> Option<&dyn AttributeSet> { (**self).attribute_set() }
}

impl<P: PullAttributeSource + ?Sized> PullAttributeSource for &P {
    fn attribute_count(&self) -> Result<i32> { (**self).attribute_count() }
    fn attribute_namespace(&self, index: i32) -> Result<Option<Text>> { (**self).attribute_namespace(index) }
    fn attribute_name(&self, index: i32) -> Result<Option<Text>> { (**self).attribute_name(index) }
    fn attribute_value(&self, lookup: Lookup<'_>) -> Result<Option<Text>> { (**self).attribute_value(lookup) }
    fn position_description(&self) -> Result<Option<Text>> { (**self).position_description() }
    fn attribute_set(&self) -> Option<&dyn AttributeSet> { (**self).attribute_set() }
}

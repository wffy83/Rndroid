// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Complete android.util.XmlPullAttributes.java and Xml.asAttributeSet.
//! All reads use the same live parser. Construction never captures attributes.
//! No same-name AttributeSetTest/XmlPullAttributesTest exists in coretests,
//! utiltests or CTS. CTS android.util.cts.XmlTest.testAsAttributeSet is the
//! applicable compiled-resource sample; its real XmlBlock consumer is separate.


#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
pub use crate::native_attribute_set::{AttributeSet, Lookup, Options, PullAttributeSource, Result, Text};

/// Holding table:
/// - parser / member (owned P) or scoped borrow (&P) / original mParser and its
///   current cursor, including independently escaping owned handles / wrapper
///   release; explicit parser close still affects every view of that parser.
/// No owner backedge or GC/finalizer protocol is introduced.
pub struct XmlPullAttributes<P> { parser: Option<P> }
impl<P: PullAttributeSource> XmlPullAttributes<P> {
    /// Original constructor accepts null and only stores mParser.
    pub fn new(parser: Option<P>) -> Self { Self { parser } }
    /// Controlled Native access to the same owned parser. Attribute borrows
    /// end before this mutable borrow can advance or replace its input.
    pub fn parser_mut(&mut self) -> Result<&mut P> {
        self.parser.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn parser(&self) -> Result<&P> {
        self.parser.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}
impl<P: PullAttributeSource> AttributeSet for XmlPullAttributes<P> {
    fn attribute_count(&self) -> Result<i32> { self.parser()?.attribute_count() }
    fn attribute_namespace(&self, index: i32) -> Result<Option<Text>> { self.parser()?.attribute_namespace(index) }
    fn attribute_name(&self, index: i32) -> Result<Option<Text>> { self.parser()?.attribute_name(index) }
    fn attribute_value(&self, lookup: Lookup<'_>) -> Result<Option<Text>> { self.parser()?.attribute_value(lookup) }
    fn position_description(&self) -> Result<Option<Text>> { self.parser()?.position_description() }
    fn attribute_name_resource(&self, _index: i32) -> Result<i32> { Ok(0) }
    fn attribute_list_value(&self, lookup: Lookup<'_>, options: Options<'_>, default: i32) -> Result<i32> {
        let value = self.attribute_value(lookup)?;
        crate::native_xml_utils_value::convert_value_to_list(value.as_deref().map(Vec::as_slice), options, default)
    }
    fn attribute_boolean_value(&self, lookup: Lookup<'_>, default: bool) -> Result<bool> {
        let value = self.attribute_value(lookup)?;
        Ok(crate::native_xml_utils_value::convert_value_to_boolean(value.as_deref().map(Vec::as_slice), default))
    }
    fn attribute_resource_value(&self, lookup: Lookup<'_>, default: i32) -> Result<i32> {
        self.attribute_int_value(lookup, default)
    }
    fn attribute_int_value(&self, lookup: Lookup<'_>, default: i32) -> Result<i32> {
        let value = self.attribute_value(lookup)?;
        crate::native_xml_utils_value::convert_value_to_int_classified(value.as_deref().map(Vec::as_slice), default)
    }
    fn attribute_unsigned_int_value(&self, lookup: Lookup<'_>, default: i32) -> Result<i32> {
        let value = self.attribute_value(lookup)?;
        crate::native_xml_utils_value::convert_value_to_unsigned_int(value.as_deref().map(Vec::as_slice), default)
    }
    fn attribute_float_value(&self, lookup: Lookup<'_>, default: f32) -> Result<f32> {
        match self.attribute_value(lookup)? {
            Some(value) => native_core_oj::native_float_parse_sdk_owner::parse_float(Some(&value)),
            None => Ok(default),
        }
    }
    fn id_attribute(&self) -> Result<Option<Text>> {
        self.attribute_value(Lookup::Name { namespace: None, name: Some(&[105, 100]) })
    }
    fn class_attribute(&self) -> Result<Option<Text>> {
        self.attribute_value(Lookup::Name { namespace: None, name: Some(&[99, 108, 97, 115, 115]) })
    }
    fn id_attribute_resource_value(&self, default: i32) -> Result<i32> {
        self.attribute_resource_value(Lookup::Name { namespace: None, name: Some(&[105, 100]) }, default)
    }
    fn style_attribute(&self) -> Result<i32> {
        self.attribute_resource_value(Lookup::Name { namespace: None, name: Some(&[115, 116, 121, 108, 101]) }, 0)
    }
}

/// Holding table:
/// - Direct(P) / member or borrow / original parser with an actual AttributeSet
///   facet, retaining identity with no wrapper allocation / handle release.
/// - Pull / member / original wrapper holding the same non-AttributeSet parser /
///   wrapper release, with no implicit close of an independently held parser.
pub struct AsAttributeSet<P>(AttributeProjection<P>);
enum AttributeProjection<P> { Direct(P), Pull(XmlPullAttributes<P>) }
impl<P: PullAttributeSource> AsAttributeSet<P> {
    /// Controlled access to the same parser when this view owns P; no parser
    /// snapshot, duplicate state or independently advancing alias is created.
    pub fn parser_mut(&mut self) -> Result<&mut P> {
        match &mut self.0 {
            AttributeProjection::Direct(parser) => Ok(parser),
            AttributeProjection::Pull(wrapper) => wrapper.parser_mut(),
        }
    }
    /// Borrows the original facet or the wrapper, preserving borrowed P lifetimes.
    pub fn attributes(&self) -> &dyn AttributeSet {
        match &self.0 {
            AttributeProjection::Direct(parser) => parser.attribute_set().expect("stable same-parser AttributeSet facet"),
            AttributeProjection::Pull(wrapper) => wrapper,
        }
    }
}
/// Original instanceof branch expressed by the concrete parser's Native facet.
/// A null parser constructs a wrapper; name-resource remains zero and parser
/// dereferences throw only when the corresponding operation actually uses it.
pub fn as_attribute_set<P: PullAttributeSource>(parser: Option<P>) -> AsAttributeSet<P> {
    super::serializer::initialize();
    match parser {
        Some(parser) if parser.attribute_set().is_some() => AsAttributeSet(AttributeProjection::Direct(parser)),
        parser => AsAttributeSet(AttributeProjection::Pull(XmlPullAttributes::new(parser))),
    }
}

/// Same BinaryXml parser used by its real SDK consumer and a scoped attribute
/// wrapper. Only short per-call borrows; nextToken updates this exact state.
/// reader / member / original parser and stream / owning SDK release. A caller
/// needing an independent escaping wrapper owns the original P (e.g. Rc<P>).
pub(crate) struct BinaryParserAttributes<R: crate::android_binary_xml::Input>(pub(crate) std::cell::RefCell<crate::android_binary_xml::Reader<R>>);
fn failure(error: std::io::Error) -> native_handler_runtime::CallbackFailure {
    let error = super::capture_binary_exception(error);
    if let Some(original) = error.get_ref().and_then(|error| error.downcast_ref::<native_handler_runtime::CallbackFailure>()) {
        return original.clone();
    }
    match super::into_uncaught(error) {
        Ok(original) => unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) },
        Err(error) => native_handler_runtime::CallbackFailure::new(error),
    }
}
impl<R: crate::android_binary_xml::Input> PullAttributeSource for BinaryParserAttributes<R> {
    fn attribute_count(&self) -> Result<i32> { Ok(self.0.borrow_mut().parser().get_attribute_count()) }
    fn attribute_namespace(&self, index: i32) -> Result<Option<Text>> {
        Ok(Some(std::sync::Arc::new(self.0.borrow_mut().parser().get_attribute_namespace(index).to_vec())))
    }
    fn attribute_name(&self, index: i32) -> Result<Option<Text>> {
        self.0.borrow_mut().parser().get_attribute_name(index).map_err(failure)
    }
    fn attribute_value(&self, lookup: Lookup<'_>) -> Result<Option<Text>> {
        let mut reader = self.0.borrow_mut();
        let parser = reader.parser();
        match lookup {
            Lookup::Index(index) => parser.get_attribute_value(index),
            Lookup::Name { namespace, name } => parser.get_attribute_value_by_name(namespace, name),
        }.map_err(failure)
    }
    fn position_description(&self) -> Result<Option<Text>> {
        Ok(Some(std::sync::Arc::new(self.0.borrow_mut().parser().get_position_description().encode_utf16().collect())))
    }
}

/// The concrete parser behind Xml's original returned XmlPullParser interface.
/// parser / owned P (or scoped borrow) / the same complete Core/Modules owner /
/// final holder or borrow end; never implicitly closes or advances that owner.
/// Native ownership constraint: a borrowed binary parser view is scoped and
/// dropped before advancing that parser through &mut. An owning AsAttributeSet
/// advances the same parser through parser_mut, after ending attribute borrows.
/// KXml keeps its original owner-local interior mutability; no binary parser
/// sharing/lock is invented merely to retain Java's independent-reference form.
/// This transparent Native projection only makes its live getters available to
/// the existing XmlPullAttributes wrapper; it is not an AttributeSet itself.
pub struct PullParser<P>(pub(crate) P);
impl<P> std::ops::Deref for PullParser<P> {
    type Target = P;
    fn deref(&self) -> &P {
        &self.0
    }
}
impl<P> std::ops::DerefMut for PullParser<P> {
    fn deref_mut(&mut self) -> &mut P {
        &mut self.0
    }
}
// Local getter projection: it leaves Core independent of Framework's
// AttributeSet interface and keeps every field/error in the original owner.
trait ParserAttributes {
    fn count(&self) -> Result<i32>;
    fn namespace(&self, index: i32) -> Result<Option<Text>>;
    fn name(&self, index: i32) -> Result<Option<Text>>;
    fn value(&self, lookup: Lookup<'_>) -> Result<Option<Text>>;
    fn position(&self) -> Result<Option<Text>>;
}
impl ParserAttributes for native_core_libart::native_kxml::KXmlParser {
    fn count(&self) -> Result<i32> {
        Ok(self.attribute_count())
    }
    fn namespace(&self, i: i32) -> Result<Option<Text>> {
        Ok(self
            .attribute_namespace(i)?
            .map(|v| std::sync::Arc::new(v.to_vec())))
    }
    fn name(&self, i: i32) -> Result<Option<Text>> {
        Ok(self
            .attribute_name(i)?
            .map(|v| std::sync::Arc::new(v.to_vec())))
    }
    fn value(&self, lookup: Lookup<'_>) -> Result<Option<Text>> {
        let value = match lookup {
            Lookup::Index(i) => self.attribute_value(i),
            Lookup::Name { namespace, name } => self.attribute_value_by_name(namespace, name),
        }?;
        Ok(value.map(|v| std::sync::Arc::new(v.to_vec())))
    }
    fn position(&self) -> Result<Option<Text>> {
        Ok(Some(std::sync::Arc::new(
            self.position_description()?.to_vec(),
        )))
    }
}
impl<R: crate::android_binary_xml::Input> ParserAttributes
    for crate::android_binary_xml::ArtBinaryXmlPullParser<R>
{
    fn count(&self) -> Result<i32> {
        Ok(self.get_attribute_count())
    }
    fn namespace(&self, i: i32) -> Result<Option<Text>> {
        Ok(Some(std::sync::Arc::new(
            self.get_attribute_namespace(i).to_vec(),
        )))
    }
    fn name(&self, i: i32) -> Result<Option<Text>> {
        self.get_attribute_name(i).map_err(failure)
    }
    fn value(&self, lookup: Lookup<'_>) -> Result<Option<Text>> {
        match lookup {
            Lookup::Index(i) => self.get_attribute_value(i),
            Lookup::Name { namespace, name } => self.get_attribute_value_by_name(namespace, name),
        }
        .map_err(failure)
    }
    fn position(&self) -> Result<Option<Text>> {
        Ok(Some(std::sync::Arc::new(
            self.get_position_description().encode_utf16().collect(),
        )))
    }
}
impl<P: ParserAttributes> PullAttributeSource for PullParser<P> {
    fn attribute_count(&self) -> Result<i32> {
        ParserAttributes::count(&self.0)
    }
    fn attribute_namespace(&self, i: i32) -> Result<Option<Text>> {
        ParserAttributes::namespace(&self.0, i)
    }
    fn attribute_name(&self, i: i32) -> Result<Option<Text>> {
        ParserAttributes::name(&self.0, i)
    }
    fn attribute_value(&self, lookup: Lookup<'_>) -> Result<Option<Text>> {
        ParserAttributes::value(&self.0, lookup)
    }
    fn position_description(&self) -> Result<Option<Text>> {
        ParserAttributes::position(&self.0)
    }
}
impl PullAttributeSource for super::TypedKXmlParser {
    fn attribute_count(&self) -> Result<i32> {
        ParserAttributes::count(&self.0)
    }
    fn attribute_namespace(&self, i: i32) -> Result<Option<Text>> {
        ParserAttributes::namespace(&self.0, i)
    }
    fn attribute_name(&self, i: i32) -> Result<Option<Text>> {
        ParserAttributes::name(&self.0, i)
    }
    fn attribute_value(&self, lookup: Lookup<'_>) -> Result<Option<Text>> {
        ParserAttributes::value(&self.0, lookup)
    }
    fn position_description(&self) -> Result<Option<Text>> {
        ParserAttributes::position(&self.0)
    }
}

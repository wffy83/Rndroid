// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/Xml.java
// Copyright (C) 2007 The Android Open Source Project

//! XmlUtils.ForcedTypedXmlPullParser and its actual Xml.newFastPullParser
//! instance. Raw parser forwards fold into the same KXml by a scoped Deref;
//! numeric/Base64/hex operations call their existing shared owners.
#![allow(missing_docs)] // Methods directly name the original typed interface operations.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_libart::native_kxml::KXmlParser;
use native_core_oj::native_buffered_input_stream::ByteArray;
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk as t;
type Result<T> = std::result::Result<T, CallbackFailure>;
fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}
fn append(output: &mut Vec<u16>, text: &[u16]) -> Result<()> {
    output
        .try_reserve(text.len())
        .map_err(|_| t::out_of_memory_failure())?;
    output.extend_from_slice(text);
    Ok(())
}
fn nullable(text: Option<&[u16]>) -> &[u16] {
    text.unwrap_or(&[110, 117, 108, 108])
}
/// parser / owned same original KXml / every forwarded call and typed getter /
/// final wrapper holder; explicit close still affects the same reader/stream.
pub struct TypedKXmlParser(pub(crate) KXmlParser);
impl std::ops::Deref for TypedKXmlParser {
    type Target = KXmlParser;
    fn deref(&self) -> &KXmlParser {
        &self.0
    }
}
macro_rules! numeric {
    ($indexed:ident,$named:ident,$default:ident,$ty:ty,$body:expr) => {
        pub fn $indexed(&self, index: i32) -> Result<$ty> {
            self.convert(index, $body)
        }
        pub fn $named(&self, namespace: Option<&[u16]>, name: Option<&[u16]>) -> Result<$ty> {
            self.$indexed(self.attribute_index_or_throw(namespace, name)?)
        }
        pub fn $default(
            &self,
            namespace: Option<&[u16]>,
            name: Option<&[u16]>,
            default: $ty,
        ) -> Result<$ty> {
            let index = self.attribute_index(namespace, name)?;
            if index == -1 {
                return Ok(default);
            }
            match self.$indexed(index) {
                Ok(value) => Ok(value),
                Err(error) if t::is_exception(&error) => Ok(default),
                Err(error) => Err(error),
            }
        }
    };
}
impl TypedKXmlParser {
    pub fn attribute_index(&self, namespace: Option<&[u16]>, name: Option<&[u16]>) -> Result<i32> {
        for i in 0..self.attribute_count() {
            if namespace.is_none() || namespace == self.attribute_namespace(i)?.as_deref() {
                let name = name.ok_or_else(t::null_pointer_failure)?;
                if Some(name) == self.attribute_name(i)?.as_deref() {
                    return Ok(i);
                }
            }
        }
        Ok(-1)
    }
    pub fn attribute_index_or_throw(
        &self,
        namespace: Option<&[u16]>,
        name: Option<&[u16]>,
    ) -> Result<i32> {
        let index = self.attribute_index(namespace, name)?;
        if index != -1 {
            return Ok(index);
        }
        let mut message = units("Missing attribute ");
        append(&mut message, nullable(name))?;
        Err(
            native_core_libart::native_xml_pull_parser_exception::new_message(Some(&message))?
                .into_callback_failure(),
        )
    }
    fn invalid(&self, index: i32, description: &[u16]) -> Result<CallbackFailure> {
        let name = self.attribute_name(index)?;
        let mut message = units("Invalid attribute ");
        append(&mut message, nullable(name.as_deref()))?;
        append(&mut message, &[58, 32])?;
        append(&mut message, description)?;
        Ok(
            native_core_libart::native_xml_pull_parser_exception::new_message(Some(&message))?
                .into_callback_failure(),
        )
    }
    fn convert<T>(
        &self,
        index: i32,
        convert: impl FnOnce(Option<&[u16]>) -> Result<T>,
    ) -> Result<T> {
        let result = self
            .attribute_value(index)
            .and_then(|value| convert(value.as_deref()));
        match result {
            Err(error) if t::is_exception(&error) => {
                // getAttributeName is evaluated before e.toString in the original catch.
                let name = self.attribute_name(index)?;
                let mut message = units("Invalid attribute ");
                append(&mut message, nullable(name.as_deref()))?;
                append(&mut message, &[58, 32])?;
                append(&mut message, &t::callback_failure_to_string(&error)?)?;
                Err(
                    native_core_libart::native_xml_pull_parser_exception::new_message(Some(
                        &message,
                    ))?
                    .into_callback_failure(),
                )
            }
            other => other,
        }
    }
    numeric!(
        attribute_int,
        attribute_int_named,
        attribute_int_or,
        i32,
        |value| native_core_oj::native_integer_sdk_owner::parse_int_radix(value, 10)
    );
    numeric!(
        attribute_int_hex,
        attribute_int_hex_named,
        attribute_int_hex_or,
        i32,
        |value| native_core_oj::native_integer_sdk_owner::parse_int_radix(value, 16)
    );
    numeric!(
        attribute_long,
        attribute_long_named,
        attribute_long_or,
        i64,
        |value| native_core_oj::native_long_sdk_owner::parse_long_radix(value, 10)
    );
    numeric!(
        attribute_long_hex,
        attribute_long_hex_named,
        attribute_long_hex_or,
        i64,
        |value| native_core_oj::native_long_sdk_owner::parse_long_radix(value, 16)
    );
    numeric!(
        attribute_float,
        attribute_float_named,
        attribute_float_or,
        f32,
        |value| native_core_oj::native_float_parse_sdk_owner::parse_float(value)
    );
    numeric!(
        attribute_double,
        attribute_double_named,
        attribute_double_or,
        f64,
        |value| native_core_oj::native_float_parse_sdk_owner::parse_double(value)
    );
    pub fn attribute_boolean(&self, index: i32) -> Result<bool> {
        let value = self.attribute_value(index)?;
        let case = |literal: &str| {
            value.as_ref().map_or(false, |text| {
                text.len() == literal.len()
                    && text.iter().zip(literal.bytes()).all(|(&c, b)| {
                        crate::native_character_client::lower_char(crate::native_character_client::upper(
                            i32::from(c),
                        ) as u16)
                            == u16::from(b)
                    })
            })
        };
        if case("true") {
            Ok(true)
        } else if case("false") {
            Ok(false)
        } else {
            Err(self.invalid(index, nullable(value.as_deref()))?)
        }
    }
    pub fn attribute_boolean_named(
        &self,
        namespace: Option<&[u16]>,
        name: Option<&[u16]>,
    ) -> Result<bool> {
        self.attribute_boolean(self.attribute_index_or_throw(namespace, name)?)
    }
    pub fn attribute_boolean_or(
        &self,
        namespace: Option<&[u16]>,
        name: Option<&[u16]>,
        default: bool,
    ) -> Result<bool> {
        let index = self.attribute_index(namespace, name)?;
        if index == -1 {
            return Ok(default);
        }
        match self.attribute_boolean(index) {
            Ok(v) => Ok(v),
            Err(e) if t::is_exception(&e) => Ok(default),
            Err(e) => Err(e),
        }
    }
    pub fn attribute_bytes_hex(&self, index: i32) -> Result<ByteArray> {
        self.convert(index, |value| {
            let bytes = crate::native_hex_dump::hex_string_to_byte_array(value)?;
            ByteArray::from_vec(bytes).map_err(|_| t::out_of_memory_failure())
        })
    }
    pub fn attribute_bytes_base64(&self, index: i32) -> Result<ByteArray> {
        self.convert(index, |value| {
            crate::native_android_util_base64::decode_utf16(value, 2).map(|bytes| bytes.storage().clone())
        })
    }
    pub fn attribute_bytes_hex_named(
        &self,
        namespace: Option<&[u16]>,
        name: Option<&[u16]>,
    ) -> Result<ByteArray> {
        self.attribute_bytes_hex(self.attribute_index_or_throw(namespace, name)?)
    }
    pub fn attribute_bytes_base64_named(
        &self,
        namespace: Option<&[u16]>,
        name: Option<&[u16]>,
    ) -> Result<ByteArray> {
        self.attribute_bytes_base64(self.attribute_index_or_throw(namespace, name)?)
    }
    pub fn attribute_bytes_hex_or(
        &self,
        namespace: Option<&[u16]>,
        name: Option<&[u16]>,
        default: Option<ByteArray>,
    ) -> Result<Option<ByteArray>> {
        self.bytes_or(namespace, name, default, Self::attribute_bytes_hex)
    }
    pub fn attribute_bytes_base64_or(
        &self,
        namespace: Option<&[u16]>,
        name: Option<&[u16]>,
        default: Option<ByteArray>,
    ) -> Result<Option<ByteArray>> {
        self.bytes_or(namespace, name, default, Self::attribute_bytes_base64)
    }
    fn bytes_or(
        &self,
        namespace: Option<&[u16]>,
        name: Option<&[u16]>,
        default: Option<ByteArray>,
        read: fn(&Self, i32) -> Result<ByteArray>,
    ) -> Result<Option<ByteArray>> {
        let index = self.attribute_index(namespace, name)?;
        if index == -1 {
            return Ok(default);
        }
        match read(self, index) {
            Ok(value) => Ok(Some(value)),
            Err(error) if t::is_exception(&error) => Ok(default),
            Err(error) => Err(error),
        }
    }
}

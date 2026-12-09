// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! XmlUtils.ForcedTypedXmlSerializer's complete actual typed operations, folded
//! over the same FastXmlSerializer used by Xml.newFastSerializer. Raw operations
//! are direct Deref calls; no copied buffers, charset, output or wrapper state.
#![allow(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_libart::native_kxml::KXmlSerializer;
use native_core_oj::native_buffered_output_stream::ByteArray;
use crate::native_fast_xml_serializer::{Error, FastXmlSerializer};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
type Result<T, E> = std::result::Result<T, E>;
/// Original raw attribute operation used by the forced-typed specialization;
/// each concrete serializer keeps its own state and exact error carrier.
pub trait AttributeSerializer {
    type Error: From<CallbackFailure>;
    unsafe fn attribute_value(
        &self,
        ns: Option<&[u16]>,
        name: Option<&[u16]>,
        value: Option<&[u16]>,
    ) -> Result<&Self, Self::Error>;
}
impl AttributeSerializer for KXmlSerializer {
    type Error = CallbackFailure;
    unsafe fn attribute_value(
        &self,
        ns: Option<&[u16]>,
        name: Option<&[u16]>,
        value: Option<&[u16]>,
    ) -> Result<&Self, Self::Error> {
        self.attribute(ns, name, value)
    }
}
impl<'a> AttributeSerializer for Arc<FastXmlSerializer<'a>> {
    type Error = Error;
    unsafe fn attribute_value(
        &self,
        ns: Option<&[u16]>,
        name: Option<&[u16]>,
        value: Option<&[u16]>,
    ) -> Result<&Self, Self::Error> {
        self.attribute(ns, name, value)?;
        Ok(self)
    }
}
/// - serializer / member same complete FastXmlSerializer / raw and typed calls /
/// last wrapper/independent raw holder; no implicit flush or output close.
pub struct TypedSerializer<S>(pub(crate) S);
/// Same forced-typed specialization selected by Xml.newFastSerializer.
pub type TypedFastSerializer<'a> = TypedSerializer<Arc<FastXmlSerializer<'a>>>;
/// Same specialization for XmlUtils.makeTyped's actual non-typed KXml result.
pub fn make_typed_serializer<S: AttributeSerializer>(
    serializer: Option<S>,
) -> Result<TypedSerializer<S>, CallbackFailure> {
    Ok(TypedSerializer(
        serializer.ok_or_else(native_throwable_sdk::null_pointer_failure)?,
    ))
}
impl<S> std::ops::Deref for TypedSerializer<S> {
    type Target = S;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
fn utf16(value: &str) -> std::result::Result<Vec<u16>, CallbackFailure> {
    let mut out = Vec::new();
    out.try_reserve_exact(value.encode_utf16().count())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    out.extend(value.encode_utf16());
    Ok(out)
}
fn signed_hex(value: i64) -> String {
    if value < 0 {
        format!("-{:x}", value.unsigned_abs())
    } else {
        format!("{value:x}")
    }
}
impl<S: AttributeSerializer> TypedSerializer<S> {
    /// Attribute conversions precede the underlying attribute call, preserving
    /// original null/encoding/failure order and returning that same delegate.
    pub unsafe fn attribute_interned(
        &self,
        ns: Option<&[u16]>,
        name: Option<&[u16]>,
        value: Option<&[u16]>,
    ) -> Result<&S, S::Error> {
        self.0.attribute_value(ns, name, value)
    }
    pub unsafe fn attribute_bytes_hex(
        &self,
        ns: Option<&[u16]>,
        name: Option<&[u16]>,
        value: Option<&ByteArray>,
    ) -> Result<&S, S::Error> {
        let value = value.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let encoded = value.with_bytes(|v| crate::native_hex_dump::to_hex_string(Some(v)))?;
        self.0.attribute_value(ns, name, Some(&utf16(&encoded)?))
    }
    pub unsafe fn attribute_bytes_base64(
        &self,
        ns: Option<&[u16]>,
        name: Option<&[u16]>,
        value: Option<&ByteArray>,
    ) -> Result<&S, S::Error> {
        let argument =
            value.map(|v| crate::native_android_util_base64::ByteArray::from_storage(v.clone()));
        let value = crate::native_android_util_base64::encode_to_string(
            argument.as_ref(),
            crate::native_android_util_base64::NO_WRAP,
        )?;
        self.0.attribute_value(ns, name, Some(value.as_slice()))
    }
    pub unsafe fn attribute_int(
        &self,
        ns: Option<&[u16]>,
        name: Option<&[u16]>,
        value: i32,
    ) -> Result<&S, S::Error> {
        self.0
            .attribute_value(ns, name, Some(&utf16(&value.to_string())?))
    }
    pub unsafe fn attribute_int_hex(
        &self,
        ns: Option<&[u16]>,
        name: Option<&[u16]>,
        value: i32,
    ) -> Result<&S, S::Error> {
        self.0
            .attribute_value(ns, name, Some(&utf16(&signed_hex(i64::from(value)))?))
    }
    pub unsafe fn attribute_long(
        &self,
        ns: Option<&[u16]>,
        name: Option<&[u16]>,
        value: i64,
    ) -> Result<&S, S::Error> {
        self.0
            .attribute_value(ns, name, Some(&utf16(&value.to_string())?))
    }
    pub unsafe fn attribute_long_hex(
        &self,
        ns: Option<&[u16]>,
        name: Option<&[u16]>,
        value: i64,
    ) -> Result<&S, S::Error> {
        self.0
            .attribute_value(ns, name, Some(&utf16(&signed_hex(value))?))
    }
    pub unsafe fn attribute_float(
        &self,
        ns: Option<&[u16]>,
        name: Option<&[u16]>,
        value: f32,
    ) -> Result<&S, S::Error> {
        self.0.attribute_value(
            ns,
            name,
            Some(&utf16(
                &native_core_oj::native_floating_decimal::float_to_string(value.to_bits()),
            )?),
        )
    }
    pub unsafe fn attribute_double(
        &self,
        ns: Option<&[u16]>,
        name: Option<&[u16]>,
        value: f64,
    ) -> Result<&S, S::Error> {
        self.0.attribute_value(
            ns,
            name,
            Some(&utf16(
                &native_core_oj::native_floating_decimal::double_to_string(value.to_bits()),
            )?),
        )
    }
    pub unsafe fn attribute_boolean(
        &self,
        ns: Option<&[u16]>,
        name: Option<&[u16]>,
        value: bool,
    ) -> Result<&S, S::Error> {
        self.0.attribute_value(
            ns,
            name,
            Some(if value {
                &[116, 114, 117, 101]
            } else {
                &[102, 97, 108, 115, 101]
            }),
        )
    }
}
impl<S> super::copy::CopyOutput for TypedSerializer<S>
where
    S: AttributeSerializer + super::copy::CopyOutput<Error = <S as AttributeSerializer>::Error>,
{
    type Error = <S as AttributeSerializer>::Error;
    unsafe fn emit(&mut self, event: super::copy::CopyEvent<'_>) -> Result<(), Self::Error> {
        super::copy::CopyOutput::emit(&mut self.0, event)
    }
}

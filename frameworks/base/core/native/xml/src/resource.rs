// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! XmlUtils.makeTyped over Resources' original compiled XML cursor.
use android_binary_xml::AttributeValue;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_framework_resources::{CompiledResourceXml, CompiledXmlAttribute, CompiledXmlEventKind};
use native_xml::{DoubleAttributeError, Event, IntAttributeError, PullReader, TypedElement};
use std::io;

/// Owns the real XmlBlock parser, whose drop releases its reference to the cached tree.
pub struct ResourceReader(pub CompiledResourceXml);

/// Raw attributes remain uncoerced until a consumer asks for their value.
pub struct ResourceElement {
    name: String,
    attributes: Vec<CompiledXmlAttribute>,
}

impl ResourceElement {
    // TypedXmlPullParser.getAttributeIndex(null, name) accepts any namespace, first match.
    fn typed_value(&self, name: &str) -> io::Result<Option<AttributeValue>> {
        let Some(attribute) = self.attributes.iter().find(|a| a.name == name)
            else { return Ok(None); };
        // The default/unsafeBoolean overload catches the original TYPE_NULL
        // IndexOutOfBoundsException. Other Native failures are not known Exceptions.
        if attribute.raw_value.is_none() && attribute.data_type == 0 { return Ok(None); }
        attribute.xml_value().map(|value| value.map(AttributeValue::String))
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))
    }
}

impl TypedElement for ResourceElement {
    fn name(&self) -> &str {
        &self.name
    }
    fn read_utf16(&self, name: &str) -> io::Result<Option<Vec<u16>>> {
        // XmlBlock.getAttributeValue(null, name) instead requires no namespace.
        let Some(attribute) = self.attributes.iter()
            .find(|a| a.name == name && a.namespace_uri.is_none()) else { return Ok(None); };
        attribute
            .xml_value()
            .map(|s| s.map(|s| s.encode_utf16().collect()))
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))
    }
    fn integer(&self, name: &str, default: i32) -> io::Result<i32> {
        Ok(self.typed_value(name)?.and_then(|v| v.as_i32()).unwrap_or(default))
    }
    fn strict_integer(&self, name: &str) -> io::Result<i32> {
        let invalid = |error| io::Error::new(io::ErrorKind::InvalidData, error);
        let attribute = self
            .attributes
            .iter()
            .find(|a| a.name == name)
            .ok_or_else(|| invalid(IntAttributeError::Missing(name.to_owned())))?;
        let value = attribute
            .xml_value()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?
            .ok_or_else(|| invalid(IntAttributeError::InvalidAttribute(name.to_owned())))?;
        AttributeValue::String(value)
            .as_i32()
            .ok_or_else(|| invalid(IntAttributeError::InvalidAttribute(name.to_owned())))
    }
    fn double(&self, name: &str) -> io::Result<f64> {
        let invalid = |error| io::Error::new(io::ErrorKind::InvalidData, error);
        let attribute = self.attributes.iter().find(|a| a.name == name)
            .ok_or_else(|| invalid(DoubleAttributeError::Missing(name.to_owned())))?;
        let value = attribute.xml_value()
            .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?
            .ok_or_else(|| invalid(DoubleAttributeError::Missing(name.to_owned())))?;
        native_xml::double_value(name, &AttributeValue::String(value)).map_err(invalid)
    }
    fn optional_boolean(&self, name: &str) -> io::Result<Option<bool>> {
        Ok(self.typed_value(name)?.and_then(|v| v.as_bool()))
    }
}

impl PullReader for ResourceReader {
    type Element = ResourceElement;
    fn next_event(&mut self) -> io::Result<Event<ResourceElement>> {
        let error = |e: native_framework_resources::PackageResourcesError| {
            io::Error::new(io::ErrorKind::InvalidData, e)
        };
        loop {
            let event = self.0.next_event().map_err(error)?;
            match event.kind {
                CompiledXmlEventKind::StartTag => {
                    return Ok(Event::Start(ResourceElement {
                        name: event.name.ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "XmlBlock START_TAG has no name",
                            )
                        })?,
                        attributes: self.0.attributes().map_err(error)?,
                    }))
                }
                CompiledXmlEventKind::EndTag => {
                    return Ok(Event::End {
                        name: event.name.ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "XmlBlock END_TAG has no name",
                            )
                        })?,
                        depth: self.0.depth().map_err(error)? as usize,
                    })
                }
                CompiledXmlEventKind::Text => {
                    return Ok(Event::Text(event.text.unwrap_or_default()))
                }
                CompiledXmlEventKind::EndDocument => return Ok(Event::EndDocument),
                _ => {}
            }
        }
    }
}

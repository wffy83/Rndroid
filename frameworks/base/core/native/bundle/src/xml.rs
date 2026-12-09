// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/PersistableBundle.java
//   Copyright (C) 2014 The Android Open Source Project

//! PersistableBundle's XmlUtils map dialect, over the caller's existing pull cursor/writer.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{PersistableBundle, Value};
use crate::native_xml::{Event, PullReader, TypedElement, serializer::ResolvedSerializer};
use std::io;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
fn invalid(message: impl Into<String>) -> Box<dyn std::error::Error + Send + Sync> {
    Box::new(io::Error::new(io::ErrorKind::InvalidData, message.into()))
}
fn attribute(element: &impl TypedElement, name: &str) -> Result<Option<String>> {
    element.read_utf16(name)?.map(|units|
        String::from_utf16(&units).map_err(|error| invalid(error.to_string()))).transpose()
}
impl PersistableBundle {
    /// Writes map entries inside the caller's already-open tag.
    pub fn save_to_xml(&self, out: &mut ResolvedSerializer<'_>) -> Result<()> {
        for (name, value) in self.entries()? {
            let tag = match &value {
                Value::Null => "null", Value::String(_) => "string", Value::Integer(_) => "int",
                Value::Long(_) => "long", Value::Double(_) => "double", Value::Boolean(_) => "boolean",
                Value::Bundle(_) => "pbundle_as_map",
            };
            out.start_tag(tag)?;
            if matches!(&value, Value::Bundle(_)) {
                let units = name.as_ref().map(|name| name.to_utf16_vec());
                out.attribute_optional_utf16("name", units.as_deref())?;
            } else if let Some(name) = name { out.attribute("name", &name)?; }
            match value {
                Value::Null => {}, Value::String(value) => out.text(&value)?,
                Value::Integer(value) => out.attribute_int("value", value)?,
                Value::Long(value) => out.attribute_long("value", value)?,
                Value::Double(value) => out.attribute_double("value", value)?,
                Value::Boolean(value) => out.attribute_boolean("value", value)?,
                Value::Bundle(value) => value.save_to_xml(out)?,
            }
            out.end_tag(tag)?;
        }
        Ok(())
    }
    /// `outer` is the already-consumed extras/pbundle start tag. Returns with its closing
    /// tag consumed, retaining the same stream/error owner and no private parser/cache.
    pub fn restore_from_xml<R: PullReader>(input: &mut R, outer: &R::Element) -> Result<Self> {
        // The current element belongs to the caller's cursor. Only its name is needed after
        // advancing, so never retain its borrowed attribute callbacks across next_event.
        let outer_name = outer.name().to_owned();
        let result = Self::new();
        let mut has_entry = false;
        loop {
            match input.next_event()? {
                Event::Start(element) => {
                    has_entry = true;
                    let name = attribute(&element, "name")?;
                    let tag = element.name();
                    if tag == "pbundle_as_map" {
                        result.put(name.as_deref(), Value::Bundle(Self::restore_from_xml(input, &element)?))?;
                        continue;
                    }
                    let text = attribute(&element, "value")?;
                    let required = || text.as_deref().ok_or_else(|| invalid(format!("Missing value in <{tag}>")));
                    let mut value = match tag {
                        "null" => Value::Null, "string" => Value::String(String::new()),
                        "int" => Value::Integer(required()?.parse().map_err(|_| invalid("Invalid int"))?),
                        "long" => Value::Long(required()?.parse().map_err(|_| invalid("Invalid long"))?),
                        "double" => Value::Double(required()?.parse().map_err(|_| invalid("Invalid double"))?),
                        "boolean" => Value::Boolean(element.optional_boolean("value")?
                            .ok_or_else(|| invalid("Invalid boolean"))?),
                        _ => return Err(invalid(format!("Unknown tag={tag}"))),
                    };
                    loop {
                        match input.next_event()? {
                            Event::End { name, .. } if name == tag => break,
                            Event::Text(text) if tag == "string" => {
                                if let Value::String(value) = &mut value { value.push_str(&text); }
                            },
                            _ => return Err(invalid(format!("Unexpected content in <{tag}>"))),
                        }
                    }
                    result.put(name.as_deref(), value)?;
                },
                Event::End { name, .. } if name == outer_name => return Ok(result),
                Event::Text(_) => {},
                Event::EndDocument if !has_entry => return Ok(result),
                _ => return Err(invalid(format!("Expected {outer_name} end tag"))),
            }
        }
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! Intent.saveToXml and restoreFromXml used by saved tasks and activities.
#[cfg(native_framework_libcore)]
use crate::native_integer;
#[cfg(not(native_framework_libcore))]
use native_integer_client as native_integer;
use crate::native_intent::{ComponentName, Intent, java_string_hash_code};
use native_handler_runtime::CallbackFailure;
use crate::native_xml::{Attribute, Element, Event, ResolvedReader, serializer::ResolvedSerializer};
use std::{error::Error, io};

/// Writes the persisted attributes and child tags inside an open Intent element.
pub fn save_persisted_xml(intent: &Intent, output: &mut ResolvedSerializer<'_>)
    -> Result<(), Box<dyn Error + Send + Sync>> {
    for (name, field) in [
        ("action", &intent.action),
        ("data", &intent.data_uri),
        ("type", &intent.mime_type),
        ("ident", &intent.identifier),
    ] {
        if let Some(value) = field {
            output.attribute(name, value)?;
        }
    }
    if let Some(component) = &intent.component {
        output.attribute("component", &component.flatten_to_short_string())?;
    }
    output.attribute("flags", &format!("{:x}", intent.flags))?;
    if !intent.categories.is_empty() {
        // Java's ArraySet orders on the signed String hash, including categories
        // whose original insertion order differs from their hash order.
        let mut categories: Vec<_> = intent.categories.iter().collect();
        categories.sort_by_key(|value| java_string_hash_code(value));
        output.start_tag("categories")?;
        for value in categories.into_iter().rev() {
            output.attribute("category", value)?;
        }
        output.end_tag("categories")?;
    }
    Ok(())
}

/// Reads an Intent from the parser already positioned at its opening element.
pub fn restore_persisted_xml(reader: &mut ResolvedReader, element: Element)
    -> Result<Intent, CallbackFailure> {
    let mut intent = Intent::default();
    // Match the original reverse iteration and mechanical setData/setType.
    for attr in element.attributes.iter().rev() {
        match attr.name.as_str() {
            "action" => intent.action = string(attr)?,
            "data" => {
                let data = string(attr)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                intent.set_data_uri(Some(data));
            }
            "type" => intent.set_mime_type(string(attr)?),
            "ident" => intent.identifier = string(attr)?,
            "component" => {
                let component = string(attr)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                intent.component = ComponentName::unflatten(&component);
            }
            "flags" => {
                intent.flags = native_integer::parse_int_radix(
                    attr.value.as_utf16().as_deref(), 16)? as u32;
            }
            name => {
                crate::native_log_output::error(crate::native_log_output::MAIN, "Intent",
                    &format!("restoreFromXml: unknown attribute={name}"));
            }
        }
    }

    loop {
        match reader.next_event().map_err(xml_failure)? {
            Event::EndDocument => break,
            Event::End { depth, .. } if depth >= element.depth => break,
            Event::Start(child) if child.name == "categories" => {
                // Intent.addCategory ignores the attribute names.
                for attr in child.attributes.iter().rev() {
                    let value = string(attr)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    intent.add_category(value);
                }
            }
            Event::Start(child) => {
                crate::native_log_output::warning(crate::native_log_output::MAIN, "Intent",
                    &format!("restoreFromXml: unknown name={}", child.name));
                loop {
                    match reader.next_event().map_err(xml_failure)? {
                        Event::EndDocument => return Ok(intent),
                        Event::End { depth, .. } if depth <= child.depth => break,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Ok(intent)
}

fn string(attribute: &Attribute) -> Result<Option<String>, CallbackFailure> {
    attribute.value.as_utf16().map(|units| String::from_utf16(&units))
        .transpose().map_err(CallbackFailure::new)
}

fn xml_failure(error: io::Error) -> CallbackFailure {
    match crate::native_xml::into_uncaught(error) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}

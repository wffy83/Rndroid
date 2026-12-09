// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! XmlUtils operations on the existing shared Resources XmlBlock.Parser client.

#[cfg(not(native_framework_libcore))]
extern crate self as native_xml_utils_resource_cursor;

use native_system_resources_client::{XmlResourceError, XmlResourceEvent, XmlResourceParser};

/// XmlUtils.beginDocument; returns the same current start event so the caller can use its depth.
/// Syntax/root failures retain XmlPullParserException; other cursor errors pass through unchanged.
pub fn begin_document(parser: &mut XmlResourceParser, first: &str)
    -> Result<XmlResourceEvent, XmlResourceError> {
    loop {
        let event = parser.next_event()?;
        if event.event_type == 1 {
            return Err(XmlResourceError::Parser("No start tag found".to_owned()));
        }
        if event.event_type != 2 { continue; }
        let name = event.name.as_deref().ok_or_else(|| XmlResourceError::Resource(
            "NullPointerException: XmlPullParser.getName() returned null".to_owned()))?;
        if name != first {
            return Err(XmlResourceError::Parser(format!(
                "Unexpected start tag: found {name}, expected {first}")));
        }
        return Ok(event);
    }
}

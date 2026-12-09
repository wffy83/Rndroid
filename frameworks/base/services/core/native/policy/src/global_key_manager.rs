// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original Policy GlobalKeyManager constructor's Resources XML read.
//!
//! The base product currently has no `<key>` entries. A mapped key is not treated as
//! handled until the same KeyEvent/broadcast consumer is connected; an overlay that adds
//! one therefore remains an explicit unfinished branch, not a silent empty key map.

use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_system_resources_client::XmlResourceError;

const TAG: &str = "GlobalKeyManager";

#[allow(dead_code)]
pub(super) struct GlobalKeyManager {
    began_from_non_interactive: bool,
}

impl GlobalKeyManager {
    pub(super) fn new(context: &NativeApplicationContext, xml_id: u32) -> Result<Self, String> {
        let manager = Self { began_from_non_interactive: false };
        let mut parser = context.context_xml(xml_id)?;
        let root = loop {
            let event = match parser.next_event() {
                Ok(event) => event,
                Err(XmlResourceError::Parser(error)) => {
                    native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, TAG,
                        "XML parser exception reading global keys file", Some(&error));
                    return Ok(manager);
                }
                Err(XmlResourceError::Resource(error)) => return Err(error),
            };
            match event.event_type {
                2 => break event.name,
                1 => {
                    native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, TAG,
                        "XML parser exception reading global keys file: no start tag", None);
                    return Ok(manager);
                }
                _ => {}
            }
        };
        if root.as_deref() != Some("global_keys") {
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, TAG,
                "XML parser exception reading global keys file: wrong root", None);
            return Ok(manager);
        }
        // XmlPullParser.getAttributeIntValue(null, "version", 0) treats an absent or
        // unparseable version as zero, so an older/newer document is ignored.
        let version = parser.attribute_value(None, "version")?
            .and_then(|value| value.parse::<i32>().ok()).unwrap_or(0);
        if version != 1 {
            return Ok(manager);
        }
        loop {
            // XmlUtils.nextElement skips text/end tags and reaches START_TAG or END_DOCUMENT.
            let event = loop {
                let event = match parser.next_event() {
                    Ok(event) => event,
                    Err(XmlResourceError::Parser(error)) => {
                        native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, TAG,
                            "XML parser exception reading global keys file", Some(&error));
                        return Ok(manager);
                    }
                    Err(XmlResourceError::Resource(error)) => return Err(error),
                };
                if event.event_type == 2 || event.event_type == 1 {
                    break event;
                }
            };
            if event.event_type == 1 {
                return Ok(manager);
            }
            if event.name.as_deref() == Some("key") {
                return Err("GlobalKeyManager mapped KeyEvent conversion and ACTION_GLOBAL_BUTTON broadcast are unfinished".to_owned());
            }
        }
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Read-only ApexInfoList schema projection used by OverlayConfig before Zygote forks.
//! No ApexManager, Binder, process state, or overlay selection policy is owned here.

use std::io::Read;
use xml::attribute::OwnedAttribute;
use xml::reader::{EventReader, XmlEvent};

extern "C" {
    fn native_apex_info_decimal_digit(value: u16) -> i32;
}

/// Fields observed by OverlayConfig; absent and present-empty strings remain distinct.
pub struct ApexInfo {
    /// Published module name, without synthesizing a value for an absent attribute.
    pub module_name: Option<String>,
    /// Factory location used by OverlayConfig to determine partition ownership.
    pub preinstalled_module_path: Option<String>,
    /// Published active flag; the schema reader defaults an absent flag to false.
    pub is_active: bool,
}

fn validate_long(value: &str) -> Result<(), String> {
    let mut units = value.encode_utf16().peekable();
    let negative = units.peek() == Some(&45);
    if matches!(units.peek(), Some(43 | 45)) {
        units.next();
    }
    let mut result = 0_i64;
    let mut count = 0;
    for unit in units {
        let digit = unsafe { native_apex_info_decimal_digit(unit) };
        if digit < 0 {
            return Err("invalid ApexInfo long attribute".to_owned());
        }
        result = result
            .checked_mul(10)
            .and_then(|v| v.checked_sub(i64::from(digit)))
            .ok_or_else(|| "ApexInfo long attribute overflow".to_owned())?;
        count += 1;
    }
    if count == 0 || (!negative && result.checked_neg().is_none()) {
        return Err("invalid ApexInfo long attribute".to_owned());
    }
    Ok(())
}

fn info(attributes: &[OwnedAttribute]) -> Result<ApexInfo, String> {
    let attribute = |name| {
        attributes
            .iter()
            .rev()
            .find(|a| a.name.local_name == name)
            .map(|a| a.value.as_str())
    };
    // The generated Java schema reader parses these even when a consumer does not use them.
    for name in ["versionCode", "lastUpdateMillis"] {
        if let Some(value) = attribute(name) {
            validate_long(value)?;
        }
    }
    Ok(ApexInfo {
        module_name: attribute("moduleName").map(str::to_owned),
        preinstalled_module_path: attribute("preinstalledModulePath").map(str::to_owned),
        is_active: attribute("isActive")
            .map(|v| v.eq_ignore_ascii_case("true"))
            .unwrap_or(false),
    })
}

/// Parses through the root closing tag, like the original generated XmlParser/ApexInfoList.
/// Unknown child subtrees are skipped; malformed input never publishes a partial list.
pub fn read_apex_info_list(input: impl Read) -> Result<Vec<ApexInfo>, String> {
    let mut reader = EventReader::new(input);
    let mut depth = 0_usize;
    let mut result = Vec::new();
    loop {
        match reader.next().map_err(|e| e.to_string())? {
            XmlEvent::StartElement {
                name, attributes, ..
            } => {
                if depth == 0 && name.local_name != "apex-info-list" {
                    return Err("unexpected ApexInfoList root".to_owned());
                }
                if depth == 1 && name.local_name == "apex-info" {
                    result.push(info(&attributes)?);
                }
                depth += 1;
            }
            XmlEvent::EndElement { .. } => {
                depth = depth
                    .checked_sub(1)
                    .ok_or("unexpected ApexInfoList closing tag")?;
                if depth == 0 {
                    return Ok(result);
                }
            }
            XmlEvent::EndDocument => return Err("ApexInfoList is not closed".to_owned()),
            XmlEvent::Characters(value) | XmlEvent::CData(value)
                if depth == 0 && !value.trim().is_empty() =>
            {
                return Err("text before ApexInfoList root".to_owned());
            }
            _ => {}
        }
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IntentFilter.readFromXml's fields consumed by IntentResolver.match(action,type,scheme,...).
//! The caller owns XML traversal and skips each complete child tag. This projection does not
//! deserialize extras or claim the general IntentFilter XML round-trip API: that match overload
//! does not inspect extras, MIME-group names, autoVerify or static/dynamic type provenance.

use super::{DataAuthority, DataPattern, IntentFilter, PatternKind};

impl IntentFilter {
    /// Restores one direct XML child's matching fields. False denotes an unknown tag, for the
    /// original reader's diagnostic. Malformed MIME types are ignored; malformed patterns and
    /// authority ports propagate, as in the original constructor calls.
    pub fn read_xml_match_field(&mut self, tag: &str,
        attribute: impl Fn(&str) -> Option<String>) -> Result<bool, String> {
        match tag {
            "action" => { if let Some(name) = attribute("name") { self.add_action(name); } }
            "cat" => { if let Some(name) = attribute("name") { self.add_category(name); } }
            "type" | "staticType" => {
                if let Some(name) = attribute("name") { let _ = self.add_data_type(name); }
            }
            "scheme" => { if let Some(name) = attribute("name") { self.add_data_scheme(name); } }
            "auth" => {
                if let Some(host) = attribute("host") {
                    let port = attribute("port").map(|port| port.parse::<i32>()
                        .map_err(|_| format!("Invalid IntentFilter authority port {port:?}")))
                        .transpose()?.filter(|port| *port >= 0);
                    // addDataAuthority appends, unlike action/type/scheme's duplicate suppression.
                    self.authorities.push(DataAuthority { host, port });
                }
            }
            "ssp" | "path" => {
                for (name, kind) in [("literal", PatternKind::Literal),
                    ("prefix", PatternKind::Prefix), ("sglob", PatternKind::SimpleGlob),
                    ("aglob", PatternKind::AdvancedGlob), ("suffix", PatternKind::Suffix)] {
                    if let Some(value) = attribute(name) {
                        let pattern = DataPattern::new(kind, value)?;
                        if tag == "ssp" { self.scheme_specific_parts.push(pattern); }
                        else { self.paths.push(pattern); }
                        break;
                    }
                }
            }
            "group" | "extras" => {}
            _ => return Ok(false),
        }
        Ok(true)
    }
}

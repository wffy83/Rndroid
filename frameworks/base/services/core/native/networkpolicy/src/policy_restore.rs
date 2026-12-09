// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Streaming API-34 `readPolicyAL` parse of the same AtomicFile/TypedXmlPullParser.
//! The caller applies each record before requesting the next one: parse failures retain the
//! original already-applied prefix, and the deprecated allowlist is merged only after EOF.

use native_framework::native_atomic_file::AtomicFile;
use native_framework::{NetworkPolicy, RestoredFields};
use native_network_template_client::NetworkTemplate;
use native_framework::RecurrenceRule;
use native_framework::native_xml::{Element, Event, ResolvedReader};
use std::collections::BTreeSet;
use std::error::Error;
use std::fmt;
use std::io;

pub(super) enum Record {
    RootRestrictBackground(bool),
    NetworkPolicy(NetworkTemplate, NetworkPolicy),
    UidPolicy(i32, i32),
    RevokedAllowlist(i32),
    DeprecatedAllowlist(i32),
}

#[derive(Debug)]
pub(super) enum RestoreError {
    Io(io::Error),
    Attribute(&'static str),
    Value(Box<dyn Error + Send + Sync>),
    OldCycleUnpaired,
}
impl fmt::Display for RestoreError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => fmt::Display::fmt(error, out),
            Self::Attribute(name) => write!(out, "Invalid network policy XML attribute {name}"),
            Self::Value(error) => fmt::Display::fmt(error, out),
            Self::OldCycleUnpaired => {
                out.write_str("pre-v11 network policy cycle restore is unfinished")
            }
        }
    }
}
impl Error for RestoreError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Value(error) => Some(error.as_ref()),
            _ => None,
        }
    }
}
impl From<io::Error> for RestoreError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

pub(super) struct PolicyReader {
    cursor: ResolvedReader,
    version: i32,
    inside_allowlist: bool,
    allowed_uids: BTreeSet<i32>,
    allowed_after_eof: bool,
}
impl PolicyReader {
    pub(super) fn open(file: &AtomicFile) -> Result<Self, RestoreError> {
        let input = file.open_read()?;
        Ok(Self {
            cursor: ResolvedReader::from_input_stream(input)?,
            version: 1,
            inside_allowlist: false,
            allowed_uids: BTreeSet::new(),
            allowed_after_eof: false,
        })
    }

    pub(super) fn next_record(&mut self) -> Result<Option<Record>, RestoreError> {
        if self.allowed_after_eof {
            if let Some(uid) = self.allowed_uids.pop_first() {
                return Ok(Some(Record::DeprecatedAllowlist(uid)));
            }
            return Ok(None);
        }
        loop {
            match self.cursor.next_event()? {
                Event::EndDocument => {
                    self.allowed_after_eof = true;
                    return self.next_record();
                }
                Event::End { name, .. } if name == "whitelist" => {
                    self.inside_allowlist = false;
                }
                Event::Start(element) => {
                    let record = match element.name.as_str() {
                        "policy-list" => {
                            self.version = int(&element, "version")?;
                            Some(Record::RootRestrictBackground(
                                self.version >= 3 && element.boolean("restrictBackground", false),
                            ))
                        }
                        "network-policy" => Some(self.network_policy(&element)?),
                        "uid-policy" => Some(Record::UidPolicy(
                            int(&element, "uid")?,
                            int(&element, "policy")?,
                        )),
                        "app-policy" => Some(Record::UidPolicy(
                            int(&element, "appId")?,
                            int(&element, "policy")?,
                        )),
                        "whitelist" => {
                            self.inside_allowlist = true;
                            None
                        }
                        "restrict-background" if self.inside_allowlist => {
                            self.allowed_uids.insert(int(&element, "uid")?);
                            None
                        }
                        "revoked-restrict-background" if self.inside_allowlist => {
                            Some(Record::RevokedAllowlist(int(&element, "uid")?))
                        }
                        _ => None,
                    };
                    if record.is_some() {
                        return Ok(record);
                    }
                }
                Event::End { .. } | Event::Text(_) => {}
            }
        }
    }

    fn network_policy(&self, element: &Element) -> Result<Record, RestoreError> {
        let mut match_rule = int(element, "networkTemplate")?;
        let subscriber_id = element.string("subscriberId");
        let network_id = if self.version >= 9 {
            element.string("networkId")
        } else {
            None
        };
        let (subscriber_match_rule, template_metered) = if self.version >= 13 {
            (
                int(element, "subscriberIdMatchRule")?,
                int(element, "templateMetered")?,
            )
        } else if match_rule == 1 {
            match_rule = 10;
            (0, 1)
        } else {
            (0, -1)
        };
        let cycle = if self.version >= 11 {
            RecurrenceRule::from_restore(
                element.string("cycleStart").as_deref(),
                element.string("cycleEnd").as_deref(),
                element.string("cyclePeriod").as_deref(),
            )
            .map_err(|error| RestoreError::Value(Box::new(error)))?
        } else {
            // The old buildRule reads ZoneId, sClock and an actual cycle day. A generic
            // null/never replacement would corrupt upgraded on-disk policy.
            return Err(RestoreError::OldCycleUnpaired);
        };
        let warning_bytes = long(element, "warningBytes")?;
        let limit_bytes = long(element, "limitBytes")?;
        let last_limit_snooze = if self.version >= 5 {
            long(element, "lastLimitSnooze")?
        } else if self.version >= 2 {
            long(element, "lastSnooze")?
        } else {
            -1
        };
        let metered = if self.version >= 4 {
            element.boolean("metered", false)
        } else {
            match_rule == 1
        };
        let last_warning_snooze = if self.version >= 5 {
            long(element, "lastWarningSnooze")?
        } else {
            -1
        };
        let inferred = self.version >= 7 && element.boolean("inferred", false);
        let template = NetworkTemplate::from_policy_restore(
            match_rule,
            template_metered,
            subscriber_match_rule,
            subscriber_id.as_deref(),
            network_id.as_deref(),
        )
        .map_err(|error| RestoreError::Value(Box::new(error)))?;
        let policy = NetworkPolicy::from_restore(
            &template,
            &cycle,
            RestoredFields {
                warning_bytes,
                limit_bytes,
                last_warning_snooze,
                last_limit_snooze,
                metered,
                inferred,
            },
        );
        Ok(Record::NetworkPolicy(template, policy))
    }
}

fn int(element: &Element, name: &'static str) -> Result<i32, RestoreError> {
    element
        .attributes
        .iter()
        .find(|attribute| attribute.name == name)
        .and_then(|attribute| attribute.value.as_i32())
        .ok_or(RestoreError::Attribute(name))
}
fn long(element: &Element, name: &'static str) -> Result<i64, RestoreError> {
    element
        .attributes
        .iter()
        .find(|attribute| attribute.name == name)
        .and_then(|attribute| attribute.value.as_i64())
        .ok_or(RestoreError::Attribute(name))
}

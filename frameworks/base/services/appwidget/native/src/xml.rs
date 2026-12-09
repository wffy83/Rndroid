// Copyright 2026 The Android Open Source Project
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//      http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Strict, allocation-bounded readers for the AOSP AppWidget XML schemas.

use std::collections::BTreeMap;

use crate::model::{
    AppWidgetState, ComponentName, HostKey, HostRecord, PackageName, ProviderKey, ProviderRecord,
    UserId, WidgetKey, WidgetOptions, WidgetRecord, INVALID_APPWIDGET_ID,
};

pub const WIDGET_BACKUP_VERSION: u32 = 2;
pub const OWNER_STATE_VERSION: u32 = 1;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum XmlError {
    InvalidUtf8,
    Malformed(String),
    MissingAttribute(&'static str),
    InvalidNumber(&'static str),
    UnsupportedVersion(u32),
    PackageMismatch,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupProvider {
    pub component: ComponentName,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupHost {
    pub package: PackageName,
    pub host_id: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupWidget {
    pub restored_id: u32,
    pub prior_restored_id: u32,
    pub host_index: usize,
    pub provider_index: Option<usize>,
    pub options: WidgetOptions,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupDocument {
    pub package: PackageName,
    pub providers: Vec<BackupProvider>,
    pub hosts: Vec<BackupHost>,
    pub widgets: Vec<BackupWidget>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Tag {
    name: String,
    attributes: BTreeMap<String, String>,
    is_end: bool,
}

fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn unescape(value: &str) -> Result<String, XmlError> {
    let bytes = value.as_bytes();
    let mut out = String::with_capacity(value.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'&' {
            let ch = value[index..]
                .chars()
                .next()
                .ok_or_else(|| XmlError::Malformed("invalid character".to_owned()))?;
            out.push(ch);
            index += ch.len_utf8();
            continue;
        }
        let tail = &value[index..];
        let end = tail
            .find(';')
            .ok_or_else(|| XmlError::Malformed("unterminated entity".to_owned()))?;
        let entity = &tail[1..end];
        match entity {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ if entity.starts_with("#x") => {
                let value = u32::from_str_radix(&entity[2..], 16)
                    .map_err(|_| XmlError::Malformed("invalid numeric entity".to_owned()))?;
                out.push(
                    char::from_u32(value)
                        .ok_or_else(|| XmlError::Malformed("invalid numeric entity".to_owned()))?,
                );
            }
            _ if entity.starts_with('#') => {
                let value = entity[1..]
                    .parse::<u32>()
                    .map_err(|_| XmlError::Malformed("invalid numeric entity".to_owned()))?;
                out.push(
                    char::from_u32(value)
                        .ok_or_else(|| XmlError::Malformed("invalid numeric entity".to_owned()))?,
                );
            }
            _ => return Err(XmlError::Malformed("unknown entity".to_owned())),
        }
        index += end + 1;
    }
    Ok(out)
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b':' | b'.')
}

fn parse_tags(payload: &[u8]) -> Result<Vec<Tag>, XmlError> {
    let input = std::str::from_utf8(payload).map_err(|_| XmlError::InvalidUtf8)?;
    let bytes = input.as_bytes();
    let mut tags = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let Some(relative) = input[index..].find('<') else {
            if !input[index..].trim().is_empty() {
                return Err(XmlError::Malformed("text outside tag".to_owned()));
            }
            break;
        };
        if !input[index..index + relative].trim().is_empty() {
            return Err(XmlError::Malformed("unexpected text".to_owned()));
        }
        index += relative;
        if input[index..].starts_with("<!--") {
            let end = input[index + 4..]
                .find("-->")
                .ok_or_else(|| XmlError::Malformed("unterminated comment".to_owned()))?;
            index += 4 + end + 3;
            continue;
        }
        if input[index..].starts_with("<?") {
            let end = input[index + 2..]
                .find("?>")
                .ok_or_else(|| XmlError::Malformed("unterminated declaration".to_owned()))?;
            index += 2 + end + 2;
            continue;
        }
        if input[index..].starts_with("<!") {
            return Err(XmlError::Malformed("doctype is not allowed".to_owned()));
        }
        index += 1;
        let is_end = index < bytes.len() && bytes[index] == b'/';
        if is_end {
            index += 1;
        }
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let name_start = index;
        while index < bytes.len() && is_name_byte(bytes[index]) {
            index += 1;
        }
        if index == name_start {
            return Err(XmlError::Malformed("missing tag name".to_owned()));
        }
        let name = input[name_start..index].to_owned();
        let mut attributes = BTreeMap::new();
        let mut self_closing = false;
        loop {
            while index < bytes.len() && bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            if index >= bytes.len() {
                return Err(XmlError::Malformed("unterminated tag".to_owned()));
            }
            if bytes[index] == b'>' {
                index += 1;
                break;
            }
            if bytes[index] == b'/' && index + 1 < bytes.len() && bytes[index + 1] == b'>' {
                if is_end {
                    return Err(XmlError::Malformed("self-closing end tag".to_owned()));
                }
                self_closing = true;
                index += 2;
                break;
            }
            if is_end {
                return Err(XmlError::Malformed("attributes on end tag".to_owned()));
            }
            let attr_start = index;
            while index < bytes.len() && is_name_byte(bytes[index]) {
                index += 1;
            }
            if index == attr_start {
                return Err(XmlError::Malformed("invalid attribute".to_owned()));
            }
            let attr_name = input[attr_start..index].to_owned();
            while index < bytes.len() && bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            if index >= bytes.len() || bytes[index] != b'=' {
                return Err(XmlError::Malformed("attribute without value".to_owned()));
            }
            index += 1;
            while index < bytes.len() && bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            if index >= bytes.len() || !matches!(bytes[index], b'\'' | b'"') {
                return Err(XmlError::Malformed("unquoted attribute".to_owned()));
            }
            let quote = bytes[index];
            index += 1;
            let value_start = index;
            while index < bytes.len() && bytes[index] != quote {
                index += 1;
            }
            if index >= bytes.len() {
                return Err(XmlError::Malformed("unterminated attribute".to_owned()));
            }
            let value = unescape(&input[value_start..index])?;
            index += 1;
            if attributes.insert(attr_name, value).is_some() {
                return Err(XmlError::Malformed("duplicate attribute".to_owned()));
            }
        }
        if is_end {
            let expected = stack
                .pop()
                .ok_or_else(|| XmlError::Malformed("unmatched end tag".to_owned()))?;
            if expected != name {
                return Err(XmlError::Malformed("mismatched end tag".to_owned()));
            }
        } else if !self_closing {
            stack.push(name.clone());
        }
        tags.push(Tag {
            name: name.clone(),
            attributes: attributes.clone(),
            is_end,
        });
        if self_closing {
            tags.push(Tag {
                name,
                attributes: BTreeMap::new(),
                is_end: true,
            });
        }
    }
    if !stack.is_empty() {
        return Err(XmlError::Malformed("unclosed tag".to_owned()));
    }
    Ok(tags)
}

fn required<'a>(tag: &'a Tag, name: &'static str) -> Result<&'a str, XmlError> {
    tag.attributes
        .get(name)
        .map(String::as_str)
        .ok_or(XmlError::MissingAttribute(name))
}

fn decimal(tag: &Tag, name: &'static str) -> Result<u32, XmlError> {
    required(tag, name)?
        .parse::<u32>()
        .map_err(|_| XmlError::InvalidNumber(name))
}

fn hex(tag: &Tag, name: &'static str) -> Result<u32, XmlError> {
    u32::from_str_radix(required(tag, name)?.trim_start_matches("0x"), 16)
        .map_err(|_| XmlError::InvalidNumber(name))
}

fn optional_hex(tag: &Tag, name: &'static str) -> Result<Option<u32>, XmlError> {
    tag.attributes
        .get(name)
        .map(|value| {
            u32::from_str_radix(value.trim_start_matches("0x"), 16)
                .map_err(|_| XmlError::InvalidNumber(name))
        })
        .transpose()
}

fn options_from_tag(tag: &Tag) -> Result<WidgetOptions, XmlError> {
    Ok(WidgetOptions {
        min_width: optional_hex(tag, "min_width")?,
        min_height: optional_hex(tag, "min_height")?,
        max_width: optional_hex(tag, "max_width")?,
        max_height: optional_hex(tag, "max_height")?,
        host_category: optional_hex(tag, "host_category")?.filter(|value| *value != 0),
        restore_completed: tag
            .attributes
            .get("restore_completed")
            .map(|value| value == "true" || value == "1")
            .unwrap_or(false),
    })
}

fn write_options(out: &mut String, options: &WidgetOptions, include_completed: bool) {
    let values = [
        ("min_width", options.min_width.unwrap_or(0)),
        ("min_height", options.min_height.unwrap_or(0)),
        ("max_width", options.max_width.unwrap_or(0)),
        ("max_height", options.max_height.unwrap_or(0)),
        ("host_category", options.host_category.unwrap_or(0)),
    ];
    for (name, value) in values {
        out.push_str(&format!(" {name}=\"{value:x}\""));
    }
    if include_completed {
        out.push_str(&format!(
            " restore_completed=\"{}\"",
            options.restore_completed
        ));
    }
}

pub fn encode_backup(document: &BackupDocument) -> Vec<u8> {
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    out.push_str(&format!(
        "<ws version=\"{}\" pkg=\"{}\">\n",
        WIDGET_BACKUP_VERSION,
        escape(document.package.as_str())
    ));
    for (index, provider) in document.providers.iter().enumerate() {
        out.push_str(&format!(
            "  <p pkg=\"{}\" cl=\"{}\" tag=\"{:x}\"/>\n",
            escape(provider.component.package.as_str()),
            escape(&provider.component.class_name),
            index
        ));
    }
    for (index, host) in document.hosts.iter().enumerate() {
        out.push_str(&format!(
            "  <h pkg=\"{}\" id=\"{:x}\" tag=\"{:x}\"/>\n",
            escape(host.package.as_str()),
            host.host_id,
            index
        ));
    }
    for widget in &document.widgets {
        out.push_str(&format!(
            "  <g id=\"{:x}\" rid=\"{:x}\" h=\"{:x}\"",
            widget.restored_id, widget.prior_restored_id, widget.host_index
        ));
        if let Some(provider_index) = widget.provider_index {
            out.push_str(&format!(" p=\"{provider_index:x}\""));
        }
        write_options(&mut out, &widget.options, false);
        out.push_str("/>\n");
    }
    out.push_str("</ws>\n");
    out.into_bytes()
}

pub fn decode_backup(
    payload: &[u8],
    expected_package: &PackageName,
) -> Result<BackupDocument, XmlError> {
    let tags = parse_tags(payload)?;
    let root = tags
        .iter()
        .find(|tag| !tag.is_end)
        .ok_or_else(|| XmlError::Malformed("empty document".to_owned()))?;
    if root.name != "ws" {
        return Err(XmlError::Malformed("root is not ws".to_owned()));
    }
    let version = decimal(root, "version")?;
    if version > WIDGET_BACKUP_VERSION {
        return Err(XmlError::UnsupportedVersion(version));
    }
    let package =
        PackageName::parse(required(root, "pkg")?).map_err(|reason| XmlError::Malformed(reason))?;
    if &package != expected_package {
        return Err(XmlError::PackageMismatch);
    }
    let mut document = BackupDocument {
        package,
        providers: Vec::new(),
        hosts: Vec::new(),
        widgets: Vec::new(),
    };
    let mut seen_root = false;
    for tag in tags.iter().filter(|tag| !tag.is_end) {
        if !seen_root {
            seen_root = true;
            continue;
        }
        match tag.name.as_str() {
            "p" => document.providers.push(BackupProvider {
                component: ComponentName::parse(required(tag, "pkg")?, required(tag, "cl")?)
                    .map_err(XmlError::Malformed)?,
            }),
            "h" => document.hosts.push(BackupHost {
                package: PackageName::parse(required(tag, "pkg")?).map_err(XmlError::Malformed)?,
                host_id: hex(tag, "id")?,
            }),
            "g" => {
                let restored_id = hex(tag, "id")?;
                if restored_id == INVALID_APPWIDGET_ID {
                    return Err(XmlError::InvalidNumber("id"));
                }
                document.widgets.push(BackupWidget {
                    restored_id,
                    prior_restored_id: optional_hex(tag, "rid")?.unwrap_or(0),
                    host_index: hex(tag, "h")? as usize,
                    provider_index: optional_hex(tag, "p")?.map(|value| value as usize),
                    options: options_from_tag(tag)?,
                });
            }
            _ => {}
        }
    }
    for widget in &document.widgets {
        if widget.host_index >= document.hosts.len()
            || widget
                .provider_index
                .map(|index| index >= document.providers.len())
                .unwrap_or(false)
        {
            return Err(XmlError::Malformed(
                "widget tag index out of bounds".to_owned(),
            ));
        }
    }
    Ok(document)
}

/// Returns the longest complete AOSP ws/p/h/g prefix. AppWidgetServiceImpl mutates while pulling
/// XML, so a later parser/index failure does not undo earlier provider/host/widget mutations.
pub fn decode_backup_complete_prefix(
    payload: &[u8],
    expected_package: &PackageName,
) -> Option<BackupDocument> {
    let input = std::str::from_utf8(payload).ok()?;
    let root_start = input.find("<ws")?;
    let root_end = input[root_start..].find('>')? + root_start + 1;
    let mut cut_points: Vec<_> = input
        .match_indices("/>")
        .map(|(offset, marker)| offset + marker.len())
        .filter(|offset| *offset >= root_end)
        .collect();
    cut_points.push(root_end);
    cut_points.sort_unstable();
    cut_points.dedup();
    for cut in cut_points.into_iter().rev() {
        let mut candidate = input[..cut].as_bytes().to_vec();
        candidate.extend_from_slice(b"</ws>");
        if let Ok(document) = decode_backup(&candidate, expected_package) {
            return Some(document);
        }
    }
    None
}

pub fn encode_owner_state(state: &AppWidgetState, user_id: UserId) -> Vec<u8> {
    let provider_tags: BTreeMap<_, _> = state
        .providers
        .keys()
        .cloned()
        .enumerate()
        .map(|(index, key)| (key, index))
        .collect();
    let host_tags: BTreeMap<_, _> = state
        .hosts
        .keys()
        .cloned()
        .enumerate()
        .map(|(index, key)| (key, index))
        .collect();
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    out.push_str(&format!("<gs version=\"{}\">\n", OWNER_STATE_VERSION));
    for provider in state
        .providers
        .values()
        .filter(|provider| provider.key.user_id == user_id)
    {
        let tag = provider_tags[&provider.key];
        out.push_str(&format!(
            "  <p pkg=\"{}\" cl=\"{}\" tag=\"{:x}\"/>\n",
            escape(provider.key.component.package.as_str()),
            escape(&provider.key.component.class_name),
            tag
        ));
    }
    for host in state
        .hosts
        .values()
        .filter(|host| host.key.user_id == user_id)
    {
        let tag = host_tags[&host.key];
        out.push_str(&format!(
            "  <h pkg=\"{}\" id=\"{:x}\" tag=\"{:x}\"/>\n",
            escape(host.key.package.as_str()),
            host.key.host_id,
            tag
        ));
    }
    for widget in state.widgets_for_user(user_id) {
        out.push_str(&format!(
            "  <g id=\"{:x}\" rid=\"{:x}\" h=\"{:x}\"",
            widget.key.app_widget_id, widget.restored_id, host_tags[&widget.host]
        ));
        if let Some(provider) = &widget.provider {
            if let Some(tag) = provider_tags.get(provider) {
                out.push_str(&format!(" p=\"{tag:x}\""));
            }
        }
        write_options(&mut out, &widget.options, true);
        out.push_str("/>\n");
    }
    out.push_str("</gs>\n");
    out.into_bytes()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoadedWidgetState {
    pub user_id: UserId,
    pub app_widget_id: u32,
    pub restored_id: u32,
    pub host_tag: u32,
    pub provider_tag: Option<u32>,
    pub options: WidgetOptions,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DecodedProfileState {
    pub version: u32,
    pub providers: Vec<(u32, ProviderRecord)>,
    pub hosts: Vec<(u32, HostRecord)>,
    pub widgets: Vec<LoadedWidgetState>,
}

pub fn decode_owner_profile(
    payload: &[u8],
    expected_user: UserId,
) -> Result<DecodedProfileState, XmlError> {
    let tags = parse_tags(payload)?;
    let root = tags
        .iter()
        .find(|tag| !tag.is_end)
        .ok_or_else(|| XmlError::Malformed("empty state".to_owned()))?;
    if root.name != "gs" {
        return Err(XmlError::Malformed("root is not gs".to_owned()));
    }
    let version = root
        .attributes
        .get("version")
        .map(|value| {
            value
                .parse::<u32>()
                .map_err(|_| XmlError::InvalidNumber("version"))
        })
        .transpose()?
        .unwrap_or(0);
    if version > OWNER_STATE_VERSION {
        return Err(XmlError::UnsupportedVersion(version));
    }
    let mut state = DecodedProfileState {
        version,
        providers: Vec::new(),
        hosts: Vec::new(),
        widgets: Vec::new(),
    };
    let mut legacy_provider_index = 0_u32;
    let mut legacy_host_index = 0_u32;
    for tag in tags.iter().skip(1) {
        if tag.is_end {
            continue;
        }
        match tag.name.as_str() {
            "p" => {
                let key = ProviderKey {
                    user_id: expected_user,
                    component: ComponentName::parse(required(tag, "pkg")?, required(tag, "cl")?)
                        .map_err(XmlError::Malformed)?,
                };
                let record = ProviderRecord {
                    key: key.clone(),
                    uid: None,
                    available: false,
                    has_provider_info: true,
                };
                let index = optional_hex(tag, "tag")?.unwrap_or(legacy_provider_index);
                legacy_provider_index = legacy_provider_index.saturating_add(1);
                state.providers.push((index, record));
            }
            "h" => {
                let key = HostKey {
                    user_id: expected_user,
                    package: PackageName::parse(required(tag, "pkg")?)
                        .map_err(XmlError::Malformed)?,
                    host_id: hex(tag, "id")?,
                };
                let record = HostRecord {
                    key: key.clone(),
                    uid: None,
                    available: false,
                };
                let index = optional_hex(tag, "tag")?.unwrap_or(legacy_host_index);
                legacy_host_index = legacy_host_index.saturating_add(1);
                state.hosts.push((index, record));
            }
            "g" => {
                let app_widget_id = hex(tag, "id")?;
                if app_widget_id == INVALID_APPWIDGET_ID {
                    return Err(XmlError::InvalidNumber("id"));
                }
                state.widgets.push(LoadedWidgetState {
                    user_id: expected_user,
                    app_widget_id,
                    restored_id: optional_hex(tag, "rid")?.unwrap_or(0),
                    host_tag: hex(tag, "h")?,
                    provider_tag: optional_hex(tag, "p")?,
                    options: options_from_tag(tag)?,
                });
            }
            _ => {}
        }
    }
    Ok(state)
}

pub fn decode_owner_state(
    payload: &[u8],
    expected_user: UserId,
) -> Result<AppWidgetState, XmlError> {
    let profile = decode_owner_profile(payload, expected_user)?;
    let mut state = AppWidgetState::default();
    let providers: BTreeMap<_, _> = profile.providers.into_iter().collect();
    let hosts: BTreeMap<_, _> = profile.hosts.into_iter().collect();
    for (_, provider) in &providers {
        state
            .providers
            .insert(provider.key.clone(), provider.clone());
    }
    for (_, host) in &hosts {
        state.hosts.insert(host.key.clone(), host.clone());
    }
    for loaded in profile.widgets {
        let host = hosts
            .get(&loaded.host_tag)
            .ok_or_else(|| XmlError::Malformed("unknown host tag".to_owned()))?
            .key
            .clone();
        let provider = loaded
            .provider_tag
            .map(|tag| {
                providers
                    .get(&tag)
                    .map(|provider| provider.key.clone())
                    .ok_or_else(|| XmlError::Malformed("unknown provider tag".to_owned()))
            })
            .transpose()?;
        let key = WidgetKey {
            host_user_id: host.user_id,
            app_widget_id: loaded.app_widget_id,
        };
        state.widgets.insert(
            key.clone(),
            WidgetRecord {
                key,
                restored_id: loaded.restored_id,
                host,
                provider,
                options: loaded.options,
            },
        );
        state.observe_app_widget_id(expected_user, loaded.app_widget_id);
    }
    state.next_app_widget_ids.entry(expected_user).or_insert(1);
    state.loaded_users.insert(expected_user);
    Ok(state)
}

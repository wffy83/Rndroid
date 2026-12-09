// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Locale-selected KeyboardTextsTable and original KeySpec string operations.
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use native_system_resources_client::{ResourceReadError, Resources};

include!(concat!(env!("OUT_DIR"), "/native_latinime_keyboard_texts.rs"));

type TextTable = &'static [(&'static str, &'static str)];

pub(super) struct KeyboardTexts<'a> {
    resources: &'a Resources,
    package: &'a str,
    locale: &'a LocaleValue,
    resource_has_locale: bool,
    selected: TextTable,
    default: TextTable,
}

impl<'a> KeyboardTexts<'a> {
    pub(super) fn new(resources: &'a Resources, package: &'a str, locale: &'a LocaleValue)
        -> Result<Self, CallbackFailure> {
        let name = String::from_utf16_lossy(&locale.locale_string().map_err(|message|
            CallbackFailure::new(std::io::Error::other(message)))?);
        let language = String::from_utf16_lossy(&locale.language().map_err(CallbackFailure::new)?);
        let default = locale_table("").ok_or_else(|| failure("KeyboardTextsTable has no default"))?;
        let selected = locale_table(&name).or_else(|| locale_table(&language)).unwrap_or(default);
        Ok(Self { resources, package, locale, resource_has_locale: name != "zz", selected, default })
    }

    pub(super) fn resolve(&self, value: Option<String>) -> Result<Option<String>, CallbackFailure> {
        let Some(mut value) = value.filter(|value| !value.is_empty()) else { return Ok(None); };
        // A backslash protects the following character through reference expansion;
        // KeySpecParser removes it only when reading a label, code or output text.
        for _ in 1..10 {
            let mut expanded = String::new();
            let mut substituted = false;
            let mut remaining = value.as_str();
            while !remaining.is_empty() {
                if let Some((name, resource)) = remaining.strip_prefix("!text/").map(|name| (name, false))
                    .or_else(|| remaining.strip_prefix("!string/").map(|name| (name, true))) {
                    let length = name.bytes().take_while(|byte|
                        byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'_').count();
                    let (name, rest) = name.split_at(length);
                    if resource {
                        let locale = self.resource_has_locale.then_some(self.locale);
                        let text = super::run_in_locale::run(self.resources, locale, |resources| {
                            let id = resources.named_identifier(name, "string", self.package)
                                .map_err(ResourceReadError::into_callback_failure)?;
                            resources.string(id).map_err(ResourceReadError::into_callback_failure)
                        })?;
                        expanded.push_str(&text);
                    } else {
                        let text = text_value(self.selected, name).or_else(|| text_value(self.default, name))
                            .ok_or_else(|| failure(&format!("Unknown keyboard text {name}")))?;
                        expanded.push_str(text);
                    }
                    remaining = rest;
                    substituted = true;
                } else {
                    let mut chars = remaining.chars();
                    let character = chars.next().expect("nonempty reference text");
                    expanded.push(character);
                    if character == '\\' {
                        if let Some(escaped) = chars.next() { expanded.push(escaped); }
                    }
                    remaining = chars.as_str();
                }
            }
            if !substituted { return Ok((!value.is_empty()).then_some(value)); }
            value = expanded;
        }
        Err(failure("Too many !text/ or !string/ reference indirections"))
    }
}

fn locale_table(locale: &str) -> Option<TextTable> {
    TABLES.binary_search_by_key(&locale, |(name, _)| *name).ok().map(|index| TABLES[index].1)
}

fn text_value(table: TextTable, name: &str) -> Option<&'static str> {
    table.binary_search_by_key(&name, |(name, _)| *name).ok().map(|index| table[index].1)
}

pub(super) const CODE_OUTPUT_TEXT: i32 = -4;
pub(super) const CODE_UNSPECIFIED: i32 = -15;

pub(super) fn parse_code(text: &str) -> Result<i32, CallbackFailure> {
    if let Some(hex) = text.strip_prefix("0x") {
        return i32::from_str_radix(hex, 16).map_err(|_| failure(&format!("Invalid key code {text}")));
    }
    let Some(name) = text.strip_prefix("!code/") else { return Ok(CODE_UNSPECIFIED); };
    Ok(match name {
        "key_tab" => 9,
        "key_enter" => 10,
        "key_space" => 32,
        "key_shift" => -1,
        "key_capslock" => -2,
        "key_switch_alpha_symbol" => -3,
        "key_output_text" => CODE_OUTPUT_TEXT,
        "key_delete" => -5,
        "key_settings" => -6,
        "key_shortcut" => -7,
        "key_action_next" => -8,
        "key_action_previous" => -9,
        "key_language_switch" => -10,
        "key_emoji" => -11,
        "key_shift_enter" => -12,
        "key_alpha_from_emoji" => -14,
        "key_unspecified" => CODE_UNSPECIFIED,
        _ => return Err(failure(&format!("Unknown key code {name}"))),
    })
}

#[derive(Clone, Default)]
pub(super) struct KeySpec {
    pub label: Option<String>,
    pub icon: Option<String>,
    pub code: i32,
    pub output: Option<String>,
}

impl KeySpec {
    pub(super) fn parse(text: &str) -> Result<Self, CallbackFailure> {
        let label_end = separator(text);
        if label_end == Some(0) { return Err(failure("Empty key label")); }
        let (label, suffix) = label_end.map_or((text, None), |index| (&text[..index], Some(&text[index + 1..])));
        if suffix.is_some_and(|value| separator(value).is_some()) {
            return Err(failure(&format!("Multiple separators in key spec {text}")));
        }
        let icon = label.strip_prefix("!icon/").map(str::to_owned);
        let label = icon.is_none().then(|| unescape(label)).filter(|label| !label.is_empty());
        let (code, output) = match suffix {
            Some(suffix) if suffix.starts_with("!code/") || suffix.starts_with("0x") =>
                (parse_code(suffix)?, None),
            Some(suffix) => code_or_output(unescape(suffix))?,
            None => code_or_output(label.clone().ok_or_else(|| failure(&format!("Empty key label: {text}")))?)?,
        };
        Ok(Self { label, icon, code, output })
    }
}

fn separator(text: &str) -> Option<usize> {
    let mut escaped = false;
    for (index, character) in text.char_indices() {
        if escaped { escaped = false; }
        else if character == '\\' { escaped = true; }
        else if character == '|' && text.len() != 1 { return Some(index); }
    }
    None
}

fn unescape(text: &str) -> String {
    let mut chars = text.chars();
    let mut output = String::new();
    while let Some(character) = chars.next() {
        if character == '\\' {
            output.push(chars.next().unwrap_or(character));
        } else { output.push(character); }
    }
    output
}

fn code_or_output(value: String) -> Result<(i32, Option<String>), CallbackFailure> {
    let mut characters = value.chars();
    let first = characters.next().ok_or_else(|| failure("Empty key output"))?;
    Ok(if characters.next().is_none() { (first as i32, None) }
        else { (CODE_OUTPUT_TEXT, Some(value)) })
}

pub(super) fn parse_grid_code(value: &str, sdk: i32) -> Result<Option<KeySpec>, CallbackFailure> {
    let mut parts = value.split('|');
    let label = parts.next().unwrap_or_default();
    let code = parts.next().filter(|value| !value.is_empty()).unwrap_or(label);
    let required = parts.next().and_then(|value| value.parse::<i32>().ok()).unwrap_or(0);
    let text = |value: &str| value.split(',').map(|value| {
        u32::from_str_radix(value, 16).ok().and_then(char::from_u32)
            .ok_or_else(|| failure(&format!("Invalid grid character {value}")))
    }).collect::<Result<String, CallbackFailure>>();
    let label = text(label)?;
    let (code, output) = if code.contains(',') { (CODE_OUTPUT_TEXT, Some(text(code)?)) }
        else { (i32::from_str_radix(code, 16).map_err(|_| failure("Invalid grid code"))?, None) };
    Ok((sdk >= required).then_some(KeySpec { label: Some(label), icon: None, code, output }))
}

pub(super) fn more_key_specs<'a>(main: Option<&'a str>, additional: Option<&'a str>, columns: i32)
    -> (Vec<&'a str>, i32) {
    let mut entries = split_specs(main);
    let mut flags = columns;
    for (prefix, mode) in [("!autoColumnOrder!", 0x100), ("!fixedColumnOrder!", 0x300)] {
        let mut selected = None;
        entries.retain(|entry| {
            if let Some(number) = entry.strip_prefix(prefix) {
                if selected.is_none() { selected = number.parse::<i32>().ok(); }
                false
            } else { true }
        });
        if let Some(count) = selected.filter(|count| *count > 0) { flags = mode | (count & 0xff); }
    }
    for (name, mask) in [("!hasLabels!", 0x4000_0000), ("!needsDividers!", 0x2000_0000),
        ("!noPanelAutoMoreKey!", 0x1000_0000)] {
        let count = entries.len();
        entries.retain(|entry| *entry != name);
        if entries.len() != count { flags |= mask; }
    }
    let mut additions = split_specs(additional).into_iter();
    let mut result = Vec::new();
    if !entries.contains(&"%") { result.extend(&mut additions); }
    for entry in entries {
        if entry == "%" { result.extend(additions.next()); }
        else { result.push(entry); }
    }
    result.extend(additions);
    (result, flags)
}

fn split_specs(value: Option<&str>) -> Vec<&str> {
    let mut result = Vec::new();
    if let Some(value) = value {
        let mut start = 0;
        let mut escaped = false;
        for (index, character) in value.char_indices() {
            if escaped { escaped = false; }
            else if character == '\\' { escaped = true; }
            else if character == ',' {
                if index != start { result.push(&value[start..index]); }
                start = index + 1;
            }
        }
        if start < value.len() { result.push(&value[start..]); }
    }
    result
}

pub(super) fn failure(message: &str) -> CallbackFailure {
    native_throwable_sdk::runtime_exception_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}

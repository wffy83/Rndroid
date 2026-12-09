// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/keyboard/KeyboardLayoutSet.java
// Copyright (C) 2011 The Android Open Source Project

//! KeyboardLayoutSet's resource lookup, mode selection and per-subtype geometry.
use native_application_abi::SharedReference;
use native_handler_runtime::CallbackFailure;
use native_input_method_service_client::EditorInfo;
use native_system_resources_client::{ResourceReadError, Resources, XmlResourceParser};
use once_cell::sync::Lazy;
use std::{collections::BTreeMap, sync::{Arc, Mutex}};
use super::{resource_ids as r, rich_imm::RichIMM, rich_subtype::RichSubtype, settings_values::SettingsValues};
#[allow(dead_code)] // Original slots; no concrete Keyboard/Key lookup consumer yet.
struct Caches {
    keyboards: Vec<(SharedReference, SharedReference)>,
    unique_keys: Vec<(SharedReference, SharedReference)>,
    unique_keys_enabled: bool,
    forcible: [Option<SharedReference>; 4],
    subtype_scripts: Vec<(SharedReference, i32)>,
}
static CACHES: Lazy<Mutex<Caches>> = Lazy::new(|| Mutex::new(Caches {
    keyboards: Vec::new(), unique_keys: Vec::new(), unique_keys_enabled: false,
    forcible: [None, None, None, None], subtype_scripts: Vec::new(),
}));
pub(crate) fn on_keyboard_theme_changed() {
    clear_keyboard_cache();
}
pub(crate) fn on_system_locale_changed() {
    clear_keyboard_cache();
}
fn clear_keyboard_cache() {
    let keyboards = std::mem::take(&mut CACHES.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).keyboards);
    drop(keyboards);
    let keys = std::mem::take(&mut CACHES.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).unique_keys);
    drop(keys);
}

const ALPHABET: i32 = 0;
const SYMBOLS: i32 = 5;
const PHONE: i32 = 7;
const PHONE_SYMBOLS: i32 = 8;
const NUMBER: i32 = 9;
const SCRIPT_LATIN: i32 = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyboardMode {
    Text,
    Url,
    Email,
    Im,
    Phone,
    Number,
    Date,
    Time,
    DateTime,
}
impl KeyboardMode {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Text => "text", Self::Url => "url", Self::Email => "email", Self::Im => "im",
            Self::Phone => "phone", Self::Number => "number", Self::Date => "date", Self::Time => "time",
            Self::DateTime => "datetime",
        }
    }
    fn for_editor(info: Option<&EditorInfo>) -> Self {
        let input = info.map_or(0, EditorInfo::input_type);
        let variation = input & 0xff0;
        match input & 0xf {
            2 => Self::Number,
            3 => Self::Phone,
            4 => match variation {
                0x10 => Self::Date,
                0x20 => Self::Time,
                _ => Self::DateTime,
            },
            1 => match variation {
                0x10 => Self::Url,
                0x20 | 0xd0 => Self::Email,
                0x30 => Self::Im,
                _ => Self::Text,
            },
            _ => Self::Text,
        }
    }

    fn element(self, base: i32) -> i32 {
        match self {
            Self::Phone if base == SYMBOLS => PHONE_SYMBOLS,
            Self::Phone => PHONE,
            Self::Number | Self::Date | Self::Time | Self::DateTime => NUMBER,
            _ => base,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Element {
    xml: u32,
    proximity: bool,
    split: bool,
    redundant_more_keys: bool,
}

pub(crate) struct KeyboardLayoutSet {
    elements: BTreeMap<i32, Element>,
    mode: KeyboardMode,
    script: i32,
    subtype: Arc<RichSubtype>,
    width: i32,
    height: i32,
    layout_name: String,
    editor: KeyboardEditor,
}

#[derive(Clone)]
struct KeyboardEditor {
    ime_action: i32,
    action_label: Option<String>,
    navigate_next: bool,
    navigate_previous: bool,
    password: bool,
    no_settings_key: bool,
    voice_key: bool,
    language_key: bool,
    multi_line: bool,
}
impl KeyboardLayoutSet {
    pub(crate) fn build(resources: &Resources, package: &str, manager: &RichIMM,
        editor: Option<&EditorInfo>, settings: &SettingsValues, user_unlocked: bool) -> Result<Arc<Self>, CallbackFailure> {
        let (width, height) = keyboard_geometry(resources, settings)?;
        let mut subtype = manager.current_subtype()?;
        let force_ascii = editor.is_some_and(|editor| editor.ime_options() & i32::MIN != 0)
            || editor.is_some_and(|editor| has_private_option(editor, package, "forceAscii"));
        if force_ascii && !subtype.raw.is_ascii_capable() {
            subtype = RichSubtype::get(None, manager)?;
        }
        let layout_name = String::from_utf16_lossy(&super::rich_imm::keyboard_layout(&subtype.raw)?);
        let name = format!("keyboard_layout_set_{layout_name}");
        let full_name = resources.resource_name(r::KEYBOARD_LAYOUT_SET_QWERTY)
            .map_err(ResourceReadError::into_callback_failure)?;
        let resource_package = full_name.split_once(':').map(|(package, _)| package)
            .ok_or_else(|| super::latin_ime::invariant("keyboard XML resource name omitted its package"))?;
        let xml = resources.named_identifier(&name, "xml", resource_package)
            .map_err(ResourceReadError::into_callback_failure)?;
        let mut parser = resources.xml(xml).map_err(ResourceReadError::into_callback_failure)?;
        let result = read_layout_set(resources, &mut parser);
        parser.close();
        let (elements, script) = result?;
        let mode = KeyboardMode::for_editor(editor);
        let ime_options = editor.map_or(0, EditorInfo::ime_options);
        let input_type = editor.map_or(0, EditorInfo::input_type);
        let action_label = editor.and_then(EditorInfo::action_label).map(|value| String::from_utf16_lossy(&value));
        let ime_action = if ime_options & 0x4000_0000 != 0 { 1 }
            else if action_label.is_some() { 256 } else { ime_options & 0xff };
        let no_settings_key = !user_unlocked || editor.is_some_and(|info| has_private_option(info, package, "noSettingsKey"));
        let fields = KeyboardEditor {
            ime_action, action_label,
            navigate_next: ime_options & 0x0800_0000 != 0 || ime_action == 5,
            navigate_previous: ime_options & 0x0400_0000 != 0 || ime_action == 7,
            password: matches!(input_type & 0xfff, 0x81 | 0xe1 | 0x91 | 0x12),
            no_settings_key,
            voice_key: settings.shows_voice_input,
            language_key: settings.shows_language_switch && manager.has_multiple_keyboards(settings.includes_other_imes)?,
            multi_line: input_type & 0x20000 != 0,
        };
        Ok(Arc::new(Self { elements, mode, script, subtype, width, height, layout_name, editor: fields }))
    }

    pub(crate) fn script(&self) -> i32 { self.script }

    pub(crate) fn select_keyboard(&self, element: i32, enable_split: bool)
        -> Result<KeyboardLayout, CallbackFailure> {
        let element = self.mode.element(element);
        let spec = self.elements.get(&element).or_else(|| self.elements.get(&ALPHABET))
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(KeyboardLayout { element, mode: self.mode, xml: spec.xml,
            proximity: spec.proximity, split: spec.split && enable_split,
            redundant_more_keys: spec.redundant_more_keys, subtype: self.subtype.clone(),
            width: self.width, height: self.height, layout_name: self.layout_name.clone(),
            ime_action: self.editor.ime_action, action_label: self.editor.action_label.clone(),
            navigate_next: self.editor.navigate_next, navigate_previous: self.editor.navigate_previous,
            password: self.editor.password, no_settings_key: self.editor.no_settings_key,
            voice_key: self.editor.voice_key, language_key: self.editor.language_key,
            multi_line: self.editor.multi_line })
    }
}

/// Parameters of the same KeyboardId and selected KeyboardBuilder resource.
pub(crate) struct KeyboardLayout {
    pub(crate) element: i32,
    pub(crate) mode: KeyboardMode,
    pub(crate) xml: u32,
    pub(crate) proximity: bool,
    pub(crate) split: bool,
    pub(crate) redundant_more_keys: bool,
    pub(crate) subtype: Arc<RichSubtype>,
    pub(crate) width: i32,
    pub(crate) height: i32,
    pub(super) layout_name: String,
    pub(super) ime_action: i32,
    pub(super) action_label: Option<String>,
    pub(super) navigate_next: bool,
    pub(super) navigate_previous: bool,
    pub(super) password: bool,
    pub(super) no_settings_key: bool,
    pub(super) voice_key: bool,
    pub(super) language_key: bool,
    pub(super) multi_line: bool,
}
impl KeyboardLayout {
    pub(super) fn element_name(&self) -> String {
        const NAMES: &[&str] = &["alphabet", "alphabetManualShifted", "alphabetAutomaticShifted",
            "alphabetShiftLocked", "alphabetShiftLockShifted", "symbols", "symbolsShifted",
            "phone", "phoneSymbols", "number", "emojiRecents"];
        match self.element {
            0..=10 => NAMES[self.element as usize].to_owned(),
            11..=26 => format!("emojiCategory{}", self.element - 10),
            element => format!("unknown<{element}>"),
        }
    }
}

fn has_private_option(editor: &EditorInfo, package: &str, option: &str) -> bool {
    let Some(raw) = editor.private_ime_options() else { return false; };
    let name: Vec<_> = format!("{package}.{option}").encode_utf16().collect();
    raw.split(|&value| value == u16::from(b',')).any(|value| value == name)
}

fn read_layout_set(resources: &Resources, parser: &mut XmlResourceParser)
    -> Result<(BTreeMap<i32, Element>, i32), CallbackFailure> {
    let mut elements = BTreeMap::new();
    let mut script = SCRIPT_LATIN;
    loop {
        let event = parser.next_event_classified().map_err(ResourceReadError::into_callback_failure)?;
        if event.event_type == 1 { break; }
        if event.event_type != 2 { continue; }
        if event.name.as_deref() != Some("KeyboardLayoutSet") {
            return Err(layout_error("expected KeyboardLayoutSet", event.name.as_deref()));
        }
        loop {
            let element = parser.next_event_classified().map_err(ResourceReadError::into_callback_failure)?;
            if element.event_type == 1 { return Ok((elements, script)); }
            if element.event_type == 3 {
                if element.name.as_deref() != Some("KeyboardLayoutSet") {
                    return Err(layout_error("expected end of KeyboardLayoutSet", element.name.as_deref()));
                }
                break;
            }
            if element.event_type != 2 { continue; }
            match element.name.as_deref() {
                Some("Element") => {
                    let mut array = resources.obtain_attributes(parser, &r::KEYBOARD_LAYOUT_SET_ELEMENT)?;
                    let result = (|| {
                        if !array.has_value(r::ELEMENT_NAME)? || !array.has_value(r::ELEMENT_KEYBOARD)? {
                            return Err(layout_error("Element requires elementName and elementKeyboard", Some("Element")));
                        }
                        read_end(parser, "Element")?;
                        let name = array.get_int_classified(r::ELEMENT_NAME, 0)?;
                        let xml = array.get_resource_id_classified(r::ELEMENT_KEYBOARD, 0)? as u32;
                        let proximity = array.get_boolean_classified(r::ELEMENT_PROXIMITY, false)?;
                        let split = array.get_boolean_classified(r::ELEMENT_SPLIT_LAYOUT, false)?;
                        let redundant_more_keys = array.get_boolean_classified(r::ELEMENT_REDUNDANT_MORE_KEYS, true)?;
                        Ok((name, Element { xml, proximity, split, redundant_more_keys }))
                    })();
                    array.recycle_classified()?;
                    let (name, element) = result?;
                    elements.insert(name, element);
                }
                Some("Feature") => {
                    let mut array = resources.obtain_attributes(parser, &r::KEYBOARD_LAYOUT_SET_FEATURE)?;
                    let result = (|| -> Result<i32, CallbackFailure> {
                        let script = array.get_int_classified(r::FEATURE_SCRIPT, -1)?;
                        read_end(parser, "Feature")?;
                        Ok(script)
                    })();
                    array.recycle_classified()?;
                    script = result?;
                }
                name => return Err(layout_error("unexpected KeyboardLayoutSet child", name)),
            }
        }
    }
    Ok((elements, script))
}

fn read_end(parser: &mut XmlResourceParser, expected: &str) -> Result<(), CallbackFailure> {
    let event = parser.next_event_classified().map_err(ResourceReadError::into_callback_failure)?;
    if event.event_type == 3 && event.name.as_deref() == Some(expected) { return Ok(()); }
    Err(layout_error("expected the closing keyboard-layout tag", event.name.as_deref()))
}

fn layout_error(problem: &str, tag: Option<&str>) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&format!(
        "{problem}: {}", tag.unwrap_or("null")).encode_utf16().collect::<Vec<_>>()))
}

fn keyboard_geometry(resources: &Resources, settings: &SettingsValues)
    -> Result<(i32, i32), CallbackFailure> {
    let metrics = resources.display_metrics()?;
    let width = metrics.width_pixels();
    let height = metrics.height_pixels();
    let resource_error = ResourceReadError::into_callback_failure;
    let override_height = super::resource_utils::device_override_value(resources, r::KEYBOARD_HEIGHTS, None)?;
    let normal = match override_height.as_deref().filter(|value| !value.is_empty()) {
        Some(value) => {
            let units = value.encode_utf16().collect::<Vec<_>>();
            native_float_parse_client::parse_float(Some(&units))? * metrics.density()
        }
        None => resources.dimension_float(r::CONFIG_DEFAULT_KEYBOARD_HEIGHT).map_err(resource_error)?,
    };
    let max = resources.fraction(r::CONFIG_MAX_KEYBOARD_HEIGHT, height, height).map_err(resource_error)?;
    let mut min = resources.fraction(r::CONFIG_MIN_KEYBOARD_HEIGHT, height, height).map_err(resource_error)?;
    if min < 0.0 {
        min = -resources.fraction(r::CONFIG_MIN_KEYBOARD_HEIGHT, width, width).map_err(resource_error)?;
    }
    let height = normal.min(max).max(min) as i32;
    let height = if settings.resize_keyboard { (height as f32 * settings.keyboard_height) as i32 } else { height };
    Ok((width, height))
}

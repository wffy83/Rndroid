// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/keyboard/internal/KeyboardBuilder.java
// Copyright (C) 2012 The Android Open Source Project

//! Original LatinIME KeyboardBuilder/KeyboardRow and key geometry.
use std::collections::BTreeMap;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ResourceReadError, Resources, Theme, ThemedTypedArray,
    XmlResourceParser, UnthemedTypedArray};
use super::{keyboard_layout_set::KeyboardLayout, keyboard_text::{KeyboardTexts, KeySpec, parse_code,
    CODE_OUTPUT_TEXT, CODE_UNSPECIFIED, failure}, resource_ids as r};

#[derive(Clone, Copy, Debug)]
pub(super) struct Bounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

pub(super) struct Key {
    pub spec: Option<KeySpec>,
    pub draw_bounds: Bounds,
    pub hit_box: Bounds,
    pub label_flags: i32,
    pub action_flags: i32,
    pub background: i32,
    pub hint: Option<String>,
    pub more_keys: Vec<KeySpec>,
    pub more_keys_flags: i32,
    pub visual_insets: (i32, i32),
    pub alt_code: i32,
    pub disabled_icon: Option<String>,
}

pub(super) struct Keyboard {
    pub element: i32,
    pub width: i32,
    pub height: i32,
    pub top_padding: i32,
    pub keys: Vec<Key>,
    pub icons: BTreeMap<&'static str, native_drawable_client::class_abi::DrawableValue>,
    pub more_keys_template: u32,
    pub touch_correction: Vec<Option<String>>,
}

impl Keyboard {
    pub(super) fn key_at(&self, x: i32, y: i32) -> Option<usize> {
        self.keys.iter().position(|key| {
            let b = key.hit_box;
            key.spec.is_some() && (b.left..b.right).contains(&x) && (b.top..b.bottom).contains(&y)
        })
    }
}

struct Geometry {
    base_width: i32,
    base_height: i32,
    vertical_gap: i32,
    horizontal_gap: i32,
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
    default_key_width: f32,
    default_row_height: f32,
    max_more_keys_columns: i32,
}

#[derive(Clone, Copy)]
struct RowAttributes {
    key_width: f32,
    label_flags: i32,
    background: i32,
}

impl RowAttributes {
    fn override_with(self, array: &UnthemedTypedArray, width: i32) -> Result<Self, CallbackFailure> {
        Ok(Self {
            key_width: fraction(array, r::KEY_KEY_WIDTH, width, self.key_width)?,
            label_flags: self.label_flags | array.get_int_classified(r::KEY_KEY_LABEL_FLAGS, 0)?,
            background: array.get_int_classified(r::KEY_BACKGROUND_TYPE, self.background)?,
        })
    }
}

struct Row {
    x: f32,
    height: i32,
    defaults: RowAttributes,
    last_key: Option<usize>,
}

#[derive(Clone, Default)]
struct KeyStyle {
    // Explicit @empty resolves to None and still overrides an inherited value.
    texts: BTreeMap<usize, Option<String>>,
    integers: BTreeMap<usize, i32>,
    label_flags: i32,
    action_flags: i32,
}

impl KeyStyle {
    fn overlay(&mut self, array: &UnthemedTypedArray, texts: &KeyboardTexts<'_>) -> Result<(), CallbackFailure> {
        for index in [r::KEY_KEY_SPEC, r::KEY_KEY_HINT_LABEL, r::KEY_MORE_KEYS,
            r::KEY_ADDITIONAL_MORE_KEYS, r::KEY_KEY_ICON_DISABLED, r::KEY_ALT_CODE] {
            if array.has_value(index)? {
                self.texts.insert(index, texts.resolve(array.get_string_classified(index)?)?);
            }
        }
        for index in [r::KEY_BACKGROUND_TYPE, r::KEY_MAX_MORE_KEYS_COLUMN] {
            if array.has_value(index)? {
                self.integers.insert(index, array.get_int_classified(index, 0)?);
            }
        }
        self.label_flags |= array.get_int_classified(r::KEY_KEY_LABEL_FLAGS, 0)?;
        self.action_flags |= array.get_int_classified(r::KEY_KEY_ACTION_FLAGS, 0)?;
        Ok(())
    }

    fn text(&self, index: usize) -> Option<String> { self.texts.get(&index).cloned().flatten() }

    fn integer(&self, index: usize, default: i32) -> i32 {
        self.integers.get(&index).copied().unwrap_or(default)
    }
}

struct Builder<'a> {
    resources: &'a Resources,
    layout: &'a KeyboardLayout,
    texts: KeyboardTexts<'a>,
    keyboard: Keyboard,
    geometry: Geometry,
    theme_id: i32,
    styles: BTreeMap<String, KeyStyle>,
    row: Option<Row>,
    y: i32,
    top_edge: bool,
}

pub(super) fn load(resources: &Resources, theme: &Theme, layout: &KeyboardLayout, package: &str)
    -> Result<Keyboard, CallbackFailure> {
    with_xml(resources, layout.xml, |parser| {
        root(parser, "Keyboard")?;
        let mut attrs = theme.obtain_styled_attributes_xml_classified(parser, &r::KB,
            r::KEYBOARD_STYLE_ATTR, r::KEYBOARD_STYLE)?;
        let result = Builder::new(resources, layout, package, parser, &attrs);
        attrs.recycle_classified()?;
        let mut builder = result?;
        builder.read_content(parser, "Keyboard", false)?;
        if !layout.redundant_more_keys { builder.remove_redundant_more_keys(); }
        let g = &builder.geometry;
        builder.keyboard.height = builder.keyboard.height.max(builder.y - g.vertical_gap + g.bottom);
        Ok(builder.keyboard)
    })
}

impl<'a> Builder<'a> {
    fn new(resources: &'a Resources, layout: &'a KeyboardLayout, package: &'a str,
        parser: &mut XmlResourceParser, attrs: &ThemedTypedArray) -> Result<Self, CallbackFailure> {
        let (width, height) = (layout.width, layout.height);
        let top = styled_fraction(attrs, r::KB_KEYBOARD_TOP_PADDING, height)? as i32;
        let bottom = styled_fraction(attrs, r::KB_KEYBOARD_BOTTOM_PADDING, height)? as i32;
        let left = styled_fraction(attrs, r::KB_KEYBOARD_LEFT_PADDING, width)? as i32;
        let right = styled_fraction(attrs, r::KB_KEYBOARD_RIGHT_PADDING, width)? as i32;
        let base_width = width - left - right;
        let vertical_gap = styled_fraction(attrs, r::KB_VERTICAL_GAP, height)? as i32;
        let base_height = height - top - bottom + vertical_gap;
        let horizontal_gap = styled_fraction(attrs, r::KB_HORIZONTAL_GAP, base_width)? as i32;
        let default_row_height = match attrs.peek_value_kind_and_data(r::KB_ROW_HEIGHT)? {
            Some((6, data)) => fraction_value(data, base_height),
            Some((5, _)) => attrs.get_dimension_classified(r::KB_ROW_HEIGHT, 0.0)?,
            _ => (base_height / 4) as f32,
        } as i32 as f32;
        let (default_key_width, max_more_keys_columns) = with_attributes(resources, parser, &r::KEY, |key| {
            let width = fraction(key, r::KEY_KEY_WIDTH, base_width, (base_width / 10) as f32)? as i32;
            Ok((width as f32, key.get_int_classified(r::KEY_MAX_MORE_KEYS_COLUMN, 5)?))
        })?;
        let icons = load_icons(attrs)?;
        let correction = attrs.get_resource_id_classified(r::KB_TOUCH_POSITION_CORRECTION_DATA, 0)? as u32;
        let touch_correction = if correction != 0 {
            resources.string_array_classified(correction).map_err(ResourceReadError::into_callback_failure)?
        } else { Vec::new() };
        Ok(Self {
            resources, layout, texts: KeyboardTexts::new(resources, package, &layout.subtype.locale)?,
            keyboard: Keyboard { element: layout.element, width, height, top_padding: top, keys: Vec::new(), icons,
                more_keys_template: attrs.get_resource_id_classified(r::KB_MORE_KEYS_TEMPLATE, 0)? as u32,
                touch_correction },
            geometry: Geometry { base_width, base_height, vertical_gap, horizontal_gap, left, right, top, bottom,
                default_key_width, default_row_height, max_more_keys_columns },
            theme_id: attrs.get_int(r::KB_THEME_ID, 0)?,
            styles: BTreeMap::new(), row: None, y: top, top_edge: true,
        })
    }

    fn read_content(&mut self, parser: &mut XmlResourceParser, end: &str, skip: bool)
        -> Result<(), CallbackFailure> {
        while let Some(tag) = child(parser, end)? {
            match tag.as_str() {
                "Row" if self.row.is_none() => self.read_row(parser, skip)?,
                "Key" | "Spacer" if self.row.is_some() => self.read_key(parser, &tag, skip)?,
                "include" => self.read_include(parser, skip)?,
                "switch" => self.read_switch(parser, skip)?,
                "key-style" => self.read_style(parser, skip)?,
                "GridRows" if self.row.is_none() => self.read_grid(parser, skip)?,
                _ => return Err(failure(&format!("Unexpected {tag} in {end}"))),
            }
        }
        Ok(())
    }

    fn row_from_xml(&self, parser: &mut XmlResourceParser) -> Result<Row, CallbackFailure> {
        let defaults = RowAttributes { key_width: self.geometry.default_key_width, label_flags: 0, background: 1 };
        let defaults = with_attributes(self.resources, parser, &r::KEY, |array|
            defaults.override_with(array, self.geometry.base_width))?;
        let height = with_attributes(self.resources, parser, &r::KB, |array| {
            let height = match array.get_type_classified(r::KB_ROW_HEIGHT)? {
                5 => {
                    let id = array.get_resource_id_classified(r::KB_ROW_HEIGHT, 0)?;
                    if id == 0 { return Err(failure("Inline Row dimension lacks an allocating Resources conversion")); }
                    self.resources.dimension_float(id as u32).map_err(ResourceReadError::into_callback_failure)?
                }
                _ => fraction(array, r::KB_ROW_HEIGHT, self.geometry.base_height, self.geometry.default_row_height)?,
            };
            Ok(height as i32)
        })?;
        Ok(Row { x: self.geometry.left as f32, height, defaults, last_key: None })
    }

    fn read_row(&mut self, parser: &mut XmlResourceParser, skip: bool) -> Result<(), CallbackFailure> {
        self.row = Some(self.row_from_xml(parser)?);
        self.read_content(parser, "Row", skip)?;
        let row = self.row.take().expect("layout closes the current Row");
        if !skip { self.finish_row(row); }
        Ok(())
    }

    fn finish_row(&mut self, row: Row) {
        if let Some(last) = row.last_key {
            self.keyboard.keys[last].hit_box.right = self.keyboard.width - self.geometry.right;
        }
        self.y += row.height;
        self.top_edge = false;
    }

    fn remove_redundant_more_keys(&mut self) {
        use std::collections::BTreeSet;
        let mut letters = BTreeSet::new();
        let mut outputs = BTreeSet::new();
        for key in self.keyboard.keys.iter().filter_map(|key| key.spec.as_ref()) {
            if char::from_u32(key.code as u32).is_some_and(char::is_alphabetic) { letters.insert(key.code); }
            else if key.code == CODE_OUTPUT_TEXT { outputs.insert(key.output.clone()); }
        }
        for key in &mut self.keyboard.keys {
            key.more_keys.retain(|spec| !letters.contains(&spec.code)
                && !(spec.code == CODE_OUTPUT_TEXT && outputs.contains(&spec.output)));
        }
    }

    fn read_key(&mut self, parser: &mut XmlResourceParser, tag: &str, skip: bool) -> Result<(), CallbackFailure> {
        if !skip {
            let result = with_attributes(self.resources, parser, &r::KEY, |array| self.make_key(array, tag == "Spacer"))?;
            let row = self.row.as_mut().expect("key is contained within a row");
            row.x = result.1;
            row.last_key = Some(self.keyboard.keys.len());
            self.keyboard.keys.push(result.0);
        }
        empty(parser, tag)
    }

    fn make_key(&self, array: &UnthemedTypedArray, spacer: bool) -> Result<(Key, f32), CallbackFailure> {
        let row = self.row.as_ref().expect("key is contained within a row");
        let mut style = self.read_key_style(array)?;
        style.overlay(array, &self.texts)?;
        let label_flags = style.label_flags | row.defaults.label_flags;
        let mut spec = if spacer { None } else {
            let text = style.text(r::KEY_KEY_SPEC).ok_or_else(|| failure("Empty keySpec"))?;
            Some(KeySpec::parse(&text)?)
        };
        let mut hint = if label_flags & 0x4000_0000 != 0 { None } else { style.text(r::KEY_KEY_HINT_LABEL) };
        let mut alt_code = style.text(r::KEY_ALT_CODE).as_deref().map(parse_code).transpose()?.unwrap_or(CODE_UNSPECIFIED);
        let uppercase = (1..=4).contains(&self.layout.element) && label_flags & 0x10000 == 0;
        if uppercase {
            hint = hint.map(|hint| self.uppercase(&hint)).transpose()?;
            if let Some(spec) = spec.as_mut() { self.uppercase_spec(spec)?; }
            if let Some(code) = char::from_u32(alt_code as u32) {
                let converted = self.uppercase(&code.to_string())?;
                if let Some(code) = single_code_point(&converted) { alt_code = code; }
            }
        }
        if let Some(spec) = spec.as_mut() {
            if label_flags & 0x40000 != 0 { spec.label = self.layout.action_label.clone(); }
            else if spec.code >= 0x10000 {
                spec.label = char::from_u32(spec.code as u32).map(|code| code.to_string());
            }
            if spec.code == CODE_UNSPECIFIED && spec.output.is_none() {
                if let Some(label) = spec.label.as_deref().filter(|label| !label.is_empty()) {
                    spec.code = single_code_point(label).unwrap_or(CODE_OUTPUT_TEXT);
                    if spec.code == CODE_OUTPUT_TEXT { spec.output = Some(label.to_owned()); }
                    if label_flags & (0x20000 | 0x400) == (0x20000 | 0x400) {
                        if let Some(first) = hint.as_deref().and_then(|hint| hint.chars().next()) { spec.code = first as i32; }
                    }
                }
            }
            if let Some(icon) = spec.icon.as_deref() { validate_icon(icon)?; }
        }
        let x = self.key_x(row, array)?;
        let width = if array.get_type_classified(r::KEY_KEY_WIDTH)? == 16
            && array.get_int_classified(r::KEY_KEY_WIDTH, 0)? == -1 {
            (self.keyboard.width - self.geometry.right) as f32 - x
        } else { fraction(array, r::KEY_KEY_WIDTH, self.geometry.base_width, row.defaults.key_width)? };
        let mut key = self.position_key(x, width, row, spacer, spec);
        key.label_flags = label_flags;
        key.action_flags = style.action_flags;
        key.background = style.integer(r::KEY_BACKGROUND_TYPE, row.defaults.background);
        key.hint = hint;
        let popup_specs = style.text(r::KEY_MORE_KEYS);
        let extra_specs = if label_flags & i32::MIN != 0 { None } else { style.text(r::KEY_ADDITIONAL_MORE_KEYS) };
        let columns = style.integer(r::KEY_MAX_MORE_KEYS_COLUMN, self.geometry.max_more_keys_columns);
        let (more_keys, flags) = super::keyboard_text::more_key_specs(popup_specs.as_deref(), extra_specs.as_deref(), columns);
        for spec in more_keys {
            let mut spec = KeySpec::parse(spec)?;
            if uppercase { self.uppercase_spec(&mut spec)?; }
            if let Some(icon) = spec.icon.as_deref() { validate_icon(icon)?; }
            key.more_keys.push(spec);
        }
        key.more_keys_flags = flags;
        if !key.more_keys.is_empty() { key.action_flags |= 8; }
        key.visual_insets = (
            java_round(fraction(array, r::KEY_VISUAL_INSETS_LEFT, self.geometry.base_width, 0.0)?),
            java_round(fraction(array, r::KEY_VISUAL_INSETS_RIGHT, self.geometry.base_width, 0.0)?),
        );
        key.alt_code = alt_code;
        key.disabled_icon = style.text(r::KEY_KEY_ICON_DISABLED).and_then(|name| name.strip_prefix("!icon/").map(str::to_owned));
        Ok((key, x + width))
    }

    fn position_key(&self, x: f32, width: f32, row: &Row, spacer: bool, spec: Option<KeySpec>) -> Key {
        let gap = if spacer { 0.0 } else { self.geometry.horizontal_gap as f32 };
        let left = java_round(x + gap / 2.0);
        let top = self.y;
        let hit_box = Bounds { left: java_round(x), top: if self.top_edge { self.geometry.top } else { top },
            right: java_round(x + width) + 1, bottom: top + row.height };
        Key { spec, hit_box, draw_bounds: Bounds { left, top, right: left + java_round(width - gap),
            bottom: top + row.height - self.geometry.vertical_gap },
            label_flags: 0, action_flags: 0, background: 0, hint: None, more_keys: Vec::new(),
            more_keys_flags: 0, visual_insets: (0, 0),
            alt_code: CODE_UNSPECIFIED, disabled_icon: None }
    }

    fn key_x(&self, row: &Row, array: &UnthemedTypedArray) -> Result<f32, CallbackFailure> {
        if !array.has_value(r::KEY_KEY_XPOS)? { return Ok(row.x); }
        let x = fraction(array, r::KEY_KEY_XPOS, self.geometry.base_width, 0.0)?;
        Ok(if x >= 0.0 { x + self.geometry.left as f32 }
            else { (x + (self.keyboard.width - self.geometry.right) as f32).max(row.x) })
    }

    fn read_key_style(&self, array: &UnthemedTypedArray) -> Result<KeyStyle, CallbackFailure> {
        let Some(name) = array.get_string_classified(r::KEY_KEY_STYLE)? else { return Ok(KeyStyle::default()); };
        self.styles.get(&name).cloned().ok_or_else(|| failure(&format!("Unknown key style {name}")))
    }

    fn read_style(&mut self, parser: &mut XmlResourceParser, skip: bool) -> Result<(), CallbackFailure> {
        let (name, parent) = with_attributes(self.resources, parser, &r::STYLE, |array| {
            let name = array.get_string_classified(r::STYLE_STYLE_NAME)?
                .ok_or_else(|| failure("key-style requires styleName"))?;
            Ok((name, array.get_string_classified(r::STYLE_PARENT_STYLE)?))
        })?;
        if !skip {
            let mut style = match parent {
                Some(parent) => self.styles.get(&parent).cloned()
                    .ok_or_else(|| failure(&format!("Unknown parentStyle {parent}")))?,
                None => KeyStyle::default(),
            };
            with_attributes(self.resources, parser, &r::KEY, |array| style.overlay(array, &self.texts))?;
            self.styles.insert(name, style);
        }
        empty(parser, "key-style")
    }

    fn read_include(&mut self, parser: &mut XmlResourceParser, skip: bool) -> Result<(), CallbackFailure> {
        if skip { return empty(parser, "include"); }
        let layout = with_attributes(self.resources, parser, &r::INCLUDE, |array| {
            if !array.has_value(r::INCLUDE_KEYBOARD_LAYOUT)? { return Err(failure("include requires keyboardLayout")); }
            Ok(array.get_resource_id_classified(r::INCLUDE_KEYBOARD_LAYOUT, 0)? as u32)
        })?;
        let saved = if let Some(row) = self.row.as_ref() {
            let (x, defaults) = with_attributes(self.resources, parser, &r::KEY, |array|
                Ok((self.key_x(row, array)?, row.defaults.override_with(array, self.geometry.base_width)?)))?;
            let row = self.row.as_mut().expect("same row");
            let saved = std::mem::replace(&mut row.defaults, defaults);
            row.x = x;
            Some(saved)
        } else { None };
        let result = (|| {
            empty(parser, "include")?;
            with_xml(self.resources, layout, |parser| {
                root(parser, "merge")?;
                self.read_content(parser, "merge", false)
            })
        })();
        if let Some(defaults) = saved { self.row.as_mut().expect("include must preserve the containing row").defaults = defaults; }
        result
    }

    fn read_switch(&mut self, parser: &mut XmlResourceParser, skip: bool) -> Result<(), CallbackFailure> {
        let mut consumed = false;
        while let Some(tag) = child(parser, "switch")? {
            let selected = match tag.as_str() {
                "case" => with_attributes(self.resources, parser, &r::CASE, |array| self.matches_case(array))?,
                "default" => true,
                _ => return Err(failure(&format!("Unexpected {tag} in switch"))),
            };
            self.read_content(parser, &tag, skip || consumed || !selected)?;
            consumed |= selected;
        }
        Ok(())
    }

    fn matches_case(&self, array: &UnthemedTypedArray) -> Result<bool, CallbackFailure> {
        let layout = self.layout;
        let mut matched = string_case(array, r::CASE_KEYBOARD_LAYOUT_SET, &layout.layout_name)?;
        matched &= typed_case(array, r::CASE_KEYBOARD_LAYOUT_SET_ELEMENT, layout.element, &layout.element_name())?;
        let theme = match self.theme_id { 0 => "ICS", 2 => "KLP", 3 => "LXXLight", 4 => "LXXDark", _ => "Unknown" };
        matched &= typed_case(array, r::CASE_KEYBOARD_THEME, self.theme_id, theme)?;
        matched &= typed_case(array, r::CASE_MODE, layout.mode as i32, layout.mode.name())?;
        for (index, value) in [(r::CASE_NAVIGATE_NEXT, layout.navigate_next),
            (r::CASE_NAVIGATE_PREVIOUS, layout.navigate_previous), (r::CASE_PASSWORD_INPUT, layout.password),
            (r::CASE_CLOBBER_SETTINGS_KEY, layout.no_settings_key), (r::CASE_HAS_SHORTCUT_KEY, layout.voice_key),
            (r::CASE_LANGUAGE_SWITCH_KEY_ENABLED, layout.language_key), (r::CASE_IS_MULTI_LINE, layout.multi_line),
            (r::CASE_IS_SPLIT_LAYOUT, layout.split)] {
            matched &= !array.has_value(index)? || array.get_boolean_classified(index, false)? == value;
        }
        matched &= !array.has_value(r::CASE_IME_ACTION)? || array.get_int_classified(r::CASE_IME_ACTION, 0)? == layout.ime_action;
        if let Some(icon) = array.get_string_classified(r::CASE_IS_ICON_DEFINED)? {
            validate_icon(&icon)?;
            matched &= self.keyboard.icons.contains_key(icon.as_str());
        }
        let locale = &layout.subtype.locale;
        let original = locale.locale_string().map_err(|message| CallbackFailure::new(std::io::Error::other(message)))?;
        let language = locale.language().map_err(CallbackFailure::new)?;
        let country = locale.country().map_err(CallbackFailure::new)?;
        matched &= string_case(array, r::CASE_LOCALE_CODE, &String::from_utf16_lossy(&original))?;
        matched &= string_case(array, r::CASE_LANGUAGE_CODE, &String::from_utf16_lossy(&language))?;
        matched &= string_case(array, r::CASE_COUNTRY_CODE, &String::from_utf16_lossy(&country))?;
        Ok(matched)
    }

    fn read_grid(&mut self, parser: &mut XmlResourceParser, skip: bool) -> Result<(), CallbackFailure> {
        if skip { return empty(parser, "GridRows"); }
        let (codes, texts) = with_attributes(self.resources, parser, &r::GRID, |array| Ok((
            array.get_resource_id_classified(r::GRID_CODES, 0)?, array.get_resource_id_classified(r::GRID_TEXTS, 0)?)))?;
        let (id, use_codes) = match (codes, texts) {
            (0, 0) => return Err(failure("GridRows requires codesArray or textsArray")),
            (0, texts) => (texts, false),
            (codes, 0) => (codes, true),
            _ => return Err(failure("GridRows has both codesArray and textsArray")),
        };
        let values = self.resources.string_array_classified(id as u32).map_err(ResourceReadError::into_callback_failure)?;
        let row = self.row_from_xml(parser)?;
        let width = row.defaults.key_width;
        let columns = (self.keyboard.width as f32 / width) as usize;
        if columns == 0 || width <= 0.0 { return Err(failure("GridRows cannot fit a key")); }
        let sdk = super::settings_values::build_compat()?.sdk;
        for values in values.chunks(columns) {
            let mut row = self.row_from_xml(parser)?;
            for value in values {
                let value = value.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let spec = if use_codes {
                    let Some(spec) = super::keyboard_text::parse_grid_code(value, sdk)? else { continue; };
                    spec
                } else { KeySpec { label: Some(value.to_owned()), icon: None,
                    code: CODE_OUTPUT_TEXT, output: Some(format!("{value} ")) } };
                let mut key = self.position_key(row.x as i32 as f32, width as i32 as f32, &row, false, Some(spec));
                key.label_flags = row.defaults.label_flags;
                key.background = row.defaults.background;
                row.last_key = Some(self.keyboard.keys.len());
                self.keyboard.keys.push(key);
                row.x += width;
            }
            self.finish_row(row);
        }
        empty(parser, "GridRows")
    }

    fn uppercase(&self, text: &str) -> Result<String, CallbackFailure> {
        let units = text.encode_utf16().collect::<Vec<_>>();
        let locale = &self.layout.subtype.locale;
        let language = locale.language().map_err(CallbackFailure::new)?;
        let root;
        let locale = if language.iter().copied().eq("el".encode_utf16()) {
            root = native_locale_client::LocaleValue::root();
            &root
        } else { locale };
        let value = native_string_case_client::uppercase_locale(&units, Some(locale))?;
        Ok(value.map_or_else(|| text.to_owned(), |value| String::from_utf16_lossy(&value)))
    }

    fn uppercase_spec(&self, spec: &mut KeySpec) -> Result<(), CallbackFailure> {
        spec.label = spec.label.as_deref().map(|label| self.uppercase(label)).transpose()?;
        spec.output = spec.output.as_deref().map(|text| self.uppercase(text)).transpose()?;
        if let Some(code) = char::from_u32(spec.code as u32) {
            let upper = self.uppercase(&code.to_string())?;
            spec.code = single_code_point(&upper).unwrap_or(CODE_UNSPECIFIED);
        }
        Ok(())
    }
}

fn single_code_point(value: &str) -> Option<i32> {
    let mut chars = value.chars();
    let first = chars.next()?;
    chars.next().is_none().then_some(first as i32)
}

fn java_round(value: f32) -> i32 { (value + 0.5).floor() as i32 }

pub(super) fn fraction_value(data: u32, base: i32) -> f32 {
    match data & 0xf {
        0 | 1 => native_system_resources_client::complex_to_float(data) * base as f32,
        _ => 0.0,
    }
}

fn styled_fraction(attrs: &ThemedTypedArray, index: usize, base: i32) -> Result<f32, CallbackFailure> {
    Ok(match attrs.peek_value_kind_and_data(index)? {
        Some((6, data)) => fraction_value(data, base),
        _ => 0.0,
    })
}

fn fraction(attrs: &UnthemedTypedArray, index: usize, base: i32, default: f32) -> Result<f32, CallbackFailure> {
    if attrs.get_type_classified(index)? != 6 { return Ok(default); }
    Ok(attrs.peek_value_data(index)?.map_or(default, |data| fraction_value(data as u32, base)))
}

fn string_case(attrs: &UnthemedTypedArray, index: usize, value: &str) -> Result<bool, CallbackFailure> {
    if !attrs.has_value(index)? { return Ok(true); }
    let choices = attrs.get_string_classified(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    Ok(choices.split('|').any(|item| item == value))
}

fn typed_case(attrs: &UnthemedTypedArray, index: usize, value: i32, name: &str) -> Result<bool, CallbackFailure> {
    match attrs.get_type_classified(index)? {
        0 => Ok(true),
        3 => string_case(attrs, index, name),
        16..=31 => Ok(attrs.get_int_classified(index, 0)? == value),
        _ => Ok(false),
    }
}

fn with_xml<T>(resources: &Resources, resource: u32,
    read: impl FnOnce(&mut XmlResourceParser) -> Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
    let mut parser = resources.xml(resource).map_err(ResourceReadError::into_callback_failure)?;
    let result = read(&mut parser);
    parser.close();
    result
}

fn with_attributes<T>(resources: &Resources, parser: &mut XmlResourceParser, ids: &[u32],
    read: impl FnOnce(&UnthemedTypedArray) -> Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
    let mut attrs = resources.obtain_attributes(parser, ids)?;
    let result = read(&attrs);
    attrs.recycle_classified()?;
    result
}

fn root(parser: &mut XmlResourceParser, expected: &str) -> Result<(), CallbackFailure> {
    loop {
        let event = parser.next_event_classified().map_err(ResourceReadError::into_callback_failure)?;
        match event.event_type {
            1 => return Err(failure(&format!("Missing {expected} root"))),
            2 if event.name.as_deref() == Some(expected) => return Ok(()),
            2 => return Err(failure(&format!("Expected {expected} root, found {:?}", event.name))),
            _ => {}
        }
    }
}

fn child(parser: &mut XmlResourceParser, end: &str) -> Result<Option<String>, CallbackFailure> {
    loop {
        let event = parser.next_event_classified().map_err(ResourceReadError::into_callback_failure)?;
        match event.event_type {
            1 => return Err(failure(&format!("Missing end of {end}"))),
            2 => return event.name.map(Some).ok_or_else(native_throwable_sdk::null_pointer_failure),
            3 if event.name.as_deref() == Some(end) => return Ok(None),
            3 => return Err(failure(&format!("Expected end of {end}, found {:?}", event.name))),
            _ => {}
        }
    }
}

fn empty(parser: &mut XmlResourceParser, tag: &str) -> Result<(), CallbackFailure> {
    if child(parser, tag)?.is_some() { Err(failure(&format!("Unexpected child in {tag}"))) } else { Ok(()) }
}

const ICONS: &[(&str, usize)] = &[
    ("shift_key", r::KB_ICON_SHIFT_KEY), ("delete_key", r::KB_ICON_DELETE_KEY),
    ("settings_key", r::KB_ICON_SETTINGS_KEY), ("space_key", r::KB_ICON_SPACE_KEY),
    ("enter_key", r::KB_ICON_ENTER_KEY), ("go_key", r::KB_ICON_GO_KEY),
    ("search_key", r::KB_ICON_SEARCH_KEY), ("send_key", r::KB_ICON_SEND_KEY),
    ("next_key", r::KB_ICON_NEXT_KEY), ("done_key", r::KB_ICON_DONE_KEY),
    ("previous_key", r::KB_ICON_PREVIOUS_KEY), ("tab_key", r::KB_ICON_TAB_KEY),
    ("shortcut_key", r::KB_ICON_SHORTCUT_KEY), ("space_key_for_number_layout", r::KB_ICON_SPACE_KEY_FOR_NUMBER_LAYOUT),
    ("shift_key_shifted", r::KB_ICON_SHIFT_KEY_SHIFTED), ("shortcut_key_disabled", r::KB_ICON_SHORTCUT_KEY_DISABLED),
    ("language_switch_key", r::KB_ICON_LANGUAGE_SWITCH_KEY), ("zwnj_key", r::KB_ICON_ZWNJ_KEY),
    ("zwj_key", r::KB_ICON_ZWJ_KEY), ("emoji_action_key", r::KB_ICON_EMOJI_ACTION_KEY),
    ("emoji_normal_key", r::KB_ICON_EMOJI_NORMAL_KEY),
];

fn validate_icon(name: &str) -> Result<(), CallbackFailure> {
    if name == "undefined" || ICONS.iter().any(|(icon, _)| *icon == name) { return Ok(()); }
    Err(failure(&format!("Unknown keyboard icon {name}")))
}

fn load_icons(attrs: &ThemedTypedArray) -> Result<BTreeMap<&'static str, native_drawable_client::class_abi::DrawableValue>, CallbackFailure> {
    let mut icons = BTreeMap::new();
    for &(name, index) in ICONS {
        if let Some(icon) = attrs.drawable_value(index)? { icons.insert(name, icon); }
    }
    Ok(icons)
}

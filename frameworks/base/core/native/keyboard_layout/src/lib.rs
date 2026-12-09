// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/hardware/input/KeyboardLayout.java
// Copyright (C) 2012 The Android Open Source Project

//! `android.hardware.input.KeyboardLayout`'s immutable Framework value at the
//! current InputManagerService keyboard-layout XML visitor.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_locale_list_client::LocaleList;

/// One original KeyboardLayout instance. LocaleList retains its own shared owner identity;
/// this value neither caches Package resources nor owns InputManager's layout registry.
pub struct KeyboardLayout {
    descriptor: String,
    label: String,
    collection: String,
    priority: i32,
    locales: LocaleList,
    layout_type: i32,
    vendor_id: i32,
    product_id: i32,
}

impl KeyboardLayout {
    /// Original eight-argument constructor, including LayoutType.of's unknown-to-undefined
    /// conversion; it does not validate the already-constructed strings or LocaleList.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        descriptor: String,
        label: String,
        collection: String,
        priority: i32,
        locales: LocaleList,
        layout_value: i32,
        vendor_id: i32,
        product_id: i32,
    ) -> Self {
        Self {
            descriptor,
            label,
            collection,
            priority,
            locales,
            layout_type: if (0..=9).contains(&layout_value) {
                layout_value
            } else {
                0
            },
            vendor_id,
            product_id,
        }
    }

    /// KeyboardLayout.getDescriptor on this same value after the original constructor runs.
    pub fn descriptor(&self) -> &str {
        &self.descriptor
    }

    /// Original user-visible layout label.
    pub fn label(&self) -> &str { &self.label }
    /// Original receiver-provided collection label.
    pub fn collection(&self) -> &str { &self.collection }
    /// Same immutable LocaleList, without constructing a second list/cache.
    pub fn locales(&self) -> &LocaleList { &self.locales }
    /// Original declared vendor ID, including the generic-layout value -1.
    pub fn vendor_id(&self) -> i32 { self.vendor_id }
    /// Original declared product ID, including the generic-layout value -1.
    pub fn product_id(&self) -> i32 { self.product_id }
    /// Original LayoutType name after the constructor's unknown-value fallback.
    pub fn layout_type(&self) -> &'static str { LAYOUT_TYPES[self.layout_type as usize] }
    /// Original LayoutType name validation; matching is case sensitive.
    pub fn is_layout_type_valid(name: &str) -> bool { LAYOUT_TYPES.contains(&name) }
    /// Original Comparable order: decreasing priority, increasing numeric type,
    /// then label and collection using Java's UTF-16 case-insensitive comparison.
    pub fn compare_to(&self, other: &Self) -> std::cmp::Ordering {
        let string_order = |left: &str, right: &str| {
            native_core_oj::native_java_lang_string::compare_to_ignore_case(
                &left.to_utf16_vec(),
                &right.to_utf16_vec()).cmp(&0)
        };
        other.priority.cmp(&self.priority)
            .then_with(|| self.layout_type.cmp(&other.layout_type))
            .then_with(|| string_order(&self.label, &other.label))
            .then_with(|| string_order(&self.collection, &other.collection))
    }
}

const LAYOUT_TYPES: [&str; 10] = ["undefined", "qwerty", "qwertz", "azerty", "dvorak",
    "colemak", "workman", "turkish_f", "turkish_q", "extended"];

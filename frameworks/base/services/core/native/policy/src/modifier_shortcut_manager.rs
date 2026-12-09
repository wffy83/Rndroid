// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/policy/ModifierShortcutManager.java
// Copyright (C) 2021 The Android Open Source Project

//! PhoneWindowManager.init's original ModifierShortcutManager construction and bookmarks load.
//! Key interception and shortcut-service registration remain later Policy consumers.

use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_intent::ParcelledIntent;
use native_framework::native_system_resources_client::XmlResourceError;
use std::collections::BTreeMap;

const TAG: &str = "WindowManager";

#[allow(dead_code)]
struct ShortcutInfo {
    title: String,
    intent: ParcelledIntent,
}

/// The two Java SparseArrays retain shortcut keys in sorted order and duplicate keys replace
/// earlier entries. The default product's category branch retains each full selector Intent.
#[allow(dead_code)]
pub(super) struct ModifierShortcutManager {
    context: NativeApplicationContext,
    intent_shortcuts: BTreeMap<i32, ShortcutInfo>,
    shift_shortcuts: BTreeMap<i32, ShortcutInfo>,
    shortcut_key_services: BTreeMap<i64, binder::SpIBinder>,
    search_key_shortcut_pending: bool,
    consume_search_key_up: bool,
}

impl ModifierShortcutManager {
    /// Original constructor: getPackageManager precedes Resources.getXml, then XmlUtils
    /// beginDocument/nextElement. XML parser/IO errors are logged and retain earlier entries.
    /// A package/class overlay cannot silently become a category shortcut while its PM lookup
    /// and ActivityInfo label branch are not yet connected.
    pub(super) fn new(
        context: NativeApplicationContext,
        bookmarks_id: u32,
    ) -> Result<Self, String> {
        let _package_manager = context
            .package_manager()
            .map_err(|error| error.to_string())?;
        let mut manager = Self {
            context: context.clone(),
            intent_shortcuts: BTreeMap::new(),
            shift_shortcuts: BTreeMap::new(),
            shortcut_key_services: BTreeMap::new(),
            search_key_shortcut_pending: false,
            consume_search_key_up: true,
        };
        let mut parser = context.context_xml(bookmarks_id)?;
        let root = loop {
            let event = match parser.next_event() {
                Ok(event) => event,
                Err(XmlResourceError::Parser(error)) => {
                    manager.log_parse_error(&error);
                    return Ok(manager);
                }
                Err(XmlResourceError::Resource(error)) => return Err(error),
            };
            match event.event_type {
                2 => break event.name,
                1 => {
                    manager.log_parse_error("No start tag found");
                    return Ok(manager);
                }
                _ => {}
            }
        };
        if root.as_deref() != Some("bookmarks") {
            manager.log_parse_error(&format!(
                "Unexpected start tag: found {}, expected bookmarks",
                root.as_deref().unwrap_or("null")
            ));
            return Ok(manager);
        }
        loop {
            // XmlUtils.nextElement skips all text/end tags and stops at START_TAG/END_DOCUMENT.
            let event = loop {
                let event = match parser.next_event() {
                    Ok(event) => event,
                    Err(XmlResourceError::Parser(error)) => {
                        manager.log_parse_error(&error);
                        return Ok(manager);
                    }
                    Err(XmlResourceError::Resource(error)) => return Err(error),
                };
                if event.event_type == 2 || event.event_type == 1 {
                    break event;
                }
            };
            if event.event_type == 1 {
                break;
            }
            if event.name.as_deref() != Some("bookmark") {
                break;
            }
            let package = parser.attribute_value(None, "package")?;
            let class = parser.attribute_value(None, "class")?;
            let shortcut = parser.attribute_value(None, "shortcut")?;
            let category = parser.attribute_value(None, "category")?;
            let shift = parser.attribute_value(None, "shift")?;
            let Some(shortcut) = shortcut.filter(|value| !value.is_empty()) else {
                native_framework::native_log_output::warning(native_framework::native_log_output::MAIN, TAG,
                    &format!("Unable to get shortcut for: {}/{}",
                        package.as_deref().unwrap_or("null"), class.as_deref().unwrap_or("null")));
                continue;
            };
            // Java String.charAt(0) is one UTF-16 code unit, not a Rust Unicode scalar.
            let shortcut_char = i32::from(
                shortcut
                    .encode_utf16()
                    .next()
                    .expect("nonempty shortcut has a first UTF-16 unit"),
            );
            let intent = if package.is_some() && class.is_some() {
                return Err("ModifierShortcutManager package/class bookmark requires original PackageManager.getActivityInfo/canonicalToCurrentPackageNames/ActivityInfo.loadLabel".to_owned());
            } else if let Some(category) = category {
                ParcelledIntent::make_main_selector_activity(
                    "android.intent.action.MAIN",
                    &category,
                )
            } else {
                native_framework::native_log_output::warning(native_framework::native_log_output::MAIN, TAG,
                    &format!("Unable to add bookmark for shortcut {shortcut}: missing package/class or category attributes"));
                continue;
            };
            let info = ShortcutInfo {
                title: String::new(),
                intent,
            };
            if shift.as_deref() == Some("true") {
                manager.shift_shortcuts.insert(shortcut_char, info);
            } else {
                manager.intent_shortcuts.insert(shortcut_char, info);
            }
        }
        Ok(manager)
    }

    fn log_parse_error(&self, cause: &str) {
        native_framework::native_log_output::error(
            native_framework::native_log_output::MAIN,
            TAG,
            &format!("Got exception parsing bookmarks: {cause}"),
        );
    }
}

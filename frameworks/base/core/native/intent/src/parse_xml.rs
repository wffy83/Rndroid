// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Intent.parseIntent for the selected Resources/XmlBlock caller.
//! The parser and AttributeSet are the same original object. The caller owns
//! closing it; this method only consumes the current intent tag and its children.
use native_handler_runtime::CallbackFailure;
use crate::native_intent::{component_reference::ComponentReference, Utf16ComponentName};
use super::Utf16Intent;
use native_system_resources_client::{ResourceReadError, Resources, XmlResourceEvent, XmlResourceParser};
use std::sync::Arc;

mod r {
    include!(concat!(env!("OUT_DIR"), "/native_intent_xml_styleable.rs"));
}

/// Original Intent.parseIntent(Resources,XmlPullParser,AttributeSet), where
/// Xml.asAttributeSet returns this same compiled-resource parser. The selected
/// manifest callers have no extra tags; parseBundleExtra's positive branch is
/// explicit unpaired rather than dropping an extra or reporting success.
pub fn parse_intent_xml(resources: &Resources, parser: &mut XmlResourceParser)
    -> Result<Utf16Intent, CallbackFailure> {
    let mut intent = Utf16Intent::default();
    let mut array = resources.obtain_attributes(parser, &r::INTENT)?;
    intent.value.action = array.get_string_units_classified(r::INTENT_ACTION)?;
    let data = array.get_string_units_classified(r::INTENT_DATA)?;
    let mime_type = array.get_string_units_classified(r::INTENT_MIMETYPE)?;
    intent.value.data_uri = data.map(|data| Arc::new(crate::native_uri::Uri::parse(&data)));
    intent.value.data.has_uri = intent.value.data_uri.is_some();
    intent.value.mime_type = mime_type;
    intent.value.identifier = array.get_string_units_classified(r::INTENT_IDENTIFIER)?;
    let package = array.get_string_units_classified(r::INTENT_TARGETPACKAGE)?;
    let class = array.get_string_units_classified(r::INTENT_TARGETCLASS)?;
    if let (Some(package), Some(class)) = (package, class) {
        intent.value.component = Some(ComponentReference::from_utf16_component(Arc::new(
            Utf16ComponentName::from_utf16(package, class))));
    }
    // The original recycle is normal-only, not a finally on getString failure.
    array.recycle_classified()?;

    let outer_depth = parser.depth();
    loop {
        let event = next(parser)?;
        if event.event_type == 1 || (event.event_type == 3 && parser.depth() <= outer_depth) {
            break;
        }
        if event.event_type == 3 || event.event_type == 4 { continue; }
        let name = event.name.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if name == "categories" {
            // TAG_CATEGORIES in the original implementation is plural, even
            // though its JavaDoc describes a singular category tag.
            let mut array = resources.obtain_attributes(parser, &r::INTENTCATEGORY)?;
            let category = array.get_string_units_classified(r::INTENTCATEGORY_NAME)?;
            array.recycle_classified()?;
            if let Some(category) = category { intent.value.categories.try_add(category)?; }
            skip_current_tag(parser)?;
        } else if name == "extra" {
            if intent.extras.is_none() {
                intent.extras = Some(crate::native_bundle_object::BundleReference::new());
            }
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Intent.parseIntent Resources.parseBundleExtra positive branch is not paired")));
        } else {
            skip_current_tag(parser)?;
        }
    }
    Ok(intent)
}

fn next(parser: &mut XmlResourceParser) -> Result<XmlResourceEvent, CallbackFailure> {
    parser.next_event_classified().map_err(ResourceReadError::into_callback_failure)
}

fn skip_current_tag(parser: &mut XmlResourceParser) -> Result<(), CallbackFailure> {
    let outer_depth = parser.depth();
    loop {
        let event = next(parser)?;
        if event.event_type == 1 || (event.event_type == 3 && parser.depth() <= outer_depth) {
            return Ok(());
        }
    }
}

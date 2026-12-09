// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original activity-construction -> setFlags -> toUri(0) path. These entry points construct
//! their own Intents, so absent data/type/extras/bounds need no unrelated runtime dependencies.
use super::{ComponentName, Intent};
use crate::native_uri_encode::{encode, encode_utf16};

const ACTION_MAIN: &str = "android.intent.action.MAIN";
const ACTION_VIEW: &str = "android.intent.action.VIEW";
const CATEGORY_LAUNCHER: &str = "android.intent.category.LAUNCHER";

fn main(flags: u32) -> Intent {
    let mut value = Intent::with_action(ACTION_MAIN);
    value.add_category(CATEGORY_LAUNCHER);
    value.flags = flags;
    value
}

// Called only on the constructor-owned, data/type/extras/bounds-free values below. This is not
// a general Intent.toUri entry point that silently drops fields from caller-supplied Intents.
fn inner(output: &mut String, intent: &Intent, default_action: Option<&str>) {
    if let Some(action) = intent.action.as_deref().filter(|value| Some(*value) != default_action) {
        output.push_str("action=");
        output.push_str(&encode(action, false));
        output.push(';');
    }
    for category in &intent.categories {
        output.push_str("category=");
        output.push_str(&encode(category, false));
        output.push(';');
    }
    if intent.flags != 0 {
        output.push_str(&format!("launchFlags=0x{:x};", intent.flags));
    }
    if let Some(component) = &intent.component {
        output.push_str("component=");
        output.push_str(&encode(&component.flatten_to_short_string(), true));
        output.push(';');
    }
}

/// Original ACTION_MAIN/CATEGORY_LAUNCHER explicit activity, setFlags(flags), toUri(0).
/// ComponentName retains its two-string constructor semantics, without package resolution here.
pub fn main_activity_to_uri(component: &ComponentName, flags: u32) -> String {
    let mut intent = main(flags);
    intent.component = Some(component.clone());
    let mut output = String::from("#Intent;");
    inner(&mut output, &intent, Some(ACTION_VIEW));
    output.push_str("end");
    output
}

/// Original makeMainSelectorActivity(action, category), setFlags(flags), toUri(0).
/// The selector belongs to this construction and is serialized after SEL with no default action;
/// it is not sent to Package/AMS, flattened into the outer Intent or stored in a second authority.
pub fn main_selector_activity_to_uri(action: &str, category: &str, flags: u32) -> String {
    let intent = main(flags);
    let mut selector = Intent::with_action(action);
    selector.add_category(category);
    let mut output = String::from("#Intent;");
    inner(&mut output, &intent, Some(ACTION_VIEW));
    output.push_str("SEL;");
    inner(&mut output, &selector, None);
    output.push_str("end");
    output
}

/// Original toUri(0) for the no-extras Intent produced by ShortcutInfo's
/// constructor/setIntents. These Intents have no selector/source bounds;
/// they are not arbitrary parcelled Intents whose unknown fields get dropped.
/// Caller supplies the same constructor's structural fields in original order.
#[allow(clippy::too_many_arguments)]
pub fn intent_without_extras_to_uri(action: Option<&str>, data: Option<&str>,
    mime_type: Option<&str>, identifier: Option<&str>, categories: &[Vec<u16>],
    flags: u32, package: Option<&str>, component: Option<&ComponentName>) -> String {
    fn entry(output: &mut String, name: &str, value: &str, slash: bool) {
        output.push_str(name);
        output.push('=');
        output.push_str(&encode(value, slash));
        output.push(';');
    }
    let mut fragment = String::new();
    if let Some(action) = action.filter(|action| *action != ACTION_VIEW) {
        entry(&mut fragment, "action", action, false);
    }
    for category in categories {
        fragment.push_str("category=");
        fragment.push_str(&encode_utf16(category, false));
        fragment.push(';');
    }
    if let Some(mime) = mime_type { entry(&mut fragment, "type", mime, true); }
    if let Some(identifier) = identifier { entry(&mut fragment, "identifier", identifier, true); }
    if flags != 0 { fragment.push_str(&format!("launchFlags=0x{flags:x};")); }
    if let Some(package) = package { entry(&mut fragment, "package", package, false); }
    if let Some(component) = component {
        entry(&mut fragment, "component", &component.flatten_to_short_string(), true);
    }
    let mut output = data.unwrap_or_default().to_owned();
    if !fragment.is_empty() {
        output.push_str("#Intent;"); output.push_str(&fragment); output.push_str("end");
    }
    output
}

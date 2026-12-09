// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/pm/ShortcutInfo.java
// Copyright (C) 2016 The Android Open Source Project

//! Original Framework AppSearchShortcutInfo/ShortcutPerson static schemas and
//! the reached ShortcutInfo converter. The service supplies retained original
//! mutable objects, not id lookups or frozen asynchronous value snapshots.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::object::{Object, FLAG_DISABLED, FLAG_DYNAMIC, FLAG_IMMUTABLE, FLAG_MANIFEST};
use native_appsearch_model_contract::{DocumentBuilder, DocumentObject, Factory, SchemaObject};
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
type Result<T> = std::result::Result<T, CallbackFailure>;
fn text(value: &str) -> Vec<u16> {
    value.to_utf16_vec()
}
/// Same original static SCHEMA, initialized once in the Framework owner.
pub fn shortcut_schema(factory: &dyn Factory) -> SchemaObject {
    static SCHEMA: OnceCell<SchemaObject> = OnceCell::new();
    SCHEMA
        .get_or_init(|| {
            let mut builder = factory.schema(text("Shortcut"));
            builder.string(text("activity"), 2, 1, 1);
            builder.string(text("shortLabel"), 2, 1, 2);
            builder.string(text("longLabel"), 2, 1, 2);
            builder.string(text("disabledMessage"), 2, 0, 0);
            builder.string(text("categories"), 1, 1, 1);
            builder.string(text("intents"), 1, 0, 0);
            builder.bytes(text("intentPersistableExtras"), 1);
            builder.document(text("person"), 1, text("ShortcutPerson"));
            builder.string(text("locusId"), 2, 1, 1);
            builder.bytes(text("extras"), 2);
            builder.string(text("flags"), 1, 1, 1);
            builder.long(text("iconResId"), 2);
            builder.string(text("iconResName"), 2, 0, 0);
            builder.string(text("iconUri"), 2, 0, 0);
            builder.string(text("disabledReason"), 3, 1, 1);
            builder.string(text("capability"), 1, 1, 1);
            builder.string(text("capabilityBindings"), 1, 1, 2);
            builder.build()
        })
        .clone()
}
/// Same actual nested schema registered even when this save has no Persons.
pub fn person_schema(factory: &dyn Factory) -> SchemaObject {
    static SCHEMA: OnceCell<SchemaObject> = OnceCell::new();
    SCHEMA
        .get_or_init(|| {
            let mut builder = factory.schema(text("ShortcutPerson"));
            builder.string(text("name"), 2, 0, 0);
            builder.string(text("key"), 2, 0, 0);
            builder.boolean(text("isBot"), 3);
            builder.boolean(text("isImportant"), 3);
            builder.bytes(text("icon"), 2);
            builder.build()
        })
        .clone()
}
fn put_string(document: &mut dyn DocumentBuilder, name: &str, value: Option<&str>, nonempty: bool) {
    if let Some(value) = value.filter(|value| !nonempty || !value.is_empty()) {
        document.strings(text(name), vec![text(value)]);
    }
}
fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        message,
    ))
}
/// Original instance getter/setter order. Each getter borrows the same class
/// briefly; no whole-object fields clone is captured before async execution.
pub fn instance(shortcut: &Object, factory: &dyn Factory) -> Result<DocumentObject> {
    let package = shortcut.fields().package_name.clone();
    let id = shortcut.fields().id.clone();
    let mut document = factory.document(text(&package), text(&id), text("Shortcut"));
    let activity={shortcut.fields().activity.clone()};
    if let Some(activity)=activity {
        let class = activity
            .class_name
            .strip_prefix(&activity.package_name)
            .filter(|suffix| suffix.starts_with('.'))
            .unwrap_or(&activity.class_name);
        put_string(
            document.as_mut(),
            "activity",
            Some(&format!("{}/{}", activity.package_name, class)),
            false,
        );
    }
    let short_label={shortcut.fields().short_label.clone()};
    put_string(
        document.as_mut(),
        "shortLabel",
        short_label.as_deref(),
        true,
    );
    let long_label={shortcut.fields().long_label.clone()};
    put_string(
        document.as_mut(),
        "longLabel",
        long_label.as_deref(),
        true,
    );
    let disabled_message={shortcut.fields().disabled_message.clone()};
    put_string(
        document.as_mut(),
        "disabledMessage",
        disabled_message.as_deref(),
        true,
    );
    let categories = shortcut.fields().categories.clone();
    if !categories.is_empty() {
        document.strings(
            text("categories"),
            categories.iter().map(<[u16]>::to_vec).collect(),
        );
    }
    // Original getIntents makes independent Intent copies and restores extras.
    // The current manifest input's fixUpIntentExtras elements are actual null.
    let intents=shortcut.get_intents()?;
    if !intents.is_empty(){
        let mut uris=Vec::with_capacity(intents.len());let mut extras=Vec::with_capacity(intents.len());
        for intent in &intents{
            if !intent.has_action(){return Err(native_throwable_sdk::null_pointer_message(Some(&text("intent's action must be set"))));}
        }
        for intent in &intents{
            if intent.has_extras(){return Err(unpaired(
                "NativeDiagnostic: reached unpaired Shortcut Intent PersistableBundle AppSearch stream"));}
            extras.push(Vec::new());
        }
        for intent in &intents{uris.push(intent.to_uri()?);}
        document.strings(text("intents"), uris);
        document.bytes(text("intentPersistableExtras"), extras);
    }
    if !shortcut.fields().extras.is_empty() {
        return Err(unpaired(
            "NativeDiagnostic: reached unpaired Shortcut PersistableBundle AppSearch stream",
        ));
    }
    let timestamp={shortcut.fields().last_changed_timestamp};
    document.creation_timestamp_ms(timestamp);
    let flags = shortcut.fields().flags;
    let flattened = [
        (FLAG_DYNAMIC, "Dyn", "nDyn"),
        (FLAG_MANIFEST, "Man", "nMan"),
        (FLAG_DISABLED, "Dis", "nDis"),
        (FLAG_IMMUTABLE, "Im", "nIm"),
    ]
    .into_iter()
    .map(|(mask, yes, no)| text(if flags & mask != 0 { yes } else { no }))
    .collect();
    let icon_resource_id = shortcut.fields().icon_resource_id;
    document.longs(text("iconResId"), vec![i64::from(icon_resource_id as i32)]);
    let icon_resource_name={shortcut.fields().icon_resource_name.clone()};
    put_string(
        document.as_mut(),
        "iconResName",
        icon_resource_name.as_deref(),
        true,
    );
    let icon_uri={shortcut.fields().icon_uri.clone()};
    put_string(
        document.as_mut(),
        "iconUri",
        icon_uri.as_deref(),
        true,
    );
    let disabled_reason={shortcut.fields().disabled_reason.to_string()};
    put_string(
        document.as_mut(),
        "disabledReason",
        Some(&disabled_reason),
        false,
    );
    if !shortcut.fields().persons.is_empty() {
        return Err(unpaired(
            "NativeDiagnostic: reached unpaired positive AppSearchShortcutPerson conversion",
        ));
    }
    let locus_id={shortcut.fields().locus_id.clone()};
    put_string(
        document.as_mut(),
        "locusId",
        locus_id.as_deref(),
        false,
    );
    if !shortcut.fields().capability_bindings.is_empty() {
        return Err(unpaired(
            "NativeDiagnostic: reached unpaired positive AppSearch capability flattening",
        ));
    }
    document.ttl_ms(90 * 24 * 60 * 60 * 1000);
    // Original build applies the four flag strings after every other setter.
    document.strings(text("flags"), flattened);
    Ok(document.build())
}
/// Original Collection iteration order, converting actual retained objects.
pub fn to_generic_documents(
    shortcuts: &[Object],
    factory: &dyn Factory,
) -> Result<Vec<DocumentObject>> {
    shortcuts
        .iter()
        .map(|shortcut| instance(shortcut, factory))
        .collect()
}

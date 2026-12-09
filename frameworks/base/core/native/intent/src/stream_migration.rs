// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Instrumentation preflight for share intents and their Chooser target.

use super::Utf16Intent;
use crate::native_bundle_object::{BundleReference, Parcelable, ParcelableArrayItem, ResidentIntent};
use crate::native_handler_runtime::CallbackFailure;
use crate::native_intent::clip_data::{ClipData, ClipDescription, ClipItem};
use crate::native_spannable::PlainText;
use crate::native_uri::Uri;
use std::sync::{Arc, Mutex};

const EXTRA_STREAM: &str = "android.intent.extra.STREAM";
const EXTRA_TEXT: &str = "android.intent.extra.TEXT";
const EXTRA_HTML: &str = "android.intent.extra.HTML_TEXT";
const READ_URI: u32 = 1;

type Item = Arc<ClipItem<Utf16Intent>>;

/// Capture the normal launch value and publish any migration back to the original Intent.
pub(crate) fn migrate_for_launch(source: &Arc<Mutex<Utf16Intent>>, launch: &mut Utf16Intent)
    -> Result<(), CallbackFailure> {
    migrate(source, launch, 0)
}

fn migrate(source: &Arc<Mutex<Utf16Intent>>, launch: &mut Utf16Intent, depth: usize)
    -> Result<(), CallbackFailure> {
    if launch.clip_data.is_some() { return Ok(()); }
    let Some(extras) = launch.extras.as_ref().filter(|extras| !extras.is_parcelled()) else { return Ok(()); };
    let migration = match launch.value.action.as_deref() {
        Some(action) if action == crate::native_view::declaration_name!("android.intent.action.CHOOSER") =>
            return migrate_chooser(extras, depth),
        Some(action) if action == crate::native_view::declaration_name!("android.intent.action.SEND") => single(extras)?,
        Some(action) if action == crate::native_view::declaration_name!("android.intent.action.SEND_MULTIPLE") => multiple(extras)?,
        _ => None,
    };
    let Some((items, read_grant)) = migration else { return Ok(()); };
    let mut description = ClipDescription::default();
    description.mime_types = Some(vec![launch.value.mime_type.clone()]);
    let clip = Arc::new(ClipData::new(description, items)?);
    let mut current = source.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if current.clip_data.is_none() && current.value.action == launch.value.action
        && current.value.mime_type == launch.value.mime_type
        && current.extras.as_ref().is_some_and(|current| current.as_owner_reference() == extras.as_owner_reference()) {
        current.clip_data = Some(Arc::clone(&clip));
        if read_grant { current.value.flags |= READ_URI; }
    }
    launch.clip_data = Some(clip);
    if read_grant { launch.value.flags |= READ_URI; }
    Ok(())
}

fn migrate_chooser(extras: &BundleReference, depth: usize) -> Result<(), CallbackFailure> {
    use super::chooser::{EXTRA_INITIAL_INTENTS, EXTRA_INTENT};
    ignore_class_cast((|| {
        if let Some(target) = extras.get_intent(EXTRA_INTENT)? { migrate_target(&target, depth)?; }
        Ok(())
    })())?;
    ignore_class_cast((|| {
        if let Some(array) = extras.get_parcelable_array(EXTRA_INITIAL_INTENTS)? {
            for item in array.iter().flatten() {
                // The original unchecked cast stops this array at the first non-Intent.
                let ParcelableArrayItem::Intent(target) = item else { break; };
                migrate_target(target, depth)?;
            }
        }
        Ok(())
    })())
}

fn ignore_class_cast(result: Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
    use native_throwable_sdk::{has_catch_membership, CatchMembership};
    match result {
        Err(error) if has_catch_membership(&error, CatchMembership::ClassCast) => Ok(()),
        result => result,
    }
}

fn migrate_target(target: &ResidentIntent, depth: usize) -> Result<(), CallbackFailure> {
    if depth >= crate::native_intent::PARCEL_NESTING_LIMIT - 1 {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            crate::native_view::declaration_name!("Intent nesting exceeds the Parcel limit"))));
    }
    let mut value = target.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    migrate(target, &mut value, depth + 1)
}

fn uri(value: &Parcelable) -> Option<Arc<Uri>> {
    // The owner authenticates the issuing Parcelable class before retaining its layout.
    unsafe { crate::native_uri::retain_parcelable(value.as_reference()) }
}

fn single(extras: &BundleReference) -> Result<Option<(Vec<Item>, bool)>, CallbackFailure> {
    let stream = extras.get_uri(EXTRA_STREAM)?;
    let text = extras.get_char_sequence(EXTRA_TEXT)?;
    let html = extras.get_string(EXTRA_HTML)?;
    if stream.is_none() && text.is_none() && html.is_none() { return Ok(None); }
    let grant_read = stream.is_some();
    let item = ClipItem::new(text, html, None, stream)?;
    Ok(Some((vec![Arc::new(item)], grant_read)))
}

fn multiple(extras: &BundleReference) -> Result<Option<(Vec<Item>, bool)>, CallbackFailure> {
    let streams = extras.parcelable_list_entries(EXTRA_STREAM)?;
    let texts = extras.string_list_entries(EXTRA_TEXT)?;
    let html = extras.string_list_entries(EXTRA_HTML)?;
    let mut lengths = [streams.as_ref().map(|value| value.len()), texts.as_ref().map(|value| value.len()),
        html.as_ref().map(|value| value.len())].into_iter().flatten();
    let Some(count) = lengths.next() else { return Ok(None); };
    if count == 0 || lengths.any(|length| length != count) { return Ok(None); }
    let mut items = Vec::with_capacity(count);
    for index in 0..count {
        let stream = match streams.as_ref().and_then(|values| values[index].as_deref()) {
            Some(value) => match uri(value) { Some(value) => Some(value), None => return Ok(None) },
            None => None,
        };
        let text = texts.as_ref().and_then(|values| values[index].clone()).map(PlainText::from_owned);
        let html = html.as_ref().and_then(|values| values[index].clone());
        items.push(Arc::new(ClipItem::new(text, html, None, stream)?));
    }
    Ok(Some((items, streams.is_some())))
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 ClipDescription, ClipData.Item and TextLinks Parcel bodies used by Intent.

use binder::binder_impl::BorrowedParcel;
use binder::{Status, StatusCode};
use crate::native_activity_task_manager_framework::task_info_parcel::{
    read_activity_info_typed, write_activity_info_typed,
};
use crate::native_binder_failure_sdk::status_to_callback_failure;
use crate::native_bitmap::Bitmap;
use crate::native_bundle::Bundle;
use crate::native_handler_runtime::CallbackFailure;
use crate::native_package_manager_internal_client::ResolvedActivity;
use crate::native_persistable_bundle::PersistableBundle;
use crate::native_spannable::{SpanKind, TextRef};
use crate::native_text_utils::parcel::{read_char_sequence, write_char_sequence};
use crate::native_uri::Uri;
use native_binder_death::proxy::{read_string16_original, read_string8_original,
    write_string16, write_string8_utf16};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(crate) struct ClipDescription {
    pub(crate) label: Option<TextRef>,
    pub(crate) mime_types: Option<Vec<Option<Vec<u16>>>>,
    extras: Option<PersistableBundle>,
    timestamp: i64,
    styled_text: bool,
    classification_status: i32,
    confidences: Bundle,
}

impl Default for ClipDescription {
    fn default() -> Self {
        Self { label: None, mime_types: None, extras: None, timestamp: 0, styled_text: false,
            classification_status: 1, confidences: Bundle::empty() }
    }
}

/// The original ClipData payload retained by an Intent, including all item fields.
pub struct ClipData<I> {
    pub(crate) description: ClipDescription,
    pub(crate) icon: Option<Arc<Bitmap>>,
    items: Mutex<Vec<Arc<ClipItem<I>>>>,
    // The original reader retains received ActivityInfo on the Items but its
    // mParcelItemActivityInfos flag starts false for a newly constructed ClipData.
    parcel_activity_infos: bool,
}

/// One original item. When both URI and Intent are supplied, grants use the URI first.
pub struct ClipItem<I> {
    text: Option<TextRef>,
    html_text: Option<Vec<u16>>,
    intent: Option<Arc<Mutex<I>>>,
    uri: Option<Arc<Uri>>,
    activity_info: Option<Arc<Mutex<ResolvedActivity>>>,
    text_links: Option<TextLinks>,
}

impl<I> ClipItem<I> {
    pub(crate) fn new(text: Option<TextRef>, html_text: Option<Vec<u16>>,
        intent: Option<Arc<Mutex<I>>>, uri: Option<Arc<Uri>>) -> Result<Self, CallbackFailure> {
        if html_text.is_some() && text.is_none() {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Plain text must be supplied if HTML text is supplied".encode_utf16().collect::<Vec<_>>())));
        }
        Ok(Self { text, html_text, intent, uri, activity_info: None, text_links: None })
    }

    /// This item's actual nested Intent.
    pub fn intent(&self) -> Option<&Arc<Mutex<I>>> { self.intent.as_ref() }

    /// This item's actual Uri.
    pub fn uri(&self) -> Option<&Arc<Uri>> { self.uri.as_ref() }
}

impl<I> ClipData<I> {
    pub(crate) fn for_chooser_uri(uri: Arc<Uri>, mime_type: Option<Vec<u16>>)
        -> Result<Self, CallbackFailure> {
        let item = Arc::new(ClipItem::new(None, None, None, Some(uri))?);
        let mut description = ClipDescription::default();
        description.mime_types = Some(mime_type.into_iter().map(Some).collect());
        Self::new(description, vec![item])
    }

    pub(crate) fn new(mut description: ClipDescription, items: Vec<Arc<ClipItem<I>>>)
        -> Result<Self, CallbackFailure> {
        if let Some(text) = items.first().and_then(|item| item.text.as_ref()).map(TextRef::text) {
            if let Some(spanned) = text.spanned() {
                let length = text.len()?;
                for kind in [SpanKind::Character, SpanKind::ParagraphStyle, SpanKind::UpdateAppearance] {
                    if spanned.next_span_transition(-1, length, Some(kind))? < length {
                        description.styled_text = true;
                        break;
                    }
                }
            }
        }
        Ok(Self { description, icon: None, items: Mutex::new(items), parcel_activity_infos: false })
    }

    /// Retains the actual items in Android parcel and grant traversal order.
    pub fn items(&self) -> Vec<Arc<ClipItem<I>>> { lock(&self.items).clone() }

    pub(crate) fn len(&self) -> usize { lock(&self.items).len() }

    pub(crate) fn item_at(&self, index: usize) -> Option<Arc<ClipItem<I>>> {
        lock(&self.items).get(index).cloned()
    }

    pub(crate) fn add_item(&self, item: Arc<ClipItem<I>>) { lock(&self.items).push(item); }

    pub(crate) fn map_intents<J>(&self, mut map: impl FnMut(&I) -> Result<J, CallbackFailure>)
        -> Result<ClipData<J>, CallbackFailure> {
        let items = self.items().iter().map(|item| Ok(Arc::new(ClipItem {
            text: item.text.clone(), html_text: item.html_text.clone(),
            intent: item.intent.as_ref().map(|value| map(&lock(value))).transpose()?
                .map(|value| Arc::new(Mutex::new(value))),
            uri: item.uri.clone(), activity_info: item.activity_info.clone(), text_links: item.text_links.clone(),
        }))).collect::<Result<Vec<_>, CallbackFailure>>()?;
        Ok(ClipData { description: self.description.clone(), icon: self.icon.clone(), items: Mutex::new(items),
            parcel_activity_infos: self.parcel_activity_infos })
    }

    pub(crate) fn write(&self, parcel: &mut BorrowedParcel<'_>,
        mut write_intent: impl FnMut(&I, &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> where I: Clone {
        self.description.write(parcel)?;
        write_optional(parcel, self.icon.as_deref(), Bitmap::write_to_parcel)?;
        let items = self.items();
        write_count(parcel, items.len())?;
        for item in &items {
            write_char_sequence(item.text.as_ref(), parcel, 0)?;
            write_string8_utf16(parcel, item.html_text.as_deref()).map_err(status_to_callback_failure)?;
            let nested = item.intent.as_ref().map(|value| lock(value).clone());
            write_optional(parcel, nested.as_ref(), &mut write_intent)?;
            write_optional(parcel, item.uri.as_deref(), |uri, parcel|
                uri.write_to_parcel(parcel).map_err(status_to_callback_failure))?;
            write_activity_info_typed(parcel, if self.parcel_activity_infos { item.activity_info.as_ref() } else { None })?;
            write_optional(parcel, item.text_links.as_ref(), TextLinks::write)?;
        }
        Ok(())
    }

    pub(crate) fn read(parcel: &BorrowedParcel<'_>,
        mut read_intent: impl FnMut(&BorrowedParcel<'_>) -> Result<I, StatusCode>)
        -> Result<Self, StatusCode> {
        let description = ClipDescription::read(parcel)?;
        let icon = read_optional(parcel, |parcel| Bitmap::read_from_parcel(parcel).map_err(parcel_status))?;
        let mut items = Vec::new();
        // TextUtils writes at least two words for null text. Every other member
        // contributes at least one word even on an otherwise empty item.
        for _ in 0..read_count(parcel, 28)?.unwrap_or_default() {
            let text = read_char_sequence(parcel).map_err(parcel_status)?;
            let html_text = read_string8_original(parcel).map_err(parcel_status)?;
            let intent = read_optional(parcel, &mut read_intent)?.map(|value| Arc::new(Mutex::new(value)));
            let uri = read_optional(parcel, |parcel| Uri::read_from_parcel(parcel)
                .map_err(status_code))?.flatten().map(Arc::new);
            let activity_info = read_activity_info_typed(parcel).map_err(parcel_status)?;
            let text_links = read_optional(parcel, TextLinks::read)?;
            let mut item = ClipItem::new(text, html_text, intent, uri).map_err(parcel_status)?;
            item.activity_info = activity_info;
            item.text_links = text_links;
            items.push(Arc::new(item));
        }
        Ok(Self { description, icon, items: Mutex::new(items), parcel_activity_infos: false })
    }
}

impl<I> std::fmt::Debug for ClipData<I> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("ClipData").field("item_count", &self.len()).finish_non_exhaustive()
    }
}

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl ClipDescription {
    fn read(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        let label = read_char_sequence(parcel).map_err(parcel_status)?;
        let mime_types = read_count(parcel, 4)?.map(|count| (0..count)
            .map(|_| read_string16_original(parcel).map_err(parcel_status)).collect::<Result<_, _>>()).transpose()?;
        Ok(Self { label, mime_types, extras: PersistableBundle::read_nullable(parcel)?,
            timestamp: parcel.read()?, styled_text: parcel.read::<i32>()? != 0,
            classification_status: parcel.read()?,
            confidences: Bundle::read_nullable(parcel)?.ok_or(StatusCode::BAD_VALUE)? })
    }

    fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        write_char_sequence(self.label.as_ref(), parcel, 0)?;
        if let Some(types) = &self.mime_types {
            write_count(parcel, types.len())?;
            for mime in types { write_string16(parcel, mime.as_deref()).map_err(status_to_callback_failure)?; }
        } else {
            parcel.write(&-1i32).map_err(raw_failure)?;
        }
        PersistableBundle::write_nullable(parcel, self.extras.as_ref()).map_err(raw_failure)?;
        parcel.write(&self.timestamp).map_err(raw_failure)?;
        parcel.write(&i32::from(self.styled_text)).map_err(raw_failure)?;
        parcel.write(&self.classification_status).map_err(raw_failure)?;
        Bundle::write_nullable(parcel, Some(&self.confidences)).map_err(raw_failure)
    }
}

#[derive(Clone)]
struct TextLinks {
    text: Option<Vec<u16>>,
    links: Option<Vec<Option<TextLink>>>,
    extras: Option<Bundle>,
}

#[derive(Clone)]
struct TextLink {
    scores: Vec<(Option<Vec<u16>>, f32)>,
    start: i32,
    end: i32,
    extras: Option<Bundle>,
}

impl TextLinks {
    fn read(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        let text = read_string16_original(parcel).map_err(parcel_status)?;
        let links = read_count(parcel, 4)?.map(|count| (0..count)
            .map(|_| read_optional(parcel, TextLink::read)).collect::<Result<_, _>>()).transpose()?;
        Ok(Self { text, links, extras: Bundle::read_nullable(parcel)? })
    }

    fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        write_string16(parcel, self.text.as_deref()).map_err(status_to_callback_failure)?;
        if let Some(links) = &self.links {
            write_count(parcel, links.len())?;
            for link in links { write_optional(parcel, link.as_ref(), TextLink::write)?; }
        } else {
            parcel.write(&-1i32).map_err(raw_failure)?;
        }
        Bundle::write_nullable(parcel, self.extras.as_ref()).map_err(raw_failure)
    }
}

impl TextLink {
    fn read(parcel: &BorrowedParcel<'_>) -> Result<Self, StatusCode> {
        let mut scores = Vec::new();
        for _ in 0..read_count(parcel, 8)?.ok_or(StatusCode::BAD_VALUE)? {
            scores.push((read_string16_original(parcel).map_err(parcel_status)?, parcel.read()?));
        }
        let start = parcel.read()?;
        let end = parcel.read()?;
        if start > end { return Err(StatusCode::BAD_VALUE); }
        Ok(Self { scores, start, end, extras: Bundle::read_nullable(parcel)? })
    }

    fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        write_count(parcel, self.scores.len())?;
        for (key, score) in &self.scores {
            write_string16(parcel, key.as_deref()).map_err(status_to_callback_failure)?;
            parcel.write(score).map_err(raw_failure)?;
        }
        parcel.write(&self.start).map_err(raw_failure)?;
        parcel.write(&self.end).map_err(raw_failure)?;
        Bundle::write_nullable(parcel, self.extras.as_ref()).map_err(raw_failure)
    }
}

fn read_count(parcel: &BorrowedParcel<'_>, minimum_size: i32) -> Result<Option<usize>, StatusCode> {
    let count = parcel.read::<i32>()?;
    if count == -1 { return Ok(None); }
    let available = parcel.get_data_size() - parcel.get_data_position();
    if count < 0 || count > available / minimum_size { return Err(StatusCode::BAD_VALUE); }
    Ok(Some(count as usize))
}

fn write_count(parcel: &mut BorrowedParcel<'_>, count: usize) -> Result<(), CallbackFailure> {
    parcel.write(&i32::try_from(count).map_err(CallbackFailure::new)?).map_err(raw_failure)
}

fn read_optional<T>(parcel: &BorrowedParcel<'_>, read: impl FnOnce(&BorrowedParcel<'_>)
    -> Result<T, StatusCode>) -> Result<Option<T>, StatusCode> {
    if parcel.read::<i32>()? == 0 { Ok(None) } else { read(parcel).map(Some) }
}

fn write_optional<T>(parcel: &mut BorrowedParcel<'_>, value: Option<&T>,
    write: impl FnOnce(&T, &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure>)
    -> Result<(), CallbackFailure> {
    parcel.write(&i32::from(value.is_some())).map_err(raw_failure)?;
    if let Some(value) = value { write(value, parcel)?; }
    Ok(())
}

fn raw_failure(status: StatusCode) -> CallbackFailure { status_to_callback_failure(status.into()) }

fn status_code(status: Status) -> StatusCode {
    let code = status.transaction_error();
    if code == StatusCode::OK { StatusCode::BAD_VALUE } else { code }
}

pub(crate) fn parcel_status(failure: CallbackFailure) -> StatusCode {
    status_code(crate::native_binder_failure_sdk::callback_failure_to_status(failure))
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccessibilityEvent and its AccessibilityRecord payloads on the original Parcel path.

use binder::binder_impl::{BorrowedParcel, Deserialize, Serialize};
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use crate::{
    native_bundle_object::Parcelable,
    native_spannable::{PlainText, TextRef},
    native_text_utils::parcel::{read_char_sequence, write_char_sequence},
};

type Result<T> = std::result::Result<T, CallbackFailure>;

pub(crate) const VIEW_FOCUSED: i32 = 0x0008;
pub(crate) const VIEW_TEXT_CHANGED: i32 = 0x0010;
pub(crate) const WINDOW_STATE_CHANGED: i32 = 0x0020;
pub(crate) const VIEW_SCROLLED: i32 = 0x1000;
pub(crate) const TEXT_SELECTION_CHANGED: i32 = 0x2000;
pub(crate) const WINDOW_CONTENT_CHANGED: i32 = 0x0800;
pub(crate) const SUBTREE_CHANGED: i32 = 0x0001;
pub(crate) const PANE_DISAPPEARED: i32 = 0x0020;
pub(crate) const STATE_DESCRIPTION_CHANGED: i32 = 0x0040;
pub(crate) const RECURRING_EVENT_DELAY_MILLIS: u64 = 100;
pub(crate) const POPULATES_TEXT: i32 =
    0x1 | 0x2 | 0x4 | VIEW_FOCUSED | WINDOW_STATE_CHANGED | 0x80 | 0x100
    | VIEW_TEXT_CHANGED | TEXT_SELECTION_CHANGED | 0x8000 | 0x20000;

const UNDEFINED: i32 = -1;
const UNDEFINED_ITEM_ID: i32 = i32::MAX;
const CHECKED: i32 = 0x001;
const ENABLED: i32 = 0x002;
const PASSWORD: i32 = 0x004;
const SCROLLABLE: i32 = 0x100;
const IMPORTANT: i32 = 0x200;
const DATA_SENSITIVE: i32 = 0x400;

fn make_node_id(view: i32, virtual_descendant: i32) -> i64 {
    (i64::from(virtual_descendant) << 32) | i64::from(view)
}

#[derive(Clone)]
pub(crate) struct AccessibilityRecord {
    pub(crate) sealed: bool,
    properties: i32,
    pub(crate) current_item_index: i32,
    pub(crate) item_count: i32,
    pub(crate) from_index: i32,
    pub(crate) to_index: i32,
    pub(crate) scroll: [i32; 2],
    pub(crate) scroll_delta: [i32; 2],
    pub(crate) max_scroll: [i32; 2],
    pub(crate) added_count: i32,
    pub(crate) removed_count: i32,
    // Original CharSequence members and text list retain their actual text/spans.
    pub(crate) class_name: Option<TextRef>,
    pub(crate) content_description: Option<TextRef>,
    pub(crate) before_text: Option<TextRef>,
    pub(crate) text: Vec<Option<TextRef>>,
    // The declaring Parcelable owns the body; there is no event-specific object registry.
    pub(crate) parcelable_data: Option<Parcelable>,
    pub(crate) window_id: i32,
    pub(crate) source_node_id: i64,
    pub(crate) display_id: i32,
}

impl Default for AccessibilityRecord {
    fn default() -> Self {
        Self {
            sealed: false,
            properties: 0,
            current_item_index: UNDEFINED,
            item_count: UNDEFINED,
            from_index: UNDEFINED,
            to_index: UNDEFINED,
            scroll: [0; 2],
            scroll_delta: [UNDEFINED; 2],
            max_scroll: [0; 2],
            added_count: UNDEFINED,
            removed_count: UNDEFINED,
            class_name: None,
            content_description: None,
            before_text: None,
            text: Vec::new(),
            parcelable_data: None,
            window_id: UNDEFINED,
            source_node_id: make_node_id(UNDEFINED_ITEM_ID, UNDEFINED_ITEM_ID),
            display_id: UNDEFINED,
        }
    }
}

impl AccessibilityRecord {
    pub(crate) fn set_source(&mut self, view_id: i32, window_id: i32, important: bool, sensitive: bool) {
        self.set_property(IMPORTANT, important);
        self.set_property(DATA_SENSITIVE, sensitive);
        self.source_node_id = make_node_id(view_id, UNDEFINED);
        self.window_id = window_id;
    }

    fn set_property(&mut self, property: i32, value: bool) {
        if value { self.properties |= property; } else { self.properties &= !property; }
    }

    pub(crate) fn set_enabled(&mut self, value: bool) { self.set_property(ENABLED, value); }
    pub(crate) fn set_password(&mut self, value: bool) { self.set_property(PASSWORD, value); }
    pub(crate) fn set_checked(&mut self, value: bool) { self.set_property(CHECKED, value); }
    pub(crate) fn set_scrollable(&mut self, value: bool) { self.set_property(SCROLLABLE, value); }
    pub(crate) fn is_sensitive(&self) -> bool { self.properties & DATA_SENSITIVE != 0 }

    pub(crate) fn append_text(&mut self, text: TextRef) -> Result<()> {
        self.text.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        self.text.push(Some(text));
        Ok(())
    }

    fn write(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<()> {
        for value in [self.properties, self.current_item_index, self.item_count, self.from_index,
            self.to_index, self.scroll[0], self.scroll[1], self.scroll_delta[0], self.scroll_delta[1],
            self.max_scroll[0], self.max_scroll[1], self.added_count, self.removed_count]
        {
            write(parcel, &value)?;
        }
        for value in [&self.class_name, &self.content_description, &self.before_text] {
            write_char_sequence(value.as_ref(), parcel, flags)?;
        }
        let class = self.parcelable_data.as_ref().map(|data| data.class_name()).unwrap_or("");
        crate::native_parcel_owner::value::write_parcelable(parcel, self.parcelable_data.as_ref(), class,
            flags, |data, parcel, flags| {
                let result = data.write(parcel, flags);
                if !result.failure.is_null() {
                    return Err(unsafe { CallbackFailure::from_owned_handle(result.failure) });
                }
                binder::binder_impl::status_result(result.status)
                    .map_err(|status| status_to_callback_failure(status.into()))
            })?;
        write(parcel, &count(self.text.len())?)?;
        for text in &self.text {
            // Parcel.writeValue checks String before CharSequence.
            match text {
                None => write(parcel, &-1_i32)?,
                Some(value) if value.text().as_any().is::<PlainText>() => {
                    write(parcel, &0_i32)?;
                    let units = value.text().to_utf16()?;
                    proxy::write_string16(parcel, Some(&units)).map_err(status_to_callback_failure)?;
                }
                Some(value) => {
                    write(parcel, &10_i32)?;
                    write_char_sequence(Some(value), parcel, 0)?;
                }
            }
        }
        write(parcel, &self.window_id)?;
        write(parcel, &self.source_node_id)?;
        write(parcel, &self.display_id)?;
        write(parcel, &i32::from(self.sealed))
    }

    fn read(parcel: &BorrowedParcel<'_>) -> Result<Self> {
        let mut record = Self {
            properties: read(parcel)?,
            current_item_index: read(parcel)?,
            item_count: read(parcel)?,
            from_index: read(parcel)?,
            to_index: read(parcel)?,
            scroll: [read(parcel)?, read(parcel)?],
            scroll_delta: [read(parcel)?, read(parcel)?],
            max_scroll: [read(parcel)?, read(parcel)?],
            added_count: read(parcel)?,
            removed_count: read(parcel)?,
            class_name: read_char_sequence(parcel)?,
            content_description: read_char_sequence(parcel)?,
            before_text: read_char_sequence(parcel)?,
            ..Self::default()
        };
        record.parcelable_data = crate::native_parcel_owner::value::read_parcelable(parcel, "android.os.Parcelable",
            |_| crate::native_parcel_owner::value::ParcelableCreatorMatch::Unimplemented)?;
        let text_count = read_count(parcel)?;
        record.text.try_reserve_exact(text_count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for _ in 0..text_count {
            let text = match read::<i32>(parcel)? {
                -1 => None,
                0 => proxy::read_string16_original(parcel)?.map(PlainText::from_owned),
                10 => read_char_sequence(parcel)?,
                _ => return Err(proxy::bad_type_parcelable_message(crate::native_view::declaration_name!(
                    "AccessibilityRecord text list contains a value outside CharSequence"))),
            };
            record.text.push(text);
        }
        record.window_id = read(parcel)?;
        record.source_node_id = read(parcel)?;
        record.display_id = read(parcel)?;
        record.sealed = read::<i32>(parcel)? == 1;
        Ok(record)
    }
}

/// Access to the owning Framework event across the original platform service boundary.
#[derive(Clone, Default)]
pub struct AccessibilityEvent {
    pub(crate) record: AccessibilityRecord,
    pub(crate) event_type: i32,
    pub(crate) movement_granularity: i32,
    pub(crate) action: i32,
    pub(crate) content_change_types: i32,
    pub(crate) window_change_types: i32,
    pub(crate) speech_state_change_types: i32,
    pub(crate) package_name: Option<TextRef>,
    pub(crate) event_time: i64,
    pub(crate) connection_id: Option<i32>,
    pub(crate) records: Vec<AccessibilityRecord>,
}

impl AccessibilityEvent {
    pub(crate) fn new(event_type: i32) -> Self {
        Self { event_type, ..Self::default() }
    }

    pub fn event_type(&self) -> i32 { self.event_type }
    pub fn window_id(&self) -> i32 { self.record.window_id }
    pub fn display_id(&self) -> i32 { self.record.display_id }
    pub fn source_node_id(&self) -> i64 { self.record.source_node_id }
    pub fn action(&self) -> i32 { self.action }
    pub fn is_important(&self) -> bool { self.record.properties & IMPORTANT != 0 }
    pub fn is_data_sensitive(&self) -> bool { self.record.is_sensitive() }
    pub fn is_sealed(&self) -> bool { self.record.sealed }
    pub fn reported_package(&self) -> Result<Option<Vec<u16>>> {
        self.package_name.as_ref().map(|name| name.text().to_utf16()).transpose()
    }
    pub fn set_reported_package(&mut self, package: Option<Vec<u16>>) {
        self.package_name = package.map(PlainText::from_owned);
    }
    pub fn set_window_id(&mut self, window: i32) { self.record.window_id = window; }
    pub fn set_display_id(&mut self, display: i32) { self.record.display_id = display; }
    pub fn set_event_time(&mut self, time: i64) { self.event_time = time; }
    pub fn clear_source(&mut self) {
        self.record.window_id = UNDEFINED;
        self.record.source_node_id = make_node_id(UNDEFINED_ITEM_ID, UNDEFINED);
        self.record.set_property(IMPORTANT, true);
    }
    pub fn seal_for_service(&mut self, connection_id: Option<i32>) {
        if connection_id.is_none() { self.clear_source(); }
        self.connection_id = connection_id;
        self.record.sealed = true;
        for record in &mut self.records { record.sealed = true; }
    }
    pub fn windows_changed(display: i32, window: i32, changes: i32) -> Self {
        let mut event = Self::new(0x0040_0000); // TYPE_WINDOWS_CHANGED
        event.record.display_id = display;
        event.record.window_id = window;
        event.window_change_types = changes;
        event.record.set_property(IMPORTANT, true);
        event
    }

    pub(crate) fn append_record(&mut self, record: AccessibilityRecord) -> Result<()> {
        self.records.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        self.records.push(record);
        Ok(())
    }

    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<()> {
        for value in [i32::from(self.record.sealed), self.event_type, self.movement_granularity,
            self.action, self.content_change_types, self.window_change_types, self.speech_state_change_types]
        {
            write(parcel, &value)?;
        }
        write_char_sequence(self.package_name.as_ref(), parcel, 0)?;
        write(parcel, &self.event_time)?;
        write(parcel, &self.connection_id.unwrap_or(UNDEFINED))?;
        self.record.write(parcel, flags)?;
        write(parcel, &count(self.records.len())?)?;
        for record in &self.records {
            record.write(parcel, flags)?;
        }
        Ok(())
    }

    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self> {
        // The body supplies the effective sealed flag, as in initFromParcel.
        let _sealed: i32 = read(parcel)?;
        let event_type = read(parcel)?;
        let movement_granularity = read(parcel)?;
        let action = read(parcel)?;
        let content_change_types = read(parcel)?;
        let window_change_types = read(parcel)?;
        let speech_state_change_types = read(parcel)?;
        let package_name = read_char_sequence(parcel)?;
        let event_time = read(parcel)?;
        let connection_id = read::<i32>(parcel)?;
        let record = AccessibilityRecord::read(parcel)?;
        let record_count = read_count(parcel)?;
        let mut records = Vec::new();
        records.try_reserve_exact(record_count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for _ in 0..record_count {
            records.push(AccessibilityRecord::read(parcel)?);
        }
        Ok(Self { record, event_type, movement_granularity, action, content_change_types, window_change_types,
            speech_state_change_types, package_name, event_time, connection_id: (connection_id != UNDEFINED)
                .then_some(connection_id), records })
    }
}

fn write<T: Serialize + ?Sized>(parcel: &mut BorrowedParcel<'_>, value: &T) -> Result<()> {
    parcel.write(value).map_err(|status| status_to_callback_failure(status.into()))
}

fn read<T: Deserialize>(parcel: &BorrowedParcel<'_>) -> Result<T> {
    parcel.read().map_err(|status| status_to_callback_failure(status.into()))
}

fn count(length: usize) -> Result<i32> {
    i32::try_from(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())
}

fn read_count(parcel: &BorrowedParcel<'_>) -> Result<usize> {
    let length: i32 = read(parcel)?;
    let remaining = parcel.get_data_size().saturating_sub(parcel.get_data_position());
    if length > remaining / 4 {
        return Err(proxy::bad_type_parcelable_message(crate::native_view::declaration_name!(
            "AccessibilityEvent list length exceeds the Parcel")));
    }
    Ok(length.max(0) as usize)
}

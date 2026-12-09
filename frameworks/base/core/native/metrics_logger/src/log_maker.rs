// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.metrics.LogMaker fields needed by the current Framework consumers.

#[cfg(native_framework_libcore)]
use crate::native_event_log_client;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_event_log_client::EventItem;
use std::collections::BTreeMap;

const CATEGORY: i32 = 757;
const TYPE: i32 = 758;
const SUBTYPE: i32 = 759;
const PACKAGE_NAME: i32 = 806;
const LATENCY_MILLIS: i32 = 1359;
const MAX_SERIALIZED_SIZE: usize = 4000;

/// Original tagged types reached by the notification, counter and display consumers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogValue {
    /// A boxed Integer.
    Int32(i32),
    /// A boxed Long.
    Int64(i64),
    /// A Java String, preserving unpaired UTF-16 surrogates.
    Text(Vec<u16>),
}

impl LogValue {
    fn string_units(&self) -> Vec<u16> {
        match self {
            Self::Int32(value) => value.to_string().to_utf16_vec(),
            Self::Int64(value) => value.to_string().to_utf16_vec(),
            Self::Text(value) => value.clone(),
        }
    }
}

// String.getBytes() uses Android's UTF-8 default charset; its malformed-input replacement
// is one '?' byte. This precaution is deliberately distinct from EventLog's JNI encoding.
fn utf8_size(units: &[u16]) -> usize {
    char::decode_utf16(units.iter().copied())
        .map(|unit| unit.map_or(1, char::len_utf8)).sum()
}

fn info(units: &[u16]) {
    native_log_println::println(4, &"LogBuilder".to_utf16_vec(), units);
}

/// Per-object original LogMaker data. Null stored by setters differs from a removed tag.
pub struct LogMaker {
    entries: BTreeMap<i32, Option<LogValue>>,
}

impl LogMaker {
    /// Original category constructor; it does not assign a type.
    pub fn new(category: i32) -> Self {
        let mut entries = BTreeMap::new();
        entries.insert(CATEGORY, Some(LogValue::Int32(category)));
        Self { entries }
    }

    /// Original LogMaker.setCategory replaces the integer 757 field without tagged-data checks.
    pub fn set_category(&mut self, category: i32) -> &mut Self {
        self.entries.insert(CATEGORY, Some(LogValue::Int32(category)));
        self
    }

    /// Replaces the type, including the explicit UNKNOWN value zero.
    pub fn set_type(&mut self, value: i32) -> &mut Self {
        self.entries.insert(TYPE, Some(LogValue::Int32(value)));
        self
    }

    /// Original getType: absent, null and a non-Integer value all mean TYPE_UNKNOWN.
    pub fn get_type(&self) -> i32 {
        match self.entries.get(&TYPE) {
            Some(Some(LogValue::Int32(value))) => *value,
            _ => 0,
        }
    }

    /// Replaces the subtype without applying the tagged-value size precaution.
    pub fn set_subtype(&mut self, value: i32) -> &mut Self {
        self.entries.insert(SUBTYPE, Some(LogValue::Int32(value)));
        self
    }

    /// Replaces package data, storing an explicit null when passed None.
    pub fn set_package_name(&mut self, value: Option<&str>) -> &mut Self {
        self.set_package_name_utf16(value.map(|text| text.to_utf16_vec()))
    }

    /// The same package setter for an original UTF-16 producer.
    pub fn set_package_name_utf16(&mut self, value: Option<Vec<u16>>) -> &mut Self {
        self.entries.insert(PACKAGE_NAME, value.map(LogValue::Text));
        self
    }

    /// Replaces latency with its original Long type.
    pub fn set_latency(&mut self, value: i64) -> &mut Self {
        self.entries.insert(LATENCY_MILLIS, Some(LogValue::Int64(value)));
        self
    }

    /// Original addTaggedData: null clears the key; an oversized value is logged and omitted.
    /// Omission leaves a previously stored value intact, as the original put is not reached.
    pub fn add_tagged_data(&mut self, tag: i32, value: Option<LogValue>) -> &mut Self {
        let Some(value) = value else {
            return self.clear_tagged_data(tag);
        };
        let units = value.string_units();
        if utf8_size(&units) > MAX_SERIALIZED_SIZE {
            let mut text: Vec<_> = "Log value too long, omitted: ".to_utf16_vec();
            text.extend_from_slice(&units);
            info(&text);
        } else {
            self.entries.insert(tag, Some(value));
        }
        self
    }

    /// Removes one tag, retaining all other entries.
    pub fn clear_tagged_data(&mut self, tag: i32) -> &mut Self {
        self.entries.remove(&tag);
        self
    }

    pub(super) fn put(&mut self, tag: i32, value: LogValue) {
        self.entries.insert(tag, Some(value));
    }

    // Arrays.toString(Object[]) has ascending SparseArray keys, brackets and comma-space
    // separators. Both explicit null and text "null" occupy four bytes in this size check.
    fn serialized_size(&self) -> usize {
        let mut size = 2;
        for (index, (key, value)) in self.entries.iter().enumerate() {
            if index != 0 { size += 2; }
            size += key.to_string().len() + 2;
            size += value.as_ref().map_or(4, |value| utf8_size(&value.string_units()));
        }
        size
    }

    pub(super) fn serialize(&self) -> Result<Vec<EventItem<'_>>, super::MetricsLogError> {
        let size = self.serialized_size();
        if size > MAX_SERIALIZED_SIZE {
            info(&format!("Log line too long, did not emit: {size} bytes.")
                .to_utf16_vec());
            return Err(super::MetricsLogError::serialized_line_too_long());
        }
        let mut out = Vec::with_capacity(self.entries.len() * 2);
        for (key, value) in &self.entries {
            out.push(EventItem::Int32(*key));
            out.push(match value {
                Some(LogValue::Int32(value)) => EventItem::Int32(*value),
                Some(LogValue::Int64(value)) => EventItem::Int64(*value),
                Some(LogValue::Text(value)) => EventItem::StringUtf16(value),
                None => EventItem::Null,
            });
        }
        Ok(out)
    }
}

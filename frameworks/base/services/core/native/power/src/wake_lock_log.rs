// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/power/WakeLockLog.java
// Copyright (C) 2019 The Android Open Source Project

//! WakeLockLog's original tag database and compact ring for Notifier acquire/release events.
//! The formatter's captured defaults remain owned here; dumpsys readout is a separate consumer.
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

use crate::native_power::PowerError;
use native_framework::native_core_oj::native_calendar::{self, SelectedCalendar};
use native_framework::native_handler_runtime::CallbackFailure;
use native_locale_client::{Category, LocaleValue};
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::borrow::Cow;
use std::sync::{Arc, Mutex};

#[allow(dead_code)]
struct DateFormat {
    // DATE_FORMAT is one static formatter, not a fresh default lookup per instance or dump.
    // Formatting must use these captured defaults with the shared ICU4C implementation.
    locale: LocaleValue,
    calendar: SelectedCalendar,
    pattern: &'static str,
}
static DATE_FORMAT: Lazy<Mutex<Option<Arc<Mutex<DateFormat>>>>> = Lazy::new(|| Mutex::new(None));

#[derive(Debug)]
struct LocaleFailure(native_locale_client::DefaultError);
impl std::fmt::Display for LocaleFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}
impl std::error::Error for LocaleFailure {}

pub(in crate::native_power) struct WakeLockLog {
    lock: Monitor,
    state: Mutex<LogState>,
    #[allow(dead_code)]
    date_format: Arc<Mutex<DateFormat>>,
}
struct LogState {
    // One tag database shared by the log's translator and eviction callback, not copied.
    tags: Vec<Option<Tag>>,
    buffer: Vec<u8>,
    temp: [u8; 9],
    #[allow(dead_code)] // Reserved original second scratch buffer for the eventual dump reader.
    read_write: [u8; 9],
    start: usize,
    end: usize,
    start_time: i64,
    latest_time: i64,
    change_count: i64,
}
struct Tag {
    name: String,
    owner_uid: i32,
    last_used: i64,
}
impl LogState {
    fn byte(&self, index: usize) -> u8 {
        self.buffer[index % self.buffer.len()]
    }
    fn set_byte(&mut self, index: usize, value: u8) {
        let index = index % self.buffer.len();
        self.buffer[index] = value;
    }
    fn entry_size(&self, index: usize) -> usize {
        let header = self.byte(index);
        if header & 0x80 != 0 {
            2
        } else if header & 0x40 != 0 {
            3
        } else {
            9
        }
    }
    fn available(&self) -> usize {
        match self.end.cmp(&self.start) {
            std::cmp::Ordering::Greater => self.buffer.len() - (self.end - self.start),
            std::cmp::Ordering::Less => self.start - self.end,
            std::cmp::Ordering::Equal => self.buffer.len(),
        }
    }
    fn remove_oldest(&mut self) {
        if self.start == self.end {
            return;
        }
        let size = self.entry_size(self.start);
        let time = if size == 9 {
            let mut bytes = [0; 8];
            for (offset, byte) in bytes.iter_mut().enumerate() {
                *byte = self.byte(self.start + offset + 1);
            }
            i64::from_be_bytes(bytes)
        } else {
            self.start_time
                .wrapping_add(i64::from(self.byte(self.start + size - 1)))
        };
        self.start = (self.start + size) % self.buffer.len();
        self.start_time = time;
        self.change_count = self.change_count.wrapping_add(1);
    }
    fn write(&mut self, bytes: &[u8], when: i64) {
        if self.start == self.end {
            self.start_time = when;
        }
        while self.available() < bytes.len() + 1 {
            self.remove_oldest();
        }
        for (offset, byte) in bytes.iter().enumerate() {
            self.set_byte(self.end + offset, *byte);
        }
        self.end = (self.end + bytes.len()) % self.buffer.len();
        self.latest_time = when;
        self.change_count = self.change_count.wrapping_add(1);
    }
    // TagDatabase's eviction callback rewrites every retained reference to INVALID(127)
    // before the oldest tag slot is reused for a different (tag, UID) identity.
    fn clear_tag_index(&mut self, tag_index: u8) {
        let mut index = self.start;
        while index != self.end {
            let size = self.entry_size(index);
            let header = self.byte(index);
            if size == 3 && self.byte(index + 1) & 0x7f == tag_index {
                self.set_byte(index + 1, 127);
            } else if size == 2 && header & 0x7f == tag_index {
                self.set_byte(index, 0xff);
            }
            index = (index + size) % self.buffer.len();
        }
    }
    fn tag_index(&mut self, name: &str, owner_uid: i32) -> u8 {
        if let Some(index) = self.tags.iter().position(|tag| {
            tag.as_ref()
                .map_or(false, |tag| tag.name == name && tag.owner_uid == owner_uid)
        }) {
            return index as u8;
        }
        let index = self
            .tags
            .iter()
            .position(Option::is_none)
            .unwrap_or_else(|| {
                self.tags
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, tag)| tag.as_ref().expect("full tag database").last_used)
                    .expect("nonempty tag database")
                    .0
            });
        if self.tags[index].is_some() {
            self.clear_tag_index(index as u8);
        }
        self.tags[index] = Some(Tag {
            name: name.to_owned(),
            owner_uid,
            last_used: 0,
        });
        index as u8
    }
    fn append(&mut self, event: u8, name: &str, owner_uid: i32, flags: u8, when: i64) {
        let index = self.tag_index(name, owner_uid);
        if self.start == self.end {
            self.start_time = when;
            self.latest_time = when;
        }
        if when < self.latest_time {
            return;
        } // Original negative-relative-time drop.
        if when - self.latest_time > 255 {
            self.temp[0] = 0;
            self.temp[1..9].copy_from_slice(&when.to_be_bytes());
            let reset = self.temp;
            self.write(&reset, when);
        }
        let relative = (when - self.latest_time) as u8;
        if event == 1 {
            self.temp[..3].copy_from_slice(&[0x40 | (flags & 0x3f), index, relative]);
            let entry = [self.temp[0], self.temp[1], self.temp[2]];
            self.write(&entry, when);
        } else {
            self.temp[..2].copy_from_slice(&[0x80 | index, relative]);
            let entry = [self.temp[0], self.temp[1]];
            self.write(&entry, when);
        }
        self.tags[index as usize]
            .as_mut()
            .expect("tag inserted")
            .last_used = when;
    }
}
impl WakeLockLog {
    pub(in crate::native_power) fn new() -> Result<Self, PowerError> {
        // Original class static initializer precedes instance construction. No Java classloader,
        // reflection or VM initialization chain is a Native dependency here.
        let date_format = {
            let mut slot = DATE_FORMAT.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(format) = &*slot {
                format.clone()
            } else {
                let locale = LocaleValue::default_category(Category::Format).map_err(|error| {
                    PowerError::Construction(CallbackFailure::new(LocaleFailure(error)))
                })?;
                let calendar = native_calendar::get_instance_for_locale_owned(&locale)
                    .map_err(|error| PowerError::Construction(CallbackFailure::new(error)))?;
                let format = Arc::new(Mutex::new(DateFormat {
                    locale,
                    calendar,
                    pattern: "MM-dd HH:mm:ss.SSS",
                }));
                *slot = Some(format.clone());
                format
            }
        };
        Ok(Self {
            lock: Monitor::new(),
            state: Mutex::new(LogState {
                tags: (0..127).map(|_| None).collect(),
                buffer: vec![0; 10 * 1024],
                temp: [0; 9],
                read_write: [0; 9],
                start: 0,
                end: 0,
                start_time: 0,
                latest_time: 0,
                change_count: 0,
            }),
            date_format,
        })
    }
    pub(in crate::native_power) fn acquired(&self, tag: &str, owner_uid: u32, flags: u32) {
        self.event(1, tag, owner_uid, flags);
    }
    pub(in crate::native_power) fn released(&self, tag: &str, owner_uid: u32) {
        self.event(2, tag, owner_uid, 0);
    }
    fn event(&self, event: u8, tag: &str, owner_uid: u32, flags: u32) {
        // WakeLockLog reads the wall clock before its own monitor, separately from PMS uptime.
        let when = native_system_time::current_time_millis();
        let level = match flags & crate::native_power::WAKE_LOCK_LEVEL_MASK {
            crate::native_power::PARTIAL_WAKE_LOCK => 1,
            crate::native_power::FULL_WAKE_LOCK => 2,
            crate::native_power::SCREEN_DIM_WAKE_LOCK => 3,
            crate::native_power::SCREEN_BRIGHT_WAKE_LOCK => 4,
            crate::native_power::PROXIMITY_SCREEN_OFF_WAKE_LOCK => 5,
            crate::native_power::DOZE_WAKE_LOCK => 6,
            crate::native_power::DRAW_WAKE_LOCK => 7,
            _ => 0,
        };
        let encoded_flags = level
            | if flags & crate::native_power::ON_AFTER_RELEASE != 0 {
                0x8
            } else {
                0
            }
            | if flags & crate::native_power::ACQUIRE_CAUSES_WAKEUP != 0 {
                0x10
            } else {
                0
            }
            | if flags & crate::native_power::SYSTEM_WAKELOCK != 0 {
                0x20
            } else {
                0
            };
        let reduced = reduce_tag(tag);
        let _monitor = self.lock.enter();
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .append(
                event,
                reduced.as_ref(),
                owner_uid as i32,
                encoded_flags,
                when,
            );
    }
}

fn reduce_tag(tag: &str) -> Cow<'_, str> {
    let Some(prefix) = ["*job*/", "*gms_scheduler*/", "IntentOp:"]
        .iter().find(|prefix| tag.starts_with(**prefix)) else { return Cow::Borrowed(tag) };
    let end = tag.rfind('/').unwrap_or(0).max(tag.rfind('.').unwrap_or(0));
    let mut reduced = prefix.to_string();
    let mut next = true;
    for character in tag[prefix.len()..end.max(prefix.len())].chars() {
        let marker = character == '/' || character == '.';
        if marker || next {
            reduced.push(character);
        }
        next = marker;
    }
    reduced.push_str(&tag[end.max(prefix.len())..]);
    Cow::Owned(reduced)
}

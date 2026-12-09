// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/accessibility/AccessibilityNodeInfo.java
// Copyright (C) 2011 The Android Open Source Project

//! Original AccessibilityNodeInfo fields produced by the native View tree.
use binder::binder_impl::{BorrowedParcel, Serialize};
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use crate::{native_spannable::TextRef, native_text_utils::parcel::write_char_sequence};

type Result<T> = std::result::Result<T, CallbackFailure>;
pub(crate) const HOST_VIEW_ID: i32 = -1;
const UNDEFINED_NODE: i64 = node_id(i32::MAX, i32::MAX);

pub(crate) mod action {
    pub(crate) const FOCUS: i32 = 1;
    pub(crate) const CLEAR_FOCUS: i32 = 2;
    pub(crate) const SELECT: i32 = 4;
    pub(crate) const CLEAR_SELECTION: i32 = 8;
    pub(crate) const CLICK: i32 = 16;
    pub(crate) const LONG_CLICK: i32 = 32;
    pub(crate) const ACCESSIBILITY_FOCUS: i32 = 64;
    pub(crate) const CLEAR_ACCESSIBILITY_FOCUS: i32 = 128;
    pub(crate) const SCROLL_FORWARD: i32 = 4096;
    pub(crate) const SCROLL_BACKWARD: i32 = 8192;
    pub(crate) const SHOW_ON_SCREEN: i32 = 0x0102_0036;
    pub(crate) const SCROLL_TO_POSITION: i32 = 0x0102_0037;
    pub(crate) const SCROLL_UP: i32 = 0x0102_0038;
    pub(crate) const SCROLL_DOWN: i32 = 0x0102_003a;
    pub(crate) const SHOW_TOOLTIP: i32 = 0x0102_0044;
    pub(crate) const HIDE_TOOLTIP: i32 = 0x0102_0045;
}

pub(crate) const fn node_id(view_id: i32, virtual_id: i32) -> i64 {
    ((virtual_id as i64) << 32) | view_id as i64
}

pub(crate) struct CollectionInfo {
    pub(crate) rows: i32,
    pub(crate) columns: i32,
    pub(crate) hierarchical: bool,
    pub(crate) selection_mode: i32,
}

pub(crate) struct CollectionItem {
    pub(crate) row: i32,
    pub(crate) heading: bool,
    pub(crate) checked: bool,
}

pub(crate) struct AccessibilityNode {
    pub(crate) source: i64,
    pub(crate) window_id: i32,
    pub(crate) parent: i64,
    pub(crate) children: Vec<i64>,
    pub(crate) bounds_in_parent: [i32; 4],
    pub(crate) bounds_in_screen: [i32; 4],
    pub(crate) bounds_in_window: [i32; 4],
    pub(crate) properties: i32,
    pub(crate) package: Option<TextRef>,
    pub(crate) class: Option<TextRef>,
    pub(crate) text: Option<TextRef>,
    pub(crate) hint: Option<TextRef>,
    pub(crate) state_description: Option<TextRef>,
    pub(crate) content_description: Option<TextRef>,
    pub(crate) pane_title: Option<TextRef>,
    pub(crate) tooltip: Option<TextRef>,
    pub(crate) view_id_resource_name: Option<Vec<u16>>,
    pub(crate) selection: [i32; 2],
    pub(crate) movement_granularities: i32,
    pub(crate) input_type: i32,
    pub(crate) live_region: i32,
    pub(crate) collection: Option<CollectionInfo>,
    pub(crate) collection_item: Option<CollectionItem>,
    pub(crate) standard_actions: i64,
}

impl Default for AccessibilityNode {
    fn default() -> Self {
        Self {
            source: UNDEFINED_NODE,
            window_id: -1,
            parent: UNDEFINED_NODE,
            children: Vec::new(),
            bounds_in_parent: [0; 4],
            bounds_in_screen: [0; 4],
            bounds_in_window: [0; 4],
            properties: 0,
            package: None,
            class: None,
            text: None,
            hint: None,
            state_description: None,
            content_description: None,
            pane_title: None,
            tooltip: None,
            view_id_resource_name: None,
            selection: [-1; 2],
            movement_granularities: 0,
            input_type: 0,
            live_region: 0,
            collection: None,
            collection_item: None,
            standard_actions: 0,
        }
    }
}

impl AccessibilityNode {
    pub(crate) const CHECKABLE: i32 = 1;
    pub(crate) const CHECKED: i32 = 1 << 1;
    pub(crate) const FOCUSABLE: i32 = 1 << 2;
    pub(crate) const FOCUSED: i32 = 1 << 3;
    pub(crate) const SELECTED: i32 = 1 << 4;
    pub(crate) const CLICKABLE: i32 = 1 << 5;
    pub(crate) const LONG_CLICKABLE: i32 = 1 << 6;
    pub(crate) const ENABLED: i32 = 1 << 7;
    pub(crate) const PASSWORD: i32 = 1 << 8;
    pub(crate) const SCROLLABLE: i32 = 1 << 9;
    pub(crate) const ACCESSIBILITY_FOCUSED: i32 = 1 << 10;
    pub(crate) const VISIBLE_TO_USER: i32 = 1 << 11;
    pub(crate) const OPENS_POPUP: i32 = 1 << 13;
    pub(crate) const IMPORTANT: i32 = 1 << 18;
    pub(crate) const DATA_SENSITIVE: i32 = 1 << 25;
    pub(crate) const SCROLL_BACKWARD: i64 = (1 << 13) | (1 << 25);
    pub(crate) const SCROLL_FORWARD: i64 = (1 << 12) | (1 << 27);
    pub(crate) const SCROLL_TO_POSITION: i64 = 1 << 23;
    pub(crate) const SHOW_ON_SCREEN: i64 = 1 << 22;
    pub(crate) const SHOW_TOOLTIP: i64 = 1 << 36;
    pub(crate) const HIDE_TOOLTIP: i64 = 1 << 37;

    pub(crate) fn add_vertical_scroll_actions(&mut self, backward: bool, forward: bool) {
        if backward { self.standard_actions |= Self::SCROLL_BACKWARD; }
        if forward { self.standard_actions |= Self::SCROLL_FORWARD; }
        if backward || forward { self.set_property(Self::SCROLLABLE, true); }
    }

    pub(crate) fn set_property(&mut self, property: i32, value: bool) {
        if value { self.properties |= property; } else { self.properties &= !property; }
    }

    // The field indices and the rectangle word order are Android 14's
    // writeToParcelNoRecycle. Omitted values have the original Java defaults.
    pub(crate) fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<()> {
        let texts = [(18, &self.package), (19, &self.class), (20, &self.text), (21, &self.hint),
            (23, &self.state_description), (24, &self.content_description), (25, &self.pane_title),
            (26, &self.tooltip)];
        let rectangles = [(11, self.bounds_in_parent), (12, self.bounds_in_screen), (13, self.bounds_in_window)];
        let mut mask = 0_i64;
        for (index, present) in [(1, self.source != UNDEFINED_NODE), (2, self.window_id != -1),
            (3, self.parent != UNDEFINED_NODE), (10, !self.children.is_empty()),
            (14, self.standard_actions != 0), (16, self.movement_granularities != 0), (17, self.properties != 0),
            (28, self.view_id_resource_name.is_some()), (30, self.selection[0] != -1),
            (31, self.selection[1] != -1), (32, self.input_type != 0),
            (33, self.live_region != 0), (38, self.collection.is_some()), (39, self.collection_item.is_some())]
        {
            if present { mask |= 1 << index; }
        }
        for (index, text) in texts {
            if text.is_some() { mask |= 1 << index; }
        }
        for (index, bounds) in rectangles {
            if bounds != [0; 4] { mask |= 1 << index; }
        }
        let has = |index: u32| mask & (1_i64 << index) != 0_i64;
        write(parcel, &mask)?;
        if has(1) { write(parcel, &self.source)?; }
        if has(2) { write(parcel, &self.window_id)?; }
        if has(3) { write(parcel, &self.parent)?; }
        if has(10) {
            let count = i32::try_from(self.children.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            write(parcel, &count)?;
            for child in &self.children { write(parcel, child)?; }
        }
        for (index, [left, top, right, bottom]) in rectangles {
            if has(index) {
                for value in [top, bottom, left, right] { write(parcel, &value)?; }
            }
        }
        if has(14) {
            write(parcel, &self.standard_actions)?;
            write(parcel, &0_i32)?;
        }
        if has(16) { write(parcel, &self.movement_granularities)?; }
        if has(17) { write(parcel, &self.properties)?; }
        for (_, value) in texts {
            if let Some(text) = value { write_char_sequence(Some(text), parcel, 0)?; }
        }
        if let Some(name) = self.view_id_resource_name.as_deref() {
            native_binder_death::proxy::write_string16(parcel, Some(name)).map_err(status_to_callback_failure)?;
        }
        if has(30) { write(parcel, &self.selection[0])?; }
        if has(31) { write(parcel, &self.selection[1])?; }
        if has(32) { write(parcel, &self.input_type)?; }
        if has(33) { write(parcel, &self.live_region)?; }
        if let Some(collection) = &self.collection {
            for value in [collection.rows, collection.columns, i32::from(collection.hierarchical),
                collection.selection_mode] { write(parcel, &value)?; }
        }
        if let Some(item) = &self.collection_item {
            use native_binder_death::proxy::write_string16;
            let failure = status_to_callback_failure;
            // ListView's CollectionItemInfo.obtain supplies no row or column title.
            write_string16(parcel, None).map_err(failure)?;
            write(parcel, &item.row)?;
            write(parcel, &1_i32)?;
            write_string16(parcel, None).map_err(failure)?;
            for value in [0, 1, i32::from(item.heading), i32::from(item.checked)] {
                write(parcel, &value)?;
            }
        }
        Ok(())
    }
}

fn write<T: Serialize + ?Sized>(parcel: &mut BorrowedParcel<'_>, value: &T) -> Result<()> {
    parcel.write(value).map_err(|status| status_to_callback_failure(status.into()))
}

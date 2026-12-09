// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original widget-picker row classes. Every constructor sorts its OWN list
//! with a NEW original WidgetItemComparator/Collator, retaining the same items.
use crate::model::{data::package_item_info::PackageItemInfo, widget_item::WidgetItem};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

pub struct EntryData {
    pub package: Arc<Mutex<PackageItemInfo>>,
    pub title_section_name: Vec<u16>,
    pub widgets: Vec<Arc<WidgetItem>>,
}
pub struct WidgetsListHeaderEntry {
    pub data: EntryData,
    pub is_widget_list_shown: bool,
    pub is_search_entry: bool,
}
pub struct WidgetsListContentEntry { pub data: EntryData, pub max_span_size: i32 }
pub enum WidgetsListBaseEntry { Header(WidgetsListHeaderEntry), Content(WidgetsListContentEntry) }
impl EntryData {
    fn new(package: Arc<Mutex<PackageItemInfo>>, section: Vec<u16>, mut items: Vec<Arc<WidgetItem>>)
        -> Result<Self, CallbackFailure> {
        // WidgetItemComparator initializes myUserHandle before Collator.
        let my_user = native_process_priority_client::my_user_handle();
        let collator = native_collator_sdk::Collator::get_instance()?;
        let mut failure = None;
        items.sort_by(|left, right| {
            if failure.is_some() { return std::cmp::Ordering::Equal; }
            let left_work = left.key.user != my_user;
            let right_work = right.key.user != my_user;
            if left_work ^ right_work { return left_work.cmp(&right_work); }
            let compare = match collator.compare(Some(&left.label), Some(&right.label)) {
                Ok(value) => value,
                Err(original) => { failure = Some(original); return std::cmp::Ordering::Equal; }
            };
            if compare != 0 { return compare.cmp(&0); }
            let left_area = left.span_x.wrapping_mul(left.span_y);
            let right_area = right.span_x.wrapping_mul(right.span_y);
            if left_area == right_area { left.span_y.cmp(&right.span_y) } else { left_area.cmp(&right_area) }
        });
        if let Some(original) = failure { return Err(original); }
        Ok(Self { package, title_section_name: section, widgets: items })
    }
}
impl WidgetsListBaseEntry {
    pub fn header(package: Arc<Mutex<PackageItemInfo>>, section: Vec<u16>, items: Vec<Arc<WidgetItem>>)
        -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self::Header(WidgetsListHeaderEntry { data: EntryData::new(package, section, items)?,
            is_widget_list_shown: false, is_search_entry: false })))
    }
    pub fn content(package: Arc<Mutex<PackageItemInfo>>, section: Vec<u16>, items: Vec<Arc<WidgetItem>>)
        -> Result<Arc<Self>, CallbackFailure> {
        Ok(Arc::new(Self::Content(WidgetsListContentEntry {
            data: EntryData::new(package, section, items)?, max_span_size: 0 })))
    }
    pub fn data(&self) -> &EntryData {
        match self { Self::Header(value) => &value.data, Self::Content(value) => &value.data }
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BaseAllAppsAdapter.AdapterItem's actual MAIN data objects. Each item keeps
//! the same AppInfo row; no copied label/icon row is introduced by the adapter.
use crate::model::data::app_info::AppInfo;
use std::{cell::{Cell, RefCell}, rc::Rc, sync::{Arc, Mutex}};

pub const VIEW_TYPE_ICON: i32 = 1 << 1;
pub const VIEW_TYPE_EMPTY_SEARCH: i32 = 1 << 2;
pub const VIEW_TYPE_ALL_APPS_DIVIDER: i32 = 1 << 3;
pub const VIEW_TYPE_WORK_EDU_CARD: i32 = 1 << 4;
pub const VIEW_TYPE_WORK_DISABLED_CARD: i32 = 1 << 5;
pub struct AdapterItem {
    pub view_type: i32,
    pub row_index: Cell<i32>,
    pub row_app_index: Cell<i32>,
    pub item_info: RefCell<Option<Arc<Mutex<AppInfo>>>>,
}
impl AdapterItem {
    pub fn new(view_type: i32) -> Rc<Self> {
        Rc::new(Self { view_type, row_index: Cell::new(0), row_app_index: Cell::new(0),
            item_info: RefCell::new(None) })
    }
    pub fn as_app(info: Arc<Mutex<AppInfo>>) -> Rc<Self> {
        let item = Self::new(VIEW_TYPE_ICON);
        *item.item_info.borrow_mut() = Some(info); item
    }
    pub fn is_counted_for_accessibility(&self) -> bool { self.view_type == VIEW_TYPE_ICON }
    pub fn is_same_as(&self, other: &Self) -> bool {
        // Both values have the actual base AdapterItem declaration here. Search
        // extension classes are not represented as fabricated base instances.
        self.view_type == other.view_type
    }
    pub fn is_content_same(&self, other: &Self) -> bool {
        self.item_info.borrow().is_none() && other.item_info.borrow().is_none()
    }
    pub fn set_decoration_fill_alpha(&self, _alpha: i32) -> bool { false }
}
pub type AdapterItems = Rc<RefCell<Vec<Rc<AdapterItem>>>>;

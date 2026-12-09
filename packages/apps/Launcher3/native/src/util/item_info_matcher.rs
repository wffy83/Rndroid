// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ItemInfoMatcher.ofItems -> ofItemIds predicate used by ModelWriter.
use crate::{model::data::item_info_ref::ItemInfoRef, util::int_set::IntSet};

#[derive(Clone)]
pub struct ItemInfoMatcher { ids: IntSet }
impl ItemInfoMatcher {
    pub fn of_items(items: &[ItemInfoRef]) -> Self {
        let mut ids = IntSet::new();
        for item in items { ids.add(item.id()); }
        Self { ids }
    }
    pub fn test(&self, item: Option<&ItemInfoRef>) -> bool {
        item.map_or(false, |item| self.ids.contains(item.id()))
    }
}

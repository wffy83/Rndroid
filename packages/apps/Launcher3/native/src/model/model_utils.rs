// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ModelUtils filtering and LauncherBinder's spatial ordering.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::data::item_info_ref::ItemInfoRef;
use crate::{launcher_settings::{CONTAINER_DESKTOP, CONTAINER_HOTSEAT}, util::int_set::IntSet};
use native_handler_runtime::CallbackFailure;

pub fn filter_current_workspace_items(current_screen_ids: &IntSet,
    all_items: &mut [ItemInfoRef]) -> (Vec<ItemInfoRef>, Vec<ItemInfoRef>) {
    // Java Collections.sort is stable. Sorting the shallow copy does not copy
    // the ItemInfo objects retained by the model or alter their field identity.
    all_items.sort_by_key(|item| item.read(|item| item.container));
    let mut items_on_screen = IntSet::new();
    let (mut current, mut other) = (Vec::new(), Vec::new());
    for item in all_items {
        let (container, screen, id) = item.read(|item| (item.container, item.screen_id, item.id));
        let selected = match container {
            CONTAINER_DESKTOP => current_screen_ids.contains(screen),
            CONTAINER_HOTSEAT => true,
            _ => items_on_screen.contains(container),
        };
        if selected {
            current.push(item.clone());
            items_on_screen.add(id);
        } else { other.push(item.clone()); }
    }
    (current, other)
}

pub fn sort_workspace_items_spatially(items: &mut [ItemInfoRef], rows: i32, columns: i32,
    studio_build: bool) -> Result<(), CallbackFailure> {
    // A fallible original Comparator cannot be returned through slice::sort_by.
    // Keep its first failure while returning equality to the remaining compare
    // calls; the caller never observes or binds the partially sorted local copy.
    let mut failure = None;
    let cell_count = columns.wrapping_mul(rows);
    items.sort_by(|left, right| {
        if failure.is_some() { return std::cmp::Ordering::Equal; }
        let left = left.read(|item| (item.container, item.screen_id, item.cell_x, item.cell_y));
        let right = right.read(|item| (item.container, item.screen_id, item.cell_x, item.cell_y));
        if left.0 != right.0 { return left.0.cmp(&right.0); }
        match left.0 {
            CONTAINER_DESKTOP => {
                let rank = |item: (i32, i32, i32, i32)| item.1.wrapping_mul(cell_count)
                    .wrapping_add(item.3.wrapping_mul(columns)).wrapping_add(item.2);
                rank(left).cmp(&rank(right))
            }
            CONTAINER_HOTSEAT => left.1.cmp(&right.1),
            _ => {
                if studio_build {
                    failure = Some(native_throwable_sdk::runtime_exception_message(Some(
                        &"Unexpected container type when sorting workspace items."
                            .to_utf16_vec())));
                }
                std::cmp::Ordering::Equal
            }
        }
    });
    failure.map_or(Ok(()), Err)
}

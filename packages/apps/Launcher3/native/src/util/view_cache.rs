// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher’s ViewCache and the reusable entries owned by each Activity.
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;
use native_view_client::ViewMember;
use std::cell::{Cell, RefCell};

pub struct CacheEntry {
    pub max_size: i32,
    pub current_size: Cell<i32>,
    pub views: RefCell<Vec<Option<ViewMember>>>,
}

pub struct ViewCache {
    entries: RefCell<Vec<(i32, CacheEntry)>>,
}

impl ViewCache {
    pub fn new() -> Self {
        Self { entries: RefCell::new(Vec::new()) }
    }

    pub fn set_cache_size(&self, layout: u32, size: i32) -> Result<(), CallbackFailure> {
        if size < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(
                Some(&size.to_string().to_utf16_vec()),
            ));
        }
        let mut views = Vec::new();
        views.try_reserve_exact(size as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        views.resize_with(size as usize, || None);
        let entry = CacheEntry {
            max_size: size,
            current_size: Cell::new(0),
            views: RefCell::new(views),
        };
        let key = layout as i32;
        let previous = {
            let mut entries = self.entries.borrow_mut();
            match entries.binary_search_by_key(&key, |entry| entry.0) {
                Ok(index) => Some(std::mem::replace(&mut entries[index].1, entry)),
                Err(index) => {
                    entries.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    entries.insert(index, (key, entry));
                    None
                }
            }
        };
        drop(previous);
        Ok(())
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Workspace's signed screen IDs in key order, retaining each CellLayout's inward member.
use native_handler_runtime::CallbackFailure;
use native_view_client::{OwnedView, ViewMember, ViewResult};
use std::cell::RefCell;

pub struct IntSparseArrayMap<T> {
    entries: RefCell<Vec<(i32, ViewMember<T>)>>,
}

impl<T> IntSparseArrayMap<T> {
    pub fn new() -> Self {
        Self { entries: RefCell::new(Vec::new()) }
    }

    pub fn key_at(&self, index: i32) -> Result<i32, CallbackFailure> {
        self.entries.borrow().get(index as usize).map(|(key, _)| *key)
            .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index))
    }

    pub fn get(&self, key: i32) -> Result<Option<OwnedView<T>>, CallbackFailure> {
        let member = {
            let entries = self.entries.borrow();
            entries.binary_search_by_key(&key, |(key, _)| *key).ok()
                .map(|index| entries[index].1.clone())
        };
        member.as_ref().map(ViewMember::acquire_on_owner).transpose()
    }

    pub fn put(&self, key: i32, member: ViewMember<T>) -> Result<(), CallbackFailure> {
        let retired = {
            let mut entries = self.entries.borrow_mut();
            match entries.binary_search_by_key(&key, |(key, _)| *key) {
                Ok(index) => Some(std::mem::replace(&mut entries[index].1, member)),
                Err(index) => {
                    if entries.len() == i32::MAX as usize {
                        return Err(native_throwable_sdk::out_of_memory_failure());
                    }
                    entries.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    entries.insert(index, (key, member));
                    None
                }
            }
        };
        drop(retired);
        Ok(())
    }

    pub fn size(&self) -> i32 {
        self.entries.borrow().len() as i32
    }

    pub fn value_at(&self, index: i32) -> Result<OwnedView<T>, CallbackFailure> {
        self.member_at(index)?.acquire_on_owner()
    }

    fn member_at(&self, index: i32) -> Result<ViewMember<T>, CallbackFailure> {
        self.entries.borrow().get(index as usize).map(|(_, member)| member.clone())
            .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index))
    }

    pub fn contains_key(&self, key: i32) -> bool {
        self.entries.borrow().binary_search_by_key(&key, |(key, _)| *key).is_ok()
    }

    pub fn clear(&self) {
        let retired = self.entries.take();
        drop(retired);
    }

    pub fn remove(&self, key: i32) {
        let retired = {
            let mut entries = self.entries.borrow_mut();
            entries.binary_search_by_key(&key, |(key, _)| *key).ok()
                .map(|index| entries.remove(index))
        };
        drop(retired);
    }

    /// Recheck the live size after each callback, which may edit this map.
    pub fn for_each(&self, source: Option<&ViewResult>, mut call: impl FnMut(&ViewResult)
        -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        let mut index = 0;
        while index < self.size() {
            let member = self.member_at(index)?;
            index += 1;
            if let Some(source) = source.filter(|source| member.is_same_object(source.member())) {
                call(source)?;
            } else {
                call(&member.rooted()?)?;
            }
        }
        Ok(())
    }
}

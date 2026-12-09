// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RecyclerView-owned holder lists. Each entry retains the original Holder and
//! item View membership without rooting their enclosing Activity.
use crate::view_holder::{RootedHolder, ViewHolder};
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;
use native_view_client::ViewMember;
use std::{cell::RefCell, rc::Rc};

pub(crate) struct HolderList {
    values: RefCell<Vec<StoredHolder>>,
}

#[derive(Clone)]
struct StoredHolder {
    holder: Rc<ViewHolder>,
    item_view: ViewMember,
}

impl StoredHolder {
    fn rooted(self) -> Result<RootedHolder, CallbackFailure> {
        Ok(RootedHolder { holder: self.holder, item_view: self.item_view.rooted()? })
    }
}

impl HolderList {
    pub(crate) fn new() -> Self {
        Self { values: RefCell::new(Vec::new()) }
    }

    pub(crate) fn size(&self) -> i32 {
        self.values.borrow().len() as i32
    }

    pub(crate) fn get(&self, index: i32) -> Result<RootedHolder, CallbackFailure> {
        let entry = self.values.borrow().get(index as usize).cloned();
        entry.ok_or_else(|| index_error(index, self.size()))?.rooted()
    }

    pub(crate) fn add(&self, value: &RootedHolder) -> Result<(), CallbackFailure> {
        let mut values = self.values.borrow_mut();
        if values.len() == i32::MAX as usize {
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        values.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.push(StoredHolder {
            holder: value.holder.clone(),
            item_view: value.item_view.member().clone(),
        });
        Ok(())
    }

    pub(crate) fn remove(&self, index: i32) -> Result<RootedHolder, CallbackFailure> {
        let size = self.size();
        if !(0..size).contains(&index) {
            return Err(index_error(index, size));
        }
        let retired = self.values.borrow_mut().remove(index as usize);
        retired.rooted()
    }

    pub(crate) fn clear(&self) {
        // Publish the empty list before dropping item memberships in order.
        // No RecyclerView storage borrow spans the original View releases.
        let mut retired = self.values.take();
        for entry in retired.drain(..) {
            drop(entry);
        }
        let mut current = self.values.borrow_mut();
        if current.capacity() == 0 {
            *current = retired;
        }
    }

    pub(crate) fn index_of(&self, holder: &Rc<ViewHolder>) -> i32 {
        self.values.borrow().iter().position(|entry| Rc::ptr_eq(&entry.holder, holder))
            .map_or(-1, |index| index as i32)
    }
}

fn index_error(index: i32, size: i32) -> CallbackFailure {
    native_throwable_sdk::index_out_of_bounds_message(
        Some(&format!("Index {index} out of bounds for length {size}").to_utf16_vec()),
    )
}

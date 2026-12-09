// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original RecyclerView pool owns its local ScrapData and adapter set.
use crate::{adapter::Adapter, holder_list::HolderList, view_holder::{RootedHolder, ViewHolder}};
use native_handler_runtime::CallbackFailure;
use std::{cell::{Cell, RefCell}, rc::Rc};
struct ScrapData { heap: HolderList, max_scrap: Cell<i32>, create_average: Cell<i64>, bind_average: Cell<i64> }
pub struct RecycledViewPool {
    // ScrapData owns the item members. Pool aliases never retain the RecyclerView.
    scrap: RefCell<Vec<(i32, Rc<ScrapData>)>>,
    attach_count: Cell<i32>,
    adapters: RefCell<Vec<Rc<dyn Adapter>>>,
}

impl RecycledViewPool {
    pub(crate) fn new() -> Result<Rc<Self>, CallbackFailure> {
        let mut scrap = Vec::new();
        scrap.try_reserve_exact(10).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        Ok(Rc::new(Self {
            scrap: RefCell::new(scrap),
            attach_count: Cell::new(0),
            adapters: RefCell::new(Vec::new()),
        }))
    }

    fn read(&self, kind: i32) -> Option<Rc<ScrapData>> {
        let entries = self.scrap.borrow();
        let index = entries.binary_search_by_key(&kind, |(key, _)| *key).ok()?;
        Some(entries[index].1.clone())
    }

    fn scrap_at(&self, index: usize) -> Option<Rc<ScrapData>> {
        self.scrap.borrow().get(index).map(|(_, data)| data.clone())
    }

    fn get_or_create(&self, kind: i32) -> Result<Rc<ScrapData>, CallbackFailure> {
        if let Some(data) = self.read(kind) {
            return Ok(data);
        }
        let heap = HolderList::new();
        let data = Rc::new(ScrapData {
            heap, max_scrap: Cell::new(5), create_average: Cell::new(0), bind_average: Cell::new(0),
        });
        let retired = {
            let mut entries = self.scrap.borrow_mut();
            match entries.binary_search_by_key(&kind, |(key, _)| *key) {
                Ok(index) => Some(std::mem::replace(&mut entries[index].1, data.clone())),
                Err(index) => {
                    entries.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    entries.insert(index, (kind, data.clone()));
                    None
                }
            }
        };
        drop(retired);
        Ok(data)
    }

    /// Notifies each original pooled item before clearing its type's scrap.
    pub fn clear(&self) -> Result<(), CallbackFailure> {
        let mut index = 0;
        while let Some(data) = self.scrap_at(index) {
            let count = data.heap.size();
            for holder in 0..count {
                native_androidx_poolingcontainer::call_on_release(&data.heap.get(holder)?.item_view)?;
            }
            data.heap.clear();
            index += 1;
        }
        Ok(())
    }
    /// Sets the limit for this type and retires excess holders in original order.
    pub fn set_max_recycled_views(&self, kind: i32, maximum: i32) -> Result<(), CallbackFailure> {
        let data = self.get_or_create(kind)?; data.max_scrap.set(maximum);
        while data.heap.size() > maximum { let old = data.heap.remove(data.heap.size().wrapping_sub(1))?; drop(old); }
        Ok(())
    }
    pub(crate) fn recycled_view(&self, kind: i32) -> Result<Option<RootedHolder>, CallbackFailure> {
        let Some(data) = self.read(kind) else { return Ok(None); };
        let mut index = data.heap.size().wrapping_sub(1);
        while index >= 0 {
            let holder = data.heap.get(index)?;
            if !holder.holder.is_attached_to_transition_overlay()? { return data.heap.remove(index).map(Some); }
            index -= 1;
        }
        Ok(None)
    }
    pub(crate) fn put_recycled_view(&self, holder: &RootedHolder) -> Result<(), CallbackFailure> {
        let kind = holder.holder.item_view_type.get();
        let data = self.get_or_create(kind)?;
        if self.read(kind).ok_or_else(native_throwable_sdk::null_pointer_failure)?.max_scrap.get() <= data.heap.size() {
            return native_androidx_poolingcontainer::call_on_release(&holder.item_view);
        }
        holder.holder.reset_internal()?;
        data.heap.add(holder)
    }
    fn running_average(old: i64, new: i64) -> i64 {
        if old == 0 { new } else { (old / 4).wrapping_mul(3).wrapping_add(new / 4) }
    }
    pub(crate) fn factor_in_create_time(&self, kind: i32, elapsed: i64) -> Result<(), CallbackFailure> {
        let data = self.get_or_create(kind)?;
        data.create_average.set(Self::running_average(data.create_average.get(), elapsed)); Ok(())
    }
    pub(crate) fn factor_in_bind_time(&self, kind: i32, elapsed: i64) -> Result<(), CallbackFailure> {
        let data = self.get_or_create(kind)?;
        data.bind_average.set(Self::running_average(data.bind_average.get(), elapsed)); Ok(())
    }
    pub(crate) fn on_adapter_changed(&self, old: Option<&Rc<dyn Adapter>>, new: Option<&Rc<dyn Adapter>>, compatible: bool)
        -> Result<(), CallbackFailure> {
        if old.is_some() { self.attach_count.set(self.attach_count.get().wrapping_sub(1)); }
        if !compatible && self.attach_count.get() == 0 { self.clear()?; }
        if new.is_some() { self.attach_count.set(self.attach_count.get().wrapping_add(1)); }
        Ok(())
    }
    pub(crate) fn attach_for_pooling_container(&self, adapter: &Rc<dyn Adapter>) -> Result<(), CallbackFailure> {
        let mut entries = self.adapters.borrow_mut();
        if entries.iter().any(|original| Rc::ptr_eq(original, adapter)) {
            return Ok(());
        }
        entries.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        entries.push(adapter.clone());
        Ok(())
    }

    pub(crate) fn detach_for_pooling_container(
        &self, adapter: Option<&Rc<dyn Adapter>>, being_replaced: bool,
    ) -> Result<(), CallbackFailure> {
        if let Some(adapter) = adapter {
            let retired = {
                let mut entries = self.adapters.borrow_mut();
                let index = entries.iter().position(|original| Rc::ptr_eq(original, adapter));
                index.map(|index| entries.remove(index))
            };
            drop(retired);
        }
        if self.adapters.borrow().is_empty() && !being_replaced {
            let mut key_index = 0;
            while let Some(data) = self.scrap_at(key_index) {
                let mut index = 0;
                while index < data.heap.size() {
                    native_androidx_poolingcontainer::call_on_release(&data.heap.get(index)?.item_view)?;
                    index += 1;
                }
                key_index += 1;
            }
        }
        Ok(())
    }
}

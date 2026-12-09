// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ViewRootRectTracker. No storage guard spans a Context/parent callback.
use native_handler_runtime::CallbackFailure;
use crate::native_view::{View, ViewReference};
use crate::native_window_session_client::KeepClearRectList;
use std::sync::{Arc, Mutex, Weak};

pub(super) enum Collector { SystemGestureExclusion, KeepClear, UnrestrictedKeepClear }
struct Fields {
    views_changed: bool,
    root_rects_changed: bool,
    root_rects: KeepClearRectList,
    view_infos: Vec<Arc<ViewInfo>>,
    mod_count: i32,
    rects: KeepClearRectList,
}
struct ViewInfo { view: Weak<View>, fields: Mutex<ViewInfoFields> }
struct ViewInfoFields {
    // Original update does not test/reset mDirty; don't repair its algorithm.
    #[allow(dead_code)] dirty: bool,
    rects: KeepClearRectList,
}
enum Change { Changed, Unchanged, Gone }
pub(super) struct ViewRootRectTracker { collector: Collector, fields: Mutex<Fields> }
fn concurrent_modification() -> CallbackFailure { native_throwable_sdk::concurrent_modification_failure() }
impl ViewInfo {
    fn new(view: &Arc<View>) -> Self {
        Self { view: Arc::downgrade(view), fields: Mutex::new(ViewInfoFields {
            dirty: true, rects: KeepClearRectList::empty() }) }
    }
    unsafe fn update(&self, collector: &Collector) -> Result<Change, CallbackFailure> {
        let Some(view) = self.view.upgrade() else { return Ok(Change::Gone); };
        if !view.is_attached_to_window() || !view.is_aggregated_visible() { return Ok(Change::Gone); }
        view.with_physical_receiver(|view| {
        let local = match collector {
            Collector::SystemGestureExclusion => view.system_gesture_exclusion_rects(),
            Collector::KeepClear => view.collect_prefer_keep_clear_rects()?,
            Collector::UnrestrictedKeepClear => view.collect_unrestricted_keep_clear_rects(),
        };
        let mut mapped = Vec::with_capacity(local.len());
        let mut iterator = local.for_each_iterator();
        while let Some(element) = iterator.next_for_each()? {
            let element = element.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut rect = *element.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(parent) = view.parent()? {
                if parent.child_visible_rect(view, &mut rect, None)? {
                    mapped.push(Some(Arc::new(Mutex::new(rect))));
                }
            }
        }
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rects.clone();
        // Original compares stored mapped rectangles with LOCAL rectangles, not
        // with the new mapping. Preserve that observable algorithm.
        if old.equals(&local) { return Ok(Change::Unchanged); }
        let retired = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .rects, KeepClearRectList::from_elements(mapped));
        drop(retired);
        Ok(Change::Changed)
        })
    }
}
impl ViewRootRectTracker {
    pub(super) fn new(collector: Collector) -> Self {
        Self { collector, fields: Mutex::new(Fields { views_changed: false,
            root_rects_changed: false, root_rects: KeepClearRectList::empty(),
            view_infos: Vec::new(), mod_count: 0, rects: KeepClearRectList::empty() }) }
    }
    pub(super) fn update_rects_for_view(&self, view: &ViewReference) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut index = 0; let mut found = false;
        while index < fields.view_infos.len() {
            let info = fields.view_infos[index].clone();
            let current = info.view.upgrade();
            if !current.as_ref().map_or(false, |view| view.is_attached_to_window() && view.is_aggregated_visible()) {
                fields.views_changed = true; fields.view_infos.remove(index);
                fields.mod_count = fields.mod_count.wrapping_add(1); continue;
            }
            if current.as_ref().map_or(false, |current| Arc::ptr_eq(current, view.view())) {
                info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dirty = true;
                found = true; break;
            }
            index += 1;
        }
        if !found && view.view().is_attached_to_window() {
            fields.view_infos.push(Arc::new(ViewInfo::new(view.view())));
            fields.mod_count = fields.mod_count.wrapping_add(1); fields.views_changed = true;
        }
    }
    /// # Safety
    /// Same hierarchy main owner and complete parent/Context/image sources.
    pub(super) unsafe fn compute_changes(&self) -> Result<bool, CallbackFailure> {
        let (mut changed, root, mut expected, mut limit) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.root_rects_changed, fields.root_rects.clone(), fields.mod_count, fields.view_infos.len())
        };
        let mut rects = root.elements(); let mut index = 0;
        // Android's ArrayList.Itr.hasNext uses its captured limit. A parent
        // callback changing the list cannot shorten/extend this iteration;
        // the original next/remove checks detect its modCount before use.
        while index < limit {
            let info = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if fields.mod_count != expected { return Err(concurrent_modification()); }
                fields.view_infos.get(index).cloned().ok_or_else(concurrent_modification)?
            };
            match info.update(&self.collector)? {
                Change::Changed => {
                    changed = true;
                    rects.extend(info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rects.elements());
                    index += 1;
                }
                Change::Unchanged => {
                    rects.extend(info.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rects.elements());
                    index += 1;
                }
                Change::Gone => {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.views_changed = true; // Original commit precedes iterator.remove's check.
                    if fields.mod_count != expected { return Err(concurrent_modification()); }
                    fields.view_infos.remove(index);
                    fields.mod_count = fields.mod_count.wrapping_add(1); expected = fields.mod_count;
                    limit -= 1; // Original iterator.remove keeps cursor and decrements limit.
                }
            }
        }
        let updated = KeepClearRectList::from_elements(rects);
        let (views_changed, old) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.views_changed, fields.rects.clone())
        };
        if changed || views_changed {
            { let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.views_changed = false; fields.root_rects_changed = false; }
            if !old.equals(&updated) {
                let retired = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rects, updated);
                drop(retired); return Ok(true);
            }
        }
        Ok(false)
    }
    pub(super) fn last_computed_rects(&self) -> KeepClearRectList {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rects.clone()
    }
}

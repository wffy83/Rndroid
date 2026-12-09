// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ViewPropertyRef linked records and the 2000-slot frame ring. The
//! actual property reads stay on SA, in ViewRef.transferTo's original order.
use super::{lock, WindowListener};
use super::view_ref::ViewRef;
use super::looper_executor::Task;
use native_application_abi::SharedReference;
use native_handler_runtime::CallbackFailure;
use native_java_lang_string_sdk::Utf16String;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub(crate) struct Data {
    // The existing positive PFD/proto/classList export remains unported in
    // dump_callback; this value preserves its real future diagnostic input.
    pub declaration_name: Option<Utf16String>, pub hash_code: i32, pub child_count: i32,
    pub id: i32, pub left: i32, pub top: i32, pub right: i32, pub bottom: i32,
    pub scroll_x: i32, pub scroll_y: i32,
    pub translate_x: f32, pub translate_y: f32, pub scale_x: f32, pub scale_y: f32,
    pub alpha: f32, pub elevation: f32, pub visibility: i32, pub will_not_draw: bool,
    // Original transferTo(ViewPropertyRef) never assigns this from ViewGroup.
    // A new record therefore keeps false, even for an actual clipping group.
    pub _clip_children: bool,
}
pub(crate) struct ViewPropertyRef { pub data: Mutex<Data>, next: Mutex<Option<Arc<Self>>> }
impl ViewPropertyRef {
    fn new() -> Arc<Self> { Arc::new(Self { data: Mutex::new(Data::default()), next: Mutex::new(None) }) }
    pub(crate) fn next(&self) -> Option<Arc<Self>> { lock(&self.next).clone() }
    fn set_next(&self, next: Option<&Arc<Self>>) {
        let old = std::mem::replace(&mut *lock(&self.next), next.cloned()); drop(old);
    }
    /// Record copy excludes next and retains the same immutable declaration
    /// text, without a Class object, definition key or View/business lifetime.
    fn transfer_to(&self, out: &Self) {
        let data = lock(&self.data).clone();
        let old = std::mem::replace(&mut *lock(&out.data), data); drop(old);
    }
    pub(crate) fn set_declaration_name(&self, value: Utf16String) {
        let old = lock(&self.data).declaration_name.replace(value); drop(old);
    }
}
pub(crate) struct Ring {
    index: Mutex<i32>, times: Mutex<Vec<i64>>, nodes: Mutex<Vec<Option<Arc<ViewPropertyRef>>>>,
}
impl Ring {
    pub(crate) fn new(memory_size: usize) -> Result<Self, CallbackFailure> {
        let mut times = Vec::new(); times.try_reserve_exact(memory_size).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        times.resize(memory_size, 0);
        let mut nodes = Vec::new(); nodes.try_reserve_exact(memory_size).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        nodes.resize_with(memory_size, || None);
        Ok(Self { index: Mutex::new(-1), times: Mutex::new(times), nodes: Mutex::new(nodes) })
    }
    fn begin_frame(&self, time: i64) -> Result<(usize, Option<Arc<ViewPropertyRef>>), CallbackFailure> {
        let memory_size = lock(&self.times).len() as i32;
        let index = {
            let mut index = lock(&self.index); *index = index.wrapping_add(1);
            if *index >= memory_size { *index = 0; }
            *index
        };
        // Preserve index advance/time-store before reading the recycled slot.
        let mut times = lock(&self.times);
        let slot = times.get_mut(index as usize).ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index))?;
        *slot = time; drop(times);
        let old = lock(&self.nodes).get(index as usize).cloned()
            .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index))?;
        Ok((index as usize, old))
    }
    fn find_in_last_frame(&self, hash: i32) -> Option<Arc<ViewPropertyRef>> {
        let index = *lock(&self.index);
        let memory_size = lock(&self.nodes).len() as i32;
        let last = if index == 0 { memory_size - 1 } else { index - 1 };
        let mut node = lock(&self.nodes).get(last as usize).cloned().flatten();
        while let Some(current) = node {
            if lock(&current.data).hash_code == hash { return Some(current); }
            node = current.next();
        }
        None
    }
    fn finish_frame(&self, index: usize, head: Option<Arc<ViewPropertyRef>>) {
        let old = std::mem::replace(&mut lock(&self.nodes)[index], head); drop(old);
    }
}
fn recycled(recycle: &mut Option<Arc<ViewPropertyRef>>) -> Arc<ViewPropertyRef> {
    match recycle.take() {
        Some(node) => { *recycle = node.next(); node.set_next(None); node }
        None => ViewPropertyRef::new(),
    }
}
impl WindowListener {
    pub(crate) fn transfer_view_ref(&self, node: &ViewRef, out: &ViewPropertyRef) -> Result<(), CallbackFailure> {
        // Preserve every already-written primitive/property if a later read
        // fails. No native data lock spans a View getter/foreign callback.
        lock(&out.data).child_count = node.child_count();
        let view = node.take_view().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        out.set_declaration_name(view.declaration_name()?);
        let value = view.identity_hash_code()?; lock(&out.data).hash_code = value;
        let value = view.id()?; lock(&out.data).id = value;
        // Separate original getter evaluations, not a MAIN or aggregate
        // property snapshot. The existing paired API projects these same
        // fields; each original getLeft/Top/Right/Bottom remains a read.
        let value = view.bounds()?[0]; lock(&out.data).left = value;
        let value = view.bounds()?[1]; lock(&out.data).top = value;
        let value = view.bounds()?[2]; lock(&out.data).right = value;
        let value = view.bounds()?[3]; lock(&out.data).bottom = value;
        let value = view.scroll()?[0]; lock(&out.data).scroll_x = value;
        let value = view.scroll()?[1]; lock(&out.data).scroll_y = value;
        let value = view.translation_x()?; lock(&out.data).translate_x = value;
        let value = view.translation_y()?; lock(&out.data).translate_y = value;
        let value = view.scale_x()?; lock(&out.data).scale_x = value;
        let value = view.scale_y()?; lock(&out.data).scale_y = value;
        let value = view.alpha()?; lock(&out.data).alpha = value;
        let value = view.elevation()?; lock(&out.data).elevation = value;
        let value = view.visibility()?; lock(&out.data).visibility = value;
        let value = view.will_not_draw()?; lock(&out.data).will_not_draw = value;
        Ok(())
    }
    pub(crate) fn capture_view_properties_bg(self: &Arc<Self>, start: &Arc<ViewRef>, admitted_source: &SharedReference) -> Result<(), CallbackFailure> {
        let (index, mut recycle) = self.ring.begin_frame(start.choreographer_time_nanos())?;
        let mut result_start: Option<Arc<ViewPropertyRef>> = None;
        let mut result_end: Option<Arc<ViewPropertyRef>> = None;
        let mut view_ref_end = start.clone();
        let mut captured_nodes = 0usize;
        loop {
            let property = recycled(&mut recycle);
            let copy = if view_ref_end.child_count() < 0 {
                let hash = view_ref_end.view_hash_code()?;
                let copy = self.ring.find_in_last_frame(hash);
                view_ref_end.set_child_count(copy.as_ref().map_or(0, |copy| lock(&copy.data).child_count));
                copy
            } else { None };
            self.transfer_view_ref(&view_ref_end, &property)?;
            captured_nodes += 1;
            if let Some(end) = &result_end { end.set_next(Some(&property)); }
            else { result_start = Some(property.clone()); }
            result_end = Some(property);
            if let Some(mut copy) = copy {
                let mut pending = lock(&copy.data).child_count;
                while pending > 0 {
                    copy = copy.next().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    pending = pending.wrapping_sub(1).wrapping_add(lock(&copy.data).child_count);
                    let property = recycled(&mut recycle);
                    copy.transfer_to(&property);
                    result_end.as_ref().expect("original nonnull resultEnd").set_next(Some(&property));
                    result_end = Some(property);
                }
            }
            let next = view_ref_end.next();
            if let Some(next) = next { view_ref_end = next; }
            else {
                // The real posted lambda retains this SAME WindowListener and
                // both original linked endpoints; close/disable do not cancel it.
                let window = self.clone(); let start = start.clone(); let end = view_ref_end.clone();
                let source = admitted_source.clone();
                let task = Task::new(move || {
                    window.owner()?.add_to_pool(&start, &end);
                    if index % 120 == 0 {
                        super::diagnostic("chain_returned", format_args!("frame={index} view_nodes={captured_nodes}"));
                    }
                    Ok(())
                }, source);
                self.owner()?.main.execute(&task)?;
                break;
            }
        }
        self.ring.finish_frame(index, result_start);
        if index % 120 == 0 {
            super::diagnostic("frame_recorded", format_args!("frame={index} view_nodes={captured_nodes}"));
        }
        // Keep the original incoming endpoint Arc through execute/CF/foreign
        // release and the final ring store, independent of the lambda's clone.
        drop(view_ref_end);
        Ok(())
    }
}

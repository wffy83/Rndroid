// Copyright (C) 2015 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original statusbar/phone/StatusBarIconList.java, including its nested Slot.
//! H is the same concrete StatusBarIconHolder used by the allocating controller;
//! this internal compile-time facet adds no registry, IPC or copied icon state.
use native_handler_runtime::CallbackFailure;
use native_print_writer_output_sdk::PrintWriter;
use native_string_format_client::{format, Argument};
use std::sync::{Arc, Mutex, MutexGuard};

const TAG_PRIMARY: i32 = 0;

pub trait IconHolder: Send + Sync {
    fn tag(&self) -> i32;
    fn description(&self) -> Result<Vec<u16>, CallbackFailure>;
}

/// Original unmodifiable live view, retaining the same slot list. It provides
/// reads only: a later insertion in the owner is visible through this view.
pub struct SlotsView<H: IconHolder> { slots: Arc<Mutex<Vec<Arc<Slot<H>>>>> }
impl<H: IconHolder> Clone for SlotsView<H> {
    fn clone(&self) -> Self { Self { slots: self.slots.clone() } }
}
impl<H: IconHolder> SlotsView<H> {
    pub fn len(&self) -> usize { lock(&self.slots).len() }
    pub fn is_empty(&self) -> bool { lock(&self.slots).is_empty() }
    pub fn get(&self, index: usize) -> Result<Arc<Slot<H>>, CallbackFailure> {
        let slots = lock(&self.slots);
        slots.get(index).cloned().ok_or_else(|| index_error(index, slots.len()))
    }
}

/// Holding table:
/// * slots / owned same list / original mSlots / list plus any live view drop.
/// * view / shared read-only projection / original mViewOnlySlots / owner drop.
/// * slot entries / strong / original list elements / removal or list drop.
/// No guard spans formatting, writer calls or final holder destruction.
pub struct StatusBarIconList<H: IconHolder> {
    slots: Arc<Mutex<Vec<Arc<Slot<H>>>>>,
    view: SlotsView<H>,
}
impl<H: IconHolder> StatusBarIconList<H> {
    pub fn new(names: impl IntoIterator<Item = Option<Vec<u16>>>) -> Self {
        let slots = Arc::new(Mutex::new(names.into_iter()
            .map(|name| Arc::new(Slot::new(name, None))).collect()));
        Self { view: SlotsView { slots: slots.clone() }, slots }
    }

    pub fn slots(&self) -> &SlotsView<H> { &self.view }

    pub fn slot(&self, name: Option<&[u16]>) -> Result<Arc<Slot<H>>, CallbackFailure> {
        let index = self.find_or_insert_slot(name)?;
        self.view.get(index)
    }

    pub fn set_icon(&self, name: Option<&[u16]>, holder: Arc<H>) -> Result<(), CallbackFailure> {
        self.slot(name)?.add_holder(holder);
        Ok(())
    }

    pub fn remove_icon(&self, name: Option<&[u16]>, tag: i32) -> Result<(), CallbackFailure> {
        self.slot(name)?.remove_for_tag(tag)?;
        Ok(())
    }

    pub fn icon_holder(&self, name: Option<&[u16]>, tag: i32)
        -> Result<Option<Arc<H>>, CallbackFailure> {
        Ok(self.slot(name)?.holder_for_tag(tag))
    }

    pub fn view_index(&self, name: Option<&[u16]>, tag: i32) -> Result<i32, CallbackFailure> {
        let index = self.find_or_insert_slot(name)?;
        let mut count: i32 = 0;
        for prior in 0..index {
            let slot = self.view.get(prior)?;
            if slot.has_icons_in_slot() { count = count.wrapping_add(slot.number_of_icons()); }
        }
        Ok(count.wrapping_add(self.view.get(index)?.view_index_offset_for_tag(tag)))
    }

    pub fn dump(&self, writer: &PrintWriter<'_>) -> Result<(), CallbackFailure> {
        writer.println(Some(&"StatusBarIconList state:".encode_utf16().collect::<Vec<_>>()))?;
        let count = self.view.len();
        writer.println(Some(&format!("  icon slots: {count}").encode_utf16().collect::<Vec<_>>()))?;
        for index in 0..count {
            let description = self.view.get(index)?.description()?;
            let line = format(&"    %2d:%s\n".encode_utf16().collect::<Vec<_>>(), &[
                Argument::Integer(Some(index as i32)), Argument::String(Some(&description))])?;
            writer.print(Some(&line))?;
        }
        Ok(())
    }

    fn find_or_insert_slot(&self, name: Option<&[u16]>) -> Result<usize, CallbackFailure> {
        let mut slots = lock(&self.slots);
        for (index, slot) in slots.iter().enumerate() {
            // Original item.getName().equals(slot) throws if a previously
            // inserted slot name is null. A null search argument is legal.
            let existing = slot.name.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if Some(existing) == name { return Ok(index); }
        }
        slots.insert(0, Arc::new(Slot::new(name.map(<[u16]>::to_vec), None)));
        Ok(0)
    }
}

struct SlotFields<H: IconHolder> {
    primary: Option<Arc<H>>,
    sub_slots: Option<Vec<Arc<H>>>,
}

/// Holding table:
/// * name / owned immutable UTF-16 / original slot name / this slot drop.
/// * primary and sub_slots / strong holders / original holder/subslot list /
///   primary replacement, removeForTag, clear, or final slot drop.
/// Returned holder-list Vecs are the original independent ArrayList snapshots;
/// their elements retain the SAME icon holders rather than cloning icon data.
pub struct Slot<H: IconHolder> {
    name: Option<Vec<u16>>,
    fields: Mutex<SlotFields<H>>,
}
impl<H: IconHolder> Slot<H> {
    pub fn new(name: Option<Vec<u16>>, holder: Option<Arc<H>>) -> Self {
        Self { name, fields: Mutex::new(SlotFields { primary: holder, sub_slots: None }) }
    }
    pub fn name(&self) -> Option<&[u16]> { self.name.as_deref() }

    pub fn holder_for_tag(&self, tag: i32) -> Option<Arc<H>> {
        let fields = lock(&self.fields);
        if tag == TAG_PRIMARY { return fields.primary.clone(); }
        fields.sub_slots.as_ref()?.iter().find(|holder| holder.tag() == tag).cloned()
    }

    pub fn add_holder(&self, holder: Arc<H>) {
        let tag = holder.tag();
        if tag == TAG_PRIMARY {
            let retired = lock(&self.fields).primary.replace(holder);
            drop(retired);
        } else {
            self.set_sub_slot(holder, tag);
        }
    }

    pub fn remove_for_tag(&self, tag: i32) -> Result<(), CallbackFailure> {
        let retired = {
            let mut fields = lock(&self.fields);
            if tag == TAG_PRIMARY { fields.primary.take() }
            else {
                let slots = fields.sub_slots.as_mut()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                slots.iter().position(|holder| holder.tag() == tag).map(|index| slots.remove(index))
            }
        };
        drop(retired);
        Ok(())
    }

    pub fn clear(&self) {
        let retired = {
            let mut fields = lock(&self.fields);
            (fields.primary.take(), fields.sub_slots.take())
        };
        drop(retired);
    }

    fn set_sub_slot(&self, holder: Arc<H>, tag: i32) {
        let mut fields = lock(&self.fields);
        let slots = fields.sub_slots.get_or_insert_with(Vec::new);
        // Existing tag keeps its original holder; replacement is intentionally
        // different from the primary-slot rule.
        if !slots.iter().any(|current| current.tag() == tag) { slots.push(holder); }
    }

    pub fn has_icons_in_slot(&self) -> bool {
        let fields = lock(&self.fields);
        fields.primary.is_some() || fields.sub_slots.as_ref().is_some_and(|slots| !slots.is_empty())
    }

    pub fn number_of_icons(&self) -> i32 {
        let fields = lock(&self.fields);
        i32::from(fields.primary.is_some()).wrapping_add(fields.sub_slots.as_ref().map_or(0, |slots| slots.len() as i32))
    }

    pub fn view_index_offset_for_tag(&self, tag: i32) -> i32 {
        let fields = lock(&self.fields);
        let Some(slots) = fields.sub_slots.as_ref() else { return 0; };
        let count = slots.len() as i32;
        if tag == TAG_PRIMARY { return count; }
        // Original getIndexForTag returns -1 for a missing tag. Do not clamp
        // the resulting offset: in that case it is exactly subSlots.size().
        let index = slots.iter().position(|holder| holder.tag() == tag).map_or(-1, |index| index as i32);
        count.wrapping_sub(index).wrapping_sub(1)
    }

    pub fn holder_list_in_view_order(&self) -> Vec<Arc<H>> {
        let fields = lock(&self.fields);
        let mut holders = Vec::new();
        if let Some(slots) = &fields.sub_slots { holders.extend(slots.iter().rev().cloned()); }
        if let Some(holder) = &fields.primary { holders.push(holder.clone()); }
        holders
    }

    pub fn holder_list(&self) -> Vec<Arc<H>> {
        let fields = lock(&self.fields);
        let mut holders = Vec::new();
        if let Some(holder) = &fields.primary { holders.push(holder.clone()); }
        if let Some(slots) = &fields.sub_slots { holders.extend(slots.iter().cloned()); }
        holders
    }

    pub fn description(&self) -> Result<Vec<u16>, CallbackFailure> {
        let primary = lock(&self.fields).primary.clone();
        // Java evaluates subSlotsString before String.format converts mHolder.
        let sub_slots = self.sub_slots_string()?;
        let primary = primary.as_ref().map(|holder| holder.description()).transpose()?;
        format(&"(%s) holder=%s %s".encode_utf16().collect::<Vec<_>>(), &[
            Argument::String(self.name()), Argument::String(primary.as_deref()),
            Argument::String(Some(&sub_slots))])
    }

    fn sub_slots_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        let slots = lock(&self.fields).sub_slots.clone();
        let Some(slots) = slots else { return Ok(Vec::new()); };
        let mut output = format!("| {} subSlots: ", slots.len()).encode_utf16().collect::<Vec<_>>();
        for (index, holder) in slots.iter().enumerate() {
            if index != 0 { output.push(b'|' as u16); }
            output.extend(holder.description()?);
        }
        Ok(output)
    }
}

fn index_error(index: usize, size: usize) -> CallbackFailure {
    native_throwable_sdk::index_out_of_bounds_message(Some(&format!(
        "Index: {index}, Size: {size}").encode_utf16().collect::<Vec<_>>()))
}
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

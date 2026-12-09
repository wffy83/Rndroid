// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AdapterHelper callbacks: the same attached ViewHolders and Core
//! cached-view list are changed at the original one-pass dispatch positions.
use crate::{adapter_helper::{self,Callback,Update},layout_params,
    recycler_view::{RecyclerView,RecyclerViewSource},view_holder::{FLAG_IGNORE,FLAG_REMOVED,FLAG_UPDATE}};
use native_handler_runtime::CallbackFailure;

macro_rules! receiver_update_methods{($receiver:ty)=>{impl Callback for $receiver{
    fn dispatch_update(&self, update: Update) -> Result<(), CallbackFailure> {
        let layout = self.layout_manager().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match update.command {
            adapter_helper::ADD => layout.value.on_items_added(update.start, update.count),
            adapter_helper::REMOVE => layout.value.on_items_removed(update.start, update.count),
            adapter_helper::UPDATE => layout.value.on_items_updated(update.start, update.count),
            adapter_helper::MOVE => layout.value.on_items_moved(update.start, update.count),
            _ => Ok(()),
        }
    }
    fn is_update_position_laid_out(&self, position: i32) -> Result<bool, CallbackFailure> {
        let children = self.child_helper()?;
        for index in 0..unsafe { children.child_count(self)? } {
            let child = unsafe { children.child_at(self, index)? }
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let holder = RecyclerView::child_holder_optional(&child)?;
            if holder.is_some_and(|holder| !holder.holder.has_any_flags(FLAG_REMOVED)
                && holder.holder.position.get() == position) {
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn offset_positions_for_add(&self,start:i32,count:i32)->Result<(),CallbackFailure>{unsafe{
        let original=self.rooted()?;let children=original.view().child_count()?;
        for index in 0..children{let child=original.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(holder)=RecyclerView::child_holder_optional(&child)?{
                if !holder.holder.has_any_flags(FLAG_IGNORE)&&holder.holder.position.get()>=start{
                    holder.holder.offset_position(count,false)?;self.state.structure_changed.set(true);}}}
        self.recycler_in_operation().offset_position_records_for_insert(start,count)?;self.request_layout_in_source(original.view())?;
        self.items_added_removed.set(true);Ok(())
    }}
    fn offset_positions_for_removing_invisible(&self,start:i32,count:i32)->Result<(),CallbackFailure>{unsafe{
        let end=start.wrapping_add(count);let original=self.rooted()?;let children=original.view().child_count()?;
        for index in 0..children{let child=original.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(holder)=RecyclerView::child_holder_optional(&child)?{if holder.holder.has_any_flags(FLAG_IGNORE){continue;}
                let position=holder.holder.position.get();
                if position>=end{holder.holder.offset_position(count.wrapping_neg(),true)?;self.state.structure_changed.set(true);}
                else if position>=start{holder.holder.flag_removed_and_offset_position(start.wrapping_sub(1),count.wrapping_neg(),true)?;
                    self.state.structure_changed.set(true);}}}
        self.recycler_in_operation().offset_position_records_for_remove(start,count,true)?;self.request_layout_in_source(original.view())?;
        self.items_added_removed.set(true);
        self.state.deleted_invisible_item_count.set(self.state.deleted_invisible_item_count.get().wrapping_add(count));Ok(())
    }}
    fn mark_view_holders_updated(&self,start:i32,count:i32)->Result<(),CallbackFailure>{unsafe{
        let end=start.wrapping_add(count);let original=self.rooted()?;let children=original.view().child_count()?;
        for index in 0..children{let child=original.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(holder)=RecyclerView::child_holder_optional(&child)?{if holder.holder.has_any_flags(FLAG_IGNORE){continue;}
                let position=holder.holder.position.get();if position>=start&&position<end{
                    holder.holder.add_flags(FLAG_UPDATE);holder.holder.add_full_update_payload();
                    let params=child.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    layout_params::with_params(&params,|params|{params.insets_dirty.set(true);Ok(())})?;}}}
        self.recycler_in_operation().view_range_update(start,count)?;self.items_changed.set(true);Ok(())
    }}
    fn offset_positions_for_move(&self,from:i32,to:i32)->Result<(),CallbackFailure>{unsafe{
        let(start,end,between)=if from<to{(from,to,-1)}else{(to,from,1)};
        let original=self.rooted()?;let children=original.view().child_count()?;
        for index in 0..children{let child=original.view().child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(holder)=RecyclerView::child_holder_optional(&child)?{let position=holder.holder.position.get();
                if position<start||position>end{continue;}
                holder.holder.offset_position(if position==from{to.wrapping_sub(from)}else{between},false)?;
                self.state.structure_changed.set(true);}}
        self.recycler_in_operation().offset_position_records_for_move(from,to)?;self.request_layout_in_source(original.view())?;self.items_added_removed.set(true);Ok(())
    }}
}
};}
receiver_update_methods!(RecyclerView);
receiver_update_methods!(RecyclerViewSource<'_>);

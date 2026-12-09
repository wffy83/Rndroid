// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Workspace's real first-bind restore/page cleanup and WorkspaceLayoutManager insertion.
//! Maps, order, hierarchy and LayoutParams stay their original owners; API loans
//! below are temporary lifetime fences, not a second business screen collection.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Workspace,pages};
use crate::{cell_layout::CellLayout,celllayout::cell_layout_layout_params::CellLayoutLayoutParams,
    model::data::item_info_ref::ItemInfoRef,util::{int_array::IntArray,int_sparse_array_map::IntSparseArrayMap},
    views::declared_view::cast_declared_view};
use native_handler_runtime::CallbackFailure;
use native_view_client::{OwnedView,View,ViewResult};
type Result<T>=std::result::Result<T,CallbackFailure>;
impl Workspace{
    pub fn restore_instance_state_for_remaining_pages(&self,view:&View)->Result<()>{
        let count=view.child_count()?;
        for index in 0..count{
            let restored=self.restored_pages.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.index_of(index)?;
            if restored<0{self.restore_instance_state_for_child(view,index)?;}
        }
        self.restored_pages.borrow_mut().as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clear();
        let retired=self.saved_states.borrow_mut().take();drop(retired);Ok(())
    }
    pub(crate) fn restore_instance_state_for_child(&self,view:&View,index:i32)->Result<()>{
        let saved=self.saved_states.borrow().clone();
        if let Some(_saved)=saved{
            {let mut slot=self.restored_pages.borrow_mut();
                let restored=slot.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let count=restored.size();restored.add(count,index)?;}
            if let Some(child)=view.child_at(index)?{
                let _same = cast_declared_view::<CellLayout>(&child)?;
                // Nonempty saved-state restoration is the preexisting unselected
                // Activity saved-state path, not fabricated into a successful restore.
                return Err(crate::boundary("selected non-null Workspace CellLayout saved state is outside first cold bind"));
            }
        }Ok(())
    }
    pub unsafe fn remove_extra_empty_screen(&self,view:&View,strip:bool)->Result<()>{
        if self.activity()?.is_workspace_loading(){return Ok(());}
        self.convert_final_screen_to_empty_screen(view)?;
        if self.has_extra_empty_screens(view)?{
            for id in [pages::EXTRA_EMPTY_SCREEN_ID,pages::EXTRA_EMPTY_SCREEN_SECOND_ID].into_iter().take(self.panel_count()? as usize){
                let page=self.screens()?.get(id)?;
                view.remove_view(page.as_ref().map(OwnedView::view))?;
                self.screens()?.remove(id);self.screen_order()?.remove_value(id)?;Ok(())?;
            }
            let next=self.paged.next_page();self.set_current_page(view,next,next)?;
            unsafe { self.show_page_indicator_at_current_scroll(view) }?;
        }
        if strip { self.strip_empty_screens(view)?; }
        Ok(())
    }
    fn convert_final_screen_to_empty_screen(&self,view:&View)->Result<()>{
        if self.activity()?.is_workspace_loading(){return Ok(());}
        let panels=self.panel_count()?;
        if self.has_extra_empty_screens(view)?||self.screen_order()?.size()<panels{return Ok(());}
        let final_screens=IntSparseArrayMap::<CellLayout>::new();
        // Keep every original temporary screen value strongly rooted even
        // after its Workspace map entry moves. No keys/state live in this fence.
        let mut loans=Vec::new();
        loans.try_reserve_exact(panels as usize).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        let result=(||{
            let count=self.screen_order()?.size();
            for index in count.wrapping_sub(panels)..count{
                let id=self.screen_order()?.get(index)?;
                let Some(screen)=self.screens()?.get(id)? else{return Ok(());};
                let occupied = screen.fields().shortcuts_read(screen.view()).with_result_fields(|_, children|
                    Ok(children.view().child_count()? != 0 || screen.fields().is_drop_pending()))?;
                if occupied{return Ok(());}
                final_screens.put(id, screen.member())?;
                loans.push(screen);
            }
            for index in 0..final_screens.size(){
                let id=final_screens.key_at(index)?;
                let screen=final_screens.get(id)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                self.screens()?.remove(id);self.screen_order()?.remove_value(id)?;
                let next=if self.screens()?.contains_key(pages::EXTRA_EMPTY_SCREEN_ID){pages::EXTRA_EMPTY_SCREEN_SECOND_ID}else{pages::EXTRA_EMPTY_SCREEN_ID};
                self.screens()?.put(next, screen.member())?;
                let order=self.screen_order()?;order.add(order.size(),next)?;
            }Ok(())
        })();
        drop(final_screens);
        result
    }
    fn strip_empty_screens(&self,view:&View)->Result<()>{
        if self.activity()?.is_workspace_loading(){return Ok(());}
        if self.paged.is_page_in_transition(){self.strip_screens_on_page_stop_moving.set(true);return Ok(());}
        let current=self.paged.next_page();let mut remove=IntArray::new()?;
        let count=self.screens()?.size();
        for index in 0..count{
            let id=self.screens()?.key_at(index)?;
            let screen=self.screens()?.value_at(index)?;
            // QSB_ON_FIRST_SCREEN is the actual compile-time true product flag.
            if id > 0 && screen.fields().shortcuts_read(screen.view())
                .with_result_fields(|_, children| children.view().child_count())? == 0 {
                remove.add(remove.size(),id)?;
            }
        }
        if self.panel_count()?==2{
            let mut index=0;while index<remove.size(){
                let id=remove.get(index)?;
                if remove.index_of(pages::screen_pair(id))?<0{remove.remove_index(index)?;}else{index+=1;}
            }
        }
        let minimum=self.panel_count()?;let mut shift=0i32;
        for index in 0..remove.size(){
            let id=remove.get(index)?;
            let screen=self.screens()?.get(id)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let result=(||{
                self.screens()?.remove(id);self.screen_order()?.remove_value(id)?;
                if view.child_count()?>minimum{
                    if view.index_of_child(screen.view())?<current{shift=shift.wrapping_add(1);}
                    view.remove_view(Some(screen.view()))?;
                }else{
                    let next=if self.panel_count()?==2&&id%2==1{pages::EXTRA_EMPTY_SCREEN_SECOND_ID}else{pages::EXTRA_EMPTY_SCREEN_ID};
                    self.screens()?.put(next, screen.member())?;
                    let order=self.screen_order()?;order.add(order.size(),next)?;
                }Ok(())
            })();result?;
        }
        if shift>=0{let next=current.wrapping_sub(shift);self.set_current_page(view,next,next)?;}Ok(())
    }
    pub unsafe fn add_in_screen_from_bind(&self,_view:&View,child:Option<&ViewResult>,info:&ItemInfoRef)->Result<()>{
        let activity=self.activity()?;let mapper=activity.cell_pos_mapper.borrow().clone();
        let position=info.read(|info|mapper.map_model_to_presenter(info));
        let mut x=position.cell_x;let mut y=position.cell_y;
        let container=info.read(|info|info.container);
        if container==-101||container==-103{
            let hotseat=activity.hotseat().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let hotseat = hotseat.acquire_on_owner()?;
            (x, y) = (hotseat.fields().cell_x_from_order(position.screen_id),
                      hotseat.fields().cell_y_from_order(position.screen_id));
        }
        let (span_x,span_y)=info.read(|info|(info.span_x,info.span_y));
        if container==-100&&self.screen_with_id(position.screen_id)?.is_none(){
            native_log_output::error_nullable(native_log_output::MAIN,Some(&"Launcher.Workspace".to_utf16_vec()),
                Some(&format!("Skipping child, screenId {} not found",position.screen_id).to_utf16_vec()))?;
            let trace=native_throwable_sdk::throwable_message(None)?.into_callback_failure();
            native_throwable_sdk::print_callback_failure(&trace)?;return Ok(());
        }
        if position.screen_id==pages::EXTRA_EMPTY_SCREEN_ID||position.screen_id==pages::EXTRA_EMPTY_SCREEN_SECOND_ID{
            return Err(native_throwable_sdk::runtime_exception_message(Some(&format!("Screen id should not be extra empty screen: {}",position.screen_id).to_utf16_vec())));
        }
        let hotseat=if container==-101||container==-103{Some(activity.hotseat().ok_or_else(native_throwable_sdk::null_pointer_failure)?)}else{None};
        if let Some(child)=child{if crate::views::declared_view::is_folder_icon(child)?{
            return Err(crate::boundary("selected FolderIcon title visibility is outside first cold bind"));
        }}
        let screen=if hotseat.is_none(){self.screen_with_id(position.screen_id)?}else{None};
        let child=child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let params=child.view().layout_params()?;
        let same = params.as_ref().map(CellLayoutLayoutParams::is_declared).transpose()?.unwrap_or(false);
        let params=if same{
            let params=params.unwrap();CellLayoutLayoutParams::with(&params,|params|{
                params.set_cell_x(x);params.set_cell_y(y);params.set_span(span_x,span_y);Ok(())})?;params
        }else{CellLayoutLayoutParams::new_layout_params(x,y,span_x,span_y)?};
        if span_x<0&&span_y<0{CellLayoutLayoutParams::with(&params,|params|{params.set_locked_to_grid(false);Ok(())})?;}
        let tag=child.view().tag()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let tagged=crate::model_item_tag::read(&tag).ok_or_else(||native_throwable_sdk::class_cast_message(None))?;
        let child_id=tagged.id();
        // No Folder declaration is constructed in this selected first-bind
        // profile; FolderIcon is deliberately a different (occupied) object.
        let added=if let Some(hotseat)=hotseat{
                let hotseat = hotseat.acquire_on_owner()?;
                hotseat.fields().cell.add_view_to_cell_layout(hotseat.view(), child, -1, child_id, &params, true)?
            }
            else{let screen=screen.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                screen.fields().add_view_to_cell_layout(screen.view(), child, -1, child_id, &params, true)?};
        if !added{
            let (x,y)=CellLayoutLayoutParams::with(&params,|params|{let fields=params.fields();Ok((fields.cell_x,fields.cell_y))})?;
            native_log_output::error_nullable(native_log_output::MAIN,Some(&"Launcher.Workspace".to_utf16_vec()),
                Some(&format!("Failed to add to item at ({x},{y}) to CellLayout").to_utf16_vec()))?;
        }
        child.view().set_haptic_feedback_enabled(false)?;
        let original=activity.class_statics().item_long_click_workspace();
        let listener = native_view_client::LongClickListener::from_arc(original);
        child.view().set_long_click_listener(Some(&listener))?;
        if crate::views::declared_view::is_drop_target(child)?{
            self.drag_controller.borrow().as_ref().and_then(std::rc::Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?.add_drop_target(child)?;
        }Ok(())
    }
}

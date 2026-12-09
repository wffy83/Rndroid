// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Workspace insertion/QSB prefix, preserving map→order→hierarchy→
//! child-state order. No empty bind, mirror screens or placeholder CellLayout.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::Workspace;
use crate::{cell_layout::CellLayout,celllayout::cell_layout_layout_params::CellLayoutLayoutParams,
    views::declared_view::own_declared_view};
use native_handler_runtime::CallbackFailure;
use native_view_client::{OwnedView,View,ViewMember};
impl Workspace{
    pub unsafe fn insert_new_workspace_screen_before_empty_screen(&self,view:&View,id:i32)
        ->Result<OwnedView<CellLayout>,CallbackFailure>{
        let order=self.screen_order()?;let mut index=order.index_of(super::pages::EXTRA_EMPTY_SCREEN_ID)?;
        if index < 0 {
            index = order.size();
        }
        unsafe { self.insert_new_workspace_screen(view, id, index) }
    }
    pub unsafe fn insert_new_workspace_screen(&self,view:&View,id:i32,index:i32)
        ->Result<OwnedView<CellLayout>,CallbackFailure>{
        if self.screens()?.contains_key(id){
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &format!("Screen id {id} already exists!").to_utf16_vec())));
        }
        let profile=self.activity()?.device_profile()?;
        let activity=self.activity()?;
        let folded=crate::config::feature_flags::FeatureFlags::foldable_single_page(activity.application_context())?
            &&profile.is_two_panels;
        let layout=if folded{crate::r::LAYOUT_WORKSPACE_SCREEN_FOLDABLE}else{crate::r::LAYOUT_WORKSPACE_SCREEN};
        let context=view.context()?;
        let screen=native_layout_inflater_client::LayoutInflater::from_context(&context)?
            .inflate_with_attach(layout,Some(view),false)?;
        let screen = own_declared_view::<CellLayout>(screen)?;
        self.screens()?.put(id, screen.member())?;
        self.screen_order()?.add(index,id)?;
        // addView(child,index) is the original overload: it obtains this SAME
        // child's existing XML LayoutParams before applying default fallback.
        view.add_view_at(Some(screen.view()),index)?;
        let state=self.activity()?.state_manager()?.state();
        let animation=self.state_animation.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { animation.apply_child_state(state, screen.fields(), screen.view(), index) }?;
        unsafe { self.update_page_scroll_values(view) }?;self.update_cell_layout_padding(Some(screen.result()))?;
        Ok(screen)
    }
    pub unsafe fn bind_and_init_first_workspace_screen(&self,view:&View)->Result<(),CallbackFailure>{
        // Original selected src_build_config FeatureFlags.QSB_ON_FIRST_SCREEN
        // is true; this is not a DeviceConfig-dependent flag or empty-DB guess.
        let page=unsafe { self.insert_new_workspace_screen(view,0,view.child_count()?) }?;
        let constructed=if self.first_page_pinned_item.borrow().is_none(){
            let context=view.context()?;
            let pinned=native_layout_inflater_client::LayoutInflater::from_context(&context)?
                .inflate_with_attach(crate::r::LAYOUT_SEARCH_CONTAINER_WORKSPACE,Some(page.view()),false)?;
            self.assign_pinned(Some(pinned.member().clone()))?;
            Some(pinned)
        }else{None};
        let span=self.activity()?.device_profile()?.invariant_profile()?.fields().num_search_container_columns;
        let params=CellLayoutLayoutParams::new_layout_params(0,0,span,1)?;
        CellLayoutLayoutParams::with(&params,|params|{params.set_can_reorder(false);Ok(())})?;
        // Re-read the original field after argument preparation. Only an exact
        // match reuses this constructor's existing complete result; a replaced
        // or preexisting field still receives independent acceptance.
        let current=self.first_page_pinned_item.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let pinned=match constructed{
            Some(pinned) if current.is_same_object(pinned.member())=>pinned,
            _=>current.rooted()?,
        };
        let added = page.fields().add_view_to_cell_layout(page.view(), &pinned, 0,
            crate::r::SEARCH_CONTAINER_WORKSPACE_ID as i32, &params, true)?;
        if !added{
            native_log_output::error_nullable(native_log_output::MAIN,Some(&"Launcher.Workspace".to_utf16_vec()),
                Some(&"Failed to add to item at (0, 0) to CellLayout".to_utf16_vec()))?;
            self.assign_pinned(None)?;
        }
        Ok(())
    }
    fn assign_pinned(&self,value:Option<ViewMember>)->Result<(),CallbackFailure>{
        let old=self.first_page_pinned_item.replace(value);drop(old);Ok(())
    }
}

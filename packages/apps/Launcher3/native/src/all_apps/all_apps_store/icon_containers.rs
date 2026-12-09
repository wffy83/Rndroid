// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AllAppsStore keeps the original icon container identities and View members.
use super::AllAppsStore;
use crate::{all_apps::all_apps_recycler_view::{ALL_APPS_CLASS, SEARCH_CLASS},
    appprediction::prediction_row_view::CLASS as PREDICTION_CLASS};
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewResult;

fn identity(container: &ViewResult) -> Result<u64, CallbackFailure> {
    if ALL_APPS_CLASS.borrow(container)?.is_some() || SEARCH_CLASS.borrow(container)?.is_some()
        || PREDICTION_CLASS.borrow(container)?.is_some() {
        return Ok(container.member().identity() as u64);
    }
    Err(crate::boundary("unpaired AllApps icon-container original class"))
}
impl AllAppsStore{
    /// Original updateAllIcons reverse live container traversal, then the
    /// captured child count. Predicate errors propagate at that exact child.
    pub fn update_notification_dots(&self,
        predicate:&dyn Fn(&crate::model::bg_data_model::PackageUserKey)->Result<bool,CallbackFailure>)
        ->Result<(),CallbackFailure>{
        let count = self.icon_containers.borrow().len();
        for index in (0..count).rev() {
            let parent = self.icon_container(index)?;
            let count=parent.view().child_count()?;
            for at in 0..count{
                let Some(child)=parent.view().child_at(at)? else{continue;};
                use crate::bubble_text_view::BubbleTextView;
                if !BubbleTextView::is_instance(&child) { continue; }
                BubbleTextView::with_base(&child, |bubble, view| {
                    let tag=view.tag()?;
                    let info=tag.as_ref().and_then(crate::model_item_tag::read);
                    if let Some(info)=info{
                        if self.temp_key.update_from_item_info(&info)?&&predicate(&self.temp_key.predicate_fields()?)?{
                            bubble.apply_dot_state(view,&info,true)?;
                        }
                    }Ok(())
                })?;
            }
        }
        Ok(())
    }
    fn icon_container(&self, index: usize) -> Result<ViewResult, CallbackFailure> {
        let member = self.icon_containers.borrow().get(index).map(|entry| entry.1.clone())
            .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index as i32))?;
        member.rooted()
    }

    pub fn register_icon_container(&self, container: Option<&ViewResult>) -> Result<(), CallbackFailure> {
        let Some(container) = container else { return Ok(()); };
        let identity = identity(container)?;
        let mut containers = self.icon_containers.borrow_mut();
        if !containers.iter().any(|entry| entry.0 == identity) {
            containers.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            containers.push((identity, container.member().clone()));
        }
        Ok(())
    }

    pub fn unregister_icon_container(&self, container: Option<&ViewResult>) -> Result<(), CallbackFailure> {
        let Some(container) = container else { return Ok(()); };
        let identity = identity(container)?;
        let removed = {
            let mut containers = self.icon_containers.borrow_mut();
            containers.iter().position(|entry| entry.0 == identity).map(|index| containers.remove(index))
        };
        drop(removed);
        Ok(())
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LauncherModel MAIN callback's original row loop. This does not synthesize
//! rows, suppress a real collision or treat a missing screen/View as ready.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::Launcher;
use crate::model::data::{item_info_ref::ItemInfoRef,
    workspace_item_info::WorkspaceItemInfo};
use native_handler_runtime::CallbackFailure;
use native_view_client::{View,ViewResult};
use std::sync::{Arc,Mutex};

impl Launcher{
    pub fn bind_items(&self,items:&[ItemInfoRef],force_animate_icons:bool)->Result<(),CallbackFailure>{
        self.bind_items_with_focus(items,force_animate_icons,false)
    }
    fn bind_items_with_focus(&self,items:&[ItemInfoRef],force_animate_icons:bool,focus_first:bool)
        ->Result<(),CallbackFailure>{
        // Original unconditional canAnimatePageChange, including the clock
        // read only when the real DragController says no drag is active.
        let _can_animate_page_change=if self.drag_controller()?.is_dragging(){false}else{
            native_system_clock_client::uptime_millis().wrapping_sub(self.last_touch_up_time.get())>5_000
        };
        let workspace=self.workspace()?;
        let mut first_view:Option<ViewResult>=None;
        for item in items{
            if item.read(|item|item.container)==-101&&self.hotseat().is_none(){continue;}
            let view=match item.read(|item|item.item_type){
                0|1|6=>{
                    let ItemInfoRef::Workspace(info)=item else{return Err(class_cast(item,"WorkspaceItemInfo"));};
                    Some(self.create_shortcut(info.clone())?)
                },
                2=>return Err(super::super::boundary("selected FolderIcon initial inflation is not paired")),
                // The original APP_PAIR case itself assigns null. Preserve it
                // until the actual later addInScreen dereference, not early.
                10=>None,
                4|5=>return Err(super::super::boundary("selected restored widget View inflation is not paired")),
                _=>return Err(native_throwable_sdk::runtime_exception_message(Some(
                    &"Invalid Item Type".to_utf16_vec())))
            };
            let mapper=self.cell_pos_mapper.borrow().clone();
            let position=item.read(|item|mapper.map_model_to_presenter(item));
            if item.read(|item|item.container)==-100{
                let screen = workspace.acquire_on_owner()?.fields().screen_with_id(position.screen_id)?;
                if let Some(screen)=screen{
                    if screen.fields().is_occupied(position.cell_x, position.cell_y)?{
                        let collision=screen.fields().child_at_cell(position.cell_x, position.cell_y)?;
                        if collision.is_none(){
                            let mut text="bindItems failed when removing colliding item=".to_utf16_vec();
                            text.extend(item.diagnostic_text()?);
                            native_log_output::error_nullable(native_log_output::MAIN,
                                Some(&"Launcher".to_utf16_vec()),Some(&text))?;
                        }
                        // Java logs a missing child, then still dereferences
                        // v.getTag(). Its genuine NPE is not a silent skip.
                        let collision=collision.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let tag=collision.view().tag()?;
                        let mut description="Collision while binding workspace item: ".to_utf16_vec();
                        description.extend(item.diagnostic_text()?);
                        description.extend(". Collides with ".encode_utf16());
                        match tag.as_ref(){
                            None=>description.extend("null".encode_utf16()),
                            Some(tag)=>match crate::model_item_tag::read(tag){
                                Some(item)=>description.extend(item.diagnostic_text()?),
                                None=>return Err(super::super::boundary("collision tag Object.toString is not paired for that actual declaration")),
                            }
                        }
                        // Actual src_build_config IS_STUDIO_BUILD=false.
                        // Keep the real delete caller instead of hiding a
                        // colliding row or replacing the model collection.
                        let writer=self.model_writer.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        writer.delete_item_from_database(item,&description)?;
                        continue;
                    }
                }
            }
            {
                let workspace = workspace.acquire_on_owner()?;
                unsafe { workspace.fields().add_in_screen_from_bind(workspace.view(), view.as_ref(), item) }?;
            }
            if force_animate_icons{
                // BaseLauncherBinder's initial load passes false. This real
                // non-initial branch is not turned into successful no animation.
                return Err(super::super::boundary("selected newly-added icon bounce animation is not paired"));
            }
            if first_view.is_none(){first_view=view;}
        }
        if focus_first&&first_view.is_some(){
            return Err(super::super::boundary("selected focusFirstItemForAccessibility event is not paired"));
        }
        workspace.rooted()?.view().request_layout()
    }
    fn create_shortcut(&self,info:Arc<Mutex<WorkspaceItemInfo>>)->Result<ViewResult,CallbackFailure>{
        let workspace=self.workspace()?.rooted()?;
        let parent=workspace.view().child_at(0)?;
        self.create_shortcut_in(parent.as_ref().map(ViewResult::view),info)
    }

    pub(crate) fn create_shortcut_drag_preview(&self, info: Arc<Mutex<WorkspaceItemInfo>>)
        -> Result<ViewResult, CallbackFailure> {
        let workspace = self.workspace()?.rooted()?;
        let parent = workspace.view().child_at(0)?;
        let result = Self::inflate_shortcut(parent.as_ref().map(ViewResult::view), info)?;
        result.view().set_important_for_accessibility(2)?;
        Ok(result)
    }
    /// Same first Workspace page Context, actual app_icon XML and declared BTV.
    /// No Launcher.onCreateView catch-all or independently constructed TextView.
    fn create_shortcut_in(&self,parent:Option<&View>,info:Arc<Mutex<WorkspaceItemInfo>>)
        ->Result<ViewResult,CallbackFailure>{
        let result = Self::inflate_shortcut(parent, info)?;
        self.attach_shortcut_click_listener(result.view())?;
        self.attach_shortcut_focus_listener(result.view())?;
        Ok(result)
    }

    fn inflate_shortcut(parent: Option<&View>, info: Arc<Mutex<WorkspaceItemInfo>>)
        -> Result<ViewResult, CallbackFailure> {
        let parent=parent.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context=parent.context()?;
        let inflater=native_layout_inflater_client::LayoutInflater::from_context(&context)?;
        let result=inflater.inflate_with_attach(crate::r::LAYOUT_APP_ICON,Some(parent),false)?;
        crate::bubble_text_view::BubbleTextView::with_base(&result, |base, view|
            base.apply_from_workspace_item(view, info))?;
        Ok(result)
    }
}
fn class_cast(item:&ItemInfoRef,target:&str)->CallbackFailure{
    let actual=match item{ItemInfoRef::Workspace(_)=>"WorkspaceItemInfo",ItemInfoRef::App(_)=>"AppInfo",
        ItemInfoRef::Folder(_)=>"FolderInfo",ItemInfoRef::Widget(_)=>"LauncherAppWidgetInfo"};
    native_throwable_sdk::class_cast_message(Some(&format!("com.android.launcher3.model.data.{actual} cannot be cast to com.android.launcher3.model.data.{target}")
        .to_utf16_vec()))
}

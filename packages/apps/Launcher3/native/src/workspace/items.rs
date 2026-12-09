// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Workspace ItemOperator loops over the captured CellLayout[] and
//! each actual live child slot. This is not a model-row or hierarchy mirror.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::Workspace;
use crate::{cell_layout::CellLayout,hotseat::Hotseat,views::declared_view::own_declared_view,
    model::data::item_info_ref::ItemInfoRef};
use native_handler_runtime::CallbackFailure;
use native_view_client::{OwnedView,View,ViewResult};

// The original local CellLayout[] survives every ItemOperator callback.
// Keep each independent result, not just its inward member, through the whole
// array traversal/CF; later removal must not revoke this old captured element.
enum Layout { Screen(OwnedView<CellLayout>), Hotseat(OwnedView<Hotseat>) }
impl Layout{
    fn result(&self) -> &ViewResult { match self { Self::Screen(value) => value.result(), Self::Hotseat(value) => value.result() } }
    fn with_shortcuts(&self,call:impl FnOnce(&ViewResult)->Result<bool,CallbackFailure>)
        ->Result<bool,CallbackFailure>{match self{
        Self::Screen(value) => value.fields().shortcuts_read(value.view()).with_result_fields(|_, children| call(children)),
        Self::Hotseat(value) => value.fields().cell.shortcuts_read(value.view()).with_result_fields(|_, children| call(children)),
    }}
}
impl Workspace{
    pub(crate) unsafe fn update_notification_dots(&self,view:&View,
        updated:&dyn Fn(&crate::model::bg_data_model::PackageUserKey)->Result<bool,CallbackFailure>)
        ->Result<(),CallbackFailure>{
        let key=crate::util::package_user_key::PackageUserKey::new_nullable(None,None);
        unsafe { self.map_over_items(view,|info,child|{
            if let Some(info)=info{
                let bubble=crate::bubble_text_view::BubbleTextView::is_instance(child);
                if matches!(info,ItemInfoRef::Workspace(_))&&bubble{
                    let matches=!key.update_from_item_info(&info)?||updated(&key.predicate_fields()?)?;
                    if matches{
                        crate::bubble_text_view::BubbleTextView::with_base(child, |base, view|
                            base.apply_dot_state(view, &info, true))?;
                    }
                }else if matches!(info,ItemInfoRef::Folder(_))&&crate::views::declared_view::is_folder_icon(child)?{
                    return Err(crate::boundary("selected FolderInfo notification dots/FolderIcon is outside cold Home"));
                }
            }Ok(false)
        }) }?;
        if self.activity()?.top_open_floating_view(1)?.is_some(){
            return Err(crate::boundary("selected open Folder notification ItemOperator is outside cold Home"));
        }Ok(())
    }
    pub(crate) unsafe fn map_over_items(&self,view:&View,
        mut operator:impl FnMut(Option<ItemInfoRef>,&native_view_client::ScopedViewResult<'_>)->Result<bool,CallbackFailure>)
        ->Result<(),CallbackFailure>{
        let count=view.child_count()?;
        let activity=self.activity()?;
        let extra=if activity.hotseat().is_some(){1}else{0};
        let length=count.wrapping_add(extra);
        if length<0{return Err(native_throwable_sdk::negative_array_size_message(Some(&length.to_string().to_utf16_vec())));}
        let mut layouts=Vec::new();
        let result=(||{
            layouts.try_reserve_exact(length as usize).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            layouts.resize_with(length as usize,||None);
            // Preserve the second actual getHotseat read before screen getters.
            if extra!=0{layouts[count as usize]=activity.hotseat()
                .map(|hotseat|hotseat.acquire_on_owner().map(Layout::Hotseat)).transpose()?;}
            let mut index=0;while index<count{
                let value=view.child_at(index)?;
                if let Some(value)=value{
                    // Checkcast at the original array assignment; retain the
                    // SAME Full instead of into_member followed by a new root.
                    layouts[index as usize] = Some(Layout::Screen(own_declared_view(value)?));
                }
                index=index.wrapping_add(1);
            }
            // Borrow the whole original array: processed pages remain alive
            // through later callbacks as well, including a removed/reparented page.
            for layout in layouts.iter().flatten(){
                let stop=layout.with_shortcuts(|children|{
                    let count=children.view().child_count()?;
                    let mut index=0;while index<count{
                        let stop=children.view().with_child_at(index,|child|{
                            let child=child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                            let tag=child.view().tag()?;
                            let item=tag.as_ref().map(|tag|crate::model_item_tag::read(tag)
                                .ok_or_else(||native_throwable_sdk::class_cast_message(None))).transpose()?;
                            // The selected operators return only a stop bit.
                            // Real stored/queued/API results must acquire Full
                            // at their original accepting boundary, not save this loan.
                            operator(item,child)
                        })?;
                        if stop{return Ok(true);}
                        index=index.wrapping_add(1);
                    }Ok(false)
                })?;
                if stop{return Ok(());}
            }Ok(())
        })();
        result.map_err(|error:CallbackFailure|{
            // Keep all already captured independent elements on partial-build,
            // callback and tag/cast failures, through their actual MAIN release
            // RETURN. Only complete source References cross CF, not bare payloads.
            for _layout in layouts.iter().flatten(){
            }
            error
        })
    }
    pub unsafe fn clear_drop_targets(&self,view:&View)->Result<(),CallbackFailure>{
        unsafe { self.map_over_items(view,|_,child|{
            if crate::views::declared_view::is_drop_target(child)?{
                return Err(crate::boundary("Workspace actual DropTarget removal is unpaired"));
            }Ok(false)
        }) }
    }
    pub(crate) unsafe fn remove_folder_listeners(&self,view:&View)->Result<(),CallbackFailure>{
        unsafe { self.map_over_items(view,|_,child|{
            if crate::views::declared_view::is_folder_icon(child)?{
                return Err(crate::boundary("Workspace actual FolderIcon.removeListeners is unpaired"));
            }Ok(false)
        }) }
    }
    /// Original removed-ID callback scans real Workspace children; an ID with
    /// no matching widget is a normal return, not a fabricated empty model.
    pub(crate) unsafe fn remove_widget(&self,view:&View,id:i32)->Result<(),CallbackFailure>{
        unsafe { self.map_over_items(view,|item,_child|{
            if let Some(ItemInfoRef::Widget(widget))=item{
                let matches=widget.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app_widget_id==id;
                if matches{return Err(crate::boundary("Workspace matching restored widget removeItem is not paired"));}
            }Ok(false)
        }) }
    }
}

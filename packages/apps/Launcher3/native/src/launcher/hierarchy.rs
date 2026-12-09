// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original hierarchy callback, including the real null RootView during XML
//! inflation and the same class-captured desktop flags before that null guard.
use super::Launcher;
use native_handler_runtime::CallbackFailure;
impl Launcher{
    pub(crate) fn top_open_floating_view(&self,mask:i32)->Result<Option<native_view_client::ViewResult>,CallbackFailure>{
        let Some(layer)=self.drag_layer_nullable()else{return Ok(None);};
        let layer=layer.rooted()?;let mut index=layer.view().child_count()?.wrapping_sub(1);
        while index>=0{
            let found=layer.view().with_child_at(index,|child|{
                if let Some(child)=child{
                    if crate::abstract_floating_view::floating_view_matches(child,mask)?
                        &&crate::abstract_floating_view::floating_view_open(child)?==Some(true){
                        // This getter really returns the winner beyond its old
                        // slot/receiver. Promote that same object before escape.
                        return child.member().rooted().map(Some);
                    }
                }Ok(None)
            })?;
            if found.is_some(){return Ok(found);}
            index=index.wrapping_sub(1);
        }Ok(None)
    }
    pub(crate) fn close_open_floating_views(&self,animate:bool,mask:i32)->Result<(),CallbackFailure>{
        let layer=self.drag_layer()?.rooted()?;let mut index=layer.view().child_count()?.wrapping_sub(1);
        while index>=0{
            layer.view().with_child_at(index,|child|{
                if let Some(child)=child{
                    if crate::abstract_floating_view::floating_view_matches(child,mask)?{
                        // handleClose may keep targets/listeners/animation work;
                        // its actual accepting path still receives independent Full.
                        let child=child.member().rooted()?;
                        crate::abstract_floating_view::close_floating_view(&child,animate)?;
                    }
                }Ok(())
            })?;
            index=index.wrapping_sub(1);
        }Ok(())
    }
    pub(crate) fn dismiss_invalid_popup(&self)->Result<(),CallbackFailure>{
        if self.top_open_floating_view(1<<1)?.is_some(){return Err(crate::boundary("selected PopupContainerWithArrow validity/close is not paired"));}Ok(())
    }
    pub(crate) fn on_drag_layer_hierarchy_changed(&self)->Result<(),CallbackFailure>{
        let (one,two)=self.class_statics.launcher_static_properties.get()?;
        if one||two{return Ok(());}
        let root=self.views.borrow().root.clone();
        if let Some(root)=root{
            let normal=self.state_manager()?.state()==crate::launcher_state::LauncherState::Normal;
            let disable=if normal{
                let layer=self.drag_layer()?.rooted()?;
                let count=layer.view().child_count()?;
                for index in (0..count).rev(){
                    let stop=layer.view().with_child_at(index,|child|{
                        let Some(child)=child else{return Ok(false);};
                        if crate::abstract_floating_view::floating_view_matches(child,(1<<22)-1)?
                            &&crate::abstract_floating_view::floating_view_open(child)?==Some(true){
                            // Keep the same selected child/scope through the
                            // original root callback and CF, not just the test.
                            let root = root.acquire_on_owner()?;
                            root.fields().set_disallow_back_gesture(root.view(), false)?;
                            return Ok(true);
                        }Ok(false)
                    })?;
                    if stop{return Ok(());}
                }true
            }else{false};
            let root = root.acquire_on_owner()?;
            root.fields().set_disallow_back_gesture(root.view(), disable)?;
        }Ok(())
    }
}

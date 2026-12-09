// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AdaptiveIconDrawable's live children/paint/mask and original virtual calls.
use super::*;
use super::super::model::{DrawableKind,adaptive::{self,LayerState,Local}};
use native_handler_runtime::CallbackFailure;

impl DrawableBorrow<'_>{
    pub(crate) fn inflate_declared(&self)->Result<(),CallbackFailure>{
        let class=self.application_class().ok_or_else(||property_failure(super::super::DrawableError::Invalid(
            "DrawableInflater returned a non-declared class for its declaring constructor".to_owned())))?;
        class.inflate(self.handle.cast())
    }
    pub(crate) fn is_adaptive(&self)->bool{
        matches!(self.instance().lock().unwrap().constant.kind,DrawableKind::LiveAdaptive(_))
    }
    fn adaptive_parts(&self)->(Arc<Mutex<LayerState>>,Arc<Local>){
        let instance=self.instance().lock().unwrap();
        (instance.adaptive_state(),instance.adaptive_local.as_ref().expect("completed Adaptive constructor").clone())
    }
    pub(crate) fn adaptive_child(&self,index:usize)->Option<DrawableChild>{
        let (state,_)=self.adaptive_parts();
        let object=state.lock().unwrap().children[index].drawable.clone();
        object.map(|object|DrawableChild{object,thread:std::marker::PhantomData})
    }
    pub(crate) fn adaptive_mask(&self)->Arc<Mutex<crate::native_graphics_path::Path>>{
        self.adaptive_parts().1.mask()
    }
    /// Original dynamic addLayer(createChildDrawable). Callback assignment and
    /// changing-config query precede committing this original child slot.
    pub(crate) fn adaptive_add_child(&self,index:usize,child:Arc<Instance>)
        ->Result<(),CallbackFailure>{
        let (state,_)=self.adaptive_parts();
        child.lock().unwrap().set_parent_callback(&self.retained_object());
        let configurations=child.lock().unwrap().changing_configurations().map_err(property_failure)?;
        let retired={let mut state=state.lock().unwrap();
            state.children_configurations|=configurations;
            let retired=state.children[index].drawable.replace(child);
            state.invalidate_cache();retired};
        drop(retired);Ok(())
    }
    pub(crate) fn adaptive_update_bounds(&self,bounds:super::super::Rect)->Result<(),CallbackFailure>{
        if bounds.left>=bounds.right||bounds.top>=bounds.bottom{return Ok(());}
        let (state,local)=self.adaptive_parts();local.suspend();
        let result=(||{
            let cx=bounds.width()/2;let cy=bounds.height()/2;
            for index in 0..3{
                let child=state.lock().unwrap().children[index].drawable.clone();
                if let Some(child)=child{
                    let width=(bounds.width()as f32/(adaptive::VIEWPORT_SCALE*2.))as i32;
                    let height=(bounds.height()as f32/(adaptive::VIEWPORT_SCALE*2.))as i32;
                    let rectangle=super::super::Rect{left:cx.wrapping_sub(width),top:cy.wrapping_sub(height),
                        right:cx.wrapping_add(width),bottom:cy.wrapping_add(height)};
                    unsafe{borrow_instance(Arc::as_ptr(&child).cast())}.set_bounds(rectangle)?;
                }
            }
            local.update_mask_bounds(bounds)
        })();
        // Actual Java finally: a resumed child invalidation may supersede the
        // body error. Do not make it normal-only or restore the old bitmap.
        if local.resume(){self.invalidate_self()?;}
        result
    }
    pub(crate) fn adaptive_stateful(&self)->Result<bool,CallbackFailure>{
        let (state,_)=self.adaptive_parts();
        {let state=state.lock().unwrap();if state.checked_stateful{return Ok(state.stateful);}}
        let mut value=false;
        for index in 0..3{
            let child=state.lock().unwrap().children[index].drawable.clone();
            if let Some(child)=child{if unsafe{borrow_instance(Arc::as_ptr(&child).cast())}.is_stateful()?{
                value=true;break;
            }}
        }
        let mut state=state.lock().unwrap();state.stateful=value;state.checked_stateful=true;Ok(value)
    }
    pub(crate) fn adaptive_focus_state(&self)->Result<bool,CallbackFailure>{
        for index in 0..3{if let Some(child)=self.adaptive_child(index){
            if child.borrowed().has_focus_state_specified()?{return Ok(true);}
        }}Ok(false)
    }
    pub(crate) fn adaptive_intrinsic(&self,horizontal:bool)->Result<i32,CallbackFailure>{
        let mut maximum=-1;
        for index in 0..3{if let Some(child)=self.adaptive_child(index){
            let size=if horizontal{child.borrowed().intrinsic_width()?}else{child.borrowed().intrinsic_height()?};
            if size>maximum{maximum=size;}
        }}Ok((maximum as f32*adaptive::VIEWPORT_SCALE)as i32)
    }
    pub(crate) fn adaptive_constant_state(&self)->Result<Option<OriginalConstantState>,CallbackFailure>{
        let (state,_)=self.adaptive_parts();
        for index in 0..3{
            if let Some(child)=self.adaptive_child(index){
                if child.borrowed().original_constant_state()?.is_none(){return Ok(None);}
            }
        }
        let configurations=self.instance().lock().unwrap().changing_configurations().map_err(property_failure)?;
        let mut state=state.lock().unwrap();
        state.configurations=configurations;
        drop(state);
        Ok(Some(OriginalConstantState(self.instance().lock().unwrap().constant.clone())))
    }
    pub(crate) fn adaptive_mutate(&self)->Result<(),CallbackFailure>{
        if self.instance().lock().unwrap().mutated{return Ok(());}
        let (original,callback,uptime)={let instance=self.instance().lock().unwrap();
            (instance.adaptive_state(),instance.adaptive_callback.as_ref().unwrap().clone(),
                instance.animation.started_at)};
        let original=original.lock().unwrap().clone();
        let parent=self.retained_object();
        let state=adaptive::copy_state(&original,&callback,Some(&parent),None,None,uptime)?;
        let retired={let mut instance=self.instance().lock().unwrap();let mut constant=(*instance.constant).clone();
            constant.kind=DrawableKind::LiveAdaptive(Arc::new(Mutex::new(state)));
            std::mem::replace(&mut instance.constant,Arc::new(constant))};
        drop(retired);
        // Same parent identity is installed before any original child mutate.
        super::progress::bind_children(&self.retained_object());
        for index in 0..3{if let Some(child)=self.adaptive_child(index){child.borrowed().mutate()?;}}
        self.instance().lock().unwrap().mutated=true;Ok(())
    }
    pub(crate) fn adaptive_set_state(&self,value:Option<crate::native_state_set::DrawableState>)->Result<bool,CallbackFailure>{
        {let mut instance=self.instance().lock().unwrap();
            if instance.has_state(value.as_ref()){return Ok(false);}instance.state=value.clone();}
        let mut changed=false;
        for index in 0..3{if let Some(child)=self.adaptive_child(index){
            if child.borrowed().is_stateful()?&&child.borrowed().set_state(value.clone())?{changed=true;}
        }}
        if changed{self.adaptive_update_bounds(self.bounds()?)?;}Ok(changed)
    }
    pub(crate) fn adaptive_set_level(&self,level:i32)->Result<bool,CallbackFailure>{
        {let mut instance=self.instance().lock().unwrap();if instance.level==level{return Ok(false);}instance.level=level;}
        let mut changed=false;
        for index in 0..3{if let Some(child)=self.adaptive_child(index){if child.borrowed().set_level(level)?{changed=true;}}}
        if changed{self.adaptive_update_bounds(self.bounds()?)?;}Ok(changed)
    }
    pub(crate) fn adaptive_set_alpha(&self,alpha:i32)->Result<(),CallbackFailure>{
        let local=self.adaptive_parts().1;
        // Same final Paint; public API preserves its own Color/Math/error order.
        local.paint().set_alpha(alpha)
    }
}


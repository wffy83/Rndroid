// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextView.Drawables state and selected absolute compound binding.
//! The strong fields are the original Drawable allocations; callbacks point
//! inward to the same TextView, not to a replacement image or APP renderer.
use super::TextView;
use native_handler_runtime::CallbackFailure;
use crate::native_view::{drawable_handle, DrawableReference, DrawingCanvas, ViewObject};
use std::sync::{Arc,Mutex};

pub(super) struct Drawables{
    pub showing:[Option<DrawableReference>;4],
    pub start:Option<DrawableReference>,pub end:Option<DrawableReference>,
    pub error:Option<DrawableReference>,pub temporary:Option<DrawableReference>,
    pub initial_left:Option<DrawableReference>,pub initial_right:Option<DrawableReference>,
    pub sizes:[i32;4],pub cross_sizes:[i32;4],
    pub start_size:i32,pub start_height:i32,pub end_size:i32,pub end_height:i32,
    pub error_size:i32,pub error_height:i32,pub temporary_size:i32,pub temporary_height:i32,
    pub saved:i32,pub padding:i32,pub rtl_compatibility:bool,pub relative_override:bool,
    pub tint:Option<native_color_state_list_client::ColorStateList>,
    pub blend_mode:Option<i32>,pub has_tint:bool,pub has_tint_mode:bool,
    pub compound_rect:[i32;4],
}
impl Drawables{
    fn has_metadata(&self)->bool{self.padding!=0||self.has_tint||self.has_tint_mode}
    fn relative(&self,index:usize)->Option<DrawableReference>{
        match index{0=>self.start.clone(),2=>self.end.clone(),_=>self.showing[index].clone()}
    }
    fn replace_relative(&mut self,index:usize,value:Option<DrawableReference>)->Option<DrawableReference>{
        match index{0=>std::mem::replace(&mut self.start,value),
            2=>std::mem::replace(&mut self.end,value),_=>std::mem::replace(&mut self.showing[index],value)}
    }
}
fn same(a:Option<&DrawableReference>,b:Option<&DrawableReference>)->bool{
    match(a,b){(None,None)=>true,(Some(a),Some(b))=>{
        let a=a.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle();
        let b=b.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle();a==b
    },_=>false}
}
fn with<T>(value:&DrawableReference,body:impl FnOnce(crate::native_graphics_drawable::DrawableBorrow<'_>)
    ->Result<T,CallbackFailure>)->Result<T,CallbackFailure>{
    let handle=value.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_native_handle();
    body(unsafe{crate::native_graphics_drawable::borrow_instance(handle)})
}
fn detach(value:Option<&DrawableReference>)->Result<(),CallbackFailure>{
    if let Some(value)=value{with(value,|drawable|{drawable.set_callback(None);Ok(())})?;}
    Ok(())
}
impl TextView{
    fn drawables(&self)->Option<Arc<Mutex<Drawables>>>{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).compound_drawables.clone()
    }
    fn new_drawables(&self)->Result<Arc<Mutex<Drawables>>,CallbackFailure>{
        let context=self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let rtl_compatibility=context.application_target_sdk()?<17||context.application_flags()?&(1<<22)==0;
        Ok(Arc::new(Mutex::new(Drawables{
            showing:std::array::from_fn(|_|None),start:None,end:None,error:None,temporary:None,
            initial_left:None,initial_right:None,sizes:[0;4],cross_sizes:[0;4],
            start_size:0,start_height:0,end_size:0,end_height:0,error_size:0,error_height:0,
            temporary_size:0,temporary_height:0,saved:-1,padding:0,rtl_compatibility,relative_override:false,
            tint:None,blend_mode:None,has_tint:false,has_tint_mode:false,compound_rect:[0;4],
        })))
    }
    fn assign_drawables(&self,value:Option<Arc<Mutex<Drawables>>>){
        let retired=std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).compound_drawables,value);
        drop(retired);
    }
    pub(super) fn set_constructor_compound_tint(&self,
        tint:Option<native_color_state_list_client::ColorStateList>,mode:Option<i32>)
        ->Result<(),CallbackFailure>{
        if tint.is_none()&&mode.is_none(){return Ok(());}
        let drawables=match self.drawables(){Some(value)=>value,None=>{
            let value=self.new_drawables()?;self.assign_drawables(Some(value.clone()));value
        }};
        // No foreign call or final old-value release is covered by this storage loan.
        let retired={let mut fields=drawables.lock().unwrap();
            let retired=if let Some(tint)=tint{fields.has_tint=true;fields.tint.replace(tint)}else{None};
            if let Some(mode)=mode{fields.blend_mode=Some(mode);fields.has_tint_mode=true;}
            retired};
        drop(retired);Ok(())
    }
    /// Original Drawable overload, including LEFT, RIGHT, TOP, BOTTOM bounds calls.
    /// # Safety
    /// Same original UI owner and each live Drawable/root through virtual calls and failure.
    pub(super) unsafe fn set_compound_drawables_with_intrinsic_bounds(&self,
        values:[Option<DrawableReference>;4])->Result<(),CallbackFailure>{
        for index in [0,2,1,3]{if let Some(value)=values[index].as_ref(){
            with(value,|drawable|{
                let width=drawable.intrinsic_width()?;let height=drawable.intrinsic_height()?;
                drawable.set_bounds(crate::native_graphics_drawable::Rect{left:0,top:0,right:width,bottom:height})
            })?;
        }}
        self.set_compound_drawables(values)
    }
    /// Constructor-only relative suffix. Unlike the public relative setter it
    /// preserves the absolute LEFT/RIGHT saved immediately before this call.
    /// # Safety
    /// Same original TextView/children and UI source through all virtual returns.
    pub(super) unsafe fn set_relative_drawables_if_needed(&self,start:Option<DrawableReference>,
        end:Option<DrawableReference>)->Result<(),CallbackFailure>{
        if start.is_none()&&end.is_none(){return Ok(());}
        let current=match self.drawables(){Some(value)=>value,None=>{
            let value=self.new_drawables()?;self.assign_drawables(Some(value.clone()));value
        }};
        self.drawables().unwrap().lock().unwrap().relative_override=true;
        let state=self.view.drawable_state()?;
        for (index,value) in [(0,start),(2,end)]{
            if let Some(value)=value{
                with(&value,|drawable|{
                    let width=drawable.intrinsic_width()?;let height=drawable.intrinsic_height()?;
                    drawable.set_bounds(crate::native_graphics_drawable::Rect{left:0,top:0,right:width,bottom:height})?;
                    drawable.set_state(state.clone())?;
                    let bounds=drawable.bounds()?;
                    current.lock().unwrap().compound_rect=[bounds.left,bounds.top,bounds.right,bounds.bottom];
                    let callback:Arc<dyn crate::native_graphics_drawable::BackgroundDrawableCallback>=self.view.clone();
                    drawable.set_callback(Some(callback));Ok(())
                })?;
                let retired={let mut fields=current.lock().unwrap();
                    let retired=fields.replace_relative(index,Some(value));
                    let rect=fields.compound_rect;
                    let width=rect[2].wrapping_sub(rect[0]);let height=rect[3].wrapping_sub(rect[1]);
                    if index==0{fields.start_size=width;fields.start_height=height;}
                    else{fields.end_size=width;fields.end_height=height;}retired};
                drop(retired);
            }else{let mut fields=current.lock().unwrap();
                if index==0{fields.start_size=0;fields.start_height=0;}
                else{fields.end_size=0;fields.end_height=0;}
            }
        }
        self.reset_compound_drawables();
        self.view.resolve_drawables(|direction|self.resolve_compound_drawables(direction))?;
        self.apply_compound_drawable_tint()
    }
    /// Original setCompoundDrawablePadding, including the pad==0 no-allocation
    /// branch and unconditional invalidate then requestLayout.
    pub fn set_compound_drawable_padding(&self,padding:i32)->Result<(),CallbackFailure>{
        let mut drawables=self.drawables();
        if padding!=0&&drawables.is_none(){let value=self.new_drawables()?;
            self.assign_drawables(Some(value.clone()));drawables=Some(value);}
        if let Some(drawables)=drawables{drawables.lock().unwrap().padding=padding;}
        self.view.invalidate()?;self.view.request_layout()
    }
    /// Original getCompoundDrawablePadding, returning zero when mDrawables is absent.
    pub fn compound_drawable_padding(&self)->i32{
        self.drawables().map_or(0,|drawables|drawables.lock().unwrap().padding)
    }
    /// Original absolute setter. Every child virtual and old-source retirement
    /// occurs after releasing TextView/Drawables storage guards.
    /// # Safety
    /// Original main View/Drawable owner and complete same-Context/code source.
    pub unsafe fn set_compound_drawables(&self,values:[Option<DrawableReference>;4])->Result<(),CallbackFailure>{
        let mut drawables=self.drawables();
        if let Some(current)=drawables.as_ref(){
            for start in [true,false]{
                let old={let current=current.lock().unwrap();if start{current.start.clone()}else{current.end.clone()}};
                detach(old.as_ref())?;
                let retired={let mut current=current.lock().unwrap();
                    if start{current.start.take()}else{current.end.take()}};drop(retired);
            }
            let mut current=current.lock().unwrap();current.start_size=0;current.start_height=0;
            current.end_size=0;current.end_height=0;
        }
        if values.iter().all(Option::is_none){
            if let Some(current)=drawables.as_ref(){
                let metadata=current.lock().unwrap().has_metadata();
                if !metadata{self.assign_drawables(None);}else{
                    for index in (0..4).rev(){
                        let old=current.lock().unwrap().showing[index].clone();detach(old.as_ref())?;
                        let retired=current.lock().unwrap().showing[index].take();drop(retired);
                    }
                    let mut current=current.lock().unwrap();current.sizes=[0;4];current.cross_sizes=[0;4];
                }
            }
        }else{
            if drawables.is_none(){let created=self.new_drawables()?;
                self.assign_drawables(Some(created.clone()));drawables=Some(created);}
            let current=drawables.as_ref().unwrap();current.lock().unwrap().relative_override=false;
            for(index,value)in values.iter().enumerate(){
                let old=current.lock().unwrap().showing[index].clone();
                if !same(old.as_ref(),value.as_ref()){detach(old.as_ref())?;}
                let retired=std::mem::replace(&mut current.lock().unwrap().showing[index],value.clone());drop(retired);
            }
            let state=self.view.drawable_state()?;
            // Original order is LEFT, RIGHT, TOP, BOTTOM, not array order.
            for index in [0,2,1,3]{
                if let Some(value)=values[index].as_ref(){
                    with(value,|drawable|drawable.set_state(state.clone()))?;
                    let bounds=with(value,|drawable|drawable.bounds())?;
                    current.lock().unwrap().compound_rect=[bounds.left,bounds.top,bounds.right,bounds.bottom];
                    let callback:Arc<dyn crate::native_graphics_drawable::BackgroundDrawableCallback>=self.view.clone();
                    with(value,|drawable|{drawable.set_callback(Some(callback));Ok(())})?;
                    let mut current=current.lock().unwrap();let rect=current.compound_rect;
                    let(width,height)=(rect[2].wrapping_sub(rect[0]),rect[3].wrapping_sub(rect[1]));
                    if index==0||index==2{current.sizes[index]=width;current.cross_sizes[index]=height;}
                    else{current.sizes[index]=height;current.cross_sizes[index]=width;}
                }else{let mut current=current.lock().unwrap();current.sizes[index]=0;current.cross_sizes[index]=0;}
            }
        }
        if let Some(current)=drawables{
            let retired={let mut current=current.lock().unwrap();
                (std::mem::replace(&mut current.initial_left,values[0].clone()),
                    std::mem::replace(&mut current.initial_right,values[2].clone()))};drop(retired);
        }
        self.reset_compound_drawables();
        self.view.resolve_drawables(|direction|self.resolve_compound_drawables(direction))?;
        self.apply_compound_drawable_tint()?;
        self.view.invalidate()?;self.view.request_layout()
    }
    /// Original relative setter. It discards absolute LEFT/RIGHT before
    /// assigning START/TOP/END/BOTTOM and resolves that same Drawables object.
    /// # Safety
    /// Same complete TextView and Drawable roots on their original main owner.
    pub unsafe fn set_compound_drawables_relative(&self,values:[Option<DrawableReference>;4])
        ->Result<(),CallbackFailure>{
        let mut drawables=self.drawables();
        if let Some(current)=drawables.as_ref(){
            for index in [0,2]{
                let old=current.lock().unwrap().showing[index].clone();detach(old.as_ref())?;
                let retired={let mut fields=current.lock().unwrap();
                    let showing=fields.showing[index].take();
                    let initial=if index==0{fields.initial_left.take()}else{fields.initial_right.take()};
                    (showing,initial)};drop(retired);
            }
            let mut fields=current.lock().unwrap();
            for index in [0,2]{fields.sizes[index]=0;fields.cross_sizes[index]=0;}
        }
        if values.iter().all(Option::is_none){
            if let Some(current)=drawables.as_ref(){
                if !current.lock().unwrap().has_metadata(){self.assign_drawables(None);}else{
                    for index in 0..4{
                        let old=current.lock().unwrap().relative(index);detach(old.as_ref())?;
                        let retired=current.lock().unwrap().replace_relative(index,None);drop(retired);
                    }
                    let mut fields=current.lock().unwrap();fields.start_size=0;fields.start_height=0;
                    fields.end_size=0;fields.end_height=0;
                    for index in [1,3]{fields.sizes[index]=0;fields.cross_sizes[index]=0;}
                }
            }
        }else{
            if drawables.is_none(){let value=self.new_drawables()?;
                self.assign_drawables(Some(value.clone()));drawables=Some(value);}
            // Java writes mDrawables.mOverride, then continues through its
            // captured dr; creation above published that original object.
            self.drawables().unwrap().lock().unwrap().relative_override=true;
            let current=drawables.as_ref().unwrap();
            for(index,value)in values.iter().enumerate(){
                let old=current.lock().unwrap().relative(index);
                if !same(old.as_ref(),value.as_ref()){detach(old.as_ref())?;}
                let retired=current.lock().unwrap().replace_relative(index,value.clone());drop(retired);
            }
            let state=self.view.drawable_state()?;
            for index in [0,2,1,3]{
                let(width,height)=if let Some(value)=values[index].as_ref(){
                    with(value,|drawable|drawable.set_state(state.clone()))?;
                    let bounds=with(value,|drawable|drawable.bounds())?;
                    current.lock().unwrap().compound_rect=[bounds.left,bounds.top,bounds.right,bounds.bottom];
                    let callback:Arc<dyn crate::native_graphics_drawable::BackgroundDrawableCallback>=self.view.clone();
                    with(value,|drawable|{drawable.set_callback(Some(callback));Ok(())})?;
                    let rect=current.lock().unwrap().compound_rect;
                    (rect[2].wrapping_sub(rect[0]),rect[3].wrapping_sub(rect[1]))
                }else{(0,0)};
                let mut fields=current.lock().unwrap();
                match index{0=>{fields.start_size=width;fields.start_height=height;},
                    2=>{fields.end_size=width;fields.end_height=height;},
                    _=>{fields.sizes[index]=height;fields.cross_sizes[index]=width;}}
            }
        }
        self.reset_compound_drawables();
        self.view.resolve_drawables(|direction|self.resolve_compound_drawables(direction))?;
        self.view.invalidate()?;self.view.request_layout()
    }
    pub(super) fn compound_padding_fields(&self)->[i32;4]{
        let mut padding=self.view.padding();
        if let Some(drawables)=self.drawables(){let fields=drawables.lock().unwrap();
            for(index,padding)in padding.iter_mut().enumerate(){if fields.showing[index].is_some(){
                *padding=padding.wrapping_add(fields.padding).wrapping_add(fields.sizes[index]);}}
        }
        padding
    }
    pub(super) fn compound_cross_sizes(&self)->[i32;4]{
        self.drawables().map_or([0;4],|drawables|drawables.lock().unwrap().cross_sizes)
    }
    pub(super) fn reset_compound_drawables(&self){
        self.view.reset_resolved_drawables();
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_layout_direction= -1;
    }
    pub(super) fn resolve_compound_drawables(&self,direction:i32)->Result<(),CallbackFailure>{
        {let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.last_layout_direction==direction{return Ok(());}
            fields.last_layout_direction=direction;}
        if let Some(drawables)=self.drawables(){
            let(previous,retired)={let mut fields=drawables.lock().unwrap();
                let previous=[fields.showing[0].clone(),fields.showing[2].clone()];
                let left=fields.initial_left.clone();let right=fields.initial_right.clone();
                let mut retired=vec![std::mem::replace(&mut fields.showing[0],left),
                    std::mem::replace(&mut fields.showing[2],right)];
                if fields.rtl_compatibility{
                    if fields.start.is_some()&&fields.showing[0].is_none(){fields.showing[0]=fields.start.clone();
                        fields.sizes[0]=fields.start_size;fields.cross_sizes[0]=fields.start_height;}
                    if fields.end.is_some()&&fields.showing[2].is_none(){fields.showing[2]=fields.end.clone();
                        fields.sizes[2]=fields.end_size;fields.cross_sizes[2]=fields.end_height;}
                }else if fields.relative_override{
                    let(start,end)=if direction==1{(2,0)}else{(0,2)};
                    let value=fields.start.clone();retired.push(std::mem::replace(&mut fields.showing[start],value));
                    fields.sizes[start]=fields.start_size;
                    fields.cross_sizes[start]=fields.start_height;
                    let value=fields.end.clone();retired.push(std::mem::replace(&mut fields.showing[end],value));
                    fields.sizes[end]=fields.end_size;
                    fields.cross_sizes[end]=fields.end_height;
                }
                // Original restore-before-error override, using this same
                // Drawables object's saved/temp fields (not an Editor model).
                let saved=match fields.saved{1=>Some(0),0=>Some(2),_=>None};
                if let Some(index)=saved{let value=fields.temporary.clone();
                    retired.push(std::mem::replace(&mut fields.showing[index],value));
                    fields.sizes[index]=fields.temporary_size;fields.cross_sizes[index]=fields.temporary_height;}
                if fields.error.is_some(){let index=if direction==1{0}else{2};
                    fields.saved=if index==0{1}else{0};
                    let value=fields.showing[index].clone();
                    retired.push(std::mem::replace(&mut fields.temporary,value));
                    fields.temporary_size=fields.sizes[index];fields.temporary_height=fields.cross_sizes[index];
                    let value=fields.error.clone();retired.push(std::mem::replace(&mut fields.showing[index],value));
                    fields.sizes[index]=fields.error_size;fields.cross_sizes[index]=fields.error_height;
                }
                (previous,retired)};
            drop(retired);
            let current={let fields=drawables.lock().unwrap();[fields.showing[0].clone(),fields.showing[2].clone()]};
            if !same(previous[0].as_ref(),current[0].as_ref())||!same(previous[1].as_ref(),current[1].as_ref()){
                // Re-read RIGHT after LEFT's callback, as the Java field read
                // does; a reentrant setter is not overwritten by a snapshot.
                for index in [0,2]{
                    let current=self.drawables().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let value=current.lock().unwrap().showing[index].clone();
                    if let Some(value)=value{
                        let direction=self.view.layout_direction()?;
                        if !matches!(direction,0|1){return Err(super::unpaired("Drawable raw LOCALE layout direction"));}
                        with(&value,|drawable|drawable.set_layout_direction(direction==1))?;
                        if with(&value,|drawable|drawable.is_stateful())?{
                            let state=self.view.drawable_state()?;
                            with(&value,|drawable|drawable.set_state(state))?;
                            with(&value,|drawable|drawable.jump_to_current_state())?;
                        }
                    }
                }
                self.apply_compound_drawable_tint()?;
            }
        }
        Ok(())
    }
    fn apply_compound_drawable_tint(&self)->Result<(),CallbackFailure>{
        let Some(drawables)=self.drawables()else{return Ok(());};
        let(has_tint,has_mode,tint,mode)={let fields=drawables.lock().unwrap();
            (fields.has_tint,fields.has_tint_mode,fields.tint.clone(),fields.blend_mode)};
        if !has_tint&&!has_mode{return Ok(());}
        let state=self.view.drawable_state()?;
        let showing=self.drawables().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for index in 0..4{
            let Some(value)=showing.lock().unwrap().showing[index].clone()else{continue;};
            let error=self.drawables().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .lock().unwrap().error.clone();
            if same(Some(&value),error.as_ref()){continue;}
            with(&value,|drawable|drawable.mutate().map(|_|()))?;
            if has_tint{with(&value,|drawable|drawable.set_tint_list(tint.clone()))?;}
            if has_mode{with(&value,|drawable|drawable.set_tint_blend_mode(mode))?;}
            if with(&value,|drawable|drawable.is_stateful())?{with(&value,|drawable|drawable.set_state(state.clone()))?;}
        }
        Ok(())
    }
    pub(super) unsafe fn draw_compound_drawables(&self,canvas:&DrawingCanvas<'_>,
        padding:[i32;4],scroll:[i32;2],bounds:[i32;4])->Result<(),CallbackFailure>{
        let mut offsets = [0, 0];
        if let Some(button) = self.parent_methods.compound_button() {
            let side = usize::from(self.view.layout_direction()? == 1);
            offsets[side] = button.horizontal_offset_for_drawables()?;
        }
        let Some(drawables)=self.drawables()else{return Ok(());};
        let vertical=bounds[3].wrapping_sub(bounds[1]).wrapping_sub(padding[3]).wrapping_sub(padding[1]);
        let horizontal=bounds[2].wrapping_sub(bounds[0]).wrapping_sub(padding[2]).wrapping_sub(padding[0]);
        for index in [0,2,1,3]{
            if drawables.lock().unwrap().showing[index].is_none(){continue;}
            canvas.save();
            let ordinary=self.view.padding();
            let(sizes,cross)={let fields=drawables.lock().unwrap();(fields.sizes,fields.cross_sizes)};
            let position=match index{
                0=>[scroll[0].wrapping_add(ordinary[0]).wrapping_add(offsets[0]),scroll[1].wrapping_add(padding[1])
                    .wrapping_add(vertical.wrapping_sub(cross[0])/2)],
                2=>[scroll[0].wrapping_add(bounds[2]).wrapping_sub(bounds[0]).wrapping_sub(ordinary[2])
                    .wrapping_sub(sizes[2]).wrapping_sub(offsets[1]),scroll[1].wrapping_add(padding[1])
                    .wrapping_add(vertical.wrapping_sub(cross[2])/2)],
                1=>[scroll[0].wrapping_add(padding[0]).wrapping_add(horizontal.wrapping_sub(cross[1])/2),
                    scroll[1].wrapping_add(ordinary[1])],
                _=>[scroll[0].wrapping_add(padding[0]).wrapping_add(horizontal.wrapping_sub(cross[3])/2),
                    scroll[1].wrapping_add(bounds[3]).wrapping_sub(bounds[1]).wrapping_sub(ordinary[3])
                        .wrapping_sub(sizes[3])],
            };
            canvas.translate(position[0]as f32,position[1]as f32);
            let current=drawables.lock().unwrap().showing[index].clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            with(&current,|drawable|drawable.draw(canvas))?;
            // Same original normal-only restoration; an APP draw Throwable
            // does not acquire a new finally or skip the following Java catch.
            canvas.restore()?;
        }
        Ok(())
    }
    pub(super) unsafe fn verify_compound_drawable(&self,who:*const std::ffi::c_void)->Result<bool,CallbackFailure>{
        let verified=self.view.verify_drawable(who);
        if !verified{if let Some(drawables)=self.drawables(){
            for index in 0..4{
                let drawable=drawables.lock().unwrap().showing[index].clone();
                if drawable.as_ref().map_or(false,|drawable|drawable.lock().unwrap().as_native_handle()==who){return Ok(true);}
            }
        }}Ok(verified)
    }
    pub(super) fn invalidate_compound_drawable(
        &self,
        who: *const std::ffi::c_void,
        dirty: crate::native_graphics_drawable::Rect,
        mut scroll: [i32; 2],
    ) -> Result<bool, CallbackFailure> {
        let Some(drawables) = self.drawables() else { return Ok(false); };
        let index = {
            let showing = drawables.lock().unwrap().showing.clone();
            [0, 2, 1, 3].into_iter().find(|&index| {
                showing[index].as_ref().is_some_and(|drawable| drawable_handle(drawable) == who)
            })
        };
        let Some(index) = index else { return Ok(false); };
        let horizontal = index == 0 || index == 2;
        let padding = if horizontal { self.compound_padding_fields() } else { self.compound_padding()? };
        let [left, top, right, bottom] = self.view.bounds();
        let ordinary = self.view.padding();
        let (size, cross) = {
            let fields = drawables.lock().unwrap();
            (fields.sizes[index], fields.cross_sizes[index])
        };
        if horizontal {
            let space = bottom.wrapping_sub(top).wrapping_sub(padding[1]).wrapping_sub(padding[3]);
            let x = if index == 0 { ordinary[0] } else {
                right.wrapping_sub(left).wrapping_sub(ordinary[2]).wrapping_sub(size)
            };
            scroll[0] = scroll[0].wrapping_add(x);
            scroll[1] = scroll[1].wrapping_add(padding[1]).wrapping_add(space.wrapping_sub(cross) / 2);
        } else {
            let space = right.wrapping_sub(left).wrapping_sub(padding[0]).wrapping_sub(padding[2]);
            let y = if index == 1 { ordinary[1] } else {
                bottom.wrapping_sub(top).wrapping_sub(ordinary[3]).wrapping_sub(size)
            };
            scroll[0] = scroll[0].wrapping_add(padding[0]).wrapping_add(space.wrapping_sub(cross) / 2);
            scroll[1] = scroll[1].wrapping_add(y);
        }
        self.view.invalidate_rect([
            dirty.left.wrapping_add(scroll[0]), dirty.top.wrapping_add(scroll[1]),
            dirty.right.wrapping_add(scroll[0]), dirty.bottom.wrapping_add(scroll[1]),
        ])?;
        Ok(true)
    }
    pub(super) unsafe fn jump_compound_drawables(&self)->Result<(),CallbackFailure>{
        let Some(drawables)=self.drawables()else{return Ok(());};
        for index in 0..4{let current=drawables.lock().unwrap().showing[index].clone();
            if let Some(current)=current{with(&current,|drawable|drawable.jump_to_current_state())?;}}
        Ok(())
    }
    pub(super) unsafe fn update_compound_drawable_state(&self,source:Option<&crate::native_view::ViewReadLoan<'_>>)->Result<(),CallbackFailure>{
        let Some(drawables)=self.drawables()else{return Ok(());};
        let state=self.view.drawable_state_in_source(source)?;
        for index in 0..4{let current=drawables.lock().unwrap().showing[index].clone();
            if let Some(current)=current{
                if with(&current,|drawable|drawable.is_stateful())?
                    &&with(&current,|drawable|drawable.set_state(state.clone()))?{
                    self.invalidate_drawable(drawable_handle(&current))?;
                }
            }
        }
        Ok(())
    }
}

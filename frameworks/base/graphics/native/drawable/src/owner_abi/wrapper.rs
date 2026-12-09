// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! DrawableWrapper(Drawable)'s actual nullable mState and strong same-child field.
//! This is the original superclass, not APP fields duplicating Wrapper behavior.
use super::*;
use super::super::model::{DrawableKind, WrapperKind, WrapperConstantState};
use native_handler_runtime::CallbackFailure;

impl DrawableBorrow<'_>{
    pub(super) fn is_wrapper(&self)->bool {
        matches!(self.instance().lock().unwrap().constant.kind, DrawableKind::PlainWrapper|DrawableKind::Wrapper{..})
    }
    pub(super) fn wrapper_state(&self)->Option<Arc<std::sync::Mutex<WrapperConstantState>>> {
        match &self.instance().lock().unwrap().constant.kind {
            DrawableKind::Wrapper{state}=>Some(state.clone()),_=>None,
        }
    }
    pub(super) fn wrapper_insets(&self)->super::super::Insets {
        let bounds=self.instance().lock().unwrap().bounds;
        let Some(state)=self.wrapper_state() else{return super::super::Insets::default()};
        let state=state.lock().unwrap();
        let WrapperKind::Inset(inset)=&state.kind else {return super::super::Insets::default()};
        super::super::Insets{left:inset.edges[0].dimension(bounds.width()),
            top:inset.edges[1].dimension(bounds.height()),right:inset.edges[2].dimension(bounds.width()),
            bottom:inset.edges[3].dimension(bounds.height())}
    }
    pub(super) fn wrapper_intrinsic(&self,horizontal:bool)->Result<i32,CallbackFailure>{
        let child=self.plain_child();
        let inset=self.wrapper_state().map_or(false,|state|matches!(state.lock().unwrap().kind,WrapperKind::Inset(_)));
        let value=match child{Some(child)=>if horizontal{child.borrowed().intrinsic_width()?}else{child.borrowed().intrinsic_height()?},
            None=>{if inset{return Err(native_throwable_sdk::null_pointer_failure());}else{return Ok(-1);}}};
        // Inset reads mState only after the child's virtual getter returns.
        if let Some(state)=self.wrapper_state(){let state=state.lock().unwrap();
            if let WrapperKind::Inset(inset)=&state.kind{return Ok(if horizontal{inset.intrinsic(value,0,2)}else{inset.intrinsic(value,1,3)});}}
        Ok(value)
    }
    pub(super) fn wrapper_padding(&self,padding:&mut super::super::Insets)->Result<bool,CallbackFailure>{
        let pad=match self.plain_child(){Some(child)=>child.borrowed().get_padding(padding)?,
            None=>false};
        let insets=self.wrapper_insets();
        padding.left=padding.left.wrapping_add(insets.left);padding.top=padding.top.wrapping_add(insets.top);
        padding.right=padding.right.wrapping_add(insets.right);padding.bottom=padding.bottom.wrapping_add(insets.bottom);
        Ok(pad||(insets.left|insets.top|insets.right|insets.bottom)!=0)
    }
    pub(super) fn wrapper_apply_theme(&self,theme:super::super::DrawableThemeRef<'_>)->Result<(),CallbackFailure>{
        if let Some(child)=self.plain_child(){
            let can={let child=child.object.lock().unwrap();child.can_apply_theme()};
            let can=can.map_err(property_failure)?;
            if can{child.borrowed().apply_theme(theme)?;}
        }
        // Original superclass captures its current mState after theming the child.
        let state=self.wrapper_state().expect("actual original subclass wrapper");
        let density=theme.resources().density_dpi();let density=if density==0{160}else{density};
        state.lock().unwrap().set_density(density);
        let attrs=state.lock().unwrap().base.theme_attrs.clone();
        if let Some(attrs)=attrs{
            let row=super::super::inflate::layer::resolve_row("wrapper",&["drawable"],&attrs,theme).map_err(property_failure)?;
            let current=self.wrapper_state().unwrap();
            let value=super::super::inflate::wrappers::base_theme_row(&current,&row);
            if value.data_type!=0||value.data==1{
                let child=if value.data_type==0{None}else{
                    let source=super::super::inflate::wrappers::drawable_source(&row).map_err(property_failure)?;
                    let uptime=native_handler_runtime::uptime_millis();
                    theme.load_drawable(&source.as_resolved_value(),0,uptime)?.map(|handle|{
                        let child=Arc::new(std::sync::Mutex::new(super::into_instance(handle)));
                        super::progress::bind_children(&child);child
                    })
                };
                self.set_wrapped_drawable(child)?;
            }
        }
        // The original subclass reads its mState anew after super.applyTheme,
        // which may have replaced the child or mutated this receiver.
        let state=self.wrapper_state().expect("actual original subclass wrapper");
        let selected= {let state=state.lock().unwrap();match &state.kind{
            WrapperKind::Inset(inset)=>Some((super::super::inflate::wrappers::INSET,inset.theme_attrs.clone())),
            WrapperKind::Scale(scale)=>Some((super::super::inflate::wrappers::SCALE,scale.theme_attrs.clone())),_=>None,
        }};
        let (names,attrs)=selected.ok_or_else(||property_failure(super::super::DrawableError::Invalid(
            "this wrapper theme subclass is not attached".to_owned())))?;
        if let Some(attrs)=attrs{
            let row=super::super::inflate::layer::resolve_row("wrapper",names,&attrs,theme).map_err(property_failure)?;
            let current=self.wrapper_state().unwrap();
            super::super::inflate::wrappers::update_subclass(&current,&row,&mut|u,v|theme.apply_dimension(u,v)).map_err(property_failure)?;
            if let Some(tag)=super::super::inflate::wrappers::missing_required(&self.wrapper_state().unwrap(),self.plain_child().is_some()){
                super::super::inflate::wrappers::theme_required_failure(tag).map_err(property_failure)?;
            }
        }
        let level=self.wrapper_state().and_then(|state|{let state=state.lock().unwrap();
            match &state.kind{WrapperKind::Scale(scale)=>Some(scale.initial_level),_=>None}});
        if let Some(level)=level{self.set_level(level)?;}Ok(())
    }
    pub(super) fn wrapper_configurations(&self)->Result<u32,CallbackFailure>{
        let own=self.instance().lock().unwrap().base_resource_configurations();
        let state=self.wrapper_state().unwrap();
        let (changes,child_state)={let state=state.lock().unwrap();(state.changing_configurations,state.child.clone())};
        let state_changes=changes|child_state.map_or(0,|state|state.changing_configurations());
        let child=self.plain_child().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let child_changes=if child.borrowed().wrapper_state().is_some(){child.borrowed().wrapper_configurations()?}
            else{let result={let child=child.object.lock().unwrap();child.changing_configurations()};
                result.map_err(property_failure)?};
        Ok(own|state_changes|child_changes)
    }
    pub(super) fn wrapper_constant_state(&self)->Result<Option<super::OriginalConstantState>,CallbackFailure>{
        let state=self.wrapper_state().unwrap();
        if state.lock().unwrap().child.is_none(){return Ok(None);}
        let changes=self.wrapper_configurations()?;
        state.lock().unwrap().changing_configurations=changes;
        Ok(Some(super::OriginalConstantState(self.instance().lock().unwrap().constant.clone())))
    }
    pub(super) fn wrapper_mutate(&self)->Result<(),CallbackFailure>{
        if self.instance().lock().unwrap().mutated{return Ok(());}
        let state=self.wrapper_state().unwrap();
        let copied={let state=state.lock().unwrap();state.copied(state.base.density)};
        let mut constant=(*self.instance().lock().unwrap().constant).clone();
        constant.kind=DrawableKind::Wrapper{state:Arc::new(std::sync::Mutex::new(copied))};
        let retired=std::mem::replace(&mut self.instance().lock().unwrap().constant,Arc::new(constant));drop(retired);
        if let Some(child)=self.plain_child(){child.borrowed().mutate()?;}
        let state=self.wrapper_state().unwrap();
        let constant=match self.plain_child(){Some(child)=>child.borrowed().original_constant_state()?.map(|state|state.0),None=>None};
        let retired=std::mem::replace(&mut state.lock().unwrap().child,constant);drop(retired);
        self.instance().lock().unwrap().mutated=true;Ok(())
    }
    pub(super) fn is_plain_wrapper(&self)->bool{
        matches!(self.instance().lock().unwrap().constant.kind,DrawableKind::PlainWrapper)
    }
    pub(super) fn plain_child(&self)->Option<DrawableChild>{
        self.instance().lock().unwrap().wrapped.clone()
            .map(|object|DrawableChild{object,thread:std::marker::PhantomData})
    }
    /// Original Wrapper.getDrawable, retaining exactly its same nullable child.
    pub(crate) fn wrapped_drawable(&self)->Result<Option<DrawableChild>,CallbackFailure>{
        self.require_plain_wrapper()?;Ok(self.plain_child())
    }
    fn require_plain_wrapper(&self)->Result<(),CallbackFailure>{
        if self.is_plain_wrapper(){Ok(())}else{Err(property_failure(super::super::DrawableError::Invalid(
            "DrawableWrapper constructor receiver is not the original nullable-state wrapper".to_owned())))}
    }
    /// Original setDrawable. Each inherited getter is evaluated at its original
    /// point after the preceding child virtual call; no parent/child storage lock
    /// is held over those calls, callbacks, or the retirement of the old child.
    pub(crate) fn set_wrapped_drawable(&self,child:Option<Arc<Instance>>)->Result<(),CallbackFailure>{
        if !self.is_wrapper(){return self.require_plain_wrapper();}
        let old=self.instance().lock().unwrap().wrapped.clone();
        if let Some(old)=old.as_ref(){old.lock().unwrap().clear_parent_callback();}
        let retired=std::mem::replace(&mut self.instance().lock().unwrap().wrapped,child.clone());
        drop(retired);drop(old);
        if let Some(child)=child{
            let parent=self.retained_object();
            child.lock().unwrap().set_parent_callback(&parent);
            let child=DrawableChild{object:child,thread:std::marker::PhantomData};
            let visible=self.instance().lock().unwrap().visible;
            child.borrowed().set_visible(visible,true)?;
            let state=self.state();child.borrowed().set_state(state)?;
            let level=self.instance().lock().unwrap().level;child.borrowed().set_level(level)?;
            child.borrowed().set_bounds(self.bounds()?)?;
            let direction=self.get_layout_direction()?;child.borrowed().set_layout_direction(direction)?;
            if let Some(state)=self.wrapper_state(){
                let constant=child.borrowed().original_constant_state()?.map(|state|state.0);
                let retired=std::mem::replace(&mut state.lock().unwrap().child,constant);drop(retired);
            }
            // Null mState of the public superclass constructor skips this call.
            // A null child also leaves the prior mDrawableState unchanged.
        }
        self.invalidate_self()
    }
    /// Original explicit super.draw invoked by FixedScaleDrawable on MODEL.
    /// # Safety
    /// Same original graphics caller retains wrapper/child/Canvas and code.
    pub(crate) unsafe fn draw_wrapper_super(&self,canvas:&crate::native_render_node::canvas::DrawingCanvas<'_>)
        ->Result<(),CallbackFailure>{
        self.require_plain_wrapper()?;
        if let Some(child)=self.plain_child(){child.borrowed().draw(canvas)?;}
        Ok(())
    }
    pub(crate) fn alpha_virtual(&self)->Result<i32,CallbackFailure>{
        if self.is_scrollbar(){return self.scrollbar_alpha();}
        let local=self.instance().lock().unwrap().container_local.clone();
        if let Some(local)=local{return Ok(local.lock().unwrap().alpha);}
        if self.is_adaptive(){
            let local=self.instance().lock().unwrap().adaptive_local.as_ref().unwrap().clone();
            return Ok(local.paint().alpha());
        }
        if let Some(class)=self.application_class(){
            if class.operations().get_alpha.is_some()||self.is_declared_base(){
                return class.alpha(self.handle.cast());
            }
        }
        if self.is_wrapper(){return self.plain_child().map_or(Ok(255),|child|child.borrowed().alpha_virtual());}
        Ok(self.instance().lock().unwrap().alpha() as i32)
    }
    pub(crate) fn set_filter_bitmap_virtual(&self,value:bool)->Result<(),CallbackFailure>{
        if let Some(class)=self.application_class(){
            if class.operations().set_filter_bitmap.is_some(){return class.set_filter_bitmap(self.handle.cast(),value);}
        }
        // DrawableWrapper inherits Drawable's empty setFilterBitmap; it does
        // not forward to the child. Image overrides remain in their own owner.
        if self.is_scrollbar()||self.is_wrapper()||self.is_adaptive()||self.application_class().is_some(){return Ok(());}
        Err(property_failure(super::super::DrawableError::Invalid(
            "this non-declared Drawable setFilterBitmap API is not yet paired".to_owned())))
    }
    pub(crate) fn set_filter_virtual(&self,filter:Option<&native_application_abi::SharedReference>)
        ->Result<(),CallbackFailure>{
        if self.is_scrollbar(){return self.scrollbar_set_filter(filter);}
        let kind=self.instance().lock().unwrap().constant.kind.clone();
        #[cfg(native_framework_libcore)]
        if matches!(kind, DrawableKind::ActionBarBackground(_)) { return Ok(()); }
        if let DrawableKind::LiveContainer(state)=&kind{
            state.lock().unwrap().style.has_filter=true;
            let different=state.lock().unwrap().style.filter.as_ref().map(|v|v.as_ptr())!=filter.map(|v|v.as_ptr());
            if different{
                let retired=std::mem::replace(&mut state.lock().unwrap().style.filter,filter.cloned());drop(retired);
                if let Some(child)=self.container_current()?{DrawableChild{object:child,thread:std::marker::PhantomData}.borrowed().set_filter_virtual(filter)?;}
            }return Ok(());
        }
        if let DrawableKind::Layer(state)|DrawableKind::Ripple(state)=kind{
            let count=state.lock().unwrap().children.len();
            for index in 0..count{let child=state.lock().unwrap().children[index].drawable.clone();
                if let Some(child)=child{DrawableChild{object:child,thread:std::marker::PhantomData}.borrowed().set_filter_virtual(filter)?;}}
            return Ok(());
        }
        if self.is_adaptive(){for index in 0..3{if let Some(child)=self.adaptive_child(index){
            child.borrowed().set_filter_virtual(filter)?;
        }}return Ok(());}
        if let Some(class)=self.application_class(){
            if class.operations().set_color_filter.is_some(){return class.set_filter(self.handle.cast(),filter.map(|value|value.as_reference()));}
        }
        if self.is_wrapper(){
            if let Some(child)=self.plain_child(){child.borrowed().set_filter_virtual(filter)?;}
            return Ok(());
        }
        // The actual FixedScale constructor owns its original ColorDrawable.
        // The Color setter only changes its same final Paint, without invalidate.
        let paint=self.instance().lock().unwrap().color_paint();
        let mut paint=paint.ok_or_else(||property_failure(super::super::DrawableError::Invalid(
            "this Drawable ColorFilter receiver is not yet paired".to_owned())))?;
        let filter=filter.map(|filter|unsafe{crate::native_graphics_color_filter::sdk::acquire(filter.as_reference())}
            .ok_or_else(||property_failure(super::super::DrawableError::Invalid(
                "ColorFilter argument is not its original allocating API object".to_owned())))).transpose()?;
        paint.set_color_filter(filter);
        Ok(())
    }
    pub(crate) fn filter_virtual(&self)->Result<Option<native_application_abi::Reference>,CallbackFailure>{
        if self.is_scrollbar(){return self.scrollbar_filter();}
        if matches!(self.instance().lock().unwrap().constant.kind,DrawableKind::LiveContainer(_)|DrawableKind::Layer(_)|DrawableKind::Ripple(_)){
            // These original classes inherit Drawable.getColorFilter's null.
            return Ok(None);
        }
        if self.is_adaptive(){return Ok(None);}
        if let Some(class)=self.application_class(){
            if class.operations().get_color_filter.is_some()||self.is_declared_base(){return class.filter(self.handle.cast());}
        }
        if self.is_wrapper(){return self.plain_child().map_or(Ok(None),|child|child.borrowed().filter_virtual());}
        let paint=self.instance().lock().unwrap().color_paint();
        if let Some(paint)=paint{return Ok(paint.color_filter()
            .as_ref().map(crate::native_graphics_color_filter::sdk::reference));}
        Err(property_failure(super::super::DrawableError::Invalid(
            "this Drawable getColorFilter receiver is not yet paired".to_owned())))
    }
    pub(crate) fn declared_constant_state(&self)->Result<Option<super::super::class_abi::ConstantState>,CallbackFailure>{
        if let Some(class)=self.application_class(){
            if class.operations().get_constant_state.is_some()||!self.is_plain_wrapper(){
                return class.constant_state(self.handle.cast());
            }
        }
        if self.is_plain_wrapper(){return Ok(None);}
        Err(property_failure(super::super::DrawableError::Invalid(
            "this non-declared ConstantState SDK receiver is not yet paired".to_owned())))
    }
}

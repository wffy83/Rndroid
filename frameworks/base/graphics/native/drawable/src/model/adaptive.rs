// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! AdaptiveIconDrawable's original instance mask fields and shared sMask.
//! Drawable state remains Framework-owned; this is not an APP mask cache.
use native_utf16::EncodeUtf16 as _;
use crate::native_graphics_path::Path;
use crate::native_graphics_matrix_client::Matrix;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,Mutex};
use super::{DrawableInstance,DrawableKind,DrawableCallback,
    DrawableCallbackReference,DrawableError,DrawableResourceAuthority};

pub(crate) const VIEWPORT_SCALE:f32=1.0/(1.0+2.0*0.25);

#[derive(Clone,Debug)]
pub(crate) struct Child{
    pub(crate) drawable:Option<Arc<Mutex<DrawableInstance>>>,
    pub(crate) theme_attrs:Option<Arc<[u32]>>,
    pub(crate) density:i32,
}
#[derive(Clone,Debug)]
pub(crate) struct LayerState{
    pub(crate) children:[Child;3],
    pub(crate) density:i32,
    pub(crate) source_density_override:i32,
    pub(crate) source_drawable_id:u32,
    pub(crate) configurations:u32,
    pub(crate) children_configurations:u32,
    pub(crate) theme_attrs:Option<Arc<[u32]>>,
    pub(crate) _opacity_override:i32,
    pub(crate) _auto_mirrored:bool,
    pub(crate) checked_opacity:bool,
    pub(crate) _opacity:i32,
    pub(crate) checked_stateful:bool,
    pub(crate) stateful:bool,
}
impl LayerState{
    pub(crate) fn new()->Self{
        Self{children:std::array::from_fn(|_|Child{drawable:None,theme_attrs:None,density:160}),
            density:160,source_density_override:0,source_drawable_id:0,
            configurations:0,children_configurations:0,theme_attrs:None,_opacity_override:0,
            _auto_mirrored:false,checked_opacity:false,_opacity:0,checked_stateful:false,stateful:false}
    }
    pub(crate) fn invalidate_cache(&mut self){self.checked_opacity=false;self.checked_stateful=false;}
    pub(crate) fn can_apply_theme(&self)->Result<bool,DrawableError>{
        if self.theme_attrs.is_some(){return Ok(true);}
        for child in &self.children{
            if child.theme_attrs.is_some(){return Ok(true);}
            if let Some(child)=&child.drawable{
                if child.lock().unwrap().can_apply_theme()?{return Ok(true);}
            }
        }
        Ok(false)
    }
}

#[derive(Default)]
struct Mutable{
    bitmap:Option<Arc<crate::native_bitmap::Bitmap>>,
    shader:Option<Arc<crate::native_graphics_shader::Shader>>,
    suspend_invalidation:bool,
    child_requested_invalidation:bool,
}
/// Original per-instance fields, not a rendered snapshot of the Adaptive icon.
/// Partial ctor fields remain absent until their original assignment; no API
/// result is published before construction has completed.
pub(crate) struct Local{
    paint:crate::native_graphics_paint::Paint,
    mask:Mutex<Option<MaskFields>>,
    canvas:Mutex<Option<Arc<crate::native_canvas::Canvas>>>,
    transparent_region:Mutex<Option<crate::native_graphics_region_client::Region>>,
    fields:Mutex<Mutable>,
}
impl Local{
    fn new(paint:crate::native_graphics_paint::Paint)->Arc<Self>{
        Arc::new(Self{paint,mask:Mutex::new(None),canvas:Mutex::new(None),
            transparent_region:Mutex::new(None),fields:Mutex::new(Mutable::default())})
    }
    fn finish(&self)->Result<(),CallbackFailure>{
        *self.mask.lock().unwrap()=Some(MaskFields::new()?);
        *self.canvas.lock().unwrap()=Some(crate::native_canvas::Canvas::new()?);
        *self.transparent_region.lock().unwrap()=Some(crate::native_graphics_region_client::Region::new());
        Ok(())
    }
    pub(crate) fn paint(&self)->crate::native_graphics_paint::Paint{self.paint.clone()}
    pub(crate) fn invalidate(&self){
        let retired=self.fields.lock().unwrap().shader.take();drop(retired);
    }
    pub(crate) fn child_invalidate(&self)->bool{
        let mut fields=self.fields.lock().unwrap();
        if fields.suspend_invalidation{fields.child_requested_invalidation=true;false}
        else{drop(fields);self.invalidate();true}
    }
    pub(crate) fn suspend(&self){self.fields.lock().unwrap().suspend_invalidation=true;}
    pub(crate) fn resume(&self)->bool{
        let mut fields=self.fields.lock().unwrap();fields.suspend_invalidation=false;
        std::mem::replace(&mut fields.child_requested_invalidation,false)
    }
    pub(crate) fn mask(&self)->Arc<Mutex<Path>>{
        self.mask.lock().unwrap().as_ref().expect("completed Adaptive constructor").mask.clone()
    }
    pub(crate) fn update_mask_bounds(&self,bounds:super::super::Rect)->Result<(),CallbackFailure>{
        self.mask.lock().unwrap().as_mut().expect("completed Adaptive constructor").update(bounds);
        let bitmap=self.fields.lock().unwrap().bitmap.clone();
        let replace=match bitmap{
            None=>true,Some(bitmap)=>bitmap.get_width()?!=bounds.width()||bitmap.get_height()?!=bounds.height(),
        };
        if replace{
            let bitmap=crate::native_bitmap::Bitmap::create(bounds.width(),bounds.height(),Some(5))?;
            let retired=self.fields.lock().unwrap().bitmap.replace(bitmap);drop(retired);
        }
        self.paint().set_shader(None);
        self.transparent_region.lock().unwrap().as_mut().expect("completed Adaptive constructor").set_empty();
        self.invalidate();Ok(())
    }
    pub(crate) unsafe fn draw(&self,state:&Arc<Mutex<LayerState>>,bounds:super::super::Rect,
        output:&crate::native_render_node::canvas::DrawingCanvas<'_>)->Result<(),CallbackFailure>{
        let bitmap=self.fields.lock().unwrap().bitmap.clone();
        let Some(bitmap)=bitmap else{return Ok(());};
        let mut paint = self.paint();
        if self.fields.lock().unwrap().shader.is_none(){
            let canvas=self.canvas.lock().unwrap().as_ref().expect("completed Adaptive constructor").clone();
            canvas.set_bitmap(Some(bitmap.clone()))?;
            let drawing=crate::native_render_node::canvas::DrawingCanvas::Raster(&canvas);
            drawing.draw_color(0xff00_0000)?;
            for index in 0..2{
                let child=state.lock().unwrap().children[index].drawable.clone();
                if let Some(child)=child{
                    super::super::owner_abi::borrow_instance(Arc::as_ptr(&child).cast()).draw(&drawing)?;
                }
            }
            let (_,shader)=crate::native_graphics_shader::BitmapShader::new(Some(bitmap),0,0)?;
            let retired=self.fields.lock().unwrap().shader.replace(shader.clone());drop(retired);
            paint.set_shader(Some(shader));
        }
        let mask=self.mask.lock().unwrap().as_ref().expect("completed Adaptive constructor").scale_only.clone();
        output.translate(bounds.left as f32,bounds.top as f32);
        {
            let mut path = mask.lock().unwrap();
            output.draw_path_with_native_path(path.as_native_handle(), paint.as_borrowed_native_handle())?;
        }
        // Original restore is normal-only, not a finally on a failed draw.
        output.translate(bounds.left.wrapping_neg()as f32,bounds.top.wrapping_neg()as f32);
        Ok(())
    }
}

/// Before an instance is handed to its resident allocation, this stable
/// original callback field has no outward mCallback. Allocation binds the
/// existing same-parent weak callback before publishing any API handle.
pub(crate) struct ChildCallback{base:Arc<DrawableCallbackReference>,local:Arc<Local>}
impl DrawableCallback for ChildCallback{
    fn invalidate(&self){if self.local.child_invalidate(){self.base.invalidate();}}
    fn schedule(&self,when:u64){self.base.schedule(when);}
    fn unschedule(&self){self.base.unschedule();}
    unsafe fn schedule_runnable(&self,who:*const std::ffi::c_void,task:Arc<super::super::ContainerAnimationRunnable>,when:Option<i64>)
        ->Result<(),CallbackFailure>{self.base.schedule_runnable(who,task,when)}

}

pub(crate) fn copy_state(original:&LayerState,callback:&Arc<ChildCallback>,
    parent:Option<&Arc<Mutex<DrawableInstance>>>,
    authority:Option<&Arc<DrawableResourceAuthority>>,resource_density:Option<i32>,uptime:u64)
    ->Result<LayerState,CallbackFailure>{
    let mut state=original.clone();
    state.density=resource_density.map_or(original.density,|density|if density==0{160}else{density});
    // Original LayerState initializes all three slots before each copy publishes
    // its completed ChildDrawable. Never hold state/instance storage over a
    // child getConstantState/newDrawable/bounds/level call or a retired root.
    state.children=std::array::from_fn(|_|Child{drawable:None,theme_attrs:None,density:0});
    for (index,child) in original.children.iter().enumerate(){
        let copied=if let Some(drawable)=&child.drawable{
            let original=unsafe{super::super::owner_abi::borrow_instance(Arc::as_ptr(drawable).cast())};
            let factory=original.original_constant_state()?;
            let copied=if let Some(factory)=factory{
                let instance=match authority{
                    Some(authority)=>DrawableInstance::from_constant_state(factory.0.clone(),authority.clone(),uptime),
                    None=>DrawableInstance::from_constant_state_without_resources(factory.0.clone()),
                }.map_err(super::super::owner_abi::property_failure)?;
                let instance=super::share_instance(instance);
                super::super::owner_abi::progress::bind_children(&instance);instance
            }else{drawable.clone()};
            if let Some(parent)=parent{
                // mutate already has the original allocated owner. Its child
                // bounds/level calls can synchronously invalidate that owner:
                // use the same failable parent callback before those calls,
                // not the unpublished constructor's legacy void callback.
                copied.lock().unwrap().set_parent_callback(parent);
            }else{
                let erased:Arc<dyn DrawableCallback>=callback.clone();
                copied.lock().unwrap().set_callback(Some(erased));
            }
            let result=unsafe{super::super::owner_abi::borrow_instance(Arc::as_ptr(&copied).cast())};
            result.set_bounds(original.bounds()?)?;
            let level=drawable.lock().unwrap().level;result.set_level(level)?;
            Some(copied)
        }else{None};
        state.children[index]=Child{drawable:copied,theme_attrs:child.theme_attrs.clone(),
            density:resource_density.map_or(child.density,|density|if density==0{160}else{density})};
    }
    Ok(state)
}
impl DrawableInstance{
    pub(crate) fn adaptive_state(&self)->Arc<Mutex<LayerState>>{
        match &self.constant.kind{DrawableKind::LiveAdaptive(state)=>state.clone(),_=>unreachable!()}
    }
    pub(crate) fn adaptive_initialize(&mut self,paint:crate::native_graphics_paint::Paint,
        density:Option<i32>,uptime:u64)->Result<(),DrawableError>{
        let local=Local::new(paint);
        let callback=Arc::new(ChildCallback{base:self.callback.clone(),local:local.clone()});
        let original=self.adaptive_state().lock().unwrap().clone();
        let state=copy_state(&original,&callback,None,self.authority.as_ref(),density,uptime)
            .map_err(DrawableError::Original)?;
        let mut constant=(*self.constant).clone();
        constant.kind=DrawableKind::LiveAdaptive(Arc::new(Mutex::new(state)));
        self.constant=Arc::new(constant);
        self.adaptive_callback=Some(callback);self.adaptive_local=Some(local.clone());
        local.finish().map_err(DrawableError::Original)
    }
    pub(crate) fn new_adaptive()->Result<Self,DrawableError>{
        let constant=Arc::new(super::super::inflate::simple_constant(DrawableKind::LiveAdaptive(
            Arc::new(Mutex::new(LayerState::new()))),-1,-1));
        Self::construct_with_optional_authority(constant,None,0,None)
    }
    pub(crate) fn adaptive_attach_inflated(&self,index:usize,child:Option<Arc<Mutex<DrawableInstance>>>,
        theme_attrs:Option<Arc<[u32]>>)->Result<(),DrawableError>{
        let state=self.adaptive_state();
        if let Some(child)=&child{
            let callback:Arc<dyn DrawableCallback>=self.adaptive_callback.as_ref().unwrap().clone();
            child.lock().unwrap().set_callback(Some(callback));
            let configurations=child.lock().unwrap().changing_configurations()?;
            state.lock().unwrap().children_configurations|=configurations;
        }
        let retired={let mut state=state.lock().unwrap();let density=state.density;
            let retired=std::mem::replace(&mut state.children[index],Child{drawable:child,theme_attrs,density});
            state.invalidate_cache();retired};
        drop(retired);Ok(())
    }
}

static MASK:Mutex<Option<Arc<Mutex<Path>>>>=Mutex::new(None);
fn path_failure(message:String)->CallbackFailure{
    // A Native allocation guard is not relabeled as an Android IO/parse error.
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,message))
}
fn current_mask()->Arc<Mutex<Path>>{
    MASK.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
        .expect("Adaptive constructor published its original sMask").clone()
}
fn constructor_mask()->Result<(),CallbackFailure>{
    let resources=if crate::native_activity_thread_package_manager::current_activity_thread().is_none(){
        native_system_resources_client::Resources::system()
    }else{
        // AT!=null is NOT an absent-Application system Resources fallback.
        let application=crate::native_activity_thread_package_manager::current_application_lease()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let object=application.application_object();
        let application=crate::native_application_activity_facet::activity_application_from_owner(object.owner())?;
        application.application_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
    };
    let data=resources.string(crate::native_graphics_drawable_r::CONFIG_ICON_MASK)
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
    let path=crate::native_path_parser::create_path_from_path_data(Some(&data.to_utf16_vec()))
        .map_err(crate::native_path_parser::PathParserError::into_failure)?;
    // This is the original assignment at EVERY constructor. Parsing happens
    // before publication; no static-field lock spans Resources/parser/destructors.
    let retired=MASK.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .replace(Arc::new(Mutex::new(path)));
    drop(retired);Ok(())
}

pub(crate) struct MaskFields{
    pub(crate) mask:Arc<Mutex<Path>>,
    pub(crate) scale_only:Arc<Mutex<Path>>,
    matrix:Matrix,
}
impl MaskFields{
    pub(crate) fn new()->Result<Self,CallbackFailure>{
        constructor_mask()?;
        // Java reads the actual shared sMask again for new Path(sMask), rather
        // than freezing a private constructor template across concurrent ctors.
        let source=current_mask();
        let mask=Arc::new(Mutex::new(Path::copy_of(&source.lock().unwrap()).map_err(path_failure)?));
        let scale_only=Arc::new(Mutex::new(Path::copy_of(&mask.lock().unwrap()).map_err(path_failure)?));
        Ok(Self{mask,scale_only,matrix:Matrix::new()})
    }
    pub(crate) fn update(&mut self,bounds:super::super::Rect){
        self.matrix.set_scale(bounds.width()as f32/100.,bounds.height()as f32/100.);
        // Both original sMask.transform calls perform a fresh static field
        // read. Their two outputs are the same retained instance Path fields.
        let source=current_mask();
        let mut output=self.scale_only.lock().unwrap();
        unsafe{source.lock().unwrap().transform_native(self.matrix.native_handle_for_render_node(),
            output.as_native_handle());}
        drop(output);
        self.matrix.post_translate(bounds.left as f32,bounds.top as f32);
        let source=current_mask();
        let mut output=self.mask.lock().unwrap();
        unsafe{source.lock().unwrap().transform_native(self.matrix.native_handle_for_render_node(),
            output.as_native_handle());}
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/EdgeEffect.java
// Copyright (C) 2010 The Android Open Source Project

//! Original EdgeEffect API fragment, folded with its owner into Framework.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_edge_effect::EdgeEffect;
use std::{ffi::c_void,sync::Arc};
// API: C:android.widget.EdgeEffect#<init>(android.content.Context)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<EdgeEffect>());}
// API: C:android.widget.EdgeEffect#<init>(android.content.Context)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<EdgeEffect>()));}
fn failure(result:Result<(),CallbackFailure>)->*mut c_void{
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
unsafe fn receiver<'a>(reference:*const Reference)->Result<&'a EdgeEffect,CallbackFailure>{
    let reference=reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !reference.has_class(REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(InvalidEdgeEffect));}
    Ok(&*reference.as_ptr().cast::<EdgeEffect>())
}
/// Same original constructor Context and Theme, retained through failure return.
/// # Safety
/// Paired live Context and one writable API output.
// API: C:android.widget.EdgeEffect#<init>(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_new(context:*const crate::native_view::object_abi::ConstructorContext,
    output:*mut Reference)->*mut c_void{construct(context,std::ptr::null(),output)}
unsafe fn construct(context:*const crate::native_view::object_abi::ConstructorContext,
    attributes:*const native_system_resources_client::XmlParserSdkView,output:*mut Reference)->*mut c_void{
    failure((||{
        let effect=EdgeEffect::new_with_styled_attributes(||{
            let context=context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let arguments=crate::native_view::constructor_context::arguments(context)?;
            let theme=arguments.context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut parser=crate::native_view::constructor_attributes(attributes)?;
            match parser.as_mut(){
                Some(parser)=>theme.obtain_styled_attributes_xml_classified(parser,
                    &native_system_resources_client::styleables::EDGEEFFECT,0,0),
                None=>theme.obtain_styled_attributes_null_classified(
                    &native_system_resources_client::styleables::EDGEEFFECT,0,0),
            }
        })?;
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(effect)).cast(),retain,release, REFERENCE_CLASS.identity()) });Ok(())
    })())
}
/// Original same incoming XML AttributeSet, with nullable attributes preserved.
/// # Safety
/// Live actual constructor Context/parser and writable original result.
// API: C:android.widget.EdgeEffect#<init>(android.content.Context,android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_new_with_attributes(
    context:*const crate::native_view::object_abi::ConstructorContext,
    attributes:*const native_system_resources_client::XmlParserSdkView,output:*mut Reference)->*mut c_void{
    construct(context,attributes,output)
}
/// Same original state predicate, not a synthesized ready bit.
/// # Safety
/// Original retained object and writable bool.
// API: M:android.widget.EdgeEffect#isFinished()
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_is_finished(value:*const Reference,output:*mut bool)->*mut c_void{
    failure(receiver(value).map(|effect|output.write(effect.is_finished())))
}
/// Original three field writes.
/// # Safety
/// Original retained object and its serialized caller.
// API: M:android.widget.EdgeEffect#finish()
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_finish(value:*const Reference)->*mut c_void{
    failure(receiver(value).map(EdgeEffect::finish))
}
/// Same original distance field.
/// # Safety
/// Original retained object and writable float.
// API: M:android.widget.EdgeEffect#getDistance()
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_distance(value:*const Reference,output:*mut f32)->*mut c_void{
    failure(receiver(value).map(|effect|output.write(effect.distance())))
}
/// Original setSize geometry, without starting an effect.
/// # Safety
/// Original retained object and its serialized caller.
// API: M:android.widget.EdgeEffect#setSize(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_set_size(value:*const Reference,width:i32,height:i32)->*mut c_void{
    failure(receiver(value).map(|effect|effect.set_size(width,height)))
}
#[derive(Debug)]struct InvalidEdgeEffect;
impl std::fmt::Display for InvalidEdgeEffect{fn fmt(&self,output:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    output.write_str("EdgeEffect receiver is not its original API allocation")}}
impl std::error::Error for InvalidEdgeEffect{}

/// # Safety
/// Same live original effect and serialized caller.
// API: M:android.widget.EdgeEffect#onPull(float,float)
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_pull(value:*const Reference,delta:f32,displacement:f32)->*mut c_void{
    failure(receiver(value).map(|effect|effect.on_pull(delta,displacement)))
}
/// # Safety
/// Same live effect and writable consumed-distance output.
// API: M:android.widget.EdgeEffect#onPullDistance(float,float)
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_pull_distance(value:*const Reference,delta:f32,displacement:f32,out:*mut f32)->*mut c_void{
    failure(receiver(value).map(|effect|out.write(effect.on_pull_distance(delta,displacement))))
}
/// # Safety
/// Same live effect and serialized caller.
// API: M:android.widget.EdgeEffect#onRelease()
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_release_pull(value:*const Reference)->*mut c_void{failure(receiver(value).map(EdgeEffect::on_release))}
/// # Safety
/// Same live effect and serialized caller.
// API: M:android.widget.EdgeEffect#onAbsorb(int)
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_absorb(value:*const Reference,velocity:i32)->*mut c_void{failure(receiver(value).map(|effect|effect.on_absorb(velocity)))}
/// # Safety
/// Same live effect and serialized caller.
// API: M:android.widget.EdgeEffect#setColor(int)
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_set_color(value:*const Reference,color:u32)->*mut c_void{failure(receiver(value).map(|effect|effect.set_color(color)))}
/// # Safety
/// Same live effect and writable output.
// API: M:android.widget.EdgeEffect#getColor()
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_get_color(value:*const Reference,out:*mut u32)->*mut c_void{failure(receiver(value).map(|effect|out.write(effect.color())))}
/// # Safety
/// Same live effect; present mode is an original BlendMode native value.
// API: M:android.widget.EdgeEffect#setBlendMode(android.graphics.BlendMode)
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_set_blend(value:*const Reference,present:bool,mode:i32)->*mut c_void{
    failure((||{let effect=receiver(value)?;
        let mode=if present{Some(crate::native_graphics_paint::BlendMode::from_value(mode).ok_or_else(||
            native_throwable_sdk::illegal_argument_message(Some(&"unknown BlendMode".to_utf16_vec())))?)}else{None};
        effect.set_blend_mode(mode);Ok(())})())
}
/// # Safety
/// Same live effect and writable nullable enum output.
// API: M:android.widget.EdgeEffect#getBlendMode()
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_get_blend(value:*const Reference,present:*mut bool,out:*mut i32)->*mut c_void{
    failure(receiver(value).map(|effect|{let mode=effect.blend_mode();present.write(mode.is_some());if let Some(mode)=mode{out.write(mode.value());}}))
}
/// # Safety
/// Same live effect and writable output.
// API: M:android.widget.EdgeEffect#getMaxHeight()
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_max_height(value:*const Reference,out:*mut i32)->*mut c_void{failure(receiver(value).map(|effect|out.write(effect.max_height())))}
/// # Safety
/// Actual retained effect and nullable original Canvas capability, on the serialized drawing owner.
// API: M:android.widget.EdgeEffect#draw(android.graphics.Canvas)
#[no_mangle]
pub unsafe extern "C" fn native_edge_effect_sdk_draw(value:*const Reference,canvas:*const Reference,out:*mut bool)->*mut c_void{
    failure((||{let effect=receiver(value)?;
        let lease=canvas.as_ref().map(|value|crate::native_render_node::canvas::DrawingCanvasLease::from_sdk_reference(value)).transpose()?;
        let borrowed=lease.as_ref().map(|value|value.borrowed());out.write(effect.draw(borrowed.as_ref())?);Ok(())})())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

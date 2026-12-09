// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/FrameLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! FrameLayout's actual constructor/protected superclass SDK, folded into Frame.
//! The receiver is the original complete View, not a second FrameLayout handle.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_view::ViewReference;
use std::ffi::c_void;

/// Original public gravity field on the canonical FrameLayout.LayoutParams.
/// # Safety
/// Same serialized parameter owner and live canonical reference/output slot.
// API: F:android.widget.FrameLayout.LayoutParams#gravity
#[no_mangle]
pub unsafe extern "C" fn native_frame_layout_sdk_layout_params_gravity(
    value:*const Reference,output:*mut i32)->*mut c_void{
    let result=(||{let params=crate::native_view::layout_params_sdk::receiver(&*value)?;
        let gravity=params.frame_gravity().ok_or_else(||native_throwable_sdk::class_cast_message(Some(
            &format!("{} cannot be cast to android.widget.FrameLayout$LayoutParams",params.class_name())
                .to_utf16_vec())))?;
        output.write(gravity);Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Writes only the same public field; setLayoutParams is a separate real call.
/// # Safety
/// Same serialized canonical FrameLayout.LayoutParams and declaring payload.
// API: F:android.widget.FrameLayout.LayoutParams#gravity
#[no_mangle]
pub unsafe extern "C" fn native_frame_layout_sdk_layout_params_set_gravity(
    value:*const Reference,gravity:i32)->*mut c_void{
    let result=(||{let params=crate::native_view::layout_params_sdk::receiver(&*value)?;
        if !params.is_frame_layout(){return Err(native_throwable_sdk::class_cast_message(Some(
            &format!("{} cannot be cast to android.widget.FrameLayout$LayoutParams",params.class_name())
                .to_utf16_vec())));}
        params.set_frame_gravity(gravity)})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Direct same-object topMargin after the original FrameLayout.LayoutParams cast.
/// # Safety
/// Same actual parameter and independently rooted constructor through RETURN.
// API: F:android.view.ViewGroup.MarginLayoutParams#topMargin
#[no_mangle]
pub unsafe extern "C" fn native_frame_layout_sdk_layout_params_top_margin(value:*const Reference,
    top:i32)->*mut c_void{
    let result=(||{
        let params=crate::native_view::layout_params_sdk::receiver(&*value)?;
        if !params.is_frame_layout(){return Err(native_throwable_sdk::class_cast_message(Some(
            &format!("{} cannot be cast to android.widget.FrameLayout$LayoutParams",params.class_name())
                .to_utf16_vec())));}
        params.margin_fields().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_top_margin_field(top);
        Ok::<_,CallbackFailure>(())
    })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

unsafe fn construct(context: *const crate::native_view::object_abi::ConstructorContext,
    attributes: *const native_system_resources_client::XmlParserSdkView,
    class_name: (*const u16, usize),
    methods: *const crate::native_view::class_abi::ClassOperations,
    styled: bool, output: *mut crate::native_view::object_abi::Object) -> *mut c_void {
    let result = (|| {
        let arguments = crate::native_view::constructor_context::arguments(&*context)?;
        let constructed=(||{
        let class = crate::native_view::constructor_class(methods, &*arguments.context)?;
        let mut parser = crate::native_view::constructor_attributes(attributes)?;
        let (class_name, class_name_length) = class_name;
        let name = std::slice::from_raw_parts(class_name, class_name_length);
        let resources = crate::native_view::ConstructorResources::framework();
        let frame = if styled {
            let source = parser.as_ref().map_or(0, |parser| parser.source_resource_id());
            crate::native_frame_layout::FrameLayout::new_styled_with_class(arguments.context, name,
                &resources, parser.as_mut(), source, class)?
        } else {
            crate::native_frame_layout::FrameLayout::new_context_with_class(arguments.context, name, &resources, class)?
        };
        Ok::<_, CallbackFailure>(crate::native_view::object_owner::result(frame.view().reference()?))
        })()?;
        Ok::<_,CallbackFailure>(constructed)
    })();
    match result {
        Ok(view) => { output.write(view); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

/// FrameLayout(Context, AttributeSet), including the original null AttributeSet.
/// # Safety
/// Context/parser/class/code/output obey the actual same-image API constructor contract.
// API: C:android.widget.FrameLayout#<init>(android.content.Context,android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_frame_layout_sdk_new(
    context: *const crate::native_view::object_abi::ConstructorContext,
    attributes: *const native_system_resources_client::XmlParserSdkView,
    class_name: *const u16, class_name_length: usize,
    methods: *const crate::native_view::class_abi::ClassOperations,
    output: *mut crate::native_view::object_abi::Object) -> *mut c_void {
    construct(context, attributes, (class_name, class_name_length), methods,  true, output)
}

/// The distinct FrameLayout(Context) overload has no two-argument style suffix.
/// # Safety
/// Same original allocating Context/image and writable uninitialized output.
// API: C:android.widget.FrameLayout#<init>(android.content.Context)
#[no_mangle]
pub unsafe extern "C" fn native_frame_layout_sdk_new_context(
    context: *const crate::native_view::object_abi::ConstructorContext,
    class_name: *const u16, class_name_length: usize,
    methods: *const crate::native_view::class_abi::ClassOperations,
    output: *mut crate::native_view::object_abi::Object) -> *mut c_void {
    construct(context, std::ptr::null(), (class_name, class_name_length), methods,  false, output)
}

unsafe fn receiver(reference: *const Reference) -> Result<ViewReference, CallbackFailure> {
    reference.as_ref().map(|reference| ViewReference::acquire_from_reference(reference)).transpose()?.flatten()
        .ok_or_else(|| CallbackFailure::new(InvalidFrameReceiver))
}
unsafe fn with<T>(reference: *const Reference,
    body: impl FnOnce(&ViewReference) -> Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
    let view = receiver(reference)?;
    body(&view)
}

/// Original explicit super.onMeasure on the same FrameLayout state and dynamic receiver.
/// # Safety
/// Same original main owner, complete View/Context/image through the call and failure.
// API: M:android.view.View#onMeasure(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_frame_layout_sdk_on_measure(reference: *const Reference,
    width: i32, height: i32) -> *mut c_void {
    let result = with(reference, |view| {
        let allocation = view.allocation()?;
        let frame = allocation.frame_layout_superclass().ok_or_else(|| CallbackFailure::new(InvalidFrameReceiver))?;
        view.with_measure_loan(|source| frame.on_measure_super_in_read(allocation.as_ref(), width, height, Some(source)))
    });
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original FrameLayout.onLayout, without recursively dispatching the APP override.
/// # Safety
/// Same complete receiver and original live child array on its main owner.
// API: M:android.view.View#onLayout(boolean,int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_frame_layout_sdk_on_layout(reference: *const Reference,
    _changed: bool, left: i32, top: i32, right: i32, bottom: i32) -> *mut c_void {
    let result = with(reference, |view| {
        let allocation = view.allocation()?;
        allocation.frame_layout_superclass().ok_or_else(|| CallbackFailure::new(InvalidFrameReceiver))?
            .layout_children(left, top, right, bottom, false)
    });
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

#[derive(Debug)]
struct InvalidFrameReceiver;
impl std::fmt::Display for InvalidFrameReceiver {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("FrameLayout super API receiver is not the original FrameLayout allocation")
    }
}
impl std::error::Error for InvalidFrameReceiver {}

/// The actual FrameLayout.LayoutParams XML superconstructor, retaining the
/// declaring APP facet on this same base object, not in a parent-side map.
/// # Safety
/// Context/parser and optional declaring/code belong to the same current image;
/// output is writable uninitialized storage on the original main owner.
// API: C:android.widget.FrameLayout.LayoutParams#<init>(android.content.Context,android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_frame_layout_sdk_layout_params_new(
    context:*const crate::native_view::object_abi::ConstructorContext,
    attributes:*const native_system_resources_client::XmlParserSdkView,
    declaring:*const Reference,output:*mut Reference,name:*const u16,name_length:usize)->*mut c_void {
    let result=(|| {
        let arguments=crate::native_view::constructor_context::arguments(&*context)?;
        let constructed=(||{
        let mut parser=crate::native_view::constructor_attributes(attributes)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let params:std::sync::Arc<dyn crate::native_view::LayoutParamsObject>=
            crate::native_frame_layout::LayoutParams::new_xml(arguments.context.as_ref(),&mut parser)?;
        let params=match declaring.as_ref() {
            Some(instance)=>crate::native_view::layout_params_sdk::declared(params,
                crate::native_view::layout_params_sdk::DeclaringClass::new(instance,
                    
                    if name_length==0{&[]}else{std::slice::from_raw_parts(name,name_length)})?),
            None=>params,
        };
        crate::native_view::layout_params_sdk::reference(params)
        })()?;
        Ok::<_,CallbackFailure>(constructed)
    })();
    match result{Ok(value)=>{output.write(value);std::ptr::null_mut()},
        Err(error)=>error.into_owned_handle()}
}

unsafe fn layout_params_declared(params:std::sync::Arc<dyn crate::native_view::LayoutParamsObject>,
    declaring:*const Reference,name:*const u16,name_length:usize)->Result<Reference,CallbackFailure>{
    let params=match declaring.as_ref(){
        Some(instance)=>crate::native_view::layout_params_sdk::declared(params,
            crate::native_view::layout_params_sdk::DeclaringClass::new(instance,
                
                if name_length==0{&[]}else{std::slice::from_raw_parts(name,name_length)})?),
        None=>params,
    };
    crate::native_view::layout_params_sdk::reference(params)
}
/// FrameLayout.LayoutParams(int,int) actual superclass fields.
/// # Safety
/// Optional declaring/code are same image main-owned; output is uninitialized.
// API: C:android.widget.FrameLayout.LayoutParams#<init>(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_frame_layout_sdk_layout_params_size(width:i32,height:i32,
    declaring:*const Reference,output:*mut Reference,name:*const u16,name_length:usize)->*mut c_void{
    match layout_params_declared(crate::native_frame_layout::LayoutParams::new(width,height),declaring,name,name_length){
        Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()
    }
}
/// The exact ViewGroup.LayoutParams static overload: width/height, not margin/gravity copy.
/// # Safety
/// Same current parameter source and optional main-local declaring class/code.
// API: C:android.widget.FrameLayout.LayoutParams#<init>(android.view.ViewGroup.LayoutParams)
#[no_mangle]
pub unsafe extern "C" fn native_frame_layout_sdk_layout_params_copy(source:*const Reference,
    declaring:*const Reference,output:*mut Reference,name:*const u16,name_length:usize)->*mut c_void{
    let result=(||{
        let source=crate::native_view::layout_params_sdk::receiver(
            source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let (width,height)=source.base().size();
        layout_params_declared(crate::native_frame_layout::LayoutParams::new(width,height),declaring,name,name_length)
    })();
    match result{Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}

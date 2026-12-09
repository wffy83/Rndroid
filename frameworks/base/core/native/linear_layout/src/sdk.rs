// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/LinearLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Same LinearLayout constructor/protected superclass, folded only into Frame.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
/// Original public LayoutParams.weight store on the SAME inflated parameters.
/// # Safety
/// Actual LinearLayout.LayoutParams and its complete View/source stay live.
// API: F:android.widget.LinearLayout.LayoutParams#weight
#[no_mangle]
pub unsafe extern "C" fn native_linear_layout_sdk_layout_weight(params:*const Reference,write:bool,value:*mut f32)->*mut c_void{
    let result=(||{let params=params.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let params=crate::native_view::layout_params_sdk::receiver(params)?;
        if !params.is_linear_layout(){return Err(native_throwable_sdk::class_cast_message(Some(&"ViewGroup.LayoutParams cannot be cast to android.widget.LinearLayout$LayoutParams".to_utf16_vec())));}
        if write{params.set_linear_weight(*value)}else{value.write(params.linear_values().ok_or_else(native_throwable_sdk::null_pointer_failure)?.0);Ok(())}
        })();result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
use std::ffi::c_void;

/// # Safety
/// The same serialized LayoutParams object and input/output slots survive the field access.
// API: F:android.widget.LinearLayout.LayoutParams#gravity
#[no_mangle]
pub unsafe extern "C" fn native_linear_layout_sdk_layout_gravity(params: *const Reference,
    value: *mut i32, present: *mut bool, write: bool) -> *mut c_void {
    let result = (|| {
        let params = crate::native_view::layout_params_sdk::receiver(&*params)?;
        let fields = params.linear_values();
        present.write(fields.is_some());
        if write {
            params.set_linear_layout_gravity(*value)
        } else {
            if let Some((_, gravity)) = fields {
                value.write(gravity);
            }
            Ok(())
        }
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The complete LinearLayout remains on its original serialized UI owner.
// API: M:android.widget.LinearLayout#setGravity(int)
#[no_mangle]
pub unsafe extern "C" fn native_linear_layout_sdk_set_gravity(value: *const Reference, gravity: i32) -> *mut c_void {
    let result = (|| {
        let view = crate::native_view::acquire_view_reference(value)?;
        let allocation = view.allocation()?;
        allocation.linear_layout_superclass().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?
            .set_gravity(gravity)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: C:android.widget.LinearLayout.LayoutParams#<init>(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_linear_layout_sdk_layout_params_new(
    width: i32, height: i32, output: *mut Reference,
) -> *mut c_void {
    match crate::native_view::layout_params_sdk::reference(crate::native_linear_layout::LayoutParams::new(width, height)) {
        Ok(params) => { output.write(params); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}
// API: M:android.widget.LinearLayout#setOrientation(int)
#[no_mangle]
pub unsafe extern "C" fn native_linear_layout_sdk_set_orientation(reference:*const Reference,value:i32)->*mut c_void{
    let result=(||{let view=crate::native_view::acquire_view_reference(reference)?;let allocation=view.allocation()?;
        allocation.linear_layout_superclass().ok_or_else(||CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "same original LinearLayout allocation required")))?.set_orientation(value)})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
// API: C:android.widget.LinearLayout#<init>(android.content.Context,android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_linear_layout_sdk_new(context:*const crate::native_view::object_abi::ConstructorContext,
    attributes:*const native_system_resources_client::XmlParserSdkView,name:*const u16,name_length:usize,
    methods:*const crate::native_view::class_abi::ClassOperations,output:*mut crate::native_view::object_abi::Object)->*mut c_void{
    let result=(||{let arguments=crate::native_view::constructor_context::arguments(&*context)?;
        let constructed=(||{
        let class=crate::native_view::constructor_class(methods, &*arguments.context)?;let mut parser=crate::native_view::constructor_attributes(attributes)?;
        let source=parser.as_ref().map_or(0,|parser|parser.source_resource_id());
        let layout=crate::native_linear_layout::LinearLayout::new_styled_with_class(arguments.context,std::slice::from_raw_parts(name,name_length),
            &crate::native_view::ConstructorResources::framework(),parser.as_mut(),source,[0,0],class)?;
        Ok::<_,CallbackFailure>(crate::native_view::object_owner::result(layout.group.view().reference()?))})()?;
        Ok::<_,CallbackFailure>(constructed)})();
    match result{Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}
// API: M:android.view.View#onMeasure(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_linear_layout_sdk_on_measure(reference:*const Reference,width:i32,height:i32)->*mut c_void{
    let result=(||{let view=crate::native_view::acquire_view_reference(reference)?;let allocation=view.allocation()?;
        let linear=allocation.linear_layout_superclass().ok_or_else(||CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "same original LinearLayout allocation required")))?;
        view.with_measure_loan(|source|linear.measure_super(width,height,Some(source)))})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original protected LinearLayout superclass layout on its live children.
/// # Safety
/// Same UI thread and receiver retained through child layout callbacks.
// API: M:android.view.View#onLayout(boolean,int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_linear_layout_sdk_on_layout(reference: *const Reference,
    _changed: bool, left: i32, top: i32, right: i32, bottom: i32) -> *mut c_void {
    let result = (|| {
        let view = crate::native_view::acquire_view_reference(reference)?;
        let allocation = view.allocation()?;
        let linear = allocation.linear_layout_superclass()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        linear.layout_super([left, top, right, bottom])
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

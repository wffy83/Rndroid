// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/RelativeLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! Original RelativeLayout API fragment, folded into the Framework product.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Same original RelativeLayout and its current gravity.
/// # Safety
/// Keep the complete receiver alive and provide a writable result slot.
// API: M:android.widget.RelativeLayout#getGravity()
#[no_mangle]
pub unsafe extern "C" fn native_relative_layout_sdk_get_gravity(
    view: *const Reference, gravity: *mut i32,
) -> *mut c_void {
    let result = (|| {
        let view = crate::native_view::acquire_view_reference(view)?;
        let receiver = view.allocation()?;
        gravity.write(receiver.relative_layout_superclass().ok_or_else(invalid_receiver)?.relative_gravity());
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Updates gravity on the same RelativeLayout and requests the original layout.
/// # Safety
/// Same serialized main owner and rooted receiver through RETURN.
// API: M:android.widget.RelativeLayout#setGravity(int)
#[no_mangle]
pub unsafe extern "C" fn native_relative_layout_sdk_set_gravity(
    view: *const Reference, gravity: i32,
) -> *mut c_void {
    let result = (|| {
        let view = crate::native_view::acquire_view_reference(view)?;
        view.allocation()?.relative_layout_superclass().ok_or_else(invalid_receiver)?
            .set_relative_gravity(gravity)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Same original RelativeLayout and its actual nullable LayoutParams argument.
// API: M:android.view.ViewGroup#checkLayoutParams(android.view.ViewGroup.LayoutParams)
#[no_mangle]
pub unsafe extern "C" fn native_relative_layout_sdk_check_params(view:*const Reference,params:*const Reference,output:*mut bool)->*mut c_void{
    let result=(||{let view=crate::native_view::acquire_view_reference(view)?;let allocation=view.allocation()?;
        if allocation.relative_layout_superclass().is_none(){return Err(invalid_receiver());}
        let value=params.as_ref().map(|value|crate::native_view::layout_params_sdk::receiver(value)).transpose()?;
        // This selected caller performs the original LayoutParams instanceof
        // test, not a declaring View's virtual checkLayoutParams override.
        output.write(value.as_ref().map_or(false,|value|value.relative_layout().is_some()));Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

/// Same Context/parser/declaration constructor over one real RelativeLayout.
/// # Safety
/// Borrowed parameters and owned output obey the same View constructor contract.
// API: C:android.widget.RelativeLayout#<init>(android.content.Context,android.util.AttributeSet,int)
#[no_mangle]
pub unsafe extern "C" fn native_relative_layout_sdk_new(
    context: *const crate::native_view::object_abi::ConstructorContext,
    attributes: *const native_system_resources_client::XmlParserSdkView, style: i32,
    name: *const u16, name_length: usize,
    methods: *const crate::native_view::class_abi::ClassOperations,
    output: *mut crate::native_view::object_abi::Object) -> *mut c_void {
    let result = (|| {
        let arguments = crate::native_view::constructor_context::arguments(&*context)?;
        let constructed=(||{
        let class = crate::native_view::constructor_class(methods, &*arguments.context)?;
        let mut parser = crate::native_view::constructor_attributes(attributes)?;
        let source = parser.as_ref().map_or(0, |parser| parser.source_resource_id());
        let relative = crate::native_relative_layout::RelativeLayout::new_styled_with_class(arguments.context,
            std::slice::from_raw_parts(name, name_length), &crate::native_view::ConstructorResources::framework(),
            parser.as_mut(), source, style as u32, class)?;
        Ok::<_, CallbackFailure>(crate::native_view::object_owner::result(relative.view().reference()?))
        })()?;
        Ok::<_,CallbackFailure>(constructed)
    })();
    match result { Ok(value) => { output.write(value); std::ptr::null_mut() }, Err(error) => error.into_owned_handle() }
}

/// Original protected superclass measure, without redispatching the APP slot.
/// # Safety
/// Same original main receiver and Context/image through callbacks and return.
// API: M:android.view.View#onMeasure(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_relative_layout_sdk_on_measure(value: *const Reference,
    width: i32, height: i32) -> *mut c_void {
    let result = (|| {
        let value = crate::native_view::acquire_view_reference(value)?;
        let allocation = value.allocation()?;
        allocation.relative_layout_superclass().ok_or_else(invalid_receiver)?
            .measure_relative_super(allocation.as_ref(), width, height)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original cached-child layout, not an APP-side geometry substitute.
/// # Safety
/// Same original concrete View and live child array on its main owner.
// API: M:android.view.View#onLayout(boolean,int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_relative_layout_sdk_on_layout(value: *const Reference,
    _changed: bool, _left: i32, _top: i32, _right: i32, _bottom: i32) -> *mut c_void {
    let result = (|| {
        let value = crate::native_view::acquire_view_reference(value)?;
        let allocation = value.allocation()?;
        allocation.relative_layout_superclass().ok_or_else(invalid_receiver)?.layout_relative_super()
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe fn params(value: *const Reference) -> Result<std::sync::Arc<dyn crate::native_view::LayoutParamsObject>, CallbackFailure> {
    let params = crate::native_view::layout_params_sdk::receiver(&*value)?;
    if params.relative_layout().is_none() { return Err(crate::native_relative_layout::cast(params.class_name())); }
    Ok(params)
}
/// Original addRule's same-object write, including invalid verb array failure.
/// # Safety
/// Same canonical parameter object on its serialized layout owner.
// API: M:android.widget.RelativeLayout.LayoutParams#addRule(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_relative_layout_sdk_add_rule(value: *const Reference, verb: i32, subject: i32) -> *mut c_void {
    let result = (|| { let params = params(value)?;
        params.relative_layout().expect("typed parameters checked").add_rule(verb, subject) })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original one-argument overload, not a distinct state/cached rule object.
/// # Safety
/// Same canonical parameters and serialized layout owner.
// API: M:android.widget.RelativeLayout.LayoutParams#addRule(int)
#[no_mangle]
pub unsafe extern "C" fn native_relative_layout_sdk_add_boolean_rule(value: *const Reference, verb: i32) -> *mut c_void {
    native_relative_layout_sdk_add_rule(value, verb, -1)
}
/// Original removeRule delegates to addRule(verb, 0).
/// # Safety
/// Same canonical parameters on their actual serialized owner.
// API: M:android.widget.RelativeLayout.LayoutParams#removeRule(int)
#[no_mangle]
pub unsafe extern "C" fn native_relative_layout_sdk_remove_rule(value: *const Reference, verb: i32) -> *mut c_void {
    native_relative_layout_sdk_add_rule(value, verb, 0)
}
/// Original no-resolution rule read; only success initializes the output.
/// # Safety
/// Same parameters and writable uninitialized primitive output.
// API: M:android.widget.RelativeLayout.LayoutParams#getRule(int)
#[no_mangle]
pub unsafe extern "C" fn native_relative_layout_sdk_get_rule(value: *const Reference, verb: i32, output: *mut i32) -> *mut c_void {
    let result = (|| { let params = params(value)?;
        let rule = params.relative_layout().expect("typed parameters checked").get_rule(verb)?;
        output.write(rule); Ok::<_, CallbackFailure>(()) })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn invalid_receiver() -> CallbackFailure { CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::InvalidInput, "NativeBoundary: expected the same original RelativeLayout allocation")) }

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same original LayoutParams allocation and its limited declaring APP facet.
//! No Context is retained by value-only LayoutParams after construction.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_view::{LayoutParamsObject,LayoutParams,MarginLayoutParams};
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure};
use crate::native_handler_runtime_owner::OwnerLocalValue;
use std::{ffi::c_void,sync::Arc};

struct Local { instance:Reference }
/// Original APP subclass payload, retired on its allocating Looper.
pub struct DeclaringClass { local:OwnerLocalValue<Local>,actual_name:Vec<u16> }
impl DeclaringClass {
    /// # Safety
    /// The same-image reference is borrowed on its allocating Looper.
    pub unsafe fn new(instance:&Reference,name:&[u16])->Result<Arc<Self>,CallbackFailure>{
        if name.is_empty(){return Err(CallbackFailure::new(InvalidLayoutParams));}
        let mut actual_name=Vec::new();actual_name.try_reserve_exact(name.len())
            .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;actual_name.extend_from_slice(name);
        let local = OwnerLocalValue::bind(Local { instance: instance.clone() }, None)
            .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
        Ok(Arc::new(Self { local, actual_name }))
    }
    fn instance(&self) -> Result<Reference, CallbackFailure> {
        self.local.with(|local| local.instance.clone()).map_err(CallbackFailure::new)
    }

}

struct Declared { superclass:Arc<dyn LayoutParamsObject>, class:Arc<DeclaringClass> }
impl LayoutParamsObject for Declared {
    fn class_name(&self)->&'static str { self.superclass.class_name() }
    fn base(&self)->&LayoutParams { self.superclass.base() }
    fn is_frame_layout(&self)->bool { self.superclass.is_frame_layout() }
    fn is_linear_layout(&self)->bool { self.superclass.is_linear_layout() }
    fn margin_fields(&self)->Option<&MarginLayoutParams> {self.superclass.margin_fields()}
    fn frame_gravity(&self)->Option<i32> {self.superclass.frame_gravity()}
    fn relative_layout(&self)->Option<&dyn crate::native_view::RelativeLayoutParams>{self.superclass.relative_layout()}
    fn set_frame_gravity(&self,gravity:i32)->Result<(),CallbackFailure>{self.superclass.set_frame_gravity(gravity)}
    fn linear_values(&self)->Option<(f32,i32)> {self.superclass.linear_values()}
    fn resolve_layout_direction(&self,direction:i32) {self.superclass.resolve_layout_direction(direction)}
    fn declaring_class(&self)->Option<Arc<DeclaringClass>> {Some(self.class.clone())}
}
/// Attaches this actual APP subclass to its same original base object.
pub fn declared(superclass:Arc<dyn LayoutParamsObject>,class:Arc<DeclaringClass>)
    ->Arc<dyn LayoutParamsObject> {Arc::new(Declared{superclass,class})}

struct Object { value:Arc<dyn LayoutParamsObject> }
/// Own the exact mutable parameters and their MAIN declaring data. Declaring
/// payloads own their Rust fields; retaining parameters does not retain a UI
/// graph through a separate field publisher.
pub fn reference(value:Arc<dyn LayoutParamsObject>)->Result<Reference,CallbackFailure> {
    Ok(unsafe { Reference::from_class_parts(Arc::into_raw(Arc::new(Object{value})).cast(),retain,release, native_application_abi::ReferenceClass::LAYOUT_PARAMS) })
}

/// Original plain LayoutParams(int,int), without a margin or subclass facet.
/// # Safety
/// Output is writable and receives one owned reference on success.
// API: C:android.view.ViewGroup.LayoutParams#<init>(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_layout_params_new(
    width: i32, height: i32, output: *mut Reference,
) -> *mut c_void {
    let value = reference(Arc::new(LayoutParams::new(width, height)));
    value.map(|params| output.write(params)).err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: M:android.view.View#getLayoutParams()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Object>());}
// API: M:android.view.View#getLayoutParams()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Object>()));}
/// # Safety
/// Borrow an actual SDK result from this same resident original owner.
pub unsafe fn receiver(value:&Reference)->Result<Arc<dyn LayoutParamsObject>,CallbackFailure>{
    if !value.has_class(native_application_abi::ReferenceClass::LAYOUT_PARAMS) {
        return Err(CallbackFailure::new(InvalidLayoutParams));
    }
    Ok((*value.as_ptr().cast::<Object>()).value.clone())
}
#[derive(Debug)]
struct InvalidLayoutParams;
impl std::fmt::Display for InvalidLayoutParams {
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result {
        out.write_str("LayoutParams receiver is not the original owner-issued object")
    }
}
impl std::error::Error for InvalidLayoutParams{}

/// Original public width/height fields; no cloned parameter object is created.
/// # Safety
/// The original same-owner SDK object and writable two-element output are live.
// API: F:android.view.ViewGroup.LayoutParams#width, F:android.view.ViewGroup.LayoutParams#height
#[no_mangle]
pub unsafe extern "C" fn native_view_layout_params_size(value:*const Reference,
    output:*mut i32)->*mut c_void {
    let result=receiver(&*value).map(|params|{
        let (width,height)=params.base().size();output.write(width);output.add(1).write(height);
    });
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Direct writes to the same original width/height fields, not setLayoutParams.
/// # Safety
/// Same retained parameters on their serialized layout owner.
// API: F:android.view.ViewGroup.LayoutParams#width, F:android.view.ViewGroup.LayoutParams#height
#[no_mangle]
pub unsafe extern "C" fn native_view_layout_params_set_size(value:*const Reference,
    width:i32,height:i32)->*mut c_void{
    let result=receiver(&*value).map(|params|{
        params.base().set_width(width);params.base().set_height(height);
    });
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

unsafe fn margin_declared(value:Arc<dyn LayoutParamsObject>,instance:*const Reference,
    name:*const u16,name_length:usize)->Result<Reference,CallbackFailure>{
    let name=if name_length==0{&[][..]}else{std::slice::from_raw_parts(name,name_length)};
    let value=match instance.as_ref(){Some(instance)=>declared(value,DeclaringClass::new(instance,
        name)?),None=>value};
    reference(value)
}
/// Original integer MarginLayoutParams constructor, including undefined
/// left/right-relative flags on this same base object.
/// # Safety
/// Same image's optional declaring payload/code; output receives one owned reference.
// API: C:android.view.ViewGroup.MarginLayoutParams#<init>(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_margin_layout_params_new(width:i32,height:i32,
    instance:*const Reference,output:*mut Reference,name:*const u16,name_length:usize)->*mut c_void{
    let result=margin_declared(Arc::new(MarginLayoutParams::new(width,height)),instance,name,name_length);
    match result{Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}
/// Original XML constructor on the actual retained themed Context/AttributeSet.
/// # Safety
/// Same constructor owner and live parser, optional class/code and writable output.
// API: C:android.view.ViewGroup.MarginLayoutParams#<init>(android.content.Context,android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_view_margin_layout_params_xml(
    context:*const crate::native_view::object_abi::ConstructorContext,
    attributes:*const native_system_resources_client::XmlParserSdkView,
    instance:*const Reference,output:*mut Reference,name:*const u16,name_length:usize)->*mut c_void{
    let result=(||{
        let context=crate::native_view::constructor_context::arguments(&*context)?;
        let constructed=(||{
        let mut parser=crate::native_view::constructor_attributes(attributes)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let params=MarginLayoutParams::new_xml(context.context.as_ref(),&mut parser)?;
        margin_declared(Arc::new(params),instance,name,name_length)
        })()?;
        Ok::<_,CallbackFailure>(constructed)
    })();
    match result{Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}
/// The two statically selected copy overloads; the plain LayoutParams overload
/// copies only size, while MarginLayoutParams copies the same margin flags too.
/// # Safety
/// Actual original source; margin_copy denotes the declared constructor overload.
// API: C:android.view.ViewGroup.MarginLayoutParams#<init>(android.view.ViewGroup.LayoutParams), C:android.view.ViewGroup.MarginLayoutParams#<init>(android.view.ViewGroup.MarginLayoutParams)
#[no_mangle]
pub unsafe extern "C" fn native_view_margin_layout_params_copy(source:*const Reference,
    margin_copy:bool,instance:*const Reference,output:*mut Reference,name:*const u16,name_length:usize)->*mut c_void{
    let result=(||{
        let source=receiver(source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let params=if margin_copy{MarginLayoutParams::copy_of(source.margin_fields()
            .ok_or_else(||native_throwable_sdk::class_cast_message(Some(&
                "LayoutParams cannot be cast to MarginLayoutParams".to_utf16_vec())))?)}
            else{MarginLayoutParams::from_base(source.base())};
        margin_declared(Arc::new(params),instance,name,name_length)
    })();
    match result{Ok(value)=>{output.write(value);std::ptr::null_mut()},Err(error)=>error.into_owned_handle()}
}
/// Original same object's resolved margin fields, without a resolve side effect.
/// # Safety
/// The original MarginLayoutParams subclass and four output ints remain live.
// API: F:android.view.ViewGroup.MarginLayoutParams#leftMargin, F:android.view.ViewGroup.MarginLayoutParams#topMargin, F:android.view.ViewGroup.MarginLayoutParams#rightMargin, F:android.view.ViewGroup.MarginLayoutParams#bottomMargin
#[no_mangle]
pub unsafe extern "C" fn native_view_layout_params_margins(value:*const Reference,
    output:*mut i32)->*mut c_void {
    let result=(||{
        let value=receiver(&*value)?;
        let margins=value.margin_fields().ok_or_else(||CallbackFailure::new(InvalidLayoutParams))?;
        std::ptr::copy_nonoverlapping(margins.margins().as_ptr(),output,4);
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original public margin field writes; unlike setMargins, relative flags stay unchanged.
/// # Safety
/// Same original MarginLayoutParams and four input ints on the serialized owner.
// API: F:android.view.ViewGroup.MarginLayoutParams#leftMargin, F:android.view.ViewGroup.MarginLayoutParams#topMargin, F:android.view.ViewGroup.MarginLayoutParams#rightMargin, F:android.view.ViewGroup.MarginLayoutParams#bottomMargin
#[no_mangle]
pub unsafe extern "C" fn native_view_layout_params_set_margins(value:*const Reference,
    input:*const i32)->*mut c_void {
    let result=(||{
        let value=receiver(&*value)?;
        let margins=value.margin_fields().ok_or_else(||CallbackFailure::new(InvalidLayoutParams))?;
        margins.set_absolute_margin_fields([*input,*input.add(1),*input.add(2),*input.add(3)]);
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original declaring facet returned only while this whole parameter object is retained.
/// # Safety
/// Arguments are valid through this call. Consume the output on success when present is true.
// API: M:android.view.View#getLayoutParams()
#[no_mangle]
pub unsafe extern "C" fn native_view_layout_params_declaring_v2(value:*const Reference,
    present:*mut bool,output:*mut Reference,
    expected:*const u16,expected_length:usize,match_expected:bool)->*mut c_void {
    let result=receiver(&*value).and_then(|value| {
        let expected=if expected_length==0{&[][..]}else{std::slice::from_raw_parts(expected,expected_length)};
        let class=value.declaring_class().filter(|class|!match_expected||class.actual_name.as_slice()==expected);
        present.write(class.is_some());
        if let Some(class)=class {output.write(class.instance()?);}
        Ok(())
    });
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/drawable/Drawable.java
// Copyright (C) 2006 The Android Open Source Project

//! Actual APP Drawable virtuals, resident ownership and Looper-local final release.
#[cfg(native_framework_libcore)]
use crate::native_state_set;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::class_abi as abi;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::OwnerLocalValue;
use std::{ffi::c_void, sync::Arc};

enum Fields {
    Local(OwnerLocalValue<Reference>),
    Shared(SharedReference),
}

impl Fields {
    /// The SDK pairs its original field operations with the declaring thread policy.
    unsafe fn new(reference: Reference, owner_local: bool) -> Result<Self, CallbackFailure> {
        if owner_local {
            OwnerLocalValue::bind(reference, None)
                .map(Self::Local)
                .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))
        } else {
            Ok(Self::Shared(unsafe { SharedReference::from_owned(reference) }))
        }
    }

    fn with<R>(&self, body: impl FnOnce(&Reference) -> R) -> Result<R, CallbackFailure> {
        match self {
            Self::Local(local) => local.with(body).map_err(CallbackFailure::new),
            Self::Shared(reference) => Ok(body(reference.as_reference())),
        }
    }
}

pub(crate) struct ApplicationClass {
    fields: Fields,
    operations: abi::OverrideTable,
    name: Arc<[u16]>,
    identity: usize,
}

impl ApplicationClass {
    /// The caller supplies the fixed size/version prefix and the complete table
    /// when that prefix declares this ABI revision.
    pub(crate) unsafe fn new(operations:*const abi::ClassOperations,wrapper:bool,name:&[u16])
        ->Result<Arc<Self>,CallbackFailure>{
        let header = unsafe { operations.cast::<[u32; 2]>().as_ref() }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if *header != [std::mem::size_of::<abi::ClassOperations>() as u32, abi::CLASS_OPERATIONS_VERSION] {
            return Err(CallbackFailure::new(InvalidOperations));
        }
        let operations = unsafe { &*operations };
        let methods = &operations.overrides;
        if operations.instance.as_ptr().is_null()
            || operations.sdk_class_identity == 0
            || name.is_empty()
            || (!wrapper && (methods.draw.is_none() || methods.set_alpha.is_none()
                || methods.set_color_filter.is_none() || methods.get_opacity.is_none()))
        {
            return Err(CallbackFailure::new(InvalidOperations));
        }
        let mut name_storage = Vec::new();
        name_storage.try_reserve_exact(name.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        name_storage.extend_from_slice(name);
        let fields = unsafe { Fields::new(operations.instance.clone(), operations.owner_local) }?;
        Ok(Arc::new(Self {
            fields,
            operations: operations.overrides,
            name: name_storage.into(),
            identity: operations.sdk_class_identity,
        }))
    }

    pub(crate) fn operations(&self) -> &abi::OverrideTable { &self.operations }

    pub(crate) fn ensure_current_owner(&self) -> Result<(), CallbackFailure> {
        self.fields.with(|_| ())
    }

    pub(crate) fn declaring_instance(&self) -> Result<Reference, CallbackFailure> {
        self.fields.with(Reference::clone)
    }

    pub(crate) fn declaring_name(&self) -> Arc<[u16]> { self.name.clone() }

    pub(crate) fn sdk_class_identity(&self) -> usize { self.identity }

    pub(crate) fn outline(self:&Arc<Self>,handle:*const c_void,
        outline:&Arc<crate::native_graphics_outline::Outline>)->Option<Result<(),CallbackFailure>>{
        let method=self.operations().get_outline?;
        let outline=crate::native_graphics_outline::sdk::reference(outline);
        Some(self.call(handle,|data,receiver|unsafe{checked(method(
            data,receiver,&outline))}))
    }
    pub(crate) fn projected(self:&Arc<Self>,handle:*const c_void)
        ->Option<Result<bool,CallbackFailure>>{
        let method=self.operations().is_projected?;
        Some(self.call(handle,|data,receiver|unsafe{
            let mut result=false;
            checked(method(data,receiver,&mut result))?;
            Ok(result)
        }))
    }
    pub(crate) fn inflate(self:&Arc<Self>,handle:*const c_void)->Result<(),CallbackFailure>{
        let method=self.operations().inflate_with_theme.ok_or_else(||CallbackFailure::new(InvalidOperations))?;
        self.call(handle,|data,receiver|unsafe{checked(method(data,receiver))})
    }
    fn call<T>(self:&Arc<Self>,handle:*const c_void,
        body:impl FnOnce(*const c_void, &abi::DrawableValue)->Result<T,CallbackFailure>)
        ->Result<T,CallbackFailure>{
        // The synchronous caller already holds the actual original allocation.
        // A fresh API capability retains that SAME allocation, not the local borrow.
        let receiver=unsafe{abi::DrawableValue::from_owner(super::owner_abi::sdk_reference_for_instance(handle))};
        self.fields.with(|instance| body(instance.as_ptr(), &receiver))?
    }
    pub(crate) unsafe fn draw(self:&Arc<Self>,handle:*const c_void,
        canvas:&crate::native_render_node::canvas::DrawingCanvas<'_>)->Result<(),CallbackFailure>{
        let canvas=canvas.api_view()?;
        self.call(handle,|data,receiver|checked((self.operations.draw.expect("actual draw override"))(
            data,receiver,&canvas)))
    }
    pub(crate) fn bounds(self:&Arc<Self>,handle:*const c_void,bounds:super::Rect)->Result<(),CallbackFailure>{
        let Some(method)=self.operations().on_bounds_change else{return Ok(());};
        self.call(handle,|data,receiver|unsafe{checked(method(data,receiver,
            bounds.left,bounds.top,bounds.right,bounds.bottom))})
    }
    pub(crate) fn set_alpha(self:&Arc<Self>,handle:*const c_void,value:i32)->Result<(),CallbackFailure>{
        self.call(handle,|data,receiver|unsafe{checked((self.operations.set_alpha.expect("actual alpha override"))(
            data,receiver,value))})
    }
    pub(crate) fn alpha(self:&Arc<Self>,handle:*const c_void)->Result<i32,CallbackFailure>{
        self.integer(handle,self.operations().get_alpha,255)
    }
    pub(crate) fn opacity(self:&Arc<Self>,handle:*const c_void)->Result<i32,CallbackFailure>{
        self.integer(handle,self.operations().get_opacity,0)
    }
    pub(crate) fn intrinsic(self:&Arc<Self>,handle:*const c_void,horizontal:bool)->Result<i32,CallbackFailure>{
        let operations=self.operations();
        self.integer(handle,if horizontal{operations.intrinsic_width}else{operations.intrinsic_height},-1)
    }
    pub(crate) fn minimum(self:&Arc<Self>,handle:*const c_void,horizontal:bool)->Result<i32,CallbackFailure>{
        let operations=self.operations();
        let method=if horizontal{operations.minimum_width}else{operations.minimum_height};
        if method.is_some(){self.integer(handle,method,0)}else{self.intrinsic(handle,horizontal).map(|value|value.max(0))}
    }
    fn integer(self:&Arc<Self>,handle:*const c_void,method:Option<abi::GetInt>,default:i32)->Result<i32,CallbackFailure>{
        let Some(method)=method else{return Ok(default);};
        self.call(handle,|data,receiver|unsafe{let mut result=0;
            checked(method(data,receiver,&mut result))?;Ok(result)})
    }
    pub(crate) fn is_stateful(self:&Arc<Self>,handle:*const c_void)->Result<bool,CallbackFailure>{
        let Some(method)=self.operations().is_stateful else{return Ok(false);};
        self.call(handle,|data,receiver|unsafe{let mut result=false;
            checked(method(data,receiver,&mut result))?;Ok(result)})
    }
    pub(crate) fn state(self:&Arc<Self>,handle:*const c_void,state:Option<crate::native_state_set::DrawableState>)
        ->Result<bool,CallbackFailure>{
        let Some(method)=self.operations().on_state_change else{return Ok(false);};
        let state=state.map(state_array);
        self.call(handle,|data,receiver|unsafe{let mut result=false;
            checked(method(data,receiver,state.as_ref().map_or(std::ptr::null(),|value|value),
                &mut result))?;Ok(result)})
    }
    pub(crate) fn set_filter(self:&Arc<Self>,handle:*const c_void,filter:Option<&Reference>)->Result<(),CallbackFailure>{
        self.call(handle,|data,receiver|unsafe{checked((self.operations.set_color_filter.expect("actual filter override"))(data,
            receiver,filter.map_or(std::ptr::null(),|value|value)))})
    }
    pub(crate) fn set_tint_list(
        self: &Arc<Self>, handle: *const c_void, tint: Option<&native_color_state_list_client::ColorStateList>,
    ) -> Option<Result<(), CallbackFailure>> {
        let method = self.operations.set_tint_list?;
        Some(self.call(handle, |data, receiver| unsafe {
            checked(method(data, receiver, tint.map_or(std::ptr::null(), |list| list.as_native_handle())))
        }))
    }
    pub(crate) fn filter(self:&Arc<Self>,handle:*const c_void)->Result<Option<Reference>,CallbackFailure>{
        self.object(handle,self.operations().get_color_filter)
    }
    pub(crate) fn set_tint_mode(
        self: &Arc<Self>, handle: *const c_void, method: abi::SetTintMode, mode: Option<i32>,
    ) -> Result<(), CallbackFailure> {
        self.call(handle, |data, receiver| unsafe {
            checked(method(data, receiver, mode.is_some(), mode.unwrap_or_default()))
        })
    }
    pub(crate) fn constant_state(self:&Arc<Self>,handle:*const c_void)->Result<Option<abi::ConstantState>,CallbackFailure>{
        let Some(method)=self.operations().get_constant_state else{return Ok(None);};
        self.call(handle,|data,receiver|unsafe{
            let mut present=false;let mut output=std::mem::MaybeUninit::uninit();
            checked(method(data,receiver,&mut present,output.as_mut_ptr()))?;
            if !present{return Ok(None);}
            let original=output.assume_init();
            // The original factory can outlive this Drawable on its own declaring Looper.
            let state = FactoryState {
                fields: Fields::new(original.instance, original.owner_local)?,
                new_drawable: original.new_drawable,
            };
            Ok(Some(abi::ConstantState { object: constant_reference(state), new_drawable: constant_new_drawable }))
        })
    }
    fn object(self:&Arc<Self>,handle:*const c_void,method:Option<abi::GetObject>)->Result<Option<Reference>,CallbackFailure>{
        let Some(method)=method else{return Ok(None);};
        self.call(handle,|data,receiver|unsafe{
            let mut present=false;let mut result=std::mem::MaybeUninit::uninit();
            checked(method(data,receiver,&mut present,result.as_mut_ptr()))?;
            Ok(if present{Some(result.assume_init())}else{None})
        })
    }
    pub(crate) fn set_filter_bitmap(self:&Arc<Self>,handle:*const c_void,value:bool)->Result<(),CallbackFailure>{
        let Some(method)=self.operations().set_filter_bitmap else{return Ok(());};
        self.call(handle,|data,receiver|unsafe{checked(method(data,receiver,value))})
    }
}
struct FactoryState {
    fields: Fields,
    new_drawable: abi::NewDrawable,
}

fn constant_reference(value: FactoryState) -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(Arc::new(value)).cast(), constant_retain, constant_release) }
}

// API: M:android.graphics.drawable.Drawable#getConstantState()
unsafe extern "C" fn constant_retain(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<FactoryState>()) };
}

// API: M:android.graphics.drawable.Drawable#getConstantState()
unsafe extern "C" fn constant_release(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<FactoryState>()) });
}

// API: M:android.graphics.drawable.Drawable.ConstantState#newDrawable(android.content.res.Resources)
unsafe extern "C" fn constant_new_drawable(data: *const c_void,
    resources: *const native_resources_read_abi::ResourcesSdkView, output: *mut abi::DrawableValue)
    -> *mut c_void {
    let factory = unsafe { &*data.cast::<FactoryState>() };
    match factory.fields.with(|fields| unsafe { (factory.new_drawable)(fields.as_ptr(), resources, output) }) {
        Ok(failure) => failure,
        Err(error) => error.into_owned_handle(),
    }
}
pub(crate) fn state_array(value:native_state_set::DrawableState)->abi::StateArray{
    unsafe {
        abi::StateArray::from_owner_parts(
            Reference::from_class_parts(Arc::into_raw(value).cast(), retain_state, release_state, STATE_REFERENCE_CLASS.identity()),
            state_length, state_get, state_set,
        )
    }
}
pub(crate) unsafe fn acquire_state(value:&abi::StateArray)->Result<crate::native_state_set::DrawableState,CallbackFailure>{
    let array = value.as_reference();
    if !array.has_class(STATE_REFERENCE_CLASS.identity()){
        return Err(CallbackFailure::new(InvalidStateArray));
    }
    Arc::increment_strong_count(array.as_ptr().cast::<crate::native_state_set::DrawableStateArray>());
    Ok(Arc::from_raw(array.as_ptr().cast::<crate::native_state_set::DrawableStateArray>()))
}
// API: M:android.graphics.drawable.Drawable#onStateChange(int[])
unsafe extern "C" fn retain_state(data:*const c_void){Arc::increment_strong_count(data.cast::<crate::native_state_set::DrawableStateArray>());}
// API: M:android.graphics.drawable.Drawable#onStateChange(int[])
unsafe extern "C" fn release_state(data:*const c_void){drop(Arc::from_raw(data.cast::<crate::native_state_set::DrawableStateArray>()));}
// API: M:android.graphics.drawable.Drawable#onStateChange(int[])
unsafe extern "C" fn state_length(data:*const c_void,output:*mut usize)->*mut c_void{
    output.write((*data.cast::<crate::native_state_set::DrawableStateArray>()).lock().unwrap_or_else(std::sync::PoisonError::into_inner).len());
    std::ptr::null_mut()
}
fn index(index:i32,len:usize)->Result<usize,CallbackFailure>{
    if index>=0&&(index as usize)<len{Ok(index as usize)}else{
        Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(&
            format!("length={len}; index={index}").to_utf16_vec())))
    }
}
// API: M:android.graphics.drawable.Drawable#onStateChange(int[])
unsafe extern "C" fn state_get(data:*const c_void,at:i32,output:*mut i32)->*mut c_void{
    let values=(*data.cast::<crate::native_state_set::DrawableStateArray>()).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let len=values.len();
    if at>=0&&(at as usize)<len{output.write(values[at as usize] as i32);return std::ptr::null_mut();}
    drop(values);
    index(at,len).unwrap_err().into_owned_handle()
}
// API: M:android.graphics.drawable.Drawable#onStateChange(int[])
unsafe extern "C" fn state_set(data:*const c_void,at:i32,value:i32)->*mut c_void{
    let mut values=(*data.cast::<crate::native_state_set::DrawableStateArray>()).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let len=values.len();
    if at>=0&&(at as usize)<len{values[at as usize]=value as u32;return std::ptr::null_mut();}
    drop(values);
    index(at,len).unwrap_err().into_owned_handle()
}
unsafe fn checked(value:*mut c_void)->Result<(),CallbackFailure>{
    if value.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(value))}
}
#[derive(Debug)]
struct InvalidOperations;
impl std::fmt::Display for InvalidOperations{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{out.write_str("Drawable constructor received an unpaired declaring-class API table")}
}
impl std::error::Error for InvalidOperations{}
#[derive(Debug)]
struct InvalidStateArray;
impl std::fmt::Display for InvalidStateArray{
    fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        out.write_str("Drawable state array is not the original resident array capability")
    }
}
impl std::error::Error for InvalidStateArray{}

static STATE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

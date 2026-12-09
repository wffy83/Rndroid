// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless access to the original same mutable ViewGroup.LayoutParams object.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
use super::declared_fields::DeclaredFields;
pub use super::object_abi::LayoutParams;

/// Exact APP LayoutParams subclass and the type of its owner-local fields.
pub struct LayoutParamsClass<T> {
    name: &'static str,
    fields: DeclaredFields<T>,
}

/// Constructor-issued LayoutParams fields for the original superclass call.
pub struct LayoutParamsDeclaration {
    instance: Reference,
    name: Vec<u16>,
}

impl<T: 'static> LayoutParamsClass<T> {
    /// Defines the subclass inside its actual APP image.
    pub const fn new(name: &'static str) -> Self {
        Self { name, fields: DeclaredFields::new() }
    }

    /// Declares fields for the same LayoutParams allocation on its constructing Looper.
    pub fn declare(&'static self, value: T) -> LayoutParamsDeclaration {
        LayoutParamsDeclaration {
            instance: self.fields.declare(value),
            name: self.name.encode_utf16().collect(),
        }
    }

    /// Borrows the actual fields on the object's owner. An unrelated subclass returns no fields.
    pub fn with<R>(&'static self, params: &LayoutParams,
        call: impl FnOnce(Option<&T>) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        let instance = params.declaring(None)?;
        call(instance.as_ref().and_then(|value| unsafe { self.fields.get(value) }))
    }

    /// Check the original binary class name before borrowing its typed fields.
    /// A matching class with an incompatible issuer fails before the caller receives fields.
    pub fn with_matching<R>(&'static self, params: &LayoutParams,
        call: impl FnOnce(Option<&T>) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        let name: Vec<u16> = self.name.encode_utf16().collect();
        let instance = params.declaring(Some(&name))?;
        let Some(instance) = instance.as_ref() else { return call(None); };
        let fields = unsafe { self.fields.get(instance) }.ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "paired same-class LayoutParams issuer required"),
        ))?;
        call(Some(fields))
    }
}

impl LayoutParamsDeclaration {
    /// Same-cohort metadata used by the superclass SDK constructor.
    #[doc(hidden)]
    pub fn constructor_parts(&self) -> (&Reference, &[u16]) {
        (&self.instance, &self.name)
    }
}
extern "C" {
    fn native_view_layout_params_size(value:*const Reference,output:*mut i32)->*mut c_void;
    fn native_view_layout_params_margins(value:*const Reference,output:*mut i32)->*mut c_void;
    fn native_view_layout_params_set_margins(value:*const Reference,input:*const i32)->*mut c_void;
    fn native_view_layout_params_declaring_v2(value:*const Reference,present:*mut bool,output:*mut Reference,
        expected:*const u16,expected_length:usize,match_expected:bool)->*mut c_void;
}
impl LayoutParams {
    /// Original MarginLayoutParams constructor with the typed declaring fields.
    pub fn new_margin_subclass(width: i32, height: i32, declaration: LayoutParamsDeclaration)
        -> Result<Self, CallbackFailure> {
        let (instance, name) = declaration.constructor_parts();
        unsafe { Self::new_margin(width, height, Some(instance), Some(name)) }
    }

    /// Original XML overload with the typed declaring fields.
    pub fn margin_subclass_from_xml(context: &super::ConstructorContext,
        attributes: &native_system_resources_client::XmlParserSdkView, declaration: LayoutParamsDeclaration)
        -> Result<Self, CallbackFailure> {
        let (instance, name) = declaration.constructor_parts();
        unsafe { Self::margin_from_xml(context, attributes, Some(instance), Some(name)) }
    }

    /// Original selected copy overload with the typed declaring fields.
    pub fn copy_margin_subclass(source: &Self, margin_copy: bool, declaration: LayoutParamsDeclaration)
        -> Result<Self, CallbackFailure> {
        let (instance, name) = declaration.constructor_parts();
        unsafe { Self::margin_copy(source, margin_copy, Some(instance), Some(name)) }
    }

    /// Constructs the original plain width/height parameters.
    pub fn new(width: i32, height: i32) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_view_layout_params_new(width: i32, height: i32, output: *mut LayoutParams) -> *mut c_void;
        }
        unsafe {
            let mut output = MaybeUninit::uninit();
            check(native_view_layout_params_new(width, height, output.as_mut_ptr()))?;
            Ok(output.assume_init())
        }
    }
    /// Original public width/height.
    pub fn size(&self)->Result<[i32;2],CallbackFailure>{
        unsafe {
            let mut out=[0;2];check(native_view_layout_params_size(&self.0,out.as_mut_ptr()))?;Ok(out)
        }
    }
    /// Direct public fields, without a layout request or receiver replacement.
    pub fn set_size_fields(&self,width:i32,height:i32)->Result<(),CallbackFailure>{
        extern "C"{fn native_view_layout_params_set_size(value:*const Reference,width:i32,height:i32)->*mut c_void;}
        unsafe {
            check(native_view_layout_params_set_size(&self.0,width,height))
        }
    }
    /// The original MarginLayoutParams(int,int) superconstructor.
    /// # Safety
    /// Optional declaring/code references belong to the same main-owned image.
    pub unsafe fn new_margin(width:i32,height:i32,declaring:Option<&Reference>,declaring_name:Option<&[u16]>)
        ->Result<Self,CallbackFailure>{
        extern "C"{fn native_view_margin_layout_params_new(width:i32,height:i32,
            declaring:*const Reference,output:*mut LayoutParams,name:*const u16,name_length:usize)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        check(native_view_margin_layout_params_new(width,height,declaring.map_or(std::ptr::null(),|v|v),
            output.as_mut_ptr(),declaring_name.map_or(std::ptr::null(),|name|name.as_ptr()),
            declaring_name.map_or(0,|name|name.len())))?;
        Ok(output.assume_init())
    }
    /// Original XML overload; no cloned attributes or other Context is used.
    /// # Safety
    /// Actual retained constructor Context/parser and same declaring image.
    pub unsafe fn margin_from_xml(context:&super::ConstructorContext,
        attributes:&native_system_resources_client::XmlParserSdkView,
        declaring:Option<&Reference>,declaring_name:Option<&[u16]>)->Result<Self,CallbackFailure>{
        extern "C"{fn native_view_margin_layout_params_xml(context:*const super::ConstructorContext,
            attributes:*const native_system_resources_client::XmlParserSdkView,
            declaring:*const Reference,output:*mut LayoutParams,name:*const u16,name_length:usize)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        check(native_view_margin_layout_params_xml(context,attributes,declaring.map_or(std::ptr::null(),|v|v),
            output.as_mut_ptr(),declaring_name.map_or(std::ptr::null(),|name|name.as_ptr()),
            declaring_name.map_or(0,|name|name.len())))?;Ok(output.assume_init())
    }
    /// Exact static copy-overload selection, not an instanceof-based copy of
    /// extra margins when Java selected the plain LayoutParams overload.
    /// # Safety
    /// Same live source, image and layout owner.
    pub unsafe fn margin_copy(source:&Self,margin_copy:bool,declaring:Option<&Reference>,declaring_name:Option<&[u16]>)
        ->Result<Self,CallbackFailure>{
        extern "C"{fn native_view_margin_layout_params_copy(source:*const Reference,margin_copy:bool,
            declaring:*const Reference,output:*mut LayoutParams,name:*const u16,name_length:usize)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        check(native_view_margin_layout_params_copy(source.as_reference(),margin_copy,
            declaring.map_or(std::ptr::null(),|v|v),output.as_mut_ptr(),
            declaring_name.map_or(std::ptr::null(),|name|name.as_ptr()),declaring_name.map_or(0,|name|name.len())))?;
        Ok(output.assume_init())
    }
    /// Original resolved margin fields, with the original subclass required.
    pub fn margins(&self)->Result<[i32;4],CallbackFailure>{
        unsafe {
            let mut out=[0;4];check(native_view_layout_params_margins(&self.0,out.as_mut_ptr()))?;Ok(out)
        }
    }
    /// Writes fields only; setLayoutParams remains the separate original caller operation.
    pub fn set_margin_fields(&self,value:[i32;4])->Result<(),CallbackFailure>{
        unsafe {
            check(native_view_layout_params_set_margins(&self.0,value.as_ptr()))
        }
    }
    fn declaring(&self, expected: Option<&[u16]>) -> Result<Option<Reference>, CallbackFailure> {
        let mut value = MaybeUninit::uninit();
        let mut present = false;
        unsafe {
            check(native_view_layout_params_declaring_v2(
                &self.0, &mut present, value.as_mut_ptr(),
                expected.map_or(std::ptr::null(), <[u16]>::as_ptr),
                expected.map_or(0, <[u16]>::len), expected.is_some(),
            ))?;
            Ok(present.then(|| value.assume_init()))
        }
    }
}
unsafe fn check(value:*mut c_void)->Result<(),CallbackFailure>{
    if value.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(value))}
}

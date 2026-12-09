// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Constructor-issued finite virtual facts and typed resident Activity inflation.
//! This is a tail of the existing Activity image metadata, not an Android object.
use native_application_abi::Reference;
use std::ffi::c_void;
#[cfg(not(native_framework_libcore))]
use std::sync::Arc;
#[cfg(native_framework_libcore)]
use crate::native_view::object_abi::View;
#[cfg(not(native_framework_libcore))]
use native_view_client::View;
/// Original Activity factory invocation against the same incoming parent, Context and XML cursor.
pub type Factory=unsafe extern "C" fn(*const c_void,*const View<'_>,*const u16,usize,
    *const c_void,*const native_system_resources_client::XmlParserSdkView,
    *mut bool,*mut Reference)->*mut c_void;
/// Resolve the actual declared constructor using this same class and incoming construction facets.
pub type Declared=unsafe extern "C" fn(*const c_void,*const u16,usize,
    *const c_void,*const native_system_resources_client::XmlParserSdkView,
    *mut bool,*mut bool,*mut Reference)->*mut c_void;
#[repr(C)]
/// Finite original Activity construction facts and resident inflation operations.
pub struct Inflation {
    /// Size in bytes of this constructor-issued metadata structure.
    pub struct_size:u32,
    /// Revision of this same metadata layout.
    pub version:u32,
    /// SAME typed Arc payload. Not the MAIN Activity Rc or a cast Launcher pointer.
    pub instance:native_application_abi::SharedReference,
    /// Actual inherited-method facts; forwarding slots alone do not establish these.
    pub inherited_resources:bool,
    /// The actual declaring class inherits the original getTheme implementation.
    pub inherited_theme:bool,
    /// The actual declaring class inherits the original onApplyThemeResource implementation.
    pub inherited_apply_theme:bool,
    /// The actual declaring class inherits the original legacy onCreateView implementation.
    pub inherited_legacy:bool,
    /// Original factory call on the same resident instance and incoming construction arguments.
    pub factory:Factory,
    /// Original declared-class construction on that same instance and arguments.
    pub declared:Declared,
}
#[cfg(not(native_framework_libcore))]
/// The original Activity's resident factories, callable independently of its local Rc.
pub trait InflationCallbacks: Send + Sync + 'static {
    /// The four-argument Activity factory. None continues the original inflater path.
    fn create_view(&self, _parent: Option<&View<'_>>, _name: Option<&[u16]>,
        _context: Option<&native_view_client::ConstructorContext>,
        _attributes: Option<&native_system_resources_client::XmlParserSdkView>)
        -> Result<Option<Reference>, native_handler_runtime::CallbackFailure> { Ok(None) }

    /// The actual class constructor, including matched and nullable results.
    fn create_declared(this: &Arc<Self>, name: &[u16], context: &native_view_client::ConstructorContext,
        attributes: &native_system_resources_client::XmlParserSdkView)
        -> Result<Option<Option<native_view_client::ViewResult>>, native_handler_runtime::CallbackFailure>;
}

#[cfg(not(native_framework_libcore))]
impl Inflation {
    /// Issues the original resident factory and its inherited virtual-method facts.
    pub fn inherited<T: InflationCallbacks>(instance: Arc<T>) -> Self {
        // API: M:android.app.Activity#onCreateView(android.view.View,String,android.content.Context,android.util.AttributeSet)
        unsafe extern "C" fn retain<T>(data: *const c_void) {
            unsafe { Arc::increment_strong_count(data.cast::<T>()) };
        }
        // API: M:android.app.Activity#onCreateView(android.view.View,String,android.content.Context,android.util.AttributeSet)
        unsafe extern "C" fn release<T>(data: *const c_void) {
            drop(unsafe { Arc::from_raw(data.cast::<T>()) });
        }
        Self {
            struct_size: std::mem::size_of::<Self>() as u32, version: 2,
            instance: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(instance).cast(), retain::<T>, release::<T>,
            )) },
            inherited_resources: true, inherited_theme: true, inherited_apply_theme: true, inherited_legacy: true,
            factory: factory::<T>, declared: declared::<T>,
        }
    }
}

#[cfg(not(native_framework_libcore))]
// API: M:android.app.Activity#onCreateView(android.view.View,String,android.content.Context,android.util.AttributeSet)
unsafe extern "C" fn factory<T: InflationCallbacks>(instance: *const c_void, parent: *const View<'_>,
    name: *const u16, length: usize, context: *const c_void,
    attributes: *const native_system_resources_client::XmlParserSdkView,
    present: *mut bool, output: *mut Reference) -> *mut c_void {
    super::image::invoke(|| {
        let instance = unsafe { &*instance.cast::<T>() };
        let value = unsafe { instance.create_view(parent.as_ref(), super::image::nullable_text(name, length)?,
            context.cast::<native_view_client::ConstructorContext>().as_ref(), attributes.as_ref()) }?;
        let has_value = value.is_some();
        if let Some(value) = value { unsafe { output.write(value) }; }
        unsafe { present.write(has_value) };
        Ok(())
    })
}

#[cfg(not(native_framework_libcore))]
// API: M:android.view.LayoutInflater#createView(String,String,android.util.AttributeSet)
unsafe extern "C" fn declared<T: InflationCallbacks>(instance: *const c_void,
    name: *const u16, length: usize, context: *const c_void,
    attributes: *const native_system_resources_client::XmlParserSdkView,
    matched: *mut bool, present: *mut bool, output: *mut Reference) -> *mut c_void {
    super::image::invoke(|| {
        let name = unsafe { super::image::nullable_text(name, length) }?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let context = unsafe { context.cast::<native_view_client::ConstructorContext>().as_ref() }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let attributes = unsafe { attributes.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let instance = unsafe {
            Arc::increment_strong_count(instance.cast::<T>());
            Arc::from_raw(instance.cast::<T>())
        };
        if let Some(value) = T::create_declared(&instance, name, context, attributes)? {
            unsafe { matched.write(true) };
            if let Some(value) = value {
                unsafe {
                    output.write(value.view().as_reference().clone());
                    present.write(true);
                }
            }
        }
        Ok(())
    })
}
/// Issue the allocating class's owned inflation metadata, or transfer the original CF.
pub type Issue=unsafe extern "C" fn(*mut c_void,*mut Inflation)->*mut c_void;

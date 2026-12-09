// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/View.java
// Copyright (C) 2006 The Android Open Source Project

//! Same original nested View.AccessibilityDelegate object; APPs carry no Frame layout.
use crate::accessibility_delegate_abi as abi;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use super::{declared_fields::DeclaredFields, ViewWeak};
use std::{ffi::c_void,mem::MaybeUninit};

/// Exact AccessibilityDelegate subclass and its allocating Looper's fields.
pub struct AccessibilityDelegateClass<T> {
    name: &'static str,
    fields: DeclaredFields<T>,
}

impl<T: 'static> AccessibilityDelegateClass<T> {
    /// Defines the subclass in the declaring APP image.
    pub const fn new(name: &'static str) -> Self {
        Self { name, fields: DeclaredFields::new() }
    }

    /// Runs the original constructor with the optional enclosing View.
    pub fn for_view(&'static self, fields: T, view: Option<&ViewWeak>)
        -> Result<AccessibilityDelegate, CallbackFailure> {
        self.construct(fields, None, view)
    }

    /// Constructor used by the Activity SDK with the original inward Activity source.
    #[doc(hidden)]
    pub fn for_activity_source(&'static self, fields: T, source: &Reference)
        -> Result<AccessibilityDelegate, CallbackFailure> {
        self.construct(fields, Some(source), None)
    }

    fn construct(&'static self, fields: T, activity: Option<&Reference>, view: Option<&ViewWeak>)
        -> Result<AccessibilityDelegate, CallbackFailure> {
        let name: Vec<u16> = self.name.encode_utf16().collect();
        let declaration = abi::Declaration {
            instance: self.fields.declare(fields),
            class_name: name.as_ptr(),
            class_name_length: name.len(),
            enclosing_activity: activity.map_or(std::ptr::null(), std::ptr::from_ref),
            enclosing_view: view.map_or(std::ptr::null(), |view| std::ptr::from_ref(view.as_metadata())),
        };
        AccessibilityDelegate::construct(Some(&declaration))
    }

    /// Borrows fields on their owner. A different class has no fields of this type.
    pub fn with<R>(&'static self, delegate: &AccessibilityDelegate,
        call: impl FnOnce(Option<&T>) -> Result<R, CallbackFailure>) -> Result<R, CallbackFailure> {
        let instance = delegate.declaring_instance(self.name)?;
        let Some(instance) = instance.as_ref() else { return call(None); };
        let fields = unsafe { self.fields.get(instance) }.ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "same original AccessibilityDelegate class required"))
        })?;
        call(Some(fields))
    }

    /// Tests the actual typed subclass without lending its fields.
    pub fn is_instance(&'static self, delegate: &AccessibilityDelegate)
        -> Result<bool, CallbackFailure> {
        let instance = delegate.declaring_instance(self.name)?;
        Ok(instance.as_ref().is_some_and(|reference| unsafe { self.fields.get(reference) }.is_some()))
    }

    /// Tests whether the delegate supplied this original named declaration.
    pub fn has_declaration(&self, delegate: &AccessibilityDelegate) -> Result<bool, CallbackFailure> {
        Ok(delegate.declaring_instance(self.name)?.is_some())
    }
}

#[derive(Clone)]
/// Complete outward reference to the original delegate and its declaring source.
pub struct AccessibilityDelegate { member:Option<abi::Member>, object:Reference }
#[derive(Clone)]
/// Same delegate's inward field facet, not an independently escaped API root.
pub struct AccessibilityDelegateMember(abi::Member);
impl AccessibilityDelegateMember{
    /// Original inward same-allocation handle for a real strong enclosing
    /// field. It is not a replacement for an outward AccessibilityDelegate API
    /// root and must not be supplied as one to API argument functions.
    pub fn as_reference(&self)->&Reference{self.0.object.as_reference()}
    /// Restores the original source. Fields remain on their allocating Looper.
    pub fn rooted(&self) -> Result<AccessibilityDelegate, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        // The constructor or getter issued this member's matched object and root operation.
        unsafe {
            check((self.0.root)(self.0.object.as_ptr(), output.as_mut_ptr()))?;
            Ok(AccessibilityDelegate { member: Some(self.0.clone()), object: output.assume_init() })
        }
    }
}
impl AccessibilityDelegate{
    /// Original empty Framework base constructor.
    pub fn new() -> Result<Self, CallbackFailure> {
        Self::construct(None)
    }

    fn construct(declaration: Option<&abi::Declaration>) -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_view_accessibility_delegate_sdk_new_v2(
                declaration: *const abi::Declaration, output: *mut abi::Object,
            ) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        let output = unsafe {
            check(native_view_accessibility_delegate_sdk_new_v2(
                declaration.map_or(std::ptr::null(), std::ptr::from_ref), output.as_mut_ptr(),
            ))?;
            output.assume_init()
        };
        Ok(Self { member: Some(output.member), object: output.object })
    }

    /// Only the allocating constructor/getter-issued inward capability is stored
    /// in a real enclosing field. A borrowed callback argument cannot issue it.
    pub fn into_member(self)->AccessibilityDelegateMember{
        AccessibilityDelegateMember(self.member.expect("original declaring constructor issued its member"))
    }
    /// Borrows this same delegate API allocation under its complete outward root.
    pub fn as_reference(&self)->&Reference{&self.object}
    /// # Safety
    /// This borrowed input is the actual callback's same-owner delegate API argument.
    pub unsafe fn from_borrowed(reference:&Reference)->Self{
        Self{member:None,object:reference.clone()}
    }
    fn declaring_instance(&self, expected: &str) -> Result<Option<Reference>, CallbackFailure> {
        // The original constructor and getter issue this immutable metadata with a live lease.
        unsafe {
            let metadata = &*self.object.as_ptr().cast::<abi::Metadata>();
            if metadata.version != 2 || metadata.struct_size != std::mem::size_of::<abi::Metadata>() as u32 {
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                    "AccessibilityDelegate metadata is from another SDK cohort")));
            }
            let actual = if metadata.class_name_length == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(metadata.class_name, metadata.class_name_length)
            };
            if !actual.iter().copied().eq(expected.encode_utf16()) {
                return Ok(None);
            }
            let Some(project) = metadata.declaring_class else { return Ok(None); };
            // The resident declaration checks and lends fields on its actual owner.
            let mut output = MaybeUninit::uninit();
            check(project(self.object.as_ptr(), output.as_mut_ptr()))?;
            Ok(Some(output.assume_init()))
        }
    }
}
impl crate::View<'_> {
    /// Returns this View's original accessibility class on its owner Looper.
    pub fn accessibility_class_name(&self) -> Result<native_spannable_client::CharSequence, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_accessibility_class_name(input: *const Reference, output: *mut Reference) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_view_sdk_accessibility_class_name(self.as_reference(), output.as_mut_ptr()))?;
            Ok(native_spannable_client::CharSequence::from_reference(output.assume_init()))
        }
    }
    /// Returns the original nullable delegate and its constructor-issued member.
    pub fn get_accessibility_delegate(&self) -> Result<Option<AccessibilityDelegate>, CallbackFailure> {
        extern "C" {
            fn native_view_sdk_get_accessibility_delegate_v2(
                view: *const Reference, present: *mut bool, output: *mut abi::Object,
            ) -> *mut c_void;
        }
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        unsafe {
            check(native_view_sdk_get_accessibility_delegate_v2(
                self.as_reference(), &mut present, output.as_mut_ptr(),
            ))?;
            if present {
                let output = output.assume_init();
                Ok(Some(AccessibilityDelegate { member: Some(output.member), object: output.object }))
            } else {
                Ok(None)
            }
        }
    }

    /// Assign the original nullable delegate on this View's owner.
    pub fn set_accessibility_delegate(&self, delegate: Option<&AccessibilityDelegate>)
        -> Result<(), CallbackFailure> {
        self.set_accessibility_delegate_inner(delegate, false)
    }

    /// Call the original superclass assignment for the same View.
    pub fn set_accessibility_delegate_super(&self, delegate: Option<&AccessibilityDelegate>)
        -> Result<(), CallbackFailure> {
        self.set_accessibility_delegate_inner(delegate, true)
    }

    fn set_accessibility_delegate_inner(&self, delegate: Option<&AccessibilityDelegate>, superclass: bool)
        -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_view_sdk_set_accessibility_delegate(
                view: *const Reference, delegate: *const Reference, superclass: bool,
            ) -> *mut c_void;
        }
        unsafe {
            check(native_view_sdk_set_accessibility_delegate(
                self.as_reference(),
                delegate.map_or(std::ptr::null(), |value| value.as_reference()),
                superclass,
            ))
        }
    }
}
unsafe fn check(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(failure))}
}

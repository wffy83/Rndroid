// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! Intent's Android API SDK. APPs retain an opaque original object and never
//! parse URI syntax, keep an extras projection, or link the Intent owner.
use native_application_abi::{Reference, SharedReference};
mod sdk_copy_client;
mod clip_data_sdk;
pub use clip_data_sdk::{ClipData, ClipItem};
use native_handler_runtime::CallbackFailure;
#[path = "sdk_context_class_client.rs"]
mod context_class;
use std::{ffi::c_void, mem::MaybeUninit};
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
mod parcelable_array_abi;
use parcelable_array_abi::ParcelableArrayLoan;

/// A Parcelable extra keeps its original owner and type rather than a serialized copy.
#[derive(Clone, Copy)]
pub enum ParcelableExtra<'a> {
    /// The same mutable Intent issued by the Framework Intent owner.
    Intent(&'a Intent),
    /// A Parcelable issued by its declaring class owner.
    Other(&'a native_bundle_object_client::Parcelable),
}

type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void;
/// SAME mutable Framework Intent allocation; clone preserves object identity.
#[derive(Clone)]
pub struct Intent(SharedReference);
impl Intent {
    /// Creates a Chooser Intent that retains this same target and the optional title.
    pub fn create_chooser(&self, title: Option<&native_spannable_client::CharSequence>)
        -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_intent_sdk_create_chooser(target: *const Reference, title: *const Reference,
                output: *mut Reference) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        let title = title.map_or(std::ptr::null(), |title| std::ptr::from_ref(title.as_reference()));
        complete(unsafe { native_intent_sdk_create_chooser(self.as_reference(), title, output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }

    /// Sets a nullable Parcelable array extra, preserving null slots and original element identity.
    pub fn put_parcelable_array_extra(&self, name: Option<&str>, values: Option<&[Option<ParcelableExtra<'_>>]>)
        -> Result<&Self, CallbackFailure> {
        extern "C" {
            fn native_intent_sdk_put_parcelable_array_extra(intent: *const Reference, name: *const u8,
                name_length: usize, items: *const ParcelableArrayLoan, count: usize, present: bool) -> *mut c_void;
        }
        let (name, length) = name.map_or((std::ptr::null(), 0), |name| (name.as_ptr(), name.len()));
        let items: Vec<_> = values.unwrap_or_default().iter().map(|value| {
            let mut loan = ParcelableArrayLoan { intent: std::ptr::null(), other: std::ptr::null() };
            match value {
                Some(ParcelableExtra::Intent(target)) => loan.intent = target.as_reference(),
                Some(ParcelableExtra::Other(other)) => loan.other = other.as_reference(),
                None => {},
            }
            loan
        }).collect();
        complete(unsafe { native_intent_sdk_put_parcelable_array_extra(self.as_reference(), name, length,
            items.as_ptr(), items.len(), values.is_some()) })?;
        Ok(self)
    }

    /// Original setSourceBounds copies the optional geometry into this Intent.
    pub fn set_source_bounds(&self, bounds: Option<[i32; 4]>) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_intent_sdk_set_source_bounds(intent: *const Reference, bounds: *const i32)
                -> *mut c_void;
        }
        let bounds = bounds.as_ref().map_or(std::ptr::null(), |bounds| bounds.as_ptr());
        complete(unsafe { native_intent_sdk_set_source_bounds(self.0.as_reference(), bounds) })
    }

    /// Writes the original Intent after the caller's typed-object marker.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_intent_sdk_write_to_parcel(intent: *const Reference, parcel: *mut c_void) -> *mut c_void;
        }
        complete(unsafe { native_intent_sdk_write_to_parcel(self.0.as_reference(), parcel.as_native_mut().cast()) })
    }

    /// Original putExtra(String,int) on this same Intent and its original Bundle.
    pub fn put_int_extra(&self, name: &str, value: i32) -> Result<&Self, CallbackFailure> {
        extern "C" {
            fn native_intent_sdk_put_int_extra(intent: *const Reference, name: *const u8,
                length: usize, value: i32) -> *mut c_void;
        }
        complete(unsafe { native_intent_sdk_put_int_extra(self.0.as_reference(), name.as_ptr(), name.len(), value) })?;
        Ok(self)
    }
    /// Original putExtra(String,String) on this same Intent and its original Bundle.
    pub fn put_string_extra(&self, name: &str, value: Option<&[u16]>) -> Result<&Self, CallbackFailure> {
        extern "C" {
            fn native_intent_sdk_put_string_extra(intent: *const Reference, name: *const u8,
                length: usize, value: *const u16, value_length: usize, value_present: bool) -> *mut c_void;
        }
        complete(unsafe { native_intent_sdk_put_string_extra(self.0.as_reference(), name.as_ptr(), name.len(),
            value.map_or(std::ptr::null(), <[u16]>::as_ptr), value.map_or(0, <[u16]>::len), value.is_some()) })?;
        Ok(self)
    }
    /// Original putExtra(String,boolean) on this same Intent and its original Bundle.
    pub fn put_boolean_extra(&self, name: &str, value: bool) -> Result<&Self, CallbackFailure> {
        extern "C" {
            fn native_intent_sdk_put_boolean_extra(intent: *const Reference, name: *const u8,
                length: usize, value: bool) -> *mut c_void;
        }
        complete(unsafe { native_intent_sdk_put_boolean_extra(self.0.as_reference(), name.as_ptr(), name.len(), value) })?;
        Ok(self)
    }
    /// Reads an original boolean extra, using default for a missing or wrong-type value.
    pub fn get_boolean_extra(&self, name: &str, default: bool) -> Result<bool, CallbackFailure> {
        extern "C" {
            fn native_intent_sdk_get_boolean_extra(intent: *const Reference, name: *const u8,
                length: usize, default: bool, output: *mut bool) -> *mut c_void;
        }
        let mut output = default;
        complete(unsafe { native_intent_sdk_get_boolean_extra(self.0.as_reference(), name.as_ptr(), name.len(), default, &mut output) })?;
        Ok(output)
    }
    /// Original getStringExtra for the actual constant-name String operands.
    /// Returned String units remain lossless; the SDK does not parse extras.
    pub fn get_string_extra(&self,name:Option<&str>)->Result<Option<Vec<u16>>,CallbackFailure>{
        extern "C"{fn native_intent_sdk_get_string_extra(reference:*const Reference,name:*const u8,
            length:usize,present:bool,context:*mut c_void,receive:TextReceiver)->*mut c_void;}
        let mut value=None;
        complete(unsafe{native_intent_sdk_get_string_extra(self.0.as_reference(),name.map_or(std::ptr::null(),str::as_ptr),
            name.map_or(0,str::len),name.is_some(),(&mut value as *mut Option<Vec<u16>>).cast(),receive_text)})?;
        Ok(value)
    }
    /// Original Intent(String), not the String/Uri overload with a fake Uri.
    pub fn new_action(action: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        extern "C" { fn native_intent_sdk_new_action(action: *const u16, length: usize,
            present: bool, output: *mut Reference) -> *mut c_void; }
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_intent_sdk_new_action(action.map_or(std::ptr::null(), <[u16]>::as_ptr),
            action.map_or(0, <[u16]>::len), action.is_some(), output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }
    /// Original same Intent setPackage with its selector/null/error prefix.
    pub fn set_package(&self, package: Option<&[u16]>) -> Result<&Self, CallbackFailure> {
        extern "C" { fn native_intent_sdk_set_package(receiver: *const Reference,
            package: *const u16, length: usize, present: bool) -> *mut c_void; }
        complete(unsafe { native_intent_sdk_set_package(self.0.as_reference(),
            package.map_or(std::ptr::null(), <[u16]>::as_ptr), package.map_or(0, <[u16]>::len),
            package.is_some()) })?;
        Ok(self)
    }
    /// Adopts the exact original object transferred by its canonical Intent
    /// API producer. No copy, parser or independent value state is created.
    /// # Safety
    /// value transfers one owned reference from this same-version allocating
    /// Intent owner, whose resident operations remain loaded through release.
    pub unsafe fn from_owned_reference(value: Reference) -> Self {
        // The original SDK owns Arc<Mutex<Utf16Intent>>.
        Self(unsafe { SharedReference::from_owned(value) })
    }
    /// Original empty constructor.
    pub fn new() -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_intent_sdk_new(output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }
    /// Original Intent(String,Uri), retaining the SAME nullable Uri object.
    pub fn new_action_data(action: Option<&[u16]>, uri: Option<&native_uri_client::Uri>)
        -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_intent_sdk_new_action_data(
            action.map_or(std::ptr::null(), <[u16]>::as_ptr), action.map_or(0, <[u16]>::len),
            action.is_some(), uri.map_or(std::ptr::null(), |uri| uri.as_reference() as *const native_uri_client::UriReference),
            output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }
    /// Original ArraySet mutation returns this same Intent, not an APP set.
    pub fn add_category(&self, category: Option<&[u16]>) -> Result<&Self, CallbackFailure> {
        complete(unsafe { native_intent_sdk_add_category(self.0.as_reference(),
            category.map_or(std::ptr::null(), <[u16]>::as_ptr), category.map_or(0, <[u16]>::len),
            category.is_some()) })?;
        Ok(self)
    }
    /// Original nullable ComponentName field store, preserving object identity.
    pub fn set_component(&self, component: Option<&native_component_name_sdk::ComponentName>)
        -> Result<&Self, CallbackFailure> {
        complete(unsafe { native_intent_sdk_set_component(self.0.as_reference(),
            component.map_or(std::ptr::null(), |component| component.as_reference() as *const Reference)) })?;
        Ok(self)
    }
    /// Original makeMainActivity with the SAME nullable component allocation.
    pub fn make_main_activity(component: Option<&native_component_name_sdk::ComponentName>)
        -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_intent_sdk_make_main_activity(component.map_or(
            std::ptr::null(), |value| value.as_reference()), output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }
    /// Original main/launcher Intent with its own selector. The action may be
    /// null; a null selector category throws at the original addCategory call.
    pub fn make_main_selector_activity(action: Option<&[u16]>, category: Option<&[u16]>)
        -> Result<Self, CallbackFailure> {
        extern "C" {
            fn native_intent_sdk_make_main_selector_activity(action: *const u16,
                action_length: usize, action_present: bool, category: *const u16,
                category_length: usize, category_present: bool, output: *mut Reference)
                -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_intent_sdk_make_main_selector_activity(
            action.map_or(std::ptr::null(), <[u16]>::as_ptr), action.map_or(0, <[u16]>::len),
            action.is_some(), category.map_or(std::ptr::null(), <[u16]>::as_ptr),
            category.map_or(0, <[u16]>::len), category.is_some(), output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }
    /// Original parseUri, including checked URISyntaxException and unmodified
    /// unchecked numeric failures, with all values retained in Framework.
    pub fn parse_uri(value: Option<&[u16]>, flags: i32) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_intent_sdk_parse_uri(value.map_or(std::ptr::null(), <[u16]>::as_ptr),
            value.map_or(0, <[u16]>::len), value.is_some(), flags, output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }
    /// Original retained reference for other Android API arguments, not a Rust ABI loan.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
    /// Retains the SAME ComponentName field; null is not an empty component.
    pub fn get_component(&self) -> Result<Option<native_component_name_sdk::ComponentName>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        let mut found = false;
        complete(unsafe { native_intent_sdk_get_component(self.0.as_reference(), output.as_mut_ptr(), &mut found) })?;
        Ok(if found { Some(unsafe { native_component_name_sdk::ComponentName::from_owned_reference(
            output.assume_init()) }) } else { None })
    }
    /// Original nullable explicit package String.
    pub fn get_package(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.read_text(native_intent_sdk_get_package)
    }
    /// Original nullable action String.
    pub fn get_action(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.read_text(native_intent_sdk_get_action)
    }
    fn read_text(&self, read: unsafe extern "C" fn(*const Reference, *mut c_void, TextReceiver)
        -> *mut c_void) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let mut output = None;
        complete(unsafe { read(self.0.as_reference(), (&mut output as *mut Option<Vec<u16>>).cast(), receive_text) })?;
        Ok(output)
    }
    /// Original hasCategory on the owner's actual category set.
    pub fn has_category(&self, category: Option<&[u16]>) -> Result<bool, CallbackFailure> {
        let mut output = false;
        complete(unsafe { native_intent_sdk_has_category(self.0.as_reference(),
            category.map_or(std::ptr::null(), <[u16]>::as_ptr), category.map_or(0, <[u16]>::len),
            category.is_some(), &mut output) })?;
        Ok(output)
    }
    /// Original getCategories nullable field test without inventing a Set copy.
    pub fn has_categories(&self)->Result<bool,CallbackFailure>{
        let mut present=false;
        complete(unsafe{native_intent_sdk_categories_present(self.0.as_reference(),&mut present)})?;
        Ok(present)
    }
    /// Original public flags value.
    pub fn flags(&self) -> Result<i32, CallbackFailure> {
        let mut value = 0;
        complete(unsafe { native_intent_sdk_get_flags(self.0.as_reference(), &mut value) })?;
        Ok(value)
    }
    /// Original fluent mutation returns this SAME object.
    pub fn add_flags(&self, flags: i32) -> Result<&Self, CallbackFailure> {
        complete(unsafe { native_intent_sdk_add_flags(self.0.as_reference(), flags) })?;
        Ok(self)
    }
    /// Original fluent setFlags on this object, not a reconstructed launch Intent.
    pub fn set_flags(&self, flags: i32) -> Result<&Self, CallbackFailure> {
        complete(unsafe { native_intent_sdk_set_flags(self.0.as_reference(), flags) })?;
        Ok(self)
    }
    /// Original selected toUri(0), preserving this object's complete paired
    /// fields. Nonzero URI flags and positive Bundle traversal are not faked.
    pub fn to_uri(&self,flags:i32)->Result<Vec<u16>,CallbackFailure>{
        let mut value=None;
        complete(unsafe{native_intent_sdk_to_uri(self.0.as_reference(),flags,
            (&mut value as *mut Option<Vec<u16>>).cast(),receive_text)})?;
        Ok(value.expect("paired original Intent.toUri nonnull String"))
    }
}
fn complete(cause: *mut c_void) -> Result<(), CallbackFailure> {
    if cause.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(cause) }) }
}
// API: M:android.content.Intent#getAction()
unsafe extern "C" fn receive_text(context: *mut c_void, value: *const u16,
    length: usize, present: bool) -> *mut c_void {
    if !present { return std::ptr::null_mut(); }
    let mut result = Vec::new();
    if result.try_reserve_exact(length).is_err() {
        return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
    }
    if length != 0 { result.extend_from_slice(std::slice::from_raw_parts(value, length)); }
    *context.cast::<Option<Vec<u16>>>() = Some(result);
    std::ptr::null_mut()
}
extern "C" {
    fn native_intent_sdk_categories_present(reference:*const Reference,output:*mut bool)->*mut c_void;
    fn native_intent_sdk_to_uri(reference:*const Reference,flags:i32,context:*mut c_void,
        receive:TextReceiver)->*mut c_void;
    fn native_intent_sdk_new(output: *mut Reference) -> *mut c_void;
    fn native_intent_sdk_new_action_data(action: *const u16, length: usize, present: bool,
        uri: *const native_uri_client::UriReference, output: *mut Reference) -> *mut c_void;
    fn native_intent_sdk_add_category(reference: *const Reference, category: *const u16,
        length: usize, present: bool) -> *mut c_void;
    fn native_intent_sdk_set_component(reference: *const Reference, component: *const Reference) -> *mut c_void;
    fn native_intent_sdk_make_main_activity(component: *const Reference, output: *mut Reference) -> *mut c_void;
    fn native_intent_sdk_parse_uri(value: *const u16, length: usize, present: bool,
        flags: i32, output: *mut Reference) -> *mut c_void;
    fn native_intent_sdk_get_component(reference: *const Reference,
        output: *mut Reference, found: *mut bool) -> *mut c_void;
    fn native_intent_sdk_get_package(reference: *const Reference, context: *mut c_void,
        receive: TextReceiver) -> *mut c_void;
    fn native_intent_sdk_get_action(reference: *const Reference, context: *mut c_void,
        receive: TextReceiver) -> *mut c_void;
    fn native_intent_sdk_has_category(reference: *const Reference, value: *const u16,
        length: usize, present: bool, output: *mut bool) -> *mut c_void;
    fn native_intent_sdk_get_flags(reference: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_intent_sdk_add_flags(reference: *const Reference, flags: i32) -> *mut c_void;
    fn native_intent_sdk_set_flags(reference: *const Reference, flags: i32) -> *mut c_void;
}

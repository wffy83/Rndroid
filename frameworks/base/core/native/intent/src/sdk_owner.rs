// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Intent API reference transport. State and parsing remain in the
//! existing Intent owner; API clones retain the SAME mutable object.

#[cfg(not(native_framework_libcore))]
extern crate self as native_intent_sdk_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_array_set;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle;
#[cfg(not(native_framework_libcore))]
extern crate native_bundle_object;
#[cfg(not(native_framework_libcore))]
extern crate native_component_name_sdk_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_intent;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;
#[cfg(not(native_framework_libcore))]
extern crate native_uri;
#[cfg(not(native_framework_libcore))]
extern crate native_xml;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
#[path = "sdk_context_class.rs"]
mod context_class;
pub use context_class::component_constructor_text;
mod parse_uri;
mod uri_utf16;
pub use parse_uri::{parse_uri,Utf16Intent};
pub use uri_utf16::to_uri_zero;
use std::{ffi::c_void, sync::{Arc, Mutex}};
mod parse_xml;
mod persisted_xml;
pub use persisted_xml::{restore_persisted_xml, save_persisted_xml};
mod sdk_copy_owner;
#[cfg(native_framework_libcore)]
mod chooser;
#[cfg(native_framework_libcore)]
pub(crate) use chooser::EXTRA_INTENT_UNITS;
#[cfg(native_framework_libcore)]
mod clip_data_sdk_owner;
#[cfg(native_framework_libcore)]
mod parcelable_array_abi;
#[cfg(native_framework_libcore)]
mod stream_migration;
#[cfg(native_framework_libcore)]
pub(crate) use stream_migration::migrate_for_launch;
pub use sdk_copy_owner::copy_original;
pub use crate::native_intent::{component_reference::ComponentReference, Utf16ComponentName};
pub use parse_xml::parse_intent_xml;
type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void;

/// # Safety
/// The Intent and the optional four Rect coordinates are borrowed for the call.
// API: M:android.content.Intent#setSourceBounds(android.graphics.Rect)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_set_source_bounds(intent: *const Reference,
    bounds: *const i32) -> *mut c_void {
    let result = (|| {
        let intent = loan(intent)?;
        let value = bounds.cast::<[i32; 4]>().as_ref().map(|&[left, top, right, bottom]|
            crate::native_rect::Rect { left, top, right, bottom });
        intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_bounds = value;
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Writes this original Intent using the shared Parcelable implementation.
/// # Safety
/// `intent` and the writable Parcel stay live through the call.
// API: M:android.content.Intent#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_write_to_parcel(intent: *const Reference,
    parcel: *mut c_void) -> *mut c_void {
    use binder::binder_impl::BorrowedParcel;
    let result = (|| {
        let mut parcel = BorrowedParcel::from_raw(parcel.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let intent = loan(intent)?;
        let value = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        write_original_intent(&value, &mut parcel)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

pub(crate) fn write_original_intent(intent: &Utf16Intent, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
    -> Result<(), CallbackFailure> {
    write_body(intent, parcel)
}

thread_local! {
    static INTENT_WRITE_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

struct IntentWriteDepth;

impl IntentWriteDepth {
    fn enter() -> Result<Self, CallbackFailure> {
        INTENT_WRITE_DEPTH.with(|slot| {
            let depth = slot.get();
            if depth >= crate::native_intent::PARCEL_NESTING_LIMIT {
                return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &"Intent nesting exceeds the Parcel limit".encode_utf16().collect::<Vec<_>>())));
            }
            slot.set(depth + 1);
            Ok(Self)
        })
    }
}

impl Drop for IntentWriteDepth {
    fn drop(&mut self) {
        INTENT_WRITE_DEPTH.with(|slot| slot.set(slot.get() - 1));
    }
}

fn write_body(intent: &Utf16Intent, parcel: &mut binder::binder_impl::BorrowedParcel<'_>)
    -> Result<(), CallbackFailure> {
    use native_binder_death::{failure::status_to_callback_failure as failure,
        proxy::{write_int, write_string16, write_string8_utf16}};
    // Bundle's ordinary Parcelable writer can reenter here with the nested target.
    let _depth = IntentWriteDepth::enter()?;
    let value = &intent.value;
    write_string8_utf16(parcel, value.action.as_deref()).map_err(failure)?;
    if let Some(uri) = &value.data_uri {
        uri.write_to_parcel(parcel).map_err(failure)?;
    } else {
        write_int(parcel, 0).map_err(failure)?;
    }
    write_string8_utf16(parcel, value.mime_type.as_deref()).map_err(failure)?;
    write_string8_utf16(parcel, value.identifier.as_deref()).map_err(failure)?;
    write_int(parcel, value.flags as i32).map_err(failure)?;
    write_string8_utf16(parcel, value.package_name.as_deref()).map_err(failure)?;
    if let Some(component) = &value.component {
        component.write_to_parcel(parcel)?;
    } else {
        write_string16(parcel, None).map_err(failure)?;
    }
    write_int(parcel, i32::from(intent.source_bounds.is_some())).map_err(failure)?;
    if let Some(bounds) = intent.source_bounds {
        for coordinate in [bounds.left, bounds.top, bounds.right, bounds.bottom] {
            write_int(parcel, coordinate).map_err(failure)?;
        }
    }
    let count = i32::try_from(value.categories.len()).map_err(CallbackFailure::new)?;
    write_int(parcel, count).map_err(failure)?;
    for category in value.categories.iter() {
        write_string8_utf16(parcel, Some(category)).map_err(failure)?;
    }
    write_int(parcel, i32::from(intent.selector.is_some())).map_err(failure)?;
    if let Some(selector) = intent.selector.as_deref() { write_body(selector, parcel)?; }
    #[cfg(native_framework_libcore)]
    {
        write_int(parcel, i32::from(intent.clip_data.is_some())).map_err(failure)?;
        if let Some(clip) = &intent.clip_data {
            clip.write(parcel, write_body)?;
        }
    }
    #[cfg(not(native_framework_libcore))]
    write_int(parcel, 0).map_err(failure)?;
    write_int(parcel, intent.content_user_hint).map_err(failure)?;
    crate::native_bundle_object::BundleReference::write_nullable(parcel, intent.extras.as_ref())?;
    write_int(parcel, i32::from(intent.original_intent.is_some())).map_err(failure)?;
    if let Some(original) = intent.original_intent.as_deref() { write_body(original, parcel)?; }
    Ok(())
}

/// Attach an original integer extra via the same lazy extras Bundle.
/// # Safety
/// A live Intent reference and the key's UTF-8 byte span are borrowed until return.
// API: M:android.content.Intent#putExtra(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_put_int_extra(reference: *const Reference, name: *const u8,
    length: usize, value: i32) -> *mut c_void {
    let result = (|| {
        let intent = loan(reference)?;
        let key = std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, length));
        let bundle = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .extras.get_or_insert_with(crate::native_bundle_object::BundleReference::new).clone();
        bundle.put_int(Some(key), value)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Attach an original String extra via the same lazy extras Bundle; a null value is kept.
/// # Safety
/// A live Intent reference, the key's UTF-8 span and the value's UTF-16 span are borrowed.
// API: M:android.content.Intent#putExtra(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_put_string_extra(reference: *const Reference, name: *const u8,
    length: usize, value: *const u16, value_length: usize, value_present: bool) -> *mut c_void {
    let result = (|| {
        let intent = loan(reference)?;
        let key = std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, length));
        let value = value_present.then(|| if value_length == 0 { &[][..] }
            else { std::slice::from_raw_parts(value, value_length) });
        let bundle = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .extras.get_or_insert_with(crate::native_bundle_object::BundleReference::new).clone();
        bundle.put_string(Some(key), value)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Attach an original boolean extra via the same lazy extras Bundle.
/// # Safety
/// A live Intent reference and the key's UTF-8 byte span are borrowed until return.
// API: M:android.content.Intent#putExtra(String,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_put_boolean_extra(reference: *const Reference, name: *const u8,
    length: usize, value: bool) -> *mut c_void {
    let result = (|| {
        let intent = loan(reference)?;
        let key = std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, length));
        let bundle = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .extras.get_or_insert_with(crate::native_bundle_object::BundleReference::new).clone();
        bundle.put_boolean(Some(key), value)
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original getStringExtra for the selected constant-name String operands.
/// The original Bundle handles nullable/type warning/unparcel outside Intent's
/// short field loan; no APP extras projection or selector fallback is used.
/// # Safety
/// Present name is a valid UTF-8 String loan from this SDK; value output stays
/// UTF-16, including any unpaired units in the original Bundle String.
// API: M:android.content.Intent#getStringExtra(String)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_get_string_extra(reference:*const Reference,name:*const u8,
    length:usize,present:bool,context:*mut c_void,receive:TextReceiver)->*mut c_void{
    let result=(||{let intent=loan(reference)?;
        let extras=intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extras.clone();
        let name=if !present{None}else if length==0{Some("")}else{
            Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(name,length)))};
        match extras{None=>Ok(None),Some(extras)=>extras.get_string_nullable(name)}
    })();
    match result{Ok(value)=>receive(context,value.as_ref().map_or(std::ptr::null(),|value|value.as_ptr()),
        value.as_ref().map_or(0,|value|value.len()),value.is_some()),Err(cause)=>cause.into_owned_handle()}
}
/// # Safety
/// Original Intent, UTF-8 key and writable result remain live through the call.
// API: M:android.content.Intent#getBooleanExtra(String,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_get_boolean_extra(reference: *const Reference, name: *const u8,
    length: usize, default: bool, output: *mut bool) -> *mut c_void {
    let result = (|| {
        let intent = unsafe { loan(reference)? };
        let extras = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extras.clone();
        let key = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, length)) };
        let value = extras.as_ref().map_or(Ok(default), |extras| extras.get_boolean(key, default))?;
        unsafe { output.write(value); }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: M:android.content.Intent#parseUri(String,int)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Mutex<Utf16Intent>>());
}
// API: M:android.content.Intent#parseUri(String,int)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Mutex<Utf16Intent>>()));
}
/// Publishes this same original Intent allocation for a platform owner's
/// typed construction. APPs use only its Android API C reference protocol.
pub fn reference(value: Utf16Intent) -> Reference {
    issued_reference(Arc::new(Mutex::new(value)))
}

fn issued_reference(value: Arc<Mutex<Utf16Intent>>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain, release, native_application_abi::ReferenceClass::INTENT) }
}

/// Activity.onNewIntent receives Instrumentation's fresh Intent copy. Keep the
/// delivered lazy Bundle and Binder handles when promoting the transport value.
pub fn copy_delivered_intent(source: &crate::native_intent::ParcelledIntent)
    -> Result<Reference, CallbackFailure> {
    Ok(reference(copy_delivered_value(source)?))
}

pub(crate) fn copy_delivered_value(source: &crate::native_intent::ParcelledIntent)
    -> Result<Utf16Intent, CallbackFailure> {
    fn copy(source: &crate::native_intent::ParcelledIntent) -> Result<Utf16Intent, CallbackFailure> {
        let value = &source.value;
        let mut categories = parse_uri::Utf16Categories::default();
        for category in value.categories.iter() {
            categories.try_add(category.to_utf16_vec())?;
        }
        let component = value.component.as_ref().map(|name| {
            let name = Utf16ComponentName::from_utf16(name.package_name().to_utf16_vec(),
                name.class_name().to_utf16_vec());
            ComponentReference::from_utf16_name(&name)
        });
        #[cfg(native_framework_libcore)]
        let kind = if source.data_uri_type == 0 { 1 } else { source.data_uri_type };
        #[cfg(native_framework_libcore)]
        let data_uri = value.data_uri.as_ref().map(|uri|
            crate::native_uri::Uri::from_parcel_spelling(kind, uri.to_utf16_vec()))
            .transpose().map_err(crate::native_binder_failure_sdk::status_to_callback_failure)?.map(Arc::new);
        #[cfg(not(native_framework_libcore))]
        let data_uri = match (value.data_uri.as_ref(), source.data_uri_type) {
            (None, _) => None,
            (Some(uri), 1) => Some(Arc::new(crate::native_uri::Uri::parse(&uri.to_utf16_vec()))),
            (Some(_), _) => return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "delivered Intent structured Uri representation"))),
        };
        Ok(Utf16Intent {
            value: crate::native_intent::Intent {
                action: value.action.as_deref().map(native_utf16::EncodeUtf16::to_utf16_vec),
                mime_type: value.mime_type.as_deref().map(native_utf16::EncodeUtf16::to_utf16_vec),
                identifier: value.identifier.as_deref().map(native_utf16::EncodeUtf16::to_utf16_vec),
                package_name: value.package_name.as_deref().map(native_utf16::EncodeUtf16::to_utf16_vec),
                data_uri, component, categories, flags: value.flags, data: value.data.clone(),
                ..Default::default()
            },
            data_uri_type: source.data_uri_type,
            source_bounds: source.source_bounds.clone(),
            selector: source.selector.as_deref().map(copy).transpose()?.map(Box::new),
            #[cfg(native_framework_libcore)]
            clip_data: source.clip_data.as_ref().map(|clip| clip.map_intents(copy))
                .transpose()?.map(Arc::new),
            content_user_hint: source.content_user_hint,
            extras: source.extras.clone().map(crate::native_bundle_object::BundleReference::from_parcelled),
            original_intent: source.original_intent.as_deref().map(copy).transpose()?.map(Box::new),
            originated_from_parcel: source.originated_from_parcel,
            local_flags: source.local_flags,
        })
    }
    copy(source)
}
/// Retains this SAME original Intent for a platform owner's typed call.
/// # Safety
/// reference is a live synchronous API loan. APPs never call this Rust interface.
pub unsafe fn original(reference: &Reference) -> Result<Arc<Mutex<Utf16Intent>>, CallbackFailure> {
    if !reference.has_class(native_application_abi::ReferenceClass::INTENT) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "Intent reference has another allocating issuer")));
    }
    let data = reference.as_ptr().cast::<Mutex<Utf16Intent>>();
    Arc::increment_strong_count(data);
    Ok(Arc::from_raw(data))
}
unsafe fn loan(reference: *const Reference) -> Result<Arc<Mutex<Utf16Intent>>, CallbackFailure> {
    original(reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
}
unsafe fn input<'a>(value: *const u16, length: usize, present: bool) -> Option<&'a [u16]> {
    present.then(|| if length == 0 { &[] } else { std::slice::from_raw_parts(value, length) })
}
/// Original Intent() empty constructor.
/// # Safety
/// output receives one owned API reference on success only.
// API: C:android.content.Intent#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_new(output: *mut Reference) -> *mut c_void {
    output.write(reference(Utf16Intent::default()));
    std::ptr::null_mut()
}
/// Original Intent(String), with setAction's nullable immutable String field.
/// # Safety
/// action is a nullable synchronous String loan; output is exclusive storage.
// API: C:android.content.Intent#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_new_action(action: *const u16, length: usize,
    present: bool, output: *mut Reference) -> *mut c_void {
    let mut value = Utf16Intent::default();
    value.value.action = input(action, length, present).map(<[u16]>::to_vec);
    output.write(reference(value)); std::ptr::null_mut()
}
/// Original setPackage: selector rejection precedes assigning this same field.
/// # Safety
/// receiver and nullable String loan are retained through the synchronous call.
// API: M:android.content.Intent#setPackage(String)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_set_package(receiver: *const Reference,
    package: *const u16, length: usize, present: bool) -> *mut c_void {
    (|| -> Result<(), CallbackFailure> {
        let value = loan(receiver)?;
        let mut value = value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if present && value.selector.is_some() {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Can't set package name when selector is already set".to_utf16_vec())));
        }
        value.value.package_name = input(package, length, present).map(<[u16]>::to_vec);
        Ok(())
    })().err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original Intent(String,Uri): setAction precedes retaining the same nullable
/// Uri. No URI text round-trip or reparsing substitutes for its object.
/// # Safety
/// Input strings/Uri borrow their canonical owners; output is exclusive storage.
// API: C:android.content.Intent#<init>(String,android.net.Uri)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_new_action_data(action: *const u16,
    length: usize, present: bool, uri: *const native_uri_abi::UriReference,
    output: *mut Reference) -> *mut c_void {
    let mut value = Utf16Intent::default();
    value.value.action = input(action, length, present).map(<[u16]>::to_vec);
    value.value.data_uri = uri.as_ref().map(|uri| crate::native_uri::retain_reference(uri));
    value.value.data.has_uri = value.value.data_uri.is_some();
    output.write(reference(value));
    std::ptr::null_mut()
}
/// Original addCategory on this same ArraySet; null throws at String.intern.
/// # Safety
/// Reference and optional String loan are live through this invocation.
// API: M:android.content.Intent#addCategory(String)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_add_category(reference: *const Reference,
    category: *const u16, length: usize, present: bool) -> *mut c_void {
    let result = (|| {
        let intent = loan(reference)?;
        intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .value.categories.ensure_allocated();
        let category = input(category, length, present)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.to_vec();
        intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.categories.try_add(category)?;
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original setComponent stores the same immutable ComponentName allocation.
/// # Safety
/// Both references are synchronous canonical API loans; null clears the field.
// API: M:android.content.Intent#setComponent(android.content.ComponentName)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_set_component(reference: *const Reference,
    component: *const Reference) -> *mut c_void {
    let result = (|| {
        let intent = loan(reference)?;
        let component = component.as_ref().map(|component|
            crate::native_intent::component_reference::ComponentReference::from_borrowed_reference(component)).transpose()?;
        let retired = std::mem::replace(&mut intent.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner).value.component, component);
        drop(retired);
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original static main-activity factory retains the supplied original ComponentName.
/// # Safety
/// Nullable component is borrowed through return; output receives one owned Intent.
// API: M:android.content.Intent#makeMainActivity(android.content.ComponentName)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_make_main_activity(component: *const Reference,
    output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let component = component.as_ref().map(|component|
            crate::native_intent::component_reference::ComponentReference::from_borrowed_reference(component)).transpose()?;
        let mut value = Utf16Intent::default();
        value.value.action = Some("android.intent.action.MAIN".to_utf16_vec());
        value.value.categories.try_add("android.intent.category.LAUNCHER".to_utf16_vec())?;
        value.value.component = component;
        output.write(reference(value));
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original makeMainSelectorActivity: the outer main/launcher Intent and its
/// owned selector use the same fields and serializer as every other Intent.
/// # Safety
/// Nullable String units are synchronous loans; output is written on success.
// API: M:android.content.Intent#makeMainSelectorActivity(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_make_main_selector_activity(action: *const u16,
    action_length: usize, action_present: bool, category: *const u16,
    category_length: usize, category_present: bool, output: *mut Reference) -> *mut c_void {
    let result = (|| {
        let mut value = Utf16Intent::default();
        value.value.action = Some("android.intent.action.MAIN".to_utf16_vec());
        value.value.categories.try_add("android.intent.category.LAUNCHER".to_utf16_vec())?;
        let mut selector = Utf16Intent::default();
        selector.value.action = input(action, action_length, action_present).map(<[u16]>::to_vec);
        selector.value.categories.ensure_allocated();
        selector.value.categories.try_add(input(category, category_length, category_present)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.to_vec())?;
        value.selector = Some(Box::new(selector));
        output.write(reference(value));
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original Intent.parseUri, preserving its checked/unchecked failure object.
/// # Safety
/// Input units are borrowed synchronously; output is initialized only on success.
// API: M:android.content.Intent#parseUri(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_parse_uri(value: *const u16, length: usize,
    present: bool, flags: i32, output: *mut Reference) -> *mut c_void {
    match parse_uri(input(value, length, present), flags) {
        Ok(value) => { output.write(reference(value)); std::ptr::null_mut() },
        Err(cause) => cause.into_owned_handle(),
    }
}

/// Original toUri(0) on this same Intent. Other URI-scheme flags stay explicit
/// unpaired instead of being ignored by the selected no-scheme caller.
/// # Safety
/// The Intent and synchronous UTF-16 receiver remain retained through return.
// API: M:android.content.Intent#toUri(int)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_to_uri(reference:*const Reference,flags:i32,
    context:*mut c_void,receive:TextReceiver)->*mut c_void {
    let result=(||{
        let intent=loan(reference)?;
        if flags!=0{return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "Intent.toUri nonzero URI-scheme flags are not paired")));}
        let text=to_uri_zero(&intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner))?;
        let result=receive(context,text.as_ptr(),text.len(),true);
        if result.is_null(){Ok(())}else{Err(CallbackFailure::from_owned_handle(result))}
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Original ComponentName field; success returns the SAME immutable allocation.
/// # Safety
/// reference is retained through this call; output is written only when found is true.
// API: M:android.content.Intent#getComponent()
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_get_component(reference: *const Reference,
    output: *mut Reference, found: *mut bool) -> *mut c_void {
    found.write(false);
    let result = (|| {
        let intent = loan(reference)?;
        let component = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .value.component.clone();
        if let Some(component) = component {
            output.write(crate::native_component_name_sdk_owner::reference(component));
            found.write(true);
        }
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe fn read_text(reference: *const Reference, package: bool, context: *mut c_void,
    receive: TextReceiver) -> *mut c_void {
    match loan(reference) {
        Ok(intent) => {
            let value = {
                let intent = intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if package { intent.value.package_name.clone() } else { intent.value.action.clone() }
            };
            // No storage lock crosses the APP receiver or its failure/release.
            receive(context, value.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()),
                value.as_ref().map_or(0, Vec::len), value.is_some())
        },
        Err(cause) => cause.into_owned_handle(),
    }
}
/// Original nullable action String field.
/// # Safety
/// reference/context/receiver remain valid through synchronous completion.
// API: M:android.content.Intent#getAction()
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_get_action(reference: *const Reference,
    context: *mut c_void, receive: TextReceiver) -> *mut c_void {
    read_text(reference, false, context, receive)
}
/// Original nullable explicit package String field.
/// # Safety
/// Same retained reference and synchronous receiver contract as getAction.
// API: M:android.content.Intent#getPackage()
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_get_package(reference: *const Reference,
    context: *mut c_void, receive: TextReceiver) -> *mut c_void {
    read_text(reference, true, context, receive)
}
/// Original exact String category membership, without exporting a copied Set.
/// # Safety
/// reference, key and output are synchronous loans.
// API: M:android.content.Intent#hasCategory(String)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_has_category(reference: *const Reference,
    value: *const u16, length: usize, present: bool, output: *mut bool) -> *mut c_void {
    let result = (|| {
        let intent = loan(reference)?;
        let value = input(value, length, present);
        let found = value.map_or(false, |value| intent.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).value.categories.contains(value));
        output.write(found);
        Ok::<_, CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Original getCategories nullable result, for this caller's null-only test.
/// # Safety
/// The original Intent is retained and output is exclusive on success.
// API: M:android.content.Intent#getCategories()
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_categories_present(reference:*const Reference,output:*mut bool)->*mut c_void{
    match loan(reference){
        Ok(intent)=>{output.write(intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .value.categories.is_present());std::ptr::null_mut()},
        Err(original)=>original.into_owned_handle(),
    }
}
/// Original public flags value from this SAME Intent.
/// # Safety
/// reference is live and output receives an int on success only.
// API: M:android.content.Intent#getFlags()
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_get_flags(reference: *const Reference,
    output: *mut i32) -> *mut c_void {
    match loan(reference) {
        Ok(intent) => { output.write(intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .value.flags as i32); std::ptr::null_mut() },
        Err(cause) => cause.into_owned_handle(),
    }
}
/// Original bitwise flags update, without allocating another Intent.
/// # Safety
/// The original API reference remains live through this call.
// API: M:android.content.Intent#addFlags(int)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_add_flags(reference: *const Reference,
    flags: i32) -> *mut c_void {
    match loan(reference) {
        Ok(intent) => { intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .value.flags |= flags as u32; std::ptr::null_mut() },
        Err(cause) => cause.into_owned_handle(),
    }
}
/// Original setFlags replaces bits on the same object.
/// # Safety
/// reference remains retained through this field assignment.
// API: M:android.content.Intent#setFlags(int)
#[no_mangle]
pub unsafe extern "C" fn native_intent_sdk_set_flags(reference: *const Reference,
    flags: i32) -> *mut c_void {
    match loan(reference) {
        Ok(intent) => { intent.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .value.flags = flags as u32; std::ptr::null_mut() },
        Err(cause) => cause.into_owned_handle(),
    }
}

/// Original resolved fields on the canonical Intent, with no data URI projection.
pub fn canonical_match_value(input: &Utf16Intent, component: Option<crate::native_intent::ComponentName>)
    -> Result<crate::native_intent::Intent, CallbackFailure> {
    fn text(value: Option<&[u16]>) -> Result<Option<String>, CallbackFailure> {
        value.map(|value| String::from_utf16(value).map_err(|_| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "Context service AIDL String wire cannot encode these original UTF16 units")))).transpose()
    }
    Ok(crate::native_intent::Intent {
        action: text(input.value.action.as_deref())?, data_uri: None,
        mime_type: text(input.value.mime_type.as_deref())?, identifier: text(input.value.identifier.as_deref())?,
        package_name: text(input.value.package_name.as_deref())?, component, categories: Default::default(),
        flags: input.value.flags,
        data: input.value.data.clone(),
        client_label: input.value.client_label,
        client_intent: input.value.client_intent.clone(),
        alarm_count: input.value.alarm_count,
        reboot_nowait: input.value.reboot_nowait,
        time_zone: input.value.time_zone.clone(),
        extra_uid: input.value.extra_uid,
        extra_user_handle: input.value.extra_user_handle,
        extra_user: input.value.extra_user,
        extra_replacing: input.value.extra_replacing,
        extra_removed_for_all_users: input.value.extra_removed_for_all_users,
        extra_dock_state: input.value.extra_dock_state,
        extra_hdmi_plugged_state: input.value.extra_hdmi_plugged_state,
        extra_phone_state: input.value.extra_phone_state.clone(),
        extra_distraction_restrictions: input.value.extra_distraction_restrictions,
        extra_setting_name: input.value.extra_setting_name.clone(),
        extra_setting_new_value: input.value.extra_setting_new_value.clone(),
        extra_setting_restored_from_sdk_int: input.value.extra_setting_restored_from_sdk_int,
        extra_resource_type: input.value.extra_resource_type,
        extra_subscription_index: input.value.extra_subscription_index,
        extra_slot_index: input.value.extra_slot_index,
        extra_device_type: input.value.extra_device_type,
        extra_is_active: input.value.extra_is_active,
        extra_realtime_ns: input.value.extra_realtime_ns,
        extra_start_reason: input.value.extra_start_reason.clone(),
        extra_from_home_key: input.value.extra_from_home_key,
        extra_text: input.value.extra_text.clone(),
        extra_time: input.value.extra_time,
        extra_condition_id: input.value.extra_condition_id.clone(),
        extra_condition_id_uri_type: input.value.extra_condition_id_uri_type,
        extra_key: input.value.extra_key.clone(),
        extra_user_id: input.value.extra_user_id,
        extra_automatic_zen_rule_id: input.value.extra_automatic_zen_rule_id.clone(),
        extra_automatic_zen_rule_status: input.value.extra_automatic_zen_rule_status,
        extra_input_method_id: input.value.extra_input_method_id.clone(),
        extra_account_name: input.value.extra_account_name.clone(),
        extra_account_type: input.value.extra_account_type.clone(),
        extra_packages: input.value.extra_packages.clone(),
        extra_changed_package_list: input.value.extra_changed_package_list.clone(),
        extra_changed_component_name_list: input.value.extra_changed_component_name_list.clone(),
        extra_changed_component_name: input.value.extra_changed_component_name.clone(),
        extra_dont_kill_app: input.value.extra_dont_kill_app,
        extra_from_foreground_app: input.value.extra_from_foreground_app,
        extra_reason: input.value.extra_reason.clone(),
        extra_changed_uid_list: input.value.extra_changed_uid_list.clone(),
        extra_app_widget_ids: input.value.extra_app_widget_ids.clone(),
        extra_app_widget_id: input.value.extra_app_widget_id,
    })
}

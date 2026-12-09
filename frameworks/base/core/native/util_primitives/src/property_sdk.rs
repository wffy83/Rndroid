// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/FloatProperty.java
//   Copyright (C) 2011 The Android Open Source Project
// frameworks/base/core/java/android/util/IntProperty.java
//   Copyright (C) 2011 The Android Open Source Project
// frameworks/base/core/java/android/util/Property.java
//   Copyright (C) 2011 The Android Open Source Project
// frameworks/base/core/java/android/util/ReflectiveProperty.java
//   Copyright (C) 2011 The Android Open Source Project

//! Property's C SDK. Values remain in their concrete issuer's ABI: get writes
//! that value to the caller's slot; set borrows it. No Object/value union, Rust
//! layout, class table, or host copy crosses this boundary. Callbacks and slots
//! must come from the same typed Native constructor. All operations are synchronous.
use super::{float_property::{FloatProperty, FloatPropertyAccess},
    int_property::{IntProperty, IntPropertyAccess}, property::{self, Name, PropertyType, Result}};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

/// Null data means null text, distinct from nonnull empty text. Borrowed during call.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    /// Nullable UTF-16 data, readable for exactly length units.
    pub data: *const u16,
    /// UTF-16 unit count, zero when data is null.
    pub length: usize,
}
impl Text {
    unsafe fn units<'a>(self) -> Result<Option<&'a [u16]>> {
        if self.data.is_null() {
            if self.length != 0 { return Err(boundary("null Property text with nonzero length")); }
            Ok(None)
        } else { Ok(Some(std::slice::from_raw_parts(self.data, self.length))) }
    }
    fn from_units(units: Option<&[u16]>) -> Self {
        units.map_or(Self { data: std::ptr::null(), length: 0 },
            |units| Self { data: units.as_ptr(), length: units.len() })
    }
}
/// storage / outward text hold / actual immutable UTF-16 result / caller release.
#[repr(C)]
pub struct OwnedText {
    /// Nullable immutable UTF-16 result.
    pub text: Text,
    /// Owns the actual data through its independent result lifetime.
    pub storage: Reference,
}
// API: M:android.util.Property#getName(), M:android.util.Property#getType()
unsafe extern "C" fn retain_text(data: *const c_void) { Arc::increment_strong_count(data.cast::<Vec<u16>>()); }
// API: M:android.util.Property#getName(), M:android.util.Property#getType()
unsafe extern "C" fn release_text(data: *const c_void) { Arc::decrement_strong_count(data.cast::<Vec<u16>>()); }
// Null text still carries a valid empty storage hold, so release is unconditional.
fn owned_text(name: Option<Name>) -> OwnedText {
    let text = Text::from_units(name.as_deref().map(Vec::as_slice));
    let storage = name.unwrap_or_else(|| Arc::new(Vec::new()));
    OwnedText { text, storage: unsafe { Reference::from_raw_parts(Arc::into_raw(storage).cast(), retain_text, release_text) } }
}
type MetadataCallback = Option<unsafe extern "C" fn(*const c_void, *mut OwnedText) -> *mut c_void>;
fn metadata_override(callback: MetadataCallback, issuer: &Reference, default: Option<Name>) -> Result<Option<Name>> {
    let Some(callback) = callback else { return Ok(default); };
    let mut output = std::mem::MaybeUninit::<OwnedText>::uninit();
    let failure = unsafe { callback(issuer.as_ptr(), output.as_mut_ptr()) };
    if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
    let output = unsafe { output.assume_init() };
    let units = unsafe { output.text.units()? };
    copy(units)
}
/// Stage 0 is direct Property override or pre-invocation/field failure; 1 is the actual METHOD BODY
/// failure; 2 is actual IllegalAccess. An error owns one canonical failure.
#[repr(C)]
pub struct CallResult {
    /// One owned canonical original failure, or null success.
    pub failure: *mut c_void,
    /// Actual throw stage as documented above; zero on success.
    pub stage: u8,
}
impl CallResult {
    unsafe fn checked(self, method: bool) -> Result<()> {
        if self.failure.is_null() {
            if self.stage == 0 { return Ok(()); }
            return Err(boundary("Property failure stage without an original failure"));
        }
        let failure = CallbackFailure::from_owned_handle(self.failure);
        Err(match self.stage {
            0 => failure,
            1 if method => property::access_failure(property::AccessFailure::Invocation(failure)),
            2 => { drop(failure); property::access_failure(property::AccessFailure::IllegalAccess) },
            _ => return Err(boundary("invalid Property accessor failure stage")),
        })
    }
}
/// issuer / member / original declaration and callback code / final Property.
/// The target/value slots are borrowed only during get/set; no target is retained.
#[repr(C)]
#[derive(Clone)]
pub struct Callbacks {
    /// Same original declaration allocation and callback-code owner.
    pub issuer: Reference,
    /// Original getter; initializes the concrete output only on success.
    pub get: unsafe extern "C" fn(*const c_void, *const Reference, *mut c_void) -> CallResult,
    /// Original setter, or absent for the base/read-only default.
    pub set: Option<unsafe extern "C" fn(*const c_void, *const Reference, *const c_void) -> CallResult>,
    /// Optional original virtual getName override, transferring owned UTF-16.
    pub get_name: MetadataCallback,
    /// Optional original virtual type-declaration override, transferring owned UTF-16.
    pub get_type: MetadataCallback,
    /// Optional original virtual query; null selects the base false default.
    pub is_read_only: Option<unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void>,
}
/// A resolved actual public member. Matching access is typed by the factory's
/// Native constructor, including its output/value ABI. DifferentType has no
/// executable access: it supplies only the actual underlying diagnostic type.
/// The factory must check exact types or the eight primitive→boxed pairs;
/// reference assignability/numeric widening never authorize a Matching access.
#[repr(C)]
pub struct Candidate {
    /// Paired actual access for this typed request, or null for a type mismatch.
    pub matching: *const Callbacks,
    /// Actual member type diagnostics, including for null requested type.
    pub underlying_type: Text,
}
/// Borrowed finite declarations from the same actual typed Native host owner.
#[repr(C)]
#[derive(Default)]
pub struct Candidates {
    /// Public getX; a found wrong type stops lookup here.
    pub get: *const Candidate,
    /// Public isX, consulted only when getX is absent.
    pub is: *const Candidate,
    /// Public exact-name field, consulted only without either getter.
    pub field: *const Candidate,
}
/// issuer / member during of / original typed host/value declaration / of return.
/// Output candidate pointers remain valid while issuer is held; selected callback
/// owner is cloned before issuer retires. This is a finite actual-owner resolver,
/// not a global property registry or a VM class/reflective method declaration.
#[repr(C)]
pub struct Factory {
    /// Same original declaration allocation and callback-code owner.
    pub issuer: Reference,
    /// Issues actual public inherited candidates without invoking business getters.
    pub resolve: unsafe extern "C" fn(*const c_void, Text, *mut Candidates) -> *mut c_void,
}
/// name,type_name / members / original immutable UTF-16 metadata / final Property.
/// callbacks / member / original access declaration / final Property.
struct Custom { name: Option<Name>, type_name: Option<Name>, callbacks: Callbacks, named: Option<bool> }
enum Operations {
    Custom(Custom),
    Float(FloatProperty<Reference, ScalarFloat>),
    Int(IntProperty<Reference, ScalarInt>),
}
/// operations / member / exactly one actual Property implementation / last handle.
struct SdkProperty { operations: Operations }
fn copy(text: Option<&[u16]>) -> Result<Option<Name>> {
    text.map(|text| { let mut owned = Vec::new(); super::append(&mut owned, text)?; Ok(Arc::new(owned)) }).transpose()
}
fn boundary(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}
fn finish(result: Result<()>) -> *mut c_void { result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle) }
// API: C:android.util.Property#<init>(Class<V>,String)
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<SdkProperty>()); }
// API: C:android.util.Property#<init>(Class<V>,String)
unsafe extern "C" fn release(data: *const c_void) { Arc::decrement_strong_count(data.cast::<SdkProperty>()); }
fn reference(operations: Operations) -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(Arc::new(SdkProperty { operations })).cast(), retain, release) }
}
impl SdkProperty {
    fn name(&self) -> Result<Option<Name>> { match &self.operations {
        Operations::Custom(value) => if value.named.is_none() {
            metadata_override(value.callbacks.get_name, &value.callbacks.issuer, value.name.clone())
        } else { Ok(value.name.clone()) },
        Operations::Float(value) => value.as_property().get_name(),
        Operations::Int(value) => value.as_property().get_name(),
    } }
    fn type_name(&self) -> Result<Option<Name>> { match &self.operations {
        Operations::Custom(value) => if value.named.is_none() {
            metadata_override(value.callbacks.get_type, &value.callbacks.issuer, value.type_name.clone())
        } else { Ok(value.type_name.clone()) },
        Operations::Float(value) => Ok(value.as_property().get_type()?.map(|value| value.name())),
        Operations::Int(value) => Ok(value.as_property().get_type()?.map(|value| value.name())),
    } }
    fn read_only(&self) -> Result<bool> { match &self.operations {
        Operations::Custom(value) => match value.named {
            Some(method) => Ok(method && value.callbacks.set.is_none()),
            None => readonly_override(value.callbacks.is_read_only, &value.callbacks.issuer),
        },
        Operations::Float(value) => value.as_property().is_read_only(),
        Operations::Int(value) => value.as_property().is_read_only(),
    } }
}
fn readonly_override(callback: Option<unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void>, issuer: &Reference) -> Result<bool> {
    let Some(callback) = callback else { return Ok(false); };
    let mut output = false;
    let failure = unsafe { callback(issuer.as_ptr(), &mut output) };
    if failure.is_null() { Ok(output) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

/// # Safety
/// Callbacks, issuer and all typed value slots are constructor-paired. All text
/// is readable through this call; output is initialized only on success.
// API: C:android.util.Property#<init>(Class<V>,String)
#[no_mangle]
/// Constructs a base Property with the actual original override callbacks.
/// # Safety
/// The handle, issuer, callbacks and concrete value slots are constructor-paired;
/// all pointer arguments satisfy the ownership and lifetime contract in property.h.
pub unsafe extern "C" fn native_util_property_create(type_name: Text, name: Text,
    callbacks: *const Callbacks, output: *mut Reference) -> *mut c_void {
    finish((|| { let callbacks = callbacks.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
        let value = Custom { name: copy(name.units()?)?, type_name: copy(type_name.units()?)?, callbacks, named: None };
        output.write(reference(Operations::Custom(value))); Ok(()) })())
}

/// Native host/value constructors select exact typed members. The first existing
/// get/is/field wins even if it has a mismatching type. No reflection is rebuilt.
/// # Safety
/// Factory and all candidate declarations/typed slots share the original issuer.
// API: M:android.util.Property#of(Class<T>,Class<V>,String)
#[no_mangle]
/// Resolves the original named property through its typed Native owner.
/// # Safety
/// The handle, issuer, callbacks and concrete value slots are constructor-paired;
/// all pointer arguments satisfy the ownership and lifetime contract in property.h.
pub unsafe extern "C" fn native_util_property_of(type_name: Text, name: Text,
    factory: *const Factory, output: *mut Reference) -> *mut c_void {
    finish((|| {
        let name = property::check_name(name.units()?)?;
        let factory = factory.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut candidates = Candidates::default();
        let error = (factory.resolve)(factory.issuer.as_ptr(), Text::from_units(Some(name)), &mut candidates);
        if !error.is_null() { return Err(CallbackFailure::from_owned_handle(error)); }
        let (candidate, method) = if !candidates.get.is_null() { (candidates.get, true) }
            else if !candidates.is.is_null() { (candidates.is, true) }
            else { (candidates.field, false) };
        let Some(candidate) = candidate.as_ref() else {
            let mut message = "No accessor method or field found for property with name ".encode_utf16().collect::<Vec<_>>();
            super::append(&mut message, name)?; return Err(property::no_such_property(&message));
        };
        let type_name = type_name.units()?;
        let callbacks = candidate.matching.as_ref();
        if callbacks.is_none() || type_name.is_none() {
            let mut message = "Underlying type (".encode_utf16().collect::<Vec<_>>();
            super::append(&mut message, candidate.underlying_type.units()?.unwrap_or(&[110,117,108,108]))?;
            super::append(&mut message, &") does not match Property type (".encode_utf16().collect::<Vec<_>>())?;
            super::append(&mut message, type_name.unwrap_or(&[110,117,108,108]))?;
            super::append(&mut message, &[41])?; return Err(property::no_such_property(&message));
        }
        let callbacks = callbacks.unwrap(); // checked nonnull matching declaration above
        if !method && callbacks.set.is_none() { return Err(boundary("field Property declaration lacks its actual setter")); }
        let value = Custom { name: copy(Some(name))?, type_name: copy(type_name)?, callbacks: callbacks.clone(), named: Some(method) };
        output.write(reference(Operations::Custom(value))); Ok(())
    })())
}
/// Transfers a separately owned immutable UTF-16 result, retaining its data
/// independently of the Property handle.
// API: M:android.util.Property#getName()
#[no_mangle]
/// Transfers the independently held nullable virtual name.
/// # Safety
/// The handle, issuer, callbacks and concrete value slots are constructor-paired;
/// all pointer arguments satisfy the ownership and lifetime contract in property.h.
pub unsafe extern "C" fn native_util_property_name(owner: *const c_void, output: *mut OwnedText) -> *mut c_void {
    finish((|| { output.write(owned_text((*owner.cast::<SdkProperty>()).name()?)); Ok(()) })())
}
/// Native typed declaration metadata; Class/reflection representation is retired.
// API: M:android.util.Property#getType()
#[no_mangle]
/// Transfers the independently held virtual Native type declaration.
/// # Safety
/// The handle, issuer, callbacks and concrete value slots are constructor-paired;
/// all pointer arguments satisfy the ownership and lifetime contract in property.h.
pub unsafe extern "C" fn native_util_property_type(owner: *const c_void, output: *mut OwnedText) -> *mut c_void {
    finish((|| { output.write(owned_text((*owner.cast::<SdkProperty>()).type_name()?)); Ok(()) })())
}
// API: M:android.util.Property#isReadOnly()
#[no_mangle]
/// Calls the original virtual read-only query on the same Property.
/// # Safety
/// The handle, issuer, callbacks and concrete value slots are constructor-paired;
/// all pointer arguments satisfy the ownership and lifetime contract in property.h.
pub unsafe extern "C" fn native_util_property_is_read_only(owner: *const c_void, output: *mut bool) -> *mut c_void {
    finish((|| { output.write((*owner.cast::<SdkProperty>()).read_only()?); Ok(()) })())
}
/// The concrete property's Native ABI defines the output slot. For Float/Int
/// this is NullableFloat/NullableInt. Success initializes it; failure does not.
// API: M:android.util.Property#get(T)
#[no_mangle]
/// Calls the same original getter into the concrete Native output slot.
/// # Safety
/// The handle, issuer, callbacks and concrete value slots are constructor-paired;
/// all pointer arguments satisfy the ownership and lifetime contract in property.h.
pub unsafe extern "C" fn native_util_property_get(owner: *const c_void, target: *const Reference, output: *mut c_void) -> *mut c_void {
    finish((|| { match &(*owner.cast::<SdkProperty>()).operations {
        Operations::Custom(value) => (value.callbacks.get)(value.callbacks.issuer.as_ptr(), target, output).checked(value.named == Some(true)),
        Operations::Float(value) => { let got = value.get(target.as_ref())?; output.cast::<NullableFloat>().write(NullableFloat { present: got.is_some(), value: got.unwrap_or(0.0) }); Ok(()) },
        Operations::Int(value) => { let got = value.get(target.as_ref())?; output.cast::<NullableInt>().write(NullableInt { present: got.is_some(), value: got.unwrap_or(0) }); Ok(()) },
    } })())
}
// API: M:android.util.Property#set(T,V), M:android.util.FloatProperty#set(T,Float), M:android.util.IntProperty#set(T,Integer)
#[no_mangle]
/// Calls the same setter, preserving the base and primitive final defaults.
/// # Safety
/// The handle, issuer, callbacks and concrete value slots are constructor-paired;
/// all pointer arguments satisfy the ownership and lifetime contract in property.h.
pub unsafe extern "C" fn native_util_property_set(owner: *const c_void, target: *const Reference, input: *const c_void) -> *mut c_void {
    finish((|| { match &(*owner.cast::<SdkProperty>()).operations {
        Operations::Custom(value) => match value.callbacks.set {
            Some(set) => set(value.callbacks.issuer.as_ptr(), target, input).checked(value.named == Some(true)),
            None => { let name = (*owner.cast::<SdkProperty>()).name()?; Err(property::read_only(name.as_deref().map(Vec::as_slice))) },
        },
        Operations::Float(value) => { let got = input.cast::<NullableFloat>().as_ref(); value.set(target.as_ref(), got.filter(|got| got.present).map(|got| got.value)) },
        Operations::Int(value) => { let got = input.cast::<NullableInt>().as_ref(); value.set(target.as_ref(), got.filter(|got| got.present).map(|got| got.value)) },
    } })())
}

#[repr(C)]
/// Nullable boxed float represented without a Float allocation.
pub struct NullableFloat {
    /// False is the original null box.
    pub present: bool,
    /// Original scalar when present; ignored when null.
    pub value: f32,
}
#[repr(C)]
/// Nullable boxed integer represented without an Integer allocation.
pub struct NullableInt {
    /// False is the original null box.
    pub present: bool,
    /// Original scalar when present; ignored when null.
    pub value: i32,
}
/// issuer / member / original concrete primitive Property override / Property end.
#[repr(C)]
pub struct FloatCallbacks {
    /// Same original declaration allocation and callback-code owner.
    pub issuer: Reference,
    /// Original getter; initializes the concrete output only on success.
    pub get: unsafe extern "C" fn(*const c_void, *const Reference, *mut NullableFloat) -> *mut c_void,
    /// Original primitive override; receives the scalar directly.
    pub set_value: unsafe extern "C" fn(*const c_void, *const Reference, f32) -> *mut c_void,
    /// Optional original virtual getName override, transferring owned UTF-16.
    pub get_name: MetadataCallback,
    /// Optional original virtual type-declaration override, transferring owned UTF-16.
    pub get_type: MetadataCallback,
    /// Optional original virtual query; null selects the base false default.
    pub is_read_only: Option<unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void>,
}
struct ScalarFloat(FloatCallbacks);
impl FloatPropertyAccess<Reference> for ScalarFloat {
    fn get(&self, object: Option<&Reference>) -> Result<Option<f32>> {
        let mut value = std::mem::MaybeUninit::<NullableFloat>::uninit();
        let failure = unsafe { (self.0.get)(self.0.issuer.as_ptr(), object.map_or(std::ptr::null(), |object| object), value.as_mut_ptr()) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        let value = unsafe { value.assume_init() }; Ok(value.present.then_some(value.value))
    }
    fn set_value(&self, object: Option<&Reference>, value: f32) -> Result<()> {
        let failure = unsafe { (self.0.set_value)(self.0.issuer.as_ptr(), object.map_or(std::ptr::null(), |object| object), value) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    fn get_name(&self, default: Option<Name>) -> Result<Option<Name>> { metadata_override(self.0.get_name, &self.0.issuer, default) }
    fn get_type(&self, default: Option<PropertyType<Option<f32>>>) -> Result<Option<PropertyType<Option<f32>>>> {
        metadata_override(self.0.get_type, &self.0.issuer, default.map(|value| value.name())).map(|value| value.map(PropertyType::from_name))
    }
    fn is_read_only(&self) -> Result<bool> { readonly_override(self.0.is_read_only, &self.0.issuer) }
}
/// issuer / member / original concrete primitive Property override / Property end.
#[repr(C)]
pub struct IntCallbacks {
    /// Same original declaration allocation and callback-code owner.
    pub issuer: Reference,
    /// Original getter; initializes the concrete output only on success.
    pub get: unsafe extern "C" fn(*const c_void, *const Reference, *mut NullableInt) -> *mut c_void,
    /// Original primitive override; receives the scalar directly.
    pub set_value: unsafe extern "C" fn(*const c_void, *const Reference, i32) -> *mut c_void,
    /// Optional original virtual getName override, transferring owned UTF-16.
    pub get_name: MetadataCallback,
    /// Optional original virtual type-declaration override, transferring owned UTF-16.
    pub get_type: MetadataCallback,
    /// Optional original virtual query; null selects the base false default.
    pub is_read_only: Option<unsafe extern "C" fn(*const c_void, *mut bool) -> *mut c_void>,
}
struct ScalarInt(IntCallbacks);
impl IntPropertyAccess<Reference> for ScalarInt {
    fn get(&self, object: Option<&Reference>) -> Result<Option<i32>> {
        let mut value = std::mem::MaybeUninit::<NullableInt>::uninit();
        let failure = unsafe { (self.0.get)(self.0.issuer.as_ptr(), object.map_or(std::ptr::null(), |object| object), value.as_mut_ptr()) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        let value = unsafe { value.assume_init() }; Ok(value.present.then_some(value.value))
    }
    fn set_value(&self, object: Option<&Reference>, value: i32) -> Result<()> {
        let failure = unsafe { (self.0.set_value)(self.0.issuer.as_ptr(), object.map_or(std::ptr::null(), |object| object), value) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    fn get_name(&self, default: Option<Name>) -> Result<Option<Name>> { metadata_override(self.0.get_name, &self.0.issuer, default) }
    fn get_type(&self, default: Option<PropertyType<Option<i32>>>) -> Result<Option<PropertyType<Option<i32>>>> {
        metadata_override(self.0.get_type, &self.0.issuer, default.map(|value| value.name())).map(|value| value.map(PropertyType::from_name))
    }
    fn is_read_only(&self) -> Result<bool> { readonly_override(self.0.is_read_only, &self.0.issuer) }
}
// API: C:android.util.FloatProperty#<init>(String)
#[no_mangle]
/// Constructs the original FloatProperty with its required primitive override.
/// # Safety
/// The handle, issuer, callbacks and concrete value slots are constructor-paired;
/// all pointer arguments satisfy the ownership and lifetime contract in property.h.
pub unsafe extern "C" fn native_util_float_property_create(name: Text, callbacks: FloatCallbacks, output: *mut Reference) -> *mut c_void {
    finish((|| { let property = FloatProperty::new(name.units()?, Arc::new(ScalarFloat(callbacks)))?;
        output.write(reference(Operations::Float(property))); Ok(()) })())
}
// API: C:android.util.IntProperty#<init>(String)
#[no_mangle]
/// Constructs the original IntProperty with its required primitive override.
/// # Safety
/// The handle, issuer, callbacks and concrete value slots are constructor-paired;
/// all pointer arguments satisfy the ownership and lifetime contract in property.h.
pub unsafe extern "C" fn native_util_int_property_create(name: Text, callbacks: IntCallbacks, output: *mut Reference) -> *mut c_void {
    finish((|| { let property = IntProperty::new(name.units()?, Arc::new(ScalarInt(callbacks)))?;
        output.write(reference(Operations::Int(property))); Ok(()) })())
}
// API: M:android.util.FloatProperty#setValue(T,float)
#[no_mangle]
/// Calls the same FloatProperty primitive override directly.
/// # Safety
/// The handle, issuer, callbacks and concrete value slots are constructor-paired;
/// all pointer arguments satisfy the ownership and lifetime contract in property.h.
pub unsafe extern "C" fn native_util_float_property_set_value(owner: *const c_void, target: *const Reference, value: f32) -> *mut c_void {
    finish(match &(*owner.cast::<SdkProperty>()).operations {
        Operations::Float(property) => property.set_value(target.as_ref(), value),
        _ => Err(boundary("FloatProperty operation requires its original FloatProperty handle")),
    })
}
// API: M:android.util.IntProperty#setValue(T,int)
#[no_mangle]
/// Calls the same IntProperty primitive override directly.
/// # Safety
/// The handle, issuer, callbacks and concrete value slots are constructor-paired;
/// all pointer arguments satisfy the ownership and lifetime contract in property.h.
pub unsafe extern "C" fn native_util_int_property_set_value(owner: *const c_void, target: *const Reference, value: i32) -> *mut c_void {
    finish(match &(*owner.cast::<SdkProperty>()).operations {
        Operations::Int(property) => property.set_value(target.as_ref(), value),
        _ => Err(boundary("IntProperty operation requires its original IntProperty handle")),
    })
}

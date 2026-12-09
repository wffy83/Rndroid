// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/Property.java
//   Copyright (C) 2011 The Android Open Source Project
// frameworks/base/core/java/android/util/ReflectiveProperty.java
//   Copyright (C) 2011 The Android Open Source Project

//! frameworks/base/core/java/android/util/Property.java and ReflectiveProperty.java.
//!
//! A Native property keeps its concrete host/value types. The original owner
//! supplies access to its own methods/fields; there is no Class, reflection,
//! object registry, or separately owned copy of the host. `of` consumes a finite
//! declaration made by that owner, rather than discovering arbitrary Rust data.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_handler_runtime::CallbackFailure;
use std::{marker::PhantomData, sync::Arc};

/// Independently owned immutable UTF-16 metadata, without String identity.
pub type Name = Arc<Vec<u16>>;
/// Same original failure from the getter, setter, or construction.
pub type Result<T> = std::result::Result<T, CallbackFailure>;

/// Compile-time value pairing plus the original type's diagnostic spelling.
/// This has no construction, casting, lookup, inheritance, or object operations.
/// name / member / immutable type diagnostic data, not a Class / final descriptor.
pub struct PropertyType<V> { name: Name, marker: PhantomData<fn() -> V> }
impl<V> Clone for PropertyType<V> { fn clone(&self) -> Self { Self::from_name(self.name.clone()) } }
impl<V> PropertyType<V> {
    /// Issued beside the actual owner's typed accessor, never inferred from data.
    pub fn new(name: &str) -> Result<Self> {
        let mut units = Vec::new();
        units.try_reserve_exact(name.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        units.extend(name.encode_utf16()); Ok(Self::from_name(Arc::new(units)))
    }
    /// Pairs existing immutable metadata with the concrete Native value type.
    pub fn from_name(name: Name) -> Self { Self { name, marker: PhantomData } }
    /// Retains the same immutable diagnostic data.
    pub fn name(&self) -> Name { self.name.clone() }
}

/// name / member / immutable arbitrary UTF-16, including null / last property.
/// type_name / member / typed Native declaration metadata / last property.
pub(crate) struct Metadata { name: Option<Name>, type_name: Option<Name> }
impl Metadata {
    pub(crate) fn new(type_name: Option<Name>, name: Option<&[u16]>) -> Result<Self> {
        let name = name.map(|name| {
            let mut copy = Vec::new();
            copy.try_reserve_exact(name.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            copy.extend_from_slice(name); Ok(Arc::new(copy))
        }).transpose()?;
        Ok(Self { name, type_name })
    }
    pub(crate) fn name(&self) -> Option<Name> { self.name.clone() }
    
}

/// Original overridable get/set/isReadOnly, including the base's deliberately
/// independent defaults: isReadOnly=false, while set throws UnsupportedOperation.
pub trait PropertyAccess<T: ?Sized, V> {
    /// Calls the actual getter, preserving the nullable receiver and value.
    fn get(&self, object: Option<&T>) -> Result<V>;
    /// Calls the actual setter; the base default reads the virtual name only when throwing.
    fn set(&self, _object: Option<&T>, _value: V, name: &dyn Fn() -> Result<Option<Name>>) -> Result<()> {
        let name = name()?; Err(read_only(name.as_deref().map(Vec::as_slice)))
    }
    /// Returns the virtual nullable name, retaining its immutable result.
    fn get_name(&self, default: Option<Name>) -> Result<Option<Name>> { Ok(default) }
    /// Returns the virtual typed Native declaration without constructing a Class.
    fn get_type(&self, default: Option<PropertyType<V>>) -> Result<Option<PropertyType<V>>> { Ok(default) }
    /// Returns the original independent read-only query result.
    fn is_read_only(&self) -> Result<bool> { Ok(false) }
}

/// metadata / member / original name and declared value type / last property.
/// access / member / same actual override or owner-issued field/method access;
/// never owns the host being accessed / last property.
pub struct Property<T: ?Sized, V, A: ?Sized = dyn PropertyAccess<T, V>> {
    metadata: Metadata,
    access: Arc<A>,
    marker: PhantomData<fn(&T) -> V>,
}
impl<T: ?Sized, V, A: ?Sized + PropertyAccess<T, V>> Property<T, V, A> {
    /// Constructs the original name/type metadata and retains the same access implementation.
    pub fn new(value_type: Option<PropertyType<V>>, name: Option<&[u16]>,
        access: Arc<A>) -> Result<Self> {
        Ok(Self { metadata: Metadata::new(value_type.as_ref().map(PropertyType::name), name)?, access, marker: PhantomData })
    }
    pub(crate) fn access(&self) -> &A { &self.access }
    /// Returns the virtual nullable name, retaining its immutable result.
    pub fn get_name(&self) -> Result<Option<Name>> { self.access.get_name(self.metadata.name()) }
    /// Returns the virtual typed Native declaration without constructing a Class.
    pub fn get_type(&self) -> Result<Option<PropertyType<V>>> {
        self.access.get_type(self.metadata.type_name.clone().map(PropertyType::from_name))
    }
    /// Returns the original independent read-only query result.
    pub fn is_read_only(&self) -> Result<bool> { self.access.is_read_only() }
    /// Calls the actual getter, preserving the nullable receiver and value.
    pub fn get(&self, object: Option<&T>) -> Result<V> { self.access.get(object) }
    /// Calls the actual setter; the base default reads the virtual name only when throwing.
    pub fn set(&self, object: Option<&T>, value: V) -> Result<()> {
        self.access.set(object, value, &|| self.get_name())
    }
}

/// Result of checking one actual member against the requested, statically
/// paired value type. A mismatching getter is still a FOUND getter.
pub enum Candidate<A> {
    /// The Native constructor has paired this member with the requested type.
    Matching {
        /// Actual owner-issued typed access, never a projected copy of the host.
        access: A,
        /// Actual member's type for errors, including a null requested type.
        underlying_type: &'static str,
    },
    /// Existing member of a different actual type; lookup must stop here.
    DifferentType(&'static str),
}
/// get/is/field / temporary owner declarations / exact original lookup order /
/// selected access moves to the property; unused declarations end at `of`.
pub struct Candidates<A> {
    /// Public zero-argument getX candidate, including inherited access.
    pub get: Option<Candidate<A>>,
    /// Public zero-argument isX candidate, consulted only without getX.
    pub is: Option<Candidate<A>>,
    /// Exact-name public field, consulted only without either getter.
    pub field: Option<Candidate<A>>,
}
impl<A> Default for Candidates<A> {
    fn default() -> Self { Self { get: None, is: None, field: None } }
}
pub(crate) fn select<A>(candidates: Candidates<A>, name: &[u16], value_type: Option<&[u16]>)
    -> Result<(A, bool)> {
    let (candidate, method) = if let Some(get) = candidates.get { (get, true) }
        else if let Some(is) = candidates.is { (is, true) }
        else if let Some(field) = candidates.field { (field, false) }
        else {
            let mut message = "No accessor method or field found for property with name ".encode_utf16().collect::<Vec<_>>();
            super::append(&mut message, name)?;
            return Err(no_such_property(&message));
        };
    match candidate {
        Candidate::Matching { access, underlying_type: _ } if value_type.is_some() => Ok((access, method)),
        Candidate::Matching { underlying_type, .. } => Err(type_mismatch(underlying_type, value_type)),
        Candidate::DifferentType(underlying) => Err(type_mismatch(underlying, value_type)),
    }
}
fn type_mismatch(underlying: &str, requested: Option<&[u16]>) -> CallbackFailure {
    let mut message = format!("Underlying type ({underlying}) does not match Property type (").encode_utf16().collect::<Vec<_>>();
    if let Err(error) = super::append(&mut message, requested.unwrap_or(&[110,117,108,108])) { return error; }
    if let Err(error) = super::append(&mut message, &[41]) { return error; }
    no_such_property(&message)
}
pub(crate) fn check_name(name: Option<&[u16]>) -> Result<&[u16]> {
    let name = name.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if name.is_empty() { return Err(native_throwable_sdk::string_index_out_of_bounds_message(
        Some(&"length=0; index=0".encode_utf16().collect::<Vec<_>>()))); }
    Ok(name)
}

/// The stages are supplied by the actual accessor. A method body failure has
/// InvocationTargetException semantics; receiver/argument checking and direct
/// field failures do not. Native never guesses this from the error's class.
pub enum AccessFailure {
    /// Receiver/argument checking or a direct field failure, propagated unchanged.
    Direct(CallbackFailure),
    /// Actual method body failure, retaining its original canonical Throwable.
    Invocation(CallbackFailure),
    /// Original reflection access rejection, converted to no-message AssertionError.
    IllegalAccess,
}
/// The original accessor result with its real failure stage retained.
pub type AccessResult<T> = std::result::Result<T, AccessFailure>;
/// Maps the exact original invocation/access catch boundary.
pub fn access_failure(failure: AccessFailure) -> CallbackFailure {
    match failure {
        AccessFailure::Direct(failure) => failure,
        AccessFailure::Invocation(failure) => {
            // InvocationTargetException always owns an actual Throwable. Native
            // declared accessors must supply that canonical cause, not an opaque
            // diagnostic error pretending to have reflection semantics.
            match native_throwable_sdk::retained_cause(&failure) {
                Some(cause) if !cause.readout.context.is_null() => native_throwable_sdk::runtime_exception_cause(cause),
                other => {
                    if let Some(cause) = other { if let Some(release) = cause.release { unsafe { release(cause.context); } } }
                    native_throwable_sdk::illegal_argument_message(Some(&"Property method failure lacks its canonical cause".encode_utf16().collect::<Vec<_>>()))
                }
            }
        },
        AccessFailure::IllegalAccess => native_throwable_sdk::from_typed_constructor(
            native_core_oj::native_throwable_sdk_owner::assertion_error_no_message()),
    }
}

/// Original resolved method/field operations. Getter is mandatory; setter is
/// absent only when the actual getter has no setter with its EXACT return type.
pub trait NamedAccess<T: ?Sized, V> {
    /// Calls the actual getter, preserving the nullable receiver and value.
    fn get(&self, object: Option<&T>) -> AccessResult<V>;
    /// Calls the actual setter; the base default reads the virtual name only when throwing.
    fn set(&self, object: Option<&T>, value: V) -> AccessResult<()>;
    /// Reports whether the actual getter has a setter of its exact return type.
    fn has_setter(&self) -> bool;
}
/// operations / member / original owner-issued typed member access / property end.
struct Named<T: ?Sized, V> { operations: Arc<dyn NamedAccess<T, V>>, method: bool }
impl<T: ?Sized, V> PropertyAccess<T, V> for Named<T, V> {
    /// Calls the actual getter, preserving the nullable receiver and value.
    fn get(&self, object: Option<&T>) -> Result<V> {
        self.operations.get(object).map_err(access_failure)
    }
    /// Calls the actual setter; the base default reads the virtual name only when throwing.
    fn set(&self, object: Option<&T>, value: V, name: &dyn Fn() -> Result<Option<Name>>) -> Result<()> {
        if self.method && !self.operations.has_setter() {
            let name = name()?; return Err(read_only(name.as_deref().map(Vec::as_slice)));
        }
        self.operations.set(object, value).map_err(access_failure)
    }
    /// Returns the original independent read-only query result.
    fn is_read_only(&self) -> Result<bool> { Ok(self.method && !self.operations.has_setter()) }
}
impl<T: ?Sized + 'static, V: 'static> Property<T, V> {
    /// The real host owner resolves the ORIGINAL name once. It must provide
    /// public inherited members, get before is before field, exact setter type,
    /// and the original single-direction primitive-to-boxed match. Rust types
    /// replace only the Class/Method/Field representation, not these obligations.
    pub fn of(value_type: Option<PropertyType<V>>, name: Option<&[u16]>,
        resolve: impl FnOnce(&[u16]) -> Result<Candidates<Arc<dyn NamedAccess<T, V>>>>) -> Result<Self> {
        let name = check_name(name)?;
        let type_name = value_type.as_ref().map(PropertyType::name);
        let (operations, method) = select(resolve(name)?, name, type_name.as_deref().map(Vec::as_slice))?;
        Self::new(value_type, Some(name), Arc::new(Named { operations, method }))
    }
}

pub(crate) fn read_only(name: Option<&[u16]>) -> CallbackFailure {
    let mut message = "Property ".encode_utf16().collect::<Vec<_>>();
    if let Err(error) = super::append(&mut message, name.unwrap_or(&[110,117,108,108])) { return error; }
    if let Err(error) = super::append(&mut message, &" is read-only".encode_utf16().collect::<Vec<_>>()) { return error; }
    native_throwable_sdk::unsupported_operation_message(Some(&message))
}
pub(crate) fn no_such_property(message: &[u16]) -> CallbackFailure {
    match no_such_property_exception(Some(message)) {
        Ok(original) => original.into_callback_failure(), Err(construction) => construction,
    }
}
/// frameworks/base/core/java/android/util/NoSuchPropertyException.java's sole
/// constructor, folded into its canonical RuntimeException producer. Nullable
/// message, original capture, runtime membership and parcel classification are
/// preserved without a second exception object or per-class constructor shell.
/// SDK callers use the existing Core declared RuntimeException constructor with
/// this original class declaration; no Java subclass/object runtime is required.
pub fn no_such_property_exception(message: Option<&[u16]>) -> Result<native_throwable_sdk::Throwable> {
    native_throwable_sdk::runtime_exception_declared("android.util.NoSuchPropertyException", message)
}

/// All eight original primitive/boxed matches; no numeric widening or reference
/// assignability. An owner uses this when declaring a named primitive accessor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Primitive {
    /// boolean / Boolean.
    Boolean,
    /// byte / Byte.
    Byte,
    /// short / Short.
    Short,
    /// char / Character.
    Character,
    /// int / Integer.
    Integer,
    /// long / Long.
    Long,
    /// float / Float.
    Float,
    /// double / Double.
    Double,
}
/// Exact identity or underlying primitive to its corresponding requested box.
pub fn primitive_matches(requested: Primitive, requested_is_primitive: bool,
    underlying: Primitive, underlying_is_primitive: bool) -> bool {
    requested == underlying && (requested_is_primitive == underlying_is_primitive || underlying_is_primitive)
}

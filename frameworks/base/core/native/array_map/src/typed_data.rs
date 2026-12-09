// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArrayMap.java
// Copyright (C) 2013 The Android Open Source Project

//! Typed transport for ArrayMap's Native K/V data; no table algorithm lives here.
//!
//! This module is paired with the physical owner and all callers as one change.
//! It deliberately does not provide an Object base, dynamic type lookup, a
//! default hash, or a general method table for every value.


use native_application_abi::Reference;
#[cfg(native_framework_libcore)]
use crate::native_integer::decimal_value as integer_to_string;
#[cfg(native_services_image)]
use native_framework::native_integer::decimal_value as integer_to_string;
#[cfg(not(any(native_framework_libcore, native_services_image)))]
use native_integer_client::to_string as integer_to_string;
use native_array_map_data_abi::{
    Borrowed, EqualsPlan, HashPlan, Input, KeyOps, KeyPlan, MapRead, MapReadOps, TextPlan,
    TextReceive,
};
use native_handler_runtime::CallbackFailure;
use native_java_lang_string_sdk::Utf16String;
use std::{ffi::c_void, marker::PhantomData, rc::Rc};

/// A Native data type's one canonical container representation.
///
/// # Safety
/// Every issuer and reader of this same Native type uses the same owner,
/// inline representation and closed-enum discriminators, independently of
/// APP/DSO or callback addresses. An input's owner/span/member survives its
/// callback RETURN. Entity aliases retain their actual object, never a value
/// reconstruction or a per-entry box. Scalar values are copied directly.
/// The issued carrier's retain operations (including both LocalFieldValue
/// References) only increment existing Arc/Rc/Weak counts: no allocation,
/// field traversal, user callback, rooting, or reentry is permitted. The
/// physical slot may perform that retain under its data guard. Admission and
/// final release remain outside that guard.
///
/// MAIN values keep their actual thread-bound Rust type and original owning
/// LocalFieldValue on readback; a bare Rc Reference cannot become a resident
/// Send value. `from_borrowed` only receives this same Native V or K: no safe
/// operation may relabel an existing Map, input, result or view as another type.
pub unsafe trait MapData: Sized {
    /// Borrows the original data while any temporary transport header is live.
    /// The continuation runs once, synchronously, on the calling thread.
    fn with_input<R>(
        &self,
        receive: impl FnOnce(&Input<'_>) -> Result<R, CallbackFailure>,
    ) -> Result<R, CallbackFailure>;

    /// Acquires this same actual value from a canonical synchronous result.
    ///
    /// # Safety
    /// The typed Map/MapView issuer proves this is the same Native type's
    /// canonical binding. Its full member/MAIN loan remains admitted through
    /// this call. A retained result owns the same original capability/span;
    /// it neither escapes a borrowed Reference nor reads an unknown layout.
    unsafe fn from_borrowed(value: &Borrowed<'_>) -> Result<Self, CallbackFailure>;
}

/// Only the key lookup capabilities needed by an actual typed Map.
///
/// # Safety
/// The plan accepts precisely Self's canonical representation. It invokes
/// original same-K hash/equality on the calling thread, without retaining a
/// loan or interpreting another Native type's payload. If Self is Send+Sync,
/// the actual data and these operations support that transfer/shared access.
pub unsafe trait MapKey: MapData {
    /// Declares the actual hash/equality implementation, never a class token.
    fn key_plan() -> KeyPlan;
}

/// Value comparison is requested only by methods that actually need it.
///
/// # Safety
/// The plan accepts exactly Self's canonical same-V data and preserves null,
/// original receiver direction, actual error and original thread constraints.
pub unsafe trait MapCompare: MapData {
    /// Declares the actual same-V comparison for this operation.
    fn equals_plan() -> EqualsPlan;
}

/// Value hashing is requested only by the actual hashCode/entry operation.
///
/// # Safety
/// The plan reads exactly Self and implements its Android value hash, not a
/// random Rust map seed or a fabricated object identity.
pub unsafe trait MapHash: MapData {
    /// Declares this value's actual hash.
    fn hash_plan() -> HashPlan;
}

/// Formatting is supplied only to operations that actually request text.
///
/// # Safety
/// The formatter accepts exactly Self's canonical representation, completes
/// its original method before receiving its nullable result, and keeps that
/// result and actual source alive to receive RETURN. Errors pass unchanged.
pub unsafe trait MapText: MapData {
    /// Declares this actual value formatter, including any real array visitor.
    fn text_plan() -> TextPlan;
}

// These are Native scalar transports, not boxed Integer/Long instances.
// API: M:android.util.ArrayMap#put(K,V), M:android.util.ArrayMap#get(Object)
unsafe extern "C" fn hash_i32(value: *const Borrowed<'_>, output: *mut i32) -> *mut c_void {
    output.write((*value).scalar() as i32);
    std::ptr::null_mut()
}
// API: M:android.util.ArrayMap#put(K,V), M:android.util.ArrayMap#get(Object)
unsafe extern "C" fn hash_i64(value: *const Borrowed<'_>, output: *mut i32) -> *mut c_void {
    let value = (*value).scalar() as u64;
    output.write((value ^ (value >> 32)) as i32);
    std::ptr::null_mut()
}
// API: M:android.util.ArrayMap#put(K,V), M:android.util.ArrayMap#get(Object)
unsafe extern "C" fn equal_i32(
    value: *const Borrowed<'_>,
    foreign: *const Borrowed<'_>,
    _instance_shortcut: bool,
    output: *mut bool,
) -> *mut c_void {
    output.write(
        foreign
            .as_ref()
            .is_some_and(|other| (*value).scalar() as i32 == other.scalar() as i32),
    );
    std::ptr::null_mut()
}
// API: M:android.util.ArrayMap#put(K,V), M:android.util.ArrayMap#get(Object)
unsafe extern "C" fn equal_i64(
    value: *const Borrowed<'_>,
    foreign: *const Borrowed<'_>,
    _instance_shortcut: bool,
    output: *mut bool,
) -> *mut c_void {
    output.write(
        foreign
            .as_ref()
            .is_some_and(|other| (*value).scalar() == other.scalar()),
    );
    std::ptr::null_mut()
}
static I32_KEYS: KeyOps = unsafe { KeyOps::new(hash_i32, equal_i32) };
static I64_KEYS: KeyOps = unsafe { KeyOps::new(hash_i64, equal_i64) };
unsafe impl MapKey for i32 {
    fn key_plan() -> KeyPlan {
        KeyPlan::Native(&I32_KEYS)
    }
}
unsafe impl MapKey for i64 {
    fn key_plan() -> KeyPlan {
        KeyPlan::Native(&I64_KEYS)
    }
}
unsafe impl MapKey for Utf16String {
    fn key_plan() -> KeyPlan {
        KeyPlan::Utf16
    }
}
// API: M:android.util.ArrayMap#containsValue(Object), M:java.util.Map.Entry#equals(Object)
unsafe extern "C" fn compare_i32(
    value: *const Borrowed<'_>,
    foreign: *const Borrowed<'_>,
    _instance_shortcut: bool,
    output: *mut bool,
) -> *mut c_void {
    equal_i32(value, foreign, _instance_shortcut, output)
}
// API: M:android.util.ArrayMap#containsValue(Object), M:java.util.Map.Entry#equals(Object)
unsafe extern "C" fn compare_i64(
    value: *const Borrowed<'_>,
    foreign: *const Borrowed<'_>,
    _instance_shortcut: bool,
    output: *mut bool,
) -> *mut c_void {
    equal_i64(value, foreign, _instance_shortcut, output)
}
unsafe impl MapCompare for i32 {
    fn equals_plan() -> EqualsPlan {
        EqualsPlan::Native(compare_i32)
    }
}
unsafe impl MapCompare for i64 {
    fn equals_plan() -> EqualsPlan {
        EqualsPlan::Native(compare_i64)
    }
}
unsafe impl MapCompare for Utf16String {
    fn equals_plan() -> EqualsPlan {
        EqualsPlan::Utf16
    }
}
unsafe impl MapHash for i32 {
    fn hash_plan() -> HashPlan {
        HashPlan::Native(hash_i32)
    }
}
unsafe impl MapHash for i64 {
    fn hash_plan() -> HashPlan {
        HashPlan::Native(hash_i64)
    }
}
unsafe impl MapHash for Utf16String {
    fn hash_plan() -> HashPlan {
        HashPlan::Utf16
    }
}

// API: M:java.lang.Object#toString()
unsafe extern "C" fn text_i32(
    value: *const Borrowed<'_>,
    context: *mut c_void,
    receive: TextReceive,
) -> *mut c_void {
    match integer_to_string((*value).scalar() as i32) {
        Ok(text) => receive(context, text.as_ptr(), text.len(), true),
        Err(error) => error.into_owned_handle(),
    }
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn text_i64(
    value: *const Borrowed<'_>,
    context: *mut c_void,
    receive: TextReceive,
) -> *mut c_void {
    #[cfg(not(any(native_framework_libcore, native_services_image)))]
    use native_long_sdk::to_string as long_to_string;
    match long_to_string((*value).scalar()) {
        Ok(text) => receive(context, text.as_ptr(), text.len(), true),
        Err(error) => error.into_owned_handle(),
    }
}
unsafe impl MapText for i32 {
    fn text_plan() -> TextPlan {
        TextPlan::Native(text_i32)
    }
}
unsafe impl MapText for i64 {
    fn text_plan() -> TextPlan {
        TextPlan::Native(text_i64)
    }
}
unsafe impl MapText for Utf16String {
    fn text_plan() -> TextPlan {
        TextPlan::Utf16
    }
}

unsafe impl MapData for i32 {
    fn with_input<R>(
        &self,
        receive: impl FnOnce(&Input<'_>) -> Result<R, CallbackFailure>,
    ) -> Result<R, CallbackFailure> {
        receive(&Input::scalar64(i64::from(*self), 0))
    }
    unsafe fn from_borrowed(value: &Borrowed<'_>) -> Result<Self, CallbackFailure> {
        Ok(value.scalar() as i32)
    }
}

unsafe impl MapData for i64 {
    fn with_input<R>(
        &self,
        receive: impl FnOnce(&Input<'_>) -> Result<R, CallbackFailure>,
    ) -> Result<R, CallbackFailure> {
        receive(&Input::scalar64(*self, 0))
    }
    unsafe fn from_borrowed(value: &Borrowed<'_>) -> Result<Self, CallbackFailure> {
        Ok(value.scalar())
    }
}

unsafe impl MapData for Utf16String {
    fn with_input<R>(
        &self,
        receive: impl FnOnce(&Input<'_>) -> Result<R, CallbackFailure>,
    ) -> Result<R, CallbackFailure> {
        // Utf16String's sole actual issuing contract already proves immutable,
        // aligned/readable data and isize-bounded length for this SAME owner.
        let units = self.units();
        let input = unsafe { Input::resident(self.as_reference(), units.as_ptr(), units.len(), 0) };
        receive(&input)
    }
    unsafe fn from_borrowed(value: &Borrowed<'_>) -> Result<Self, CallbackFailure> {
        let owner = value
            .reference()
            .expect("canonical Utf16String retains its actual owner");
        let units = value.utf16();
        Ok(Utf16String::from_owned_parts(
            owner.clone(),
            units.as_ptr(),
            units.len(),
        ))
    }
}

/// One invariant same-V result loan. It is deliberately not Send or Sync.
/// The original producer owns the actual member/MAIN admission through RETURN.
pub struct BorrowedValue<'a, V> {
    data: &'a Borrowed<'a>,
    _value: PhantomData<fn(V) -> V>,
    _thread: PhantomData<Rc<()>>,
}

impl<'a, V: MapData> BorrowedValue<'a, V> {
    unsafe fn from_data(data: &'a Borrowed<'a>) -> Self {
        Self {
            data,
            _value: PhantomData,
            _thread: PhantomData,
        }
    }

    /// Retains the same canonical V, keeping its actual thread/owning carrier.
    /// A scalar is copied; UTF16 retains its existing owner and span.
    pub fn to_owned(&self) -> Result<V, CallbackFailure> {
        unsafe { V::from_borrowed(self.data) }
    }

    /// Reads only this declaring V's canonical representation.
    ///
    /// # Safety
    /// The caller interprets exactly V, keeps all reads within this loan, and
    /// cannot escape/send a raw MAIN Reference. No generic type query or cast
    /// to another Native type is provided by this access.
    pub unsafe fn data(&self) -> &Borrowed<'a> {
        self.data
    }
}

#[derive(Debug)]
enum ReadContractFailure {
    RepeatedResult,
    MissingResult,
}
impl std::fmt::Display for ReadContractFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(match self {
            Self::RepeatedResult => "Native Map.get delivered more than one result",
            Self::MissingResult => "Native Map.get returned without its nullable result",
        })
    }
}
impl std::error::Error for ReadContractFailure {}

fn complete(error: *mut c_void) -> Result<(), CallbackFailure> {
    if error.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}

/// A finite view of a real Map implementation with the same Native K and V.
///
/// The original Map retains its algorithms, state and get/contains semantics.
/// Different implementations or APP/DSO profiles do not compare type/function
/// addresses. A real cross-family adapter explicitly supplies its exact same-K
/// query bridge and same-V result loan, rather than declaring incompatibility.
pub struct MapView<'a, K, V> {
    read: MapRead<'a>,
    _types: PhantomData<fn(K, V) -> (K, V)>,
    _thread: PhantomData<Rc<()>>,
}

impl<'a, K: MapData, V: MapData> MapView<'a, K, V> {
    /// Binds the original Map owner and its three same-K/V live operations.
    ///
    /// # Safety
    /// Owner and operations are one real declaring implementation, with the
    /// exact canonical Native K/V representations. The caller holds the full
    /// actual data source and any MAIN admission through this view's lifetime.
    /// Callbacks run synchronously on the calling thread and never unwind over
    /// C. Get completes its original method/finally/monitor exit before exactly
    /// one nullable result callback. No data guard spans that callback; the
    /// original result/member remains held until its RETURN. A failed get does
    /// not deliver a result; receiver failures are returned unchanged.
    pub unsafe fn from_owner(owner: &'a Reference, operations: &'static MapReadOps) -> Self {
        Self {
            read: MapRead::foreign(owner, operations),
            _types: PhantomData,
            _thread: PhantomData,
        }
    }

    pub(crate) unsafe fn from_array_map(
        owner: &'a Reference,
        operations: &'static MapReadOps,
    ) -> Self {
        Self {
            read: MapRead::array_map(owner, operations),
            _types: PhantomData,
            _thread: PhantomData,
        }
    }
    /// Borrows only this inseparably bound finite Map capability. Its operations
    /// remain unsafe without this same canonical K/V and whole source proof.
    pub fn read(&self) -> &MapRead<'a> {
        &self.read
    }
    /// Reads the original current Map size.
    pub fn size(&self) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        unsafe {
            complete(self.read.size(&mut output))?;
        }
        Ok(output)
    }

    /// Executes original containsKey on a real nullable same-K argument.
    pub fn contains_key(&self, key: Option<&K>) -> Result<bool, CallbackFailure> {
        let call = |input: *const Input<'_>| {
            let mut output = false;
            unsafe {
                complete(self.read.contains(input, &mut output))?;
            }
            Ok(output)
        };
        match key {
            Some(key) => key.with_input(|input| call(input)),
            None => call(std::ptr::null()),
        }
    }

    /// Completes original get, then consumes its actual nullable V loan.
    /// The higher-ranked receiver cannot retain a borrowed result as R. Owned
    /// readback uses `BorrowedValue::to_owned`, preserving the actual carrier.
    pub fn get<R, F>(&self, key: Option<&K>, mut receive: F) -> Result<R, CallbackFailure>
    where
        F: for<'value> FnMut(Option<BorrowedValue<'value, V>>) -> Result<R, CallbackFailure>,
    {
        struct Context<'callback, V, F, R> {
            receive: &'callback mut F,
            output: Option<R>,
            called: bool,
            failure: Option<CallbackFailure>,
            _value: PhantomData<fn(V) -> V>,
        }
        // API: M:android.util.ArrayMap#get(Object)
        unsafe extern "C" fn result<V: MapData, F, R>(
            context: *mut c_void,
            value: *const Borrowed<'_>,
        ) -> *mut c_void
        where
            F: for<'value> FnMut(Option<BorrowedValue<'value, V>>) -> Result<R, CallbackFailure>,
        {
            let context = &mut *context.cast::<Context<'_, V, F, R>>();
            if context.called {
                let error = CallbackFailure::new(ReadContractFailure::RepeatedResult);
                context.failure = Some(error.clone());
                return error.into_owned_handle();
            }
            context.called = true;
            match (context.receive)(value.as_ref().map(|value| BorrowedValue::from_data(value))) {
                Ok(value) => {
                    context.output = Some(value);
                    std::ptr::null_mut()
                }
                Err(error) => {
                    context.failure = Some(error.clone());
                    error.into_owned_handle()
                }
            }
        }
        let mut context = Context::<V, F, R> {
            receive: &mut receive,
            output: None,
            called: false,
            failure: None,
            _value: PhantomData,
        };
        let mut call = |input: *const Input<'_>| unsafe {
            complete(self.read.get(
                input,
                (&mut context as *mut Context<'_, V, F, R>).cast(),
                result::<V, F, R>,
            ))
        };
        match key {
            Some(key) => key.with_input(|input| call(input))?,
            None => call(std::ptr::null())?,
        }
        if let Some(error) = context.failure {
            return Err(error);
        }
        context
            .output
            .ok_or_else(|| CallbackFailure::new(ReadContractFailure::MissingResult))
    }
}

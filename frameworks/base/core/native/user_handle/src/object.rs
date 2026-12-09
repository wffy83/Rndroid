// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/UserHandle.java
//   Copyright (C) 2011 The Android Open Source Project

//! Canonical UserHandle object/cache in its original Framework owner. Value
//! arithmetic stays in the existing parent module; no APP invents a handle Ref.

#[cfg(native_framework_libcore)]
use crate::native_user_handle;
#[cfg(not(native_framework_libcore))]
extern crate self as native_user_handle_object;

use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use crate::native_sparse_array::SparseArray;
use once_cell::sync::OnceCell;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex},
};
mod original_text;
mod original_text_sdk;
mod uid_text;
mod value_members;
#[cfg(not(native_framework_libcore))]
pub use uid_text::{format_uid_builder, format_uid_print_writer, format_uid_string};
pub use value_members::{is_isolated, UserHandles};
#[cfg(not(native_framework_libcore))]
pub use value_members::{
    from_user_handles, get_calling_app_id, get_calling_user_id, get_user_handle_for_uid, my_user_id,
    parse_user_arg, read_from_parcel, to_user_handles, write_to_parcel, Creator, UserHandleList, CREATOR,
};
/// Original immutable identifier and the actual Arc allocation owned by its
/// canonical cache/callers. Java class prefixes and unused identity slots retire.
pub struct UserHandle {
    identifier: i32,
}
// Fixed handles / static member / original final objects / process end;
// cached / static member / eight original final handles / process end;
// extra / static member / SAME public SparseArray and its object monitor /
// process end. The short storage lock never spans Random construction/calls or
// retirement. There is no second cache, strong backedge or global object table.
struct Statics {
    all: Arc<UserHandle>,
    current: Arc<UserHandle>,
    current_or_self: Arc<UserHandle>,
    null: Arc<UserHandle>,
    owner: Arc<UserHandle>,
    system: Arc<UserHandle>,
    cached: Vec<Arc<UserHandle>>,
    extra: Mutex<SparseArray<Arc<UserHandle>>>,
    extra_monitor: Monitor,
}
static STATICS: OnceCell<Statics> = OnceCell::new();
fn statics() -> Result<&'static Statics, CallbackFailure> {
    STATICS.get_or_try_init(initialize)
}
/// Original static initializer, available at the actual Zygote preload boundary.
/// No VM Class/init state is constructed; all fields remain in this owner.
pub fn initialize_statics() -> Result<(), CallbackFailure> {
    statics().map(|_| ())
}
fn handle(identifier: i32) -> Arc<UserHandle> {
    Arc::new(UserHandle { identifier })
}
impl UserHandle {
    /// Immutable identifier of this same original allocation.
    pub fn identifier(&self) -> i32 {
        self.identifier
    }
    /// Original virtual hashCode reads mHandle, independently of identity hashing.
    pub fn hash_code(&self) -> i32 {
        self.identifier
    }
    /// Same retained allocation, never a wrapper/cache-key or a hash issuer.
    pub fn identity(&self) -> usize {
        self as *const Self as usize
    }
    /// Identifier equality on this actual nullable Native type.
    pub fn equals(&self, other: Option<&Self>) -> bool {
        other.is_some_and(|other| self.identifier == other.identifier)
    }
    /// Original instance getUid, using this same mHandle.
    pub fn get_uid(&self, app_id: i32) -> i32 {
        native_user_handle::get_uid(self.identifier, app_id)
    }
    /// Original deprecated owner check.
    pub fn is_owner(&self) -> bool {
        self.identifier == native_user_handle::USER_OWNER
    }
    /// Original system-user check.
    pub fn is_system(&self) -> bool {
        self.identifier == native_user_handle::USER_SYSTEM
    }
    /// Original Parcelable has no file descriptors.
    pub fn describe_contents(&self) -> i32 {
        0
    }
}
/// Explicit constructor/readFromParcel allocation, never a cache lookup; CREATOR uses of().
pub fn new(identifier: i32) -> Result<Arc<UserHandle>, CallbackFailure> {
    initialize_statics()?;
    Ok(handle(identifier))
}
fn initialize() -> Result<Statics, CallbackFailure> {
    // Original distinct OWNER and SYSTEM allocations, constants then 8 slots.
    let all = handle(-1);
    let current = handle(-2);
    let current_or_self = handle(-3);
    let null = handle(-10000);
    let owner = handle(0);
    let system = handle(0);
    let mut cached = Vec::new();
    cached
        .try_reserve_exact(8)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    // Original extra SparseArray(0) exists before filling CACHED_USER_HANDLES.
    let extra = SparseArray::try_with_capacity(0)?;
    for identifier in 10..18 {
        cached.push(handle(identifier));
    }
    Ok(Statics {
        all,
        current,
        current_or_self,
        null,
        owner,
        system,
        cached,
        extra: Mutex::new(extra),
        extra_monitor: Monitor::new(),
    })
}
/// Returns the original cached handle or creates its original extra-cache entry.
pub fn of(identifier: i32) -> Result<Arc<UserHandle>, CallbackFailure> {
    let fields = statics()?;
    let fixed = match identifier {
        0 => Some(&fields.system),
        -1 => Some(&fields.all),
        -2 => Some(&fields.current),
        -3 => Some(&fields.current_or_self),
        10..=17 => Some(&fields.cached[(identifier - 10) as usize]),
        -10000 => Some(&fields.null),
        _ => None,
    };
    if let Some(fixed) = fixed {
        return Ok(fixed.clone());
    }
    get_user_handle_from_extra_cache(identifier)
}
/// Original synchronized(sExtraUserHandleCache), including direct callers that
/// intentionally bypass the fixed cache. Every path uses this SAME monitor.
pub fn get_user_handle_from_extra_cache(
    identifier: i32,
) -> Result<Arc<UserHandle>, CallbackFailure> {
    let fields = statics()?;
    let _monitor = fields.extra_monitor.enter();
    let existing = {
        fields
            .extra
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(identifier)
    };
    if let Some(existing) = existing {
        return Ok(existing);
    }
    let size = {
        fields
            .extra
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .size_compacted()
    };
    if size >= native_user_handle::MAX_EXTRA_USER_HANDLE_CACHE_SIZE {
        #[cfg(target_os = "android")]
        {
            // Same shared Core Random() and nextInt(32), not an APP PRNG or a
            // deterministic victim. Original removal precedes newHandle/put.
            let random = crate::native_java_random_client::JavaRandom::new_default();
            let index =
                random.next_int(native_user_handle::MAX_EXTRA_USER_HANDLE_CACHE_SIZE as i32)?;
            let retired = {
                fields
                    .extra
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove_at(index)?
            };
            drop(retired);
        }
        #[cfg(not(target_os = "android"))]
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "original Random() shared default constructor is Android-only in this owner",
        )));
    }
    let same = handle(identifier);
    let retired = {
        fields
            .extra
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .put(identifier, same.clone())?
    };
    drop(retired);
    Ok(same)
}
/// Original public static sExtraUserHandleCache. Borrow the actual SparseArray;
/// callers end this short data loan before any callback. Synchronization uses
/// extra_cache_monitor(), including when calling of() reentrantly.
pub fn extra_cache() -> Result<&'static Mutex<SparseArray<Arc<UserHandle>>>, CallbackFailure> {
    Ok(&statics()?.extra)
}
/// SAME object monitor used by getUserHandleFromExtraCache.
pub fn extra_cache_monitor() -> Result<&'static Monitor, CallbackFailure> {
    Ok(&statics()?.extra_monitor)
}
/// Original ALL static final allocation.
pub fn all() -> Result<Arc<UserHandle>, CallbackFailure> {
    Ok(statics()?.all.clone())
}
/// Original CURRENT static final allocation.
pub fn current() -> Result<Arc<UserHandle>, CallbackFailure> {
    Ok(statics()?.current.clone())
}
/// Original CURRENT_OR_SELF static final allocation.
pub fn current_or_self() -> Result<Arc<UserHandle>, CallbackFailure> {
    Ok(statics()?.current_or_self.clone())
}
/// Original deprecated OWNER, distinct from the equal SYSTEM allocation.
pub fn owner() -> Result<Arc<UserHandle>, CallbackFailure> {
    Ok(statics()?.owner.clone())
}
/// Original SYSTEM static final allocation.
pub fn system() -> Result<Arc<UserHandle>, CallbackFailure> {
    Ok(statics()?.system.clone())
}
// API: M:android.os.UserHandle#of(int)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<UserHandle>());
}
// API: M:android.os.UserHandle#of(int)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<UserHandle>()));
}
/// Transfers this same canonical allocation into one independently owned API reference.
pub fn reference(value: Arc<UserHandle>) -> Reference {
    unsafe { Reference::from_class_parts(
        Arc::into_raw(value).cast(),
        retain,
        release, REFERENCE_CLASS.identity()) }
}
/// Resolve this original owner's UserHandle API result for another Framework
/// Parcelable. No of()/cache lookup may replace the supplied object's identity.
pub fn from_reference(value: &Reference) -> Result<Arc<UserHandle>, CallbackFailure> {
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"Reference is not the allocating UserHandle owner".encode_utf16().collect::<Vec<_>>())));
    }
    unsafe { Arc::increment_strong_count(value.as_ptr().cast::<UserHandle>());
        Ok(Arc::from_raw(value.as_ptr().cast::<UserHandle>())) }
}
unsafe fn original<'a>(value: *const Reference) -> Option<&'a UserHandle> {
    let value = value.as_ref()?;
    // The private typed SDK/API issuer proves the actual Native type. No
    // retainer address, layout prefix or class descriptor is used as evidence.
    Some(&*value.as_ptr().cast::<UserHandle>())
}
/// # Safety
/// Writable owned output; the same canonical original cache is used on every call.
// API: M:android.os.UserHandle#of(int)
#[no_mangle]
pub unsafe extern "C" fn native_user_handle_sdk_of(
    identifier: i32,
    output: *mut Reference,
) -> *mut c_void {
    match of(identifier) {
        Ok(value) => {
            output.write(reference(value));
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}
const _: native_user_handle_sdk::Constructor = native_user_handle_sdk_of;
/// # Safety
/// Same canonical original UserHandle, not an integer/temporary envelope pointer.
// API: M:android.os.UserHandle#getIdentifier(), M:java.lang.Object#hashCode()
#[no_mangle]
pub unsafe extern "C" fn native_user_handle_sdk_identifier(
    value: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    match original(value) {
        Some(value) => {
            output.write(value.identifier);
            std::ptr::null_mut()
        }
        None => CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "canonical Frame UserHandle issuer required",
        ))
        .into_owned_handle(),
    }
}
/// # Safety
/// Left is an actual Native UserHandle; right is null or the same Native type.
/// The private typed API proves both owners. A real heterogeneous Native caller
/// admits its own foreign domain before this call; no class-prefix cast occurs.
// API: M:java.lang.Object#equals(Object)
#[no_mangle]
pub unsafe extern "C" fn native_user_handle_sdk_equals(
    left: *const Reference,
    right: *const Reference,
    output: *mut bool,
) -> *mut c_void {
    let Some(left)=original(left)else{return native_throwable_sdk::null_pointer_failure().into_owned_handle();};
    output.write(left.equals(original(right)));
    std::ptr::null_mut()
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

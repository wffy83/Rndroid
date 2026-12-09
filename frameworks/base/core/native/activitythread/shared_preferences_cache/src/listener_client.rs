// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Safe declaration of the original SharedPreferences weak listener key.
use super::{CallbackFailure, NativeSharedPreferences};
use native_application_abi::fields::{ComponentPayloadKind, ComponentPayloadSource};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_shared_preferences_abi::{self as abi, PreferenceCaptureDeclaration, PreferenceKeyReceiver};
use std::{
    ffi::c_void,
    mem::ManuallyDrop,
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{Arc, Weak},
};

/// Notification on the original ActivityThread Handler, with the same preferences and key.
pub trait OnSharedPreferenceChange: Send + Sync + 'static {
    /// The original listener receives the same SharedPreferences and nullable key.
    fn on_shared_preference_changed(
        self: &Arc<Self>,
        preferences: &NativeSharedPreferences,
        key: Option<&str>,
    ) -> Result<(), CallbackFailure>;
}

/// Identity of the original weak listener key, used to remove its registration.
#[derive(Clone, Copy)]
pub struct PreferenceListenerKey(pub(super) usize);

impl PreferenceListenerKey {
    /// The original listener object must remain live through unregistration.
    pub fn of(listener: &impl OnSharedPreferenceChange) -> Self {
        Self(std::ptr::from_ref(listener) as usize)
    }
}

/// One weak-key registration declaration and the original listener's inward owner.
pub struct PreferenceChangeListener {
    pub(super) declaration: native_shared_preferences_abi::PreferenceChangeListener,
    _original: Option<SharedReference>,
}

struct Key<T, A> {
    listener: Weak<T>,
    application_owner: Option<Weak<A>>,
}

impl PreferenceChangeListener {
    /// Pair a listener with its original View or Activity and retain its inward fields.
    pub fn new<T, O>(listener: Weak<T>, source: ComponentPayloadSource, original: Arc<O>) -> Self
    where
        T: OnSharedPreferenceChange,
        O: Send + Sync + 'static,
    {
        let (kind, object) = source.into_parts();
        let capture = PreferenceCaptureDeclaration {
            kind: match kind {
                ComponentPayloadKind::View => abi::CAPTURE_VIEW,
                ComponentPayloadKind::Activity => abi::CAPTURE_ACTIVITY,
            },
            object,
            application_acquire: None,
            application_identity: 0,
            requires_app_owner: false,
        };
        Self::declare::<T, ()>(listener, capture, Some(arc_reference(original)), None)
    }

    /// Register a weak listener already owned by its original Application or component.
    pub fn for_application<T: OnSharedPreferenceChange>(listener: &Arc<T>, application: &SourceBinding) -> Self {
        Self::declare::<T, ()>(Arc::downgrade(listener), application_capture(application, false), None, None)
    }

    /// Pair the original Application listener with the same APP-owned weak capture.
    /// Both the listener and its APP owner are accepted under the preferences lock.
    pub fn for_application_with_owner<T, A>(listener: &Arc<T>, application: &SourceBinding, owner: Weak<A>) -> Self
    where
        T: OnSharedPreferenceChange,
        A: Send + Sync + 'static,
    {
        Self::declare(Arc::downgrade(listener), application_capture(application, true),
            Some(arc_reference(listener.clone())), Some(owner))
    }

    /// The same object identity retained in this declaration's registration.
    pub fn key(&self) -> PreferenceListenerKey { PreferenceListenerKey(self.declaration.identity) }

    fn declare<T, A>(listener: Weak<T>, capture: PreferenceCaptureDeclaration,
        original: Option<SharedReference>, owner: Option<Weak<A>>) -> Self
    where
        T: OnSharedPreferenceChange,
        A: Send + Sync + 'static,
    {
        let identity = listener.as_ptr() as usize;
        let key = Arc::new(Key { listener, application_owner: owner });
        Self {
            declaration: native_shared_preferences_abi::PreferenceChangeListener {
                identity,
                object: arc_reference(key),
                capture,
                promote: promote::<T, A>,
                on_change: on_change::<T>,
            },
            _original: original,
        }
    }
}

fn application_capture(application: &SourceBinding, requires_app_owner: bool) -> PreferenceCaptureDeclaration {
    PreferenceCaptureDeclaration {
        kind: abi::CAPTURE_APPLICATION,
        object: application.weak_owner().clone(),
        application_acquire: Some(application.acquire_operation()),
        application_identity: application.allocation_identity(),
        requires_app_owner,
    }
}

fn arc_reference<T: Send + Sync + 'static>(value: Arc<T>) -> SharedReference {
    unsafe { SharedReference::from_owned(Reference::from_raw_parts(
        Arc::into_raw(value).cast(), retain::<T>, release::<T>,
    )) }
}

// API: M:android.content.SharedPreferences#registerOnSharedPreferenceChangeListener(android.content.SharedPreferences.OnSharedPreferenceChangeListener)
unsafe extern "C" fn retain<T: Send + Sync>(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<T>()) };
}

// API: M:android.content.SharedPreferences#registerOnSharedPreferenceChangeListener(android.content.SharedPreferences.OnSharedPreferenceChangeListener)
unsafe extern "C" fn release<T: Send + Sync>(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<T>()) });
}

// API: M:android.content.SharedPreferences#registerOnSharedPreferenceChangeListener(android.content.SharedPreferences.OnSharedPreferenceChangeListener)
unsafe extern "C" fn promote<T: OnSharedPreferenceChange, A: Send + Sync + 'static>(
    data: *const c_void, context: *mut c_void, receive: PreferenceKeyReceiver,
) -> bool {
    let key = unsafe { &*data.cast::<Key<T, A>>() };
    let Some(listener) = key.listener.upgrade() else { return false };
    let owner = key.application_owner.as_ref().and_then(Weak::upgrade);
    let borrowed_owner = owner.as_ref().map(|owner| ManuallyDrop::new(unsafe {
        SharedReference::from_owned(Reference::from_raw_parts(Arc::as_ptr(owner).cast(), retain::<A>, release::<A>))
    }));
    // A live key is delivered even if its required APP owner has retired. The
    // implementation reports a capture failure and releases partial pins outside its lock.
    let owner_ptr = borrowed_owner.as_deref().map_or(std::ptr::null(), |value| value);
    unsafe { receive(context, arc_reference(listener), owner_ptr) };
    true
}

// API: M:android.content.SharedPreferences.OnSharedPreferenceChangeListener#onSharedPreferenceChanged(android.content.SharedPreferences,String)
unsafe extern "C" fn on_change<T: OnSharedPreferenceChange>(
    data: *const c_void, preferences: *mut c_void, key: *const u8, length: usize, present: bool,
) -> *mut c_void {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let listener = ManuallyDrop::new(unsafe { Arc::from_raw(data.cast::<T>()) });
        let preferences = ManuallyDrop::new(unsafe { NativeSharedPreferences::from_raw(preferences) });
        let key = if present {
            let bytes = if length == 0 { &[] } else { unsafe { std::slice::from_raw_parts(key, length) } };
            Some(std::str::from_utf8(bytes).map_err(CallbackFailure::new)?)
        } else { None };
        listener.on_shared_preference_changed(&preferences, key)
    })).unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("SharedPreferences callback panicked"))));
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

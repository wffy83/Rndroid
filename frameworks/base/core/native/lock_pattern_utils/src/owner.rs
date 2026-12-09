// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/widget/LockPatternUtils.java
// Copyright (C) 2007 The Android Open Source Project

//! LockPatternUtils.StrongAuthTracker's shared Handler, Binder and per-tracker state.
#[cfg(native_framework_libcore)]
use crate::native_property_invalidated_cache as property_cache;
#[cfg(not(native_framework_libcore))]
use native_property_invalidated_cache_client as property_cache;
mod constructor;
#[cfg(native_framework_libcore)]
pub(crate) use constructor::{
    native_lock_pattern_utils_register_tracker,
};
mod resources { include!(concat!(env!("OUT_DIR"), "/lock_pattern_resource_ids.rs")); }

#[cfg(native_framework_libcore)]
use crate::native_lock_settings_internal as native_lock_settings_internal_client;
use binder::{BinderFeatures, FromIBinder, Interface, SpIBinder, Strong};
use crate::native_context_impl::NativeApplicationContext;
use native_handler_runtime::{CallbackFailure, HandlerError, Looper, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_strong_auth_tracker_aidl::aidl::android::app::trust::IStrongAuthTracker::{
    BnStrongAuthTracker, IStrongAuthTracker,
};
use once_cell::sync::OnceCell;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    marker::PhantomData,
    rc::Rc,
    sync::{Arc, atomic::{AtomicI32, Ordering}},
};

struct State {
    default_flags: AtomicI32,
    flags: RefCell<BTreeMap<i32, i32>>,
    biometric: RefCell<BTreeMap<i32, bool>>,
    hook: Option<Box<dyn StrongAuthChangeHandler>>,
}
// Mutations occur only on the original tracker Handler. Out-of-Looper strong reads are allowed
// only under the caller's original subclass monitor, also held by its protected-method hook.
// Biometric state has no off-Looper read API on this admitted LSS path.
unsafe impl Send for State {}
unsafe impl Sync for State {}
impl State {
    fn flags(&self, user: i32) -> i32 {
        self.flags.borrow().get(&user).copied().unwrap_or_else(|| self.default_flags.load(Ordering::Acquire))
    }
    fn strong_change(&self, flags: i32, user: i32) {
        if let Some(hook) = &self.hook {
            hook.handle(BaseStrongAuthState { state: self, owner_thread: PhantomData }, flags, user);
        } else { self.base_strong_change(flags, user); }
    }
    fn base_strong_change(&self, flags: i32, user: i32) {
        if flags != self.flags(user) {
            if flags == self.default_flags.load(Ordering::Acquire) { self.flags.borrow_mut().remove(&user); }
            else { self.flags.borrow_mut().insert(user, flags); }
            // Original base onStrongAuthRequiredChanged is empty; LSS does not override it.
        }
    }
    fn biometric_change(&self, allowed: bool, user: i32) {
        let old = self.biometric.borrow().get(&user).copied().unwrap_or(true);
        if allowed != old {
            if allowed { self.biometric.borrow_mut().remove(&user); }
            else { self.biometric.borrow_mut().insert(user, false); }
            // Original base onIsNonStrongBiometricAllowedChanged is empty for this subclass.
        }
    }
}
enum Event { Strong(i32, i32), Biometric(bool, i32) }
struct Dispatch(Arc<State>);
impl TypedEventDispatcher<Event> for Dispatch {
    fn dispatch(&self, event: Event) {
        match event { Event::Strong(flags, user) => self.0.strong_change(flags, user),
            Event::Biometric(allowed, user) => self.0.biometric_change(allowed, user) }
    }
}
struct Stub { handler: Arc<OnceCell<TypedHandler<Event>>> }
impl Interface for Stub {}
impl Stub {
    fn send(&self, event: Event, what: i32) -> binder::Result<()> {
        match self.handler.get().expect("Tracker constructor completed").send(event,
            MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // sendToTarget ignores false.
            Err(error) => Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some(error.to_string()))),
        }
    }
}
impl IStrongAuthTracker for Stub {
    fn onStrongAuthRequiredChanged(&self, flags: i32, user: i32) -> binder::Result<()> {
        self.send(Event::Strong(flags, user), 1)
    }
    fn onIsNonStrongBiometricAllowedChanged(&self, allowed: bool, user: i32) -> binder::Result<()> {
        self.send(Event::Biometric(allowed, user), 2)
    }
}

/// Same original LockPatternUtils instance and service cache as the constructor-only client.
pub use crate::native_lock_pattern_utils_constructor::LockPatternUtils;
/// Original isSecure through this same instance's credential cache and LockSettings owner.
#[cfg(target_os = "android")]
pub fn is_secure(owner: &LockPatternUtils, user: i32)
    -> Result<bool, CallbackFailure> {
    // The constructor issues this opaque reference; no state is copied into the client.
    unsafe { constructor::is_secure(owner.owner_reference(), user) }
}
/// Original instance query through the same constructor owner and per-user/service caches.
#[cfg(target_os = "android")]
pub fn is_separate_profile_challenge_enabled(owner: &LockPatternUtils, user: i32)
    -> Result<bool, CallbackFailure> {
    // LockPatternUtils::new is the sole source of this Reference, not an arbitrary SDK object.
    unsafe { constructor::is_separate_profile_challenge_enabled(
        owner.owner_reference(), user) }
}
fn lock_settings_internal() -> binder::Result<native_lock_settings_internal_client::LockSettingsInternal> {
    native_lock_settings_internal_client::LockSettingsInternal::get().ok_or_else(||
        binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
            Some("Only available to system server itself")))
}
/// Original LockPatternUtils.createNewUser: nullable LocalServices lookup on each call,
/// followed by the original LocalService. No Binder identity clear or UID special case.
pub fn create_new_user(user: i32, serial: i32) -> binder::Result<()> {
    lock_settings_internal()?.create_new_user(user, serial)
}
/// Original LockPatternUtils.removeUser, through the same process-shared registry.
pub fn remove_user(user: i32) -> binder::Result<()> {
    lock_settings_internal()?.remove_user(user)
}
/// Original LockPatternUtils.unlockUserKeyIfUnsecured: nullable LocalService lookup on each
/// call, then the same LSS LocalService method on this thread and under its own SP monitor.
pub fn unlock_user_key_if_unsecured(user: i32)
    -> Result<(), CallbackFailure> {
    lock_settings_internal()
        .map_err(native_binder_death::failure::status_to_callback_failure)?
        .unlock_user_key_if_unsecured(user)
}

/// Original FRP_CREDENTIAL_ENABLED=true followed by this Context's actual Resources read.
pub fn frp_credential_enabled(context: &NativeApplicationContext) -> Result<bool, String> {
    context.system_context_boolean(resources::CONFIG_ENABLECREDENTIALFACTORYRESETPROTECTION)
}

/// Original LPU static invalidation, delegated to the one shared PropertyInvalidatedCache
/// owner (including its cork/disable state). No direct property write or owner-local nonce.
#[cfg(native_framework_libcore)]
pub use crate::native_system_properties::WriteError as CacheInvalidationError;
#[cfg(not(native_framework_libcore))]
pub use property_cache::PropertyWriteError as CacheInvalidationError;
/// Invalidates the credential-type cache, retaining the first original property-write error.
pub fn invalidate_credential_type_cache() -> Result<(), CacheInvalidationError> {
    // PropertyInvalidatedCache.createPropertyName(MODULE_SYSTEM, "getCredentialType").
    property_cache::invalidate(std::ffi::CStr::from_bytes_with_nul(
        b"cache_key.system_server.get_credential_type\0").expect("constant cache property"))
}
/// Reads this Context's actual retained Resources every time; not a process-default flag cache.
pub fn default_strong_auth_flags(context: &NativeApplicationContext) -> Result<i32, String> {
    context.system_context_boolean(resources::CONFIG_STRONGAUTHREQUIREDONBOOT)
        .map(|required| if required { 1 } else { 0 })
}
/// Original constructor failures before the tracker can be published.
#[derive(Debug)]
pub enum TrackerConstructionError {
    /// An explicit Handler Looper was null; this is not a resource lookup failure.
    MissingLooper,
    /// Actual Context Resources failure, still using that existing textual error boundary.
    Resources(String),
}
impl std::fmt::Display for TrackerConstructionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::MissingLooper => f.write_str("StrongAuthTracker constructed without a Looper"),
            Self::Resources(message) => f.write_str(message) }
    }
}
impl std::error::Error for TrackerConstructionError {}
/// Original base handler borrowed for the duration of the protected override.
pub struct BaseStrongAuthState<'a> {
    state: &'a State,
    owner_thread: PhantomData<Rc<()>>,
}

impl BaseStrongAuthState<'_> {
    /// Invokes the base method while the caller holds the original subclass monitor.
    pub fn handle_strong_auth_required_changed(&self, flags: i32, user: i32) {
        self.state.base_strong_change(flags, user);
    }
}

/// Original protected method overridden by the LockSettings and Notification services.
pub trait StrongAuthChangeHandler: Send + Sync + 'static {
    /// Runs synchronously on the tracker’s original Handler.
    fn handle(&self, base: BaseStrongAuthState<'_>, flags: i32, user: i32);
}

/// One original Tracker Binder reference, preserving its allocation and death identity.
#[derive(Clone)]
pub struct StrongAuthTrackerCallback(SpIBinder);

impl StrongAuthTrackerCallback {
    /// Returns the same Binder used for registration and death tracking.
    pub fn as_binder(&self) -> SpIBinder {
        self.0.clone()
    }

    /// # Safety
    /// The Binder must be registered as an IStrongAuthTracker callback.
    pub unsafe fn from_registered_binder(binder: SpIBinder) -> Self {
        Self(binder)
    }

    fn interface(&self) -> binder::Result<Strong<dyn IStrongAuthTracker>> {
        <dyn IStrongAuthTracker>::try_from(self.0.clone()).map_err(binder::Status::from)
    }

    /// Delivers locally on the allocating Stub or through the original remote AIDL proxy.
    pub fn strong_auth_required_changed(&self, flags: i32, user: i32) -> binder::Result<()> {
        self.interface()?.onStrongAuthRequiredChanged(flags, user)
    }

    /// Delivers the original second one-way callback.
    pub fn non_strong_biometric_allowed_changed(&self, allowed: bool, user: i32) -> binder::Result<()> {
        self.interface()?.onIsNonStrongBiometricAllowedChanged(allowed, user)
    }
}

/// Owns the original Tracker. Registered Binder references and queued work retain its state.
pub struct StrongAuthTracker {
    state: Arc<State>,
    stub: Strong<dyn IStrongAuthTracker>,
}

impl StrongAuthTracker {
    /// Initializes the Stub, its Handler and then the original Context flags.
    pub fn new(
        context: &NativeApplicationContext,
        hook: Option<Box<dyn StrongAuthChangeHandler>>,
    ) -> Result<Self, TrackerConstructionError> {
        let queue = Looper::current_queue();
        let state = Arc::new(State {
            default_flags: AtomicI32::new(0),
            flags: RefCell::new(BTreeMap::new()),
            biometric: RefCell::new(BTreeMap::new()),
            hook,
        });
        let handler = Arc::new(OnceCell::new());
        let stub = BnStrongAuthTracker::new_binder(
            Stub { handler: handler.clone() },
            BinderFeatures::default(),
        );
        let tracker = Self { state, stub };
        let typed_handler = queue.ok_or(TrackerConstructionError::MissingLooper)?
            .create_handler(false, false).typed(Arc::new(Dispatch(tracker.state.clone())));
        assert!(handler.set(typed_handler).is_ok(), "original final Handler initialized once");
        let flags = default_strong_auth_flags(context).map_err(TrackerConstructionError::Resources)?;
        tracker.state.default_flags.store(flags, Ordering::Release);
        Ok(tracker)
    }

    /// Returns the same original one-way Stub.
    pub fn binder(&self) -> StrongAuthTrackerCallback {
        StrongAuthTrackerCallback(self.stub.as_binder())
    }

    /// # Safety
    /// Call on the original Looper or under the subclass monitor used by the registered override.
    pub unsafe fn strong_auth_for_user(&self, user: i32) -> i32 {
        self.state.flags(user)
    }
}

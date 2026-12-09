// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original SubscriptionManager.OnSubscriptionsChangedListener instance and constructor.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::{CallbackFailure, HandlerExecutor, Looper};
use std::{ffi::c_void, sync::Arc};

/// Narrow reference to the original listener object, not to a RegistryManager wrapper.
#[repr(C)]
#[derive(Clone)]
pub struct SubscriptionListenerReference {
    /// Original object identity and lifetime operations.
    pub object: SharedReference,
    /// Invokes the consumer override; null is success, otherwise an owned CallbackFailure.
    pub changed: unsafe extern "C" fn(*const c_void) -> *mut c_void,
}
struct Listener<F> { _executor: HandlerExecutor, changed: F }
/// One listener object. Clones preserve the object used as the original manager-map key.
#[derive(Clone)]
pub struct OnSubscriptionsChangedListener { reference: SubscriptionListenerReference }
impl OnSubscriptionsChangedListener {
    /// Runs the original default constructor on the current Looper. The stored executor does
    /// not override an explicit Executor passed to addOnSubscriptionsChangedListener.
    pub fn new<F>(changed: F) -> Result<Self, CallbackFailure>
        where F: Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static {
        let queue = Looper::current_queue().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,
            "Can't create handler inside thread that has not called Looper.prepare()")))?;
        let handler = queue.create_handler(false, false);
        let executor = HandlerExecutor::new(&handler);
        unsafe extern "C" fn retain<F>(pointer: *const c_void) {
            Arc::increment_strong_count(pointer.cast::<Listener<F>>());
        }
        unsafe extern "C" fn release<F>(pointer: *const c_void) {
            Arc::decrement_strong_count(pointer.cast::<Listener<F>>());
        }
        unsafe extern "C" fn invoke<F>(pointer: *const c_void) -> *mut c_void
            where F: Fn() -> Result<(), CallbackFailure> {
            ((*pointer.cast::<Listener<F>>()).changed)().err()
                .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        Ok(Self { reference: SubscriptionListenerReference {
            object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(Arc::new(Listener { _executor: executor, changed })).cast(),
                retain::<F>, release::<F>,
            )) },
            changed: invoke::<F>,
        } })
    }
    /// Borrows this exact listener for an owner-specific registration operation.
    pub fn reference(&self) -> &SubscriptionListenerReference { &self.reference }
    /// Retains this original listener's API reference; does not run its constructor again.
    pub fn from_reference(reference: &SubscriptionListenerReference) -> Self {
        Self { reference: reference.clone() }
    }
    /// Original default onAddListenerFailed, used by this reached anonymous listener.
    pub fn on_add_listener_failed(&self) {
        native_log_output::warning(1 /* RADIO */, "SubscriptionManager", "onAddListenerFailed not overridden");
    }
}

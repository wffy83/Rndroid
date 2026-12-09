// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Borrowed Android API values and owned original-object leases for the Context SDK.
//! No Context, manager cache, callback dispatcher or authority state lives in this crate.
use std::ffi::c_void;

/// Borrowed original immutable UTF-16 value, including isolated code units.
#[repr(C)]
pub struct Utf16 {
    /// Original live code-unit backing.
    pub data: *const u16,
    /// Original number of code units.
    pub len: usize,
}
/// Synchronous original Uri.getPathSegments value result.
pub type UriSegmentsResult = unsafe extern "C" fn(*mut c_void, *const Utf16, usize);
#[path = "context_sdk_values.rs"]
mod values;
pub use values::{Intent, IntentData, IntentFilter, ReceiverRegistrationSpec};

/// Received Intent's process-local state and the same original owner lease.
/// The selected value Parcel is not a reconstruction of arbitrary Bundle values.
/// Local trust/defusable state is not serialized by Intent.writeToParcel.
#[repr(C)]
#[derive(Clone)]
pub struct ReceivedIntentState {
    /// Same prepared Intent/owner payload allocation, opaque to an APP.
    pub object: native_application_abi::SharedReference,
    /// Original Intent process-local trust bits.
    pub local_flags: i32,
    /// Original Bundle.setDefusable process-entry policy, including typed DTO extras.
    pub extras_defusable: bool,
    /// Presence of real typed extras or the original opaque owner payload.
    pub has_extras: bool,
    /// Retained bytes still require their original owner's decoder, not an empty Bundle.
    pub has_owner_payload: bool,
}
impl std::fmt::Debug for ReceivedIntentState {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("ReceivedIntentState").field("local_flags", &self.local_flags)
            .field("extras_defusable", &self.extras_defusable)
            .field("has_extras", &self.has_extras)
            .field("has_owner_payload", &self.has_owner_payload).finish_non_exhaustive()
    }
}

/// Original BroadcastReceiver subclass callback with an actual PendingResult lease.
#[repr(C)]
#[derive(Clone)]
pub struct ReceiverDispatch {
    /// Resident lifetime of the actual subclass callback allocation.
    pub object: native_application_abi::SharedReference,
    /// Acquires the same original enclosing object only for an outward receiver
    /// publication. Each present=false leaves its output untouched. The last
    /// flag identifies an inward code binding: when required but no code root
    /// can be acquired, no subclass callback runs. A code root, when present,
    /// is transferred before entering the enclosing-object callback, including
    /// its failure path. The resident reader releases target before code.
    // API: C:android.content.BroadcastReceiver#<init>()
    pub outward_reference: unsafe extern "C" fn(*const c_void, *mut Reference,
        *mut bool, *mut Reference, *mut bool, *mut bool) -> *mut c_void,
    /// Typed Intent, borrowed original PendingResult with its sending user, and exactly mOuterContext. The latter
    /// roots the component/image until callback and release return; failure is owned.
    /// The final borrowed reference is this same Record's receiver. Cloning it
    /// retains the real receiver/dispatch/code source, not a client wrapper.
    pub on_receive: unsafe extern "C" fn(*const c_void, *mut c_void,
        *const Reference, i32, *const Reference, *const ReceivedIntentState,
        *const Reference) -> *mut c_void,
    /// Actual virtual Object.toString at the original receiving-error catch. The
    /// class and identity hash belong to this same constructor-issued receiver;
    /// the UTF-16 result is synchronously borrowed by its resident collector.
    pub object_to_string: unsafe extern "C" fn(*const c_void, *const u8, usize, i32,
        *mut c_void, unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void,
}

/// ContentObserver subclass callback; only the original URI collection and flags cross C.
#[repr(C)]
#[derive(Clone)]
pub struct ObserverDispatch {
    /// Resident lease of the original observer subclass.
    pub object: native_application_abi::SharedReference,
    /// Synchronous value Parcel callback, returning one owned original failure or null.
    pub changed: unsafe extern "C" fn(*const c_void, *mut c_void) -> *mut c_void,
}
/// ContentObserver subclass lifetime construction at the original mTransport publication
/// point. The factory's resident dispatch holds inward edges only; success transfers one
/// complete callback dispatch rooting that same subclass, failure transfers its original CF.
#[repr(C)]
#[derive(Clone)]
pub struct ObserverRootFactory {
    /// Inward-only subclass factory lease, separate from each published generation.
    pub object: native_application_abi::SharedReference,
    /// Transfers the complete same subclass dispatch at original mTransport publication.
    // API: C:android.database.ContentObserver#<init>(android.os.Handler)
    pub create: unsafe extern "C" fn(*const c_void, *mut ObserverDispatch) -> *mut c_void,
}
pub use native_application_abi::{Reference, SharedReference, ResourceStringView as Text};
pub use native_context_abi::StatusRef;

/// Original createWindowContext result's same-object private-member projection.
/// The ordinary returned Context is still outward. Only the matched SDK member
/// conversion uses this metadata; escaping uses promote the same WindowContext.
#[repr(C)]
#[derive(Clone)]
pub struct WindowContextInwardReference {
    /// Same ContextImpl/outer object with an inward member lifetime reference.
    pub context: native_application_abi::Context,
    /// Allocating owner's member lease; opaque to APP and other owners.
    pub object: native_application_abi::SharedReference,
    /// Transfers one whole outward Context when that same object is still live.
    /// Success writes presence; false leaves output untouched. A nonnull
    /// return owns the actual source-admission failure, not a released object.
    // API: M:android.content.Context#createWindowContext(android.view.Display,int,android.os.Bundle)
    pub promote: unsafe extern "C" fn(*const c_void,*mut bool,*mut native_application_abi::Context)->*mut c_void,
}

/// Original FoldStateListener Consumer<Boolean>, not an owner state/cache.
#[repr(C)]
#[derive(Clone)]
pub struct FoldStateConsumerDispatch {
    /// Same supplied Consumer and its original code-resident release.
    pub object: native_application_abi::SharedReference,
    /// Original Consumer.accept at the Frame callback's committed lastResult.
    // API: M:java.util.function.Consumer#accept(T)
    pub accept: unsafe extern "C" fn(*const c_void, bool) -> *mut c_void,
}

/// Original DeviceStateCallback and the three virtuals reached by Global's replay.
#[repr(C)]
#[derive(Clone)]
pub struct DeviceStateCallbackDispatch {
    /// Same supplied APP callback object, released by its own resident operations.
    pub object: native_application_abi::SharedReference,
    /// Original mutable supported-state copy, synchronously borrowed during invocation.
    pub supported: unsafe extern "C" fn(*const c_void, *const i32, usize) -> *mut c_void,
    /// Original base-state callback.
    pub base: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
    /// Original current-state callback.
    pub current: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
}
/// The actual Executor input at DeviceStateManager.registerCallback. No queue lives here.
#[repr(C)]
#[derive(Clone)]
pub struct DeviceStateExecutorDispatch {
    /// Same original executor allocation; it decides inline versus enqueue/rejection.
    pub object: native_application_abi::SharedReference,
    /// Transfers one original Runnable reference on every path, including rejection.
    pub execute: unsafe extern "C" fn(*const c_void, Reference,
        unsafe extern "C" fn(*const c_void) -> *mut c_void) -> *mut c_void,
}

/// Same original DisplayListener, borrowed at registration. Its whole outward
/// source is acquired before Global can accept it, not reconstructed at dequeue.
#[repr(C)]
#[derive(Clone)]
pub struct DisplayListenerDispatch {
    /// Exact-size receipt for paired publisher/reader.
    pub struct_size: u32,
    /// Reserved zero; no alternate compatible form.
    pub reserved: u32,
    /// The original APP listener allocation, not a dispatcher identity cookie.
    pub object: native_application_abi::SharedReference,
    /// Original onDisplayAdded; null or one owned original failure.
    pub added: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
    /// Original onDisplayChanged on the selected Handler thread.
    pub changed: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
    /// Original onDisplayRemoved on the selected Handler thread.
    pub removed: unsafe extern "C" fn(*const c_void, i32) -> *mut c_void,
}

/// Exactly one synchronous completion; the Status borrows its producer until return.
/// A non-null failure transfers one original CallbackFailure lease to the receiver.
pub type Complete = unsafe extern "C" fn(*mut c_void, StatusRef, *mut c_void);
/// A nullable manager result. Successful references are borrowed during this callback;
/// the receiver retains them with their original C operations, never by reading the payload.
pub type ReferenceResult = unsafe extern "C" fn(*mut c_void, *const Reference,
    StatusRef, *mut c_void);
/// Synchronous borrowed typed object result from a Context getter.
pub type ContextObjectResult<T> = unsafe extern "C" fn(*mut c_void, *const T, StatusRef, *mut c_void);

/// Original AppWidgetManager lease shared by the Context and constructor SDKs.
/// Its thread contract remains that of the original non-shared Reference.
#[repr(transparent)]
#[derive(Clone)]
pub struct AppWidgetManagerHandle(Reference);

impl AppWidgetManagerHandle {
    /// Admits a lease issued by the original AppWidgetManager getter.
    #[doc(hidden)]
    pub fn from_owner_reference(reference: Reference) -> Option<Self> {
        reference.has_class(native_application_abi::ReferenceClass::CONTEXT_APP_WIDGET_MANAGER)
            .then_some(Self(reference))
    }

    /// Borrows the retained original manager for its synchronous API.
    pub fn as_reference(&self) -> &Reference {
        &self.0
    }
}

/// Original Context result; the caller clones the borrowed Context only on success.
pub type ContextResult = unsafe extern "C" fn(*mut c_void, *const native_application_abi::Context,
    StatusRef, *mut c_void);
/// createPackageContext's checked NameNotFound branch is classified by its actual producer.
/// The Boolean is not a diagnostic or guessed Binder exception code.
pub type PackageContextResult = unsafe extern "C" fn(*mut c_void,
    *const native_application_abi::Context, bool, StatusRef, *mut c_void);
/// Synchronous original Resources lease. A null view is a null Resources object.
pub type ResourcesResult = unsafe extern "C" fn(*mut c_void,
    *const native_resources_read_abi::ResourcesSdkView);

/// Original Context-aware service factory inputs, all borrowed during createService.
#[repr(C)]
pub struct ServiceFactoryArgs {
    /// Cycle-free original outer Context reference, never an Application replacement.
    pub outer: Reference,
    /// ConnectivityManager's existing C constructor operations, or null for another wrapper.
    pub connectivity: *const native_connectivity_manager_client::ConstructorContext,
}
/// Original module's stateless Context-aware wrapper factory.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ServiceFactory {
    /// Null remains the original null-producer registration error.
    pub create: Option<unsafe extern "C" fn(*const ServiceFactoryArgs,
        *mut binder::unstable_api::AIBinder, ReferenceResult, *mut c_void)>,
}

/// Only the actually reached SystemService public lifecycle, not any concrete hidden constructor.
/// The resident service owner owns the object; these operations borrow its same original Context.
#[repr(transparent)]
#[derive(Clone)]
pub struct SystemService(SystemServiceParts);

impl SystemService {
    /// Receives an original SystemService and its lifecycle operations.
    ///
    /// # Safety
    /// The allocating service owner issued all parts for this same instance
    /// and keeps the operations and object live through final release.
    pub unsafe fn from_owner_parts(parts: SystemServiceParts) -> Self {
        Self(parts)
    }
}

impl std::ops::Deref for SystemService {
    type Target = SystemServiceParts;

    fn deref(&self) -> &Self::Target { &self.0 }
}

/// C layout of the object and lifecycle methods paired by the original service owner.
#[repr(C)]
#[derive(Clone)]
pub struct SystemServiceParts {
    /// Original service instance lease; retain/release never publish or start another service.
    pub object: SharedReference,
    /// SystemService.getContext, returning the original constructor-selected Context.
    pub get_context: unsafe extern "C" fn(*const c_void, ContextResult, *mut c_void),
    /// SystemService.onStart on the original system-server main Looper.
    pub on_start: unsafe extern "C" fn(*const c_void, Complete, *mut c_void),
    /// SystemService.onBootPhase, with the original phase and failure escape.
    pub on_boot_phase: unsafe extern "C" fn(*const c_void, i32, Complete, *mut c_void),
}

/// Immutable scalar fields of the original PowerSaveState returned by PowerManager.
/// A nullable state is represented by the caller's separate presence output.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PowerSaveState {
    /// Service-specific BatterySaverPolicy result.
    pub battery_saver_enabled: bool,
    /// Original global battery-saver bit from the same policy state.
    pub global_battery_saver_enabled: bool,
    /// Original location mode.
    pub location_mode: i32,
    /// Original sound-trigger mode.
    pub sound_trigger_mode: i32,
    /// Original brightness factor.
    pub brightness_factor: f32,
}

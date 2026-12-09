// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ITransitionPlayer Stub holder and stateless WindowOrganizer/metrics SDK calls.

#[cfg(not(native_framework_libcore))]
extern crate self as native_transition_player_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_display_change_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_task_organizer_sdk;

use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
/// Same ABI readouts used by the issuing Framework and APP client.
#[path = "transition_value_abi.rs"]
pub mod value_abi;
#[path = "transition_info_sdk_client.rs"]
mod transition_info;
pub use transition_info::{TransitionInfo};
#[cfg(not(native_framework_libcore))]
pub use transition_info::{Change, RemoteAnimationTarget, Root};
#[path = "transition_request_sdk_client.rs"]
mod transition_request;
#[cfg(not(native_framework_libcore))]
pub use transition_request::{DisplayChange, Request, TransitionRequestInfo};
/// Original remote playback Binder contracts shared by Shell and Quickstep.
#[path = "remote_transition_playback.rs"]
pub mod remote_transition_playback;

/// Same inner Stub declaration. Resident constructor edges are inward; asBinder
/// acquires the actual enclosing object before its native carrier escapes.
#[repr(C)]
#[derive(Clone)]
pub struct PlayerDeclaration {
    /// Original client-local declaration, not a second player identity.
    pub object: SharedReference,
    /// Transfers the same enclosing object's outward lease or its original failure.
    // API: M:android.os.IInterface#asBinder()
    pub root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
    /// Original typed Binder callback; both transactions belong to Framework.
    pub ready: unsafe extern "C" fn(
        *const c_void, *mut binder::unstable_api::AIBinder, *const Reference,
        *const Reference, *const Reference,
    ) -> *mut c_void,
    /// Original nullable request Binder callback.
    pub request: unsafe extern "C" fn(
        *const c_void, *mut binder::unstable_api::AIBinder, *const Reference,
    ) -> *mut c_void,
}
/// Original unregistered Binder Stub object, with one stable weak carrier cache.
#[derive(Clone)]
pub struct TransitionPlayer(SharedReference);
impl TransitionPlayer {
    /// Original Binder superclass construction and declaring subclass metadata.
    pub fn new(declaration:&PlayerDeclaration, source:&SourceBinding)->Result<Self,CallbackFailure>{
        extern "C"{fn native_transition_player_sdk_new(declaration:*const PlayerDeclaration,source:*const SourceBinding,output:*mut SharedReference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();
        complete(unsafe{native_transition_player_sdk_new(declaration,source,output.as_mut_ptr())})?;
        Ok(Self(unsafe{output.assume_init()}))
    }
    /// Borrow of that same constructor-issued object, not its transient native carrier.
    pub fn as_reference(&self)->&Reference{self.0.as_reference()}
}
/// Original stateless WindowOrganizer instance used by this graph.
pub struct WindowOrganizer;
/// Original WindowContainerTransactionCallback's same inner Stub declaration.
#[repr(C)]
#[derive(Clone)]
pub struct TransactionCallbackDeclaration {
    /// Resident subclass body, not a permanent outer Application/queue root.
    pub object: SharedReference,
    /// Same outer object's actual outward lease before Binder escape/invocation.
    // API: M:android.os.IInterface#asBinder()
    pub root: unsafe extern "C" fn(*const c_void, *mut Reference) -> *mut c_void,
    /// Original nullable Transaction argument; the override performs its own original Executor.
    // API: M:android.window.WindowContainerTransactionCallback#onTransactionReady(int,android.view.SurfaceControl.Transaction)
    pub ready: unsafe extern "C" fn(*const c_void, i32, *const Reference) -> *mut c_void,
}
/// Original callback object and final inner Stub, with no APP Binder engine.
#[derive(Clone)]
pub struct TransactionCallback(SharedReference);
impl TransactionCallback {
    /// Original Binder field initializer, without evaluating WindowOrganizer Singleton.
    pub fn new(declaration: &TransactionCallbackDeclaration, source: &SourceBinding)
        -> Result<Self, CallbackFailure> {
        extern "C" { fn native_window_container_transaction_callback_sdk_new(
            declaration: *const TransactionCallbackDeclaration, source: *const SourceBinding,
            output: *mut SharedReference) -> *mut c_void; }
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_window_container_transaction_callback_sdk_new(declaration,
            source, output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Same original callback object for WindowOrganizer.
    pub fn as_reference(&self) -> &Reference { self.0.as_reference() }
}
impl Default for WindowOrganizer { fn default()->Self{Self::new()} }
impl WindowOrganizer{
    /// Original applySyncTransaction and returned sync ID, not a commit-success marker.
    pub fn apply_sync_transaction(&self,
        transaction: Option<&crate::native_display_change_sdk::WindowContainerTransaction>,
        callback: Option<&TransactionCallback>) -> Result<i32, CallbackFailure> {
        extern "C" { fn native_window_organizer_sdk_apply_sync_transaction(
            transaction: *const Reference, callback: *const Reference, output: *mut i32) -> *mut c_void; }
        let mut output = -1;
        complete(unsafe { native_window_organizer_sdk_apply_sync_transaction(
            transaction.map_or(std::ptr::null(), |value| value.as_reference()),
            callback.map_or(std::ptr::null(), |value| value.as_reference()), &mut output) })?;
        Ok(output)
    }
    /// Original no-field constructor; does not evaluate the controller Singleton.
    pub fn new()->Self{Self}
    /// Original nullable token branch and same libgui default-queue sharing.
    pub fn share_transaction_queue(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_window_organizer_sdk_share_queue(output:*mut bool)->*mut c_void;}
        let mut output=false;complete(unsafe{native_window_organizer_sdk_share_queue(&mut output)})?;Ok(output)
    }
    /// Original WindowOrganizer.startNewTransition on the shared controller.
    pub fn start_new_transition(&self, transition_type: i32,
        transaction: Option<&crate::native_display_change_sdk::WindowContainerTransaction>,
    ) -> Result<Option<binder::SpIBinder>, CallbackFailure> {
        extern "C" {
            fn native_window_organizer_sdk_start_new_transition(
                transition_type: i32, transaction: *const Reference,
                output: *mut *mut binder::unstable_api::AIBinder,
            ) -> *mut c_void;
        }
        let mut token = std::ptr::null_mut();
        complete(unsafe { native_window_organizer_sdk_start_new_transition(
            transition_type, transaction.map_or(std::ptr::null(), |value| value.as_reference()), &mut token,
        ) })?;
        Ok(unsafe { binder::unstable_api::new_spibinder(token) })
    }

    /// Original WindowOrganizer.startTransition on WMCore's request token.
    pub fn start_transition(&self, token: &binder::SpIBinder,
        transaction: Option<&crate::native_display_change_sdk::WindowContainerTransaction>,
    ) -> Result<(), CallbackFailure> {
        extern "C" {
            fn native_window_organizer_sdk_start_transition(
                token: *mut binder::unstable_api::AIBinder, transaction: *const Reference,
            ) -> *mut c_void;
        }
        complete(unsafe { native_window_organizer_sdk_start_transition(
            token.as_raw(), transaction.map_or(std::ptr::null(), |value| value.as_reference()),
        ) })
    }

    /// Original WindowOrganizer.finishTransition. A callback, when supplied, uses its
    /// original Binder transport and sync ID.
    pub fn finish_transition(&self, token: &binder::SpIBinder,
        transaction: Option<&crate::native_display_change_sdk::WindowContainerTransaction>,
        callback: Option<&TransactionCallback>,
    ) -> Result<i32, CallbackFailure> {
        extern "C" {
            fn native_window_organizer_sdk_finish_transition(
                token: *mut binder::unstable_api::AIBinder, transaction: *const Reference,
                callback: *const Reference, output: *mut i32,
            ) -> *mut c_void;
        }
        let mut sync_id = -1;
        complete(unsafe { native_window_organizer_sdk_finish_transition(
            token.as_raw(),
            transaction.map_or(std::ptr::null(), |value| value.as_reference()),
            callback.map_or(std::ptr::null(), |value| value.as_reference()),
            &mut sync_id,
        ) })?;
        Ok(sync_id)
    }

    /// Original same player registration with Remote-only SystemServer rethrow.
    pub fn register_player(&self,player:&TransitionPlayer)->Result<(),CallbackFailure>{
        extern "C"{fn native_window_organizer_sdk_register_player(player:*const Reference)->*mut c_void;}
        complete(unsafe{native_window_organizer_sdk_register_player(player.as_reference())})
    }
}
/// Preloads the actual original Framework TransitionMetrics singleton.
pub fn preload_metrics()->Result<(),CallbackFailure>{
    extern "C"{fn native_transition_metrics_sdk_get_instance(output:*mut Reference)->*mut c_void;}
    let mut output=MaybeUninit::uninit();complete(unsafe{native_transition_metrics_sdk_get_instance(output.as_mut_ptr())})?;
    drop(unsafe{output.assume_init()});Ok(())
}
fn complete(failure:*mut c_void)->Result<(),CallbackFailure>{
    if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}
}

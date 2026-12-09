// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Shell-shared IStartingWindowListener generated protocol. This
//! AIDL belongs to the static SystemUISharedLib sources, not a Frame service.
use binder::{binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, FLAG_ONEWAY}, BinderFeatures, SpIBinder};
use native_binder_constructor_abi::Declaration;
use native_binder_constructor_sdk::{BinderImplementation,LogicalBinder,TransactionMetadata};
use native_binder_failure_sdk::{self as wire, BinderTransactionFailure};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
/// Original Shell IStartingWindow descriptor.
pub const CONTROLLER_DESCRIPTOR: &str = "com.android.wm.shell.startingsurface.IStartingWindow";
const LISTENER_DESCRIPTOR: &str = "com.android.wm.shell.startingsurface.IStartingWindowListener";
/// Explicit ordinal in IStartingWindow.aidl.
pub const SET_LISTENER: u32 = FIRST_CALL_TRANSACTION + 43;
const ON_TASK_LAUNCHING: u32 = FIRST_CALL_TRANSACTION;

/// Register or clear the original launcher endpoint.
pub fn set_listener(controller: &SpIBinder, listener: Option<&SpIBinder>)
    -> Result<(), BinderTransactionFailure> {
    let descriptor = CONTROLLER_DESCRIPTOR.encode_utf16().collect::<Vec<_>>();
    wire::transact_with_descriptor(controller, &descriptor, SET_LISTENER, FLAG_ONEWAY, false, |mut parcel| {
        wire::write_strong_binder(&mut parcel, listener)
    }).map(|_| ())
}

/// Forward one task's starting surface type and background color.
pub fn on_task_launching(listener: &SpIBinder, task: i32, kind: i32, color: i32)
    -> Result<(), BinderTransactionFailure> {
    let descriptor = LISTENER_DESCRIPTOR.encode_utf16().collect::<Vec<_>>();
    wire::transact_with_descriptor(listener, &descriptor, ON_TASK_LAUNCHING,
        FLAG_ONEWAY, false, |mut parcel| {
            wire::write_int(&mut parcel, task)?;
            wire::write_int(&mut parcel, kind)?;
            wire::write_int(&mut parcel, color)
        }).map(|_| ())
}
/// Same concrete starting-window listener retained by the original logical Stub.
pub trait Listener:Send+Sync+'static{
    /// Original onTaskLaunching arguments and synchronous owned callback failure.
    fn on_task_launching(&self,task:i32,supported_type:i32,color:i32)->Result<(),CallbackFailure>;
}
struct Stub{body:Arc<dyn Listener>}
impl BinderImplementation for Stub{
    fn on_transact(&self,code:u32,data:&BorrowedParcel<'_>,_reply:&mut BorrowedParcel<'_>)
        ->Result<Result<(),binder::StatusCode>,CallbackFailure>{
        if code != ON_TASK_LAUNCHING { return Ok(Err(binder::StatusCode::UNKNOWN_TRANSACTION)); }
        let task=data.read().map_err(|error|native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let kind=data.read().map_err(|error|native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        let color=data.read().map_err(|error|native_binder_failure_sdk::status_to_callback_failure(error.into()))?;
        wire::enforce_no_data_avail(data)?;
        self.body.on_task_launching(task,kind,color)?;Ok(Ok(()))
    }
}
/// Original Stub superclass constructor; no native peer is published here.
/// # Safety
/// declaration describes this SAME resident subclass and its real weak outer.
pub unsafe fn new(body:Arc<dyn Listener>,declaration:&Declaration)->Result<LogicalBinder,CallbackFailure>{
    native_binder_constructor_sdk::new_attached_logical(Stub{body},BinderFeatures::default(),declaration,
        LISTENER_DESCRIPTOR,
        "com.android.launcher3.QuickstepTransitionManager$StartingWindowListener",
        &[TransactionMetadata{code:ON_TASK_LAUNCHING,method_name:"onTaskLaunching",
            trace_name:"AIDL::java::IStartingWindowListener::onTaskLaunching::server"}])
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/ErrorDialogController.java
// Copyright (C) 2020 The Android Open Source Project

//! Original per-ProcessRecord ErrorDialogController's selected ANR dialog fields.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{app_not_responding_dialog::AnrDialogData,process::ProcessAnrReference};
use native_framework::{native_application_abi::SharedReference,
    native_context_impl::NativeApplicationContext, native_dialog::DialogReference,
    native_handler_runtime::{CallbackFailure,CallbackToken,Handler},
    native_message::RustMessageCallback};
use std::sync::{Arc,Mutex,MutexGuard};

/// Same android.app.AnrController interface selected from ATMS's original list.
pub use native_framework::native_activity_manager_internal_client::AnrController as AnrDelayController;

type DialogList=Arc<Mutex<Vec<DialogReference>>>;
#[derive(Default)]
struct Fields{
    crash_dialogs:Option<DialogList>,anr_dialogs:Option<DialogList>,
    violation_dialogs:Option<DialogList>,wait_dialog:Option<DialogReference>,
    anr_controller:Option<Arc<dyn AnrDelayController>>
}
pub(crate) struct ErrorDialogController{fields:Mutex<Fields>}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
impl ErrorDialogController{
    pub(crate) fn new()->Self{Self{fields:Mutex::new(Fields::default())}}
    pub(crate) fn has_debug_waiting_dialog(&self)->bool{lock(&self.fields).wait_dialog.is_some()}
    pub(crate) fn clear_all_error_dialogs(&self,handler:&Handler)->Result<(),CallbackFailure>{
        let crash=lock(&self.fields).crash_dialogs.clone();
        if let Some(crash)=crash{
            schedule(handler,crash,Operation::Dismiss)?;
            let retired=lock(&self.fields).crash_dialogs.take();drop(retired);
        }
        self.clear_anr_dialogs(handler)?;
        let violation=lock(&self.fields).violation_dialogs.clone();
        if let Some(violation)=violation{
            schedule(handler,violation,Operation::Dismiss)?;
            let retired=lock(&self.fields).violation_dialogs.take();drop(retired);
        }
        let waiting=lock(&self.fields).wait_dialog.clone();
        if let Some(waiting)=waiting{
            schedule(handler,Arc::new(Mutex::new(vec![waiting])),Operation::Dismiss)?;
            let retired=lock(&self.fields).wait_dialog.take();drop(retired);
        }
        Ok(())
    }
    pub(crate) fn has_anr_dialogs(&self)->bool{lock(&self.fields).anr_dialogs.is_some()}
    pub(crate) fn anr_controller(&self)->Option<Arc<dyn AnrDelayController>>{
        lock(&self.fields).anr_controller.clone()
    }
    pub(crate) fn set_anr_controller(&self,controller:Option<Arc<dyn AnrDelayController>>){
        let retired=std::mem::replace(&mut lock(&self.fields).anr_controller,controller);drop(retired);
    }
    /// Caller owns original mProcLock. Actual constructors and rooted fields are
    /// admitted on UiThread, outside every additional native storage borrow.
    pub(crate) fn show_anr_dialogs(&self,data:Arc<AnrDialogData>,process:&ProcessAnrReference,
        last_used_only:bool, ui_handler:&Handler,
        fallback_context:impl FnOnce()->Result<NativeApplicationContext,CallbackFailure>,
        mut construct:impl FnMut(NativeApplicationContext,Arc<AnrDialogData>)->Result<DialogReference,CallbackFailure>)
        ->Result<(),CallbackFailure>{
        let mut contexts=Vec::new();
        if !last_used_only{process.window().display_contexts_with_error_dialogs(&mut contexts)?;}
        if contexts.is_empty()||last_used_only{
            contexts.push(fallback_context()?);
        }
        let dialogs=Arc::new(Mutex::new(Vec::new()));
        // Original assigns the empty list BEFORE constructing its first dialog.
        // A later constructor failure preserves the already-published partial list.
        let retired=lock(&self.fields).anr_dialogs.replace(dialogs.clone());drop(retired);
        for context in contexts.into_iter().rev(){
            let dialog=construct(context,data.clone())?;
            lock(&dialogs).push(dialog);
        }
        schedule(ui_handler,dialogs,Operation::Show)
    }
    /// Original clear schedules the SAME old list before clearing either field.
    pub(crate) fn clear_anr_dialogs(&self,ui_handler:&Handler)->Result<(),CallbackFailure>{
        let dialogs=lock(&self.fields).anr_dialogs.clone();
        let Some(dialogs)=dialogs else{return Ok(());};
        schedule(ui_handler,dialogs,Operation::Dismiss)?;
        let (retired_list,retired_controller)={let mut fields=lock(&self.fields);
            (fields.anr_dialogs.take(),fields.anr_controller.take())};
        drop(retired_list);drop(retired_controller);Ok(())
    }
}
#[derive(Clone,Copy)]
enum Operation{Show,Dismiss}
struct DialogTaskSource{_roots:Vec<SharedReference>}
struct DialogTask{
    dialogs:DialogList,
    operation:Operation,
    token:CallbackToken,
    source:Arc<DialogTaskSource>,
}
impl RustMessageCallback for DialogTask{
    fn identity(&self)->CallbackToken{self.token}
    // The compiler-generated Java lambda class is language form. This is the
    // actual private Native Runnable declaration, never a guessed Java class.
    fn class_name_utf16(&self)->Option<Vec<u16>>{Some(std::any::type_name::<Self>().to_utf16_vec())}
    unsafe fn run(&self)->Result<(),CallbackFailure>{
        let count=lock(&self.dialogs).len();
        for index in (0..count).rev(){
            let dialog=lock(&self.dialogs).get(index).cloned()
                .ok_or_else(native_framework::native_throwable_sdk::index_out_of_bounds_failure)?;
            match self.operation{Operation::Show=>dialog.borrow_on_owner().show()?,
                Operation::Dismiss=>dialog.dismiss()?}
        }
        Ok(())
    }
}
fn schedule(handler:&Handler,dialogs:DialogList,operation:Operation)->Result<(),CallbackFailure>{
    let count=lock(&dialogs).len();
    let mut roots=Vec::new();
    for index in 0..count{
        let dialog=lock(&dialogs).get(index).cloned()
            .ok_or_else(native_framework::native_throwable_sdk::index_out_of_bounds_failure)?;
        roots.push(unsafe { SharedReference::from_owned(dialog.source_reference()?) });
    }
    let source=Arc::new(DialogTaskSource{_roots:roots});
    let task=Arc::new(DialogTask{dialogs,operation,token:CallbackToken::new(),source:source.clone()});
    let message=native_framework::native_message::obtain_with_callback(Some(task));
    // post=false is ignored by the original. Message owns its real Runnable,
    // callback identity and target; no typed Event replaces Message.callback.
    unsafe{handler.send_message(message.as_raw())}
        .map(|_|())
}

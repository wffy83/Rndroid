// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/BaseErrorDialog.java
// Copyright (C) 2006 The Android Open Source Project

//! Original BaseErrorDialog, embedded in the SAME concrete ANR Dialog allocation.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::{native_alert_dialog::AlertDialog,
    native_context_impl::NativeApplicationContext,
    native_context_sdk::{NativeBroadcastReceiver, NativeBroadcastReceiverObject,
        BroadcastDelivery, BroadcastPendingResult, ReceiverCallbackError, ReceiverRegistrationSpec,
        IntentFilter}, native_dialog::{DialogBinding, DialogReference},
    native_handler_runtime::{CallbackFailure, Handler}, native_handler_runtime_owner::LooperLocalLease,
    native_key_event::KeyEvent, native_message_client::Message,
    native_window::{DefaultFeatureResources, WindowContext}, native_window_manager_impl::WindowManagerImpl};
use once_cell::unsync::OnceCell;
use std::{cell::{Cell,RefCell}, rc::{Rc,Weak}, sync::Arc};

const ENABLE_BUTTONS:i32=0;
const DISABLE_BUTTONS:i32=1;
const CLOSE_SYSTEM_DIALOGS:&str="android.intent.action.CLOSE_SYSTEM_DIALOGS";

/// Actual selected subclass virtuals; this is not another dialog or queue target.
pub(crate) trait BaseErrorDialogObject:'static {
    fn base_error_dialog(&self)->&BaseErrorDialog;
    // Actual override lowered on its constructor owner. The default receiver scheduler
    // remains ActivityThread MAIN, so delivery must not borrow the UiThread Rc.
    fn close_dialog_action(&self)->Arc<dyn Fn()->Result<(),CallbackFailure>+Send+Sync>;
}

pub(crate) struct BaseErrorDialog {
    alert:AlertDialog,
    base:Arc<NativeApplicationContext>,
    consuming:Cell<bool>,
    receiver:RefCell<Option<NativeBroadcastReceiverObject>>,
    handler:OnceCell<Handler>,
    binding:OnceCell<DialogBinding>,
    button_ids:[i32;3],
}
impl BaseErrorDialog {
    /// Prefix through Dialog's real superclass construction. finish_constructor follows bind.
    pub(crate) unsafe fn new_before_bind(base:Arc<NativeApplicationContext>,
        window_context:Arc<dyn WindowContext>,theme:u32,ids:&DefaultFeatureResources,
        button_ids:[i32;3],get_manager:impl FnOnce()->Result<Option<Arc<WindowManagerImpl>>,CallbackFailure>)
        ->Result<Self,CallbackFailure>{
        let alert=AlertDialog::new_before_bind(window_context,theme,ids,get_manager)?;
        Ok(Self{alert,base,consuming:Cell::new(true),receiver:RefCell::new(None),
            handler:OnceCell::new(),binding:OnceCell::new(),button_ids})
    }
    /// Completes Alert before the BaseErrorDialog instance initializer and body.
    pub(crate) unsafe fn finish_constructor<T:BaseErrorDialogObject>(this:&Rc<T>,reference:&DialogReference)
        ->Result<(),CallbackFailure>{
        let base=this.base_error_dialog();
        base.alert.finish_constructor(reference)?;
        let weak=WeakDialog{object:LooperLocalLease::from_current_rc(Rc::new(Rc::downgrade(this))),
            dialog:reference.inward_binding()};
        let raw=native_framework::native_handler_runtime_owner::new_current_rust_message_handler(false,
            Some(Arc::new(ButtonHandler(weak))))
            .map_err(|failure|CallbackFailure::from_owned_handle(failure))?;
        base.handler.set(Handler::from_owned_native_handle(raw))
            .unwrap_or_else(|_|panic!("BaseErrorDialog Handler initializes once"));
        base.binding.set(reference.inward_binding())
            .unwrap_or_else(|_|panic!("BaseErrorDialog binds once"));
        base.base.assert_runtime_overlay_themable()?;
        let window=base.alert.dialog().window();
        window.set_type(2003)?;
        window.set_flags(0x0002_0000,0x0002_0000)?;
        let attrs=window.attributes_reference();
        let retired=std::mem::replace(&mut *attrs.attributes().title.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
            Some(Arc::from("Error Dialog".to_utf16_vec())));
        drop(retired);
        window.set_attributes(&attrs)
    }
    pub(crate) fn alert(&self)->&AlertDialog{&self.alert}
    pub(crate) fn binding(&self)->&DialogBinding{self.binding.get().expect("original constructor completed")}
    unsafe fn set_enabled(&self,enabled:bool)->Result<(),CallbackFailure>{
        for id in self.button_ids {
            if let Some(view)=self.alert.find_view_by_id(id)?{
                let allocation=view.allocation()?;
                view.with_read(|read|unsafe{allocation.set_enabled_in_read(enabled,read)})?;
            }
        }
        Ok(())
    }
    pub(crate) unsafe fn on_start<T:BaseErrorDialogObject>(&self,this:&Rc<T>)->Result<(),CallbackFailure>{
        self.alert.on_start()?;
        let source=self.binding().source_reference()?;
        let handler=self.handler.get().expect("original BaseErrorDialog Handler");
        handler.send_empty_message(DISABLE_BUTTONS,&source)?;
        let message=Message::obtain();message.set_what(ENABLE_BUTTONS);
        // Same actual Message and Handler; only the original 1000ms delay changes when.
        let target=unsafe{native_framework::native_handler_runtime_owner::handler_with_source_lease(
            handler.clone().into_owned_native_handle(),
            native_framework::native_application_abi::SourceLease::from_reference(source))};
        unsafe{native_framework::native_message::send_to_handler_delayed(message.as_raw(),target,1000)
            .map_err(|failure|CallbackFailure::from_owned_handle(failure))?;}
        if self.receiver.borrow().is_none(){
            let receiver=NativeBroadcastReceiverObject::new("com.android.server.am.BaseErrorDialog$1",
                Box::new(CloseReceiver{dialog:self.binding().clone(),action:this.close_dialog_action()}));
            *self.receiver.borrow_mut()=Some(receiver.clone());
            let mut filter=IntentFilter::default();filter.add_action(CLOSE_SYSTEM_DIALOGS);
            self.alert.dialog().context().view_context()?.register_receiver(&receiver,
                ReceiverRegistrationSpec{filter,required_permission:None,flags:2},None)?;
        }
        Ok(())
    }
    pub(crate) unsafe fn on_stop(&self)->Result<(),CallbackFailure>{
        self.alert.on_stop()?;
        let receiver=self.receiver.borrow().clone();
        if let Some(receiver)=receiver{
            if let Err(error)=self.alert.dialog().context().view_context()?.unregister_receiver(&receiver){
                if !native_framework::native_throwable_sdk::has_catch_membership(&error,
                    native_framework::native_throwable_sdk::CatchMembership::IllegalArgument){return Err(error);}
                let readout=native_framework::native_throwable_sdk::borrowed_readout(&error)
                    .ok_or_else(||error.clone())?;
                let view=unsafe{readout.root()}.ok_or_else(||error.clone())?;
                let description=unsafe{view.description.as_ref()}.ok_or_else(||error.clone())?;
                let mut text="unregisterReceiver threw exception: ".to_utf16_vec();
                match description.message(){Some(message)=>text.extend_from_slice(message),
                    None=>text.extend("null".encode_utf16())}
                native_framework::native_log_output::record_utf16(
                    native_framework::native_log_output::SYSTEM,6,
                    &"BaseErrorDialog".to_utf16_vec(),&text);
            }
            let retired=self.receiver.borrow_mut().take();drop(retired);
        }
        Ok(())
    }
    pub(crate) unsafe fn dispatch_key_event(&self,event:&KeyEvent)->Result<bool,CallbackFailure>{
        if self.consuming.get(){return Ok(true);}
        self.alert.dialog().dispatch_key_event(event)
    }
}

// Weak local metadata only. Queue/registered-receiver roots are independently admitted
// before escaping, and keep the actual Dialog/Proc/Context through final release RETURN.
struct WeakDialog<T:BaseErrorDialogObject>{object:LooperLocalLease<Weak<T>>,dialog:DialogBinding}
impl<T:BaseErrorDialogObject> Clone for WeakDialog<T>{fn clone(&self)->Self{
    Self{object:self.object.clone(),dialog:self.dialog.clone()}}}
impl<T:BaseErrorDialogObject> WeakDialog<T>{
    unsafe fn borrow(&self)->Result<Rc<T>,CallbackFailure>{
        self.object.borrow_on_owner().upgrade().ok_or_else(||CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,"BaseErrorDialog lost its original queued owner")))
    }
}
struct ButtonHandler<T:BaseErrorDialogObject>(WeakDialog<T>);
impl<T:BaseErrorDialogObject> native_framework::native_handler_runtime_owner::RustMessageDispatcher
    for ButtonHandler<T>{
    fn class_name(&self)->&'static str{"com.android.server.am.BaseErrorDialog$2"}
    unsafe fn handle_message(&self,message:*const std::ffi::c_void)
        ->Result<(),native_framework::native_handler_runtime_owner::CallbackFailure>{
        (||{
            let _source=self.0.dialog.source_reference()?;
            let owner=self.0.borrow()?;let base=owner.base_error_dialog();
                match native_framework::native_message::native_message_scalars(message).what{
                    ENABLE_BUTTONS=>{base.consuming.set(false);base.set_enabled(true)},
                    DISABLE_BUTTONS=>base.set_enabled(false),_=>Ok(())}
        })().map_err(|error:CallbackFailure|native_framework::native_handler_runtime_owner::CallbackFailure::
            from_owned_runtime_handle(error.into_owned_handle()))
    }
}
struct CloseReceiver{dialog:DialogBinding,action:Arc<dyn Fn()->Result<(),CallbackFailure>+Send+Sync>}
impl NativeBroadcastReceiver for CloseReceiver{
    fn outward_reference(&self)->Result<Option<native_framework::native_application_abi::Reference>,CallbackFailure>{
        self.dialog.source_reference().map(Some)
    }
    fn on_receive(&self,_:&NativeBroadcastReceiverObject,delivery:&BroadcastDelivery,
        _:&mut BroadcastPendingResult,_:&native_framework::native_application_abi::Reference)
        ->Result<(),ReceiverCallbackError>{
        if delivery.intent.action.as_deref()!=Some(CLOSE_SYSTEM_DIALOGS){return Ok(());}
        (self.action)().map_err(ReceiverCallbackError::Original)
    }
}

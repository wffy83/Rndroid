// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/AppNotRespondingDialog.java
// Copyright (C) 2006 The Android Open Source Project

//! Original AppNotRespondingDialog/Data and their SAME ProcessRecord roots.
#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(any(native_framework_libcore, native_services_image)))]
use native_system_time_client as native_system_time;

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{app_errors::{AppErrorsAuthority,AppErrorsBinding},
    base_error_dialog::{BaseErrorDialog,BaseErrorDialogObject},
    process::{ProcessAnrBinding,ProcessAnrReference,ProcessAnrRoot,ProcessListAuthority}};
use native_framework::{native_application_abi::Reference,
    native_application_info_client::ApplicationInfo,native_context_impl::NativeApplicationContext,
    native_dialog::{Dialog,DialogObject,DialogReference,DialogBinding},
    native_handler_runtime::{CallbackFailure,Handler,ObjectToken},
    native_handler_runtime_owner::LooperLocalLease,native_key_event::KeyEvent,
    native_message::{RustMessageObject},native_message_client::Message,
    native_view::{ComponentFieldSource,ViewReference,OnClickListener},
    native_window::{DefaultFeatureResources,WindowContext}};
use once_cell::unsync::OnceCell as LocalOnce;
use std::{any::Any,ffi::c_void,rc::{Rc,Weak},sync::{Arc,atomic::{AtomicI32,Ordering::Relaxed}}};

pub(crate) const FORCE_CLOSE:i32=1;
pub(crate) const WAIT:i32=2;
pub(crate) const WAIT_AND_REPORT:i32=3;
pub(crate) const CANT_SHOW:i32=-1;
pub(crate) const ALREADY_SHOWING:i32=-2;

/// Original R fields, supplied by the existing exact framework-res generator.
#[derive(Clone)]
pub(crate) struct AnrDialogResources{
    pub error_theme:u32,pub app_anr_dialog:u32,pub custom:i32,pub custom_panel:i32,
    pub button_ids:[i32;3],pub report:i32,pub close:i32,pub wait:i32,
    pub activity_application:u32,pub application_process:u32,pub activity_process:u32,pub process:u32,
}
impl AnrDialogResources {
    pub(crate) fn framework() -> Self {
        use native_framework::native_system_resources_client::styleables as r;
        Self { error_theme:r::ANR_THEME_APP_ERROR,app_anr_dialog:r::ANR_DIALOG_LAYOUT,
            custom:r::ANR_ID_CUSTOM as i32,custom_panel:r::ANR_ID_CUSTOM_PANEL as i32,
            button_ids:[r::ANR_ID_BUTTON1 as i32,r::ANR_ID_BUTTON2 as i32,r::ANR_ID_BUTTON3 as i32],
            report:r::ANR_ID_REPORT as i32,close:r::ANR_ID_CLOSE as i32,wait:r::ANR_ID_WAIT as i32,
            activity_application:r::ANR_ACTIVITY_APPLICATION,application_process:r::ANR_APPLICATION_PROCESS,
            activity_process:r::ANR_ACTIVITY_PROCESS,process:r::ANR_PROCESS }
    }
}
/// This is the original Data allocation, not a report snapshot or a new process key.
/// Inward members are promoted by each actual Message/Window escape independently.
pub struct AnrDialogData{
    process:ProcessAnrBinding,
    errors:AppErrorsBinding,
    a_info:Option<Arc<ApplicationInfo>>,
    above_system:bool,
    continuous:bool,
    token:ObjectToken,
    hash:AtomicI32,
}
pub(crate) struct DataRoot{
    data:Arc<AnrDialogData>,
    process:ProcessAnrRoot,
    errors:AppErrorsAuthority,
    _owner:Arc<dyn Send+Sync>,
}
impl AnrDialogData{
    pub(crate) fn new(errors:&AppErrorsAuthority,processes:&ProcessListAuthority,
        process:&ProcessAnrReference,a_info:Option<Arc<ApplicationInfo>>,above_system:bool,continuous:bool)->Arc<Self>{
        Arc::new(Self{process:processes.anr_dialog_binding(process),errors:errors.inward_binding(),
            a_info,above_system,continuous,token:ObjectToken::new(),hash:AtomicI32::new(0)})
    }
    fn rooted(self:&Arc<Self>)->Result<Arc<DataRoot>,CallbackFailure>{
        let process=self.process.rooted()?;
        let errors=self.errors.rooted()?;
        let owner=errors.original_service_root()?;
        Ok(Arc::new(DataRoot{data:self.clone(),process,errors,_owner:owner}))
    }
    pub(crate) fn message_object(self:&Arc<Self>)->Result<Arc<dyn RustMessageObject>,CallbackFailure>{
        Ok(Arc::new(DataMessage(self.rooted()?)))
    }
    pub(crate) fn from_message(object:&dyn RustMessageObject)->Option<Arc<Self>>{
        object.as_any().downcast_ref::<DataMessage>().map(|value|value.0.data.clone())
    }
    pub(crate) fn object_token(&self)->ObjectToken{self.token}
    pub(crate) fn process(&self)->Result<ProcessAnrRoot,CallbackFailure>{self.process.rooted()}
}
struct DataMessage(Arc<DataRoot>);
impl RustMessageObject for DataMessage{
    fn as_any(&self)->&dyn Any{self}
    fn identity(&self)->ObjectToken{self.0.data.token}
    unsafe fn to_string_utf16(&self)->Result<Option<Vec<u16>>,CallbackFailure>{
        let hash=native_core_oj::native_java_lang_object::identity_hash_code(&self.0.data.hash);
        native_object_sdk::default_to_string("com.android.server.am.AppNotRespondingDialog$Data",hash).map(Some)
    }
}

pub(crate) struct AppNotRespondingDialog{
    base:BaseErrorDialog,
    data:Arc<AnrDialogData>,
    context:Arc<NativeApplicationContext>,
    handler:LocalOnce<Handler>,
    ids:AnrDialogResources,
    local:LocalOnce<LooperLocalLease<Weak<AppNotRespondingDialog>>>,
}
impl AppNotRespondingDialog{
    pub(crate) unsafe fn create(context:NativeApplicationContext,data:Arc<AnrDialogData>,ids:AnrDialogResources)
        ->Result<DialogReference,CallbackFailure>{
        let root=data.rooted()?;
        let context=Arc::new(context);
        let feature_ids=DefaultFeatureResources{
            options_panel:native_framework::native_system_resources_client::styleables::CONFIG_DEFAULTWINDOWFEATUREOPTIONSPANEL,
            context_menu:native_framework::native_system_resources_client::styleables::CONFIG_DEFAULTWINDOWFEATURECONTEXTMENU};
        let base=BaseErrorDialog::new_before_bind(context.clone(),context.clone().window_context(),
            ids.error_theme,&feature_ids,ids.button_ids,||context.window_manager().map(|manager|Some(manager.owner())))?;
        let this=Rc::new(Self{base,data:data.clone(),context:context.clone(),handler:LocalOnce::new(),
            ids,local:LocalOnce::new()});
        let object:Rc<dyn DialogObject>=this.clone();
        let dialog=Dialog::bind(object,||context.window_manager().map(|manager|manager.owner()))?;
        BaseErrorDialog::finish_constructor(&this,&dialog)?;
        let local=LooperLocalLease::from_current_rc(Rc::new(Rc::downgrade(&this)));
        this.local.set(local.clone()).unwrap_or_else(|_|panic!("ANR dialog binds once"));
        let handler=native_framework::native_handler_runtime_owner::new_current_rust_message_handler(false,
            Some(Arc::new(ActionHandler{local,dialog:dialog.inward_binding()})))
            .map_err(|failure|CallbackFailure::from_owned_handle(failure))?;
        this.handler.set(Handler::from_owned_native_handle(handler))
            .unwrap_or_else(|_|panic!("ANR Handler initializes once"));
        // AppNotRespondingDialog's original instance Handler precedes this body.
        let resources=WindowContext::resources(context.clone().window_context().as_ref())?
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        this.base.alert().dialog().set_cancelable(false);
        let name1=if let Some(info)=data.a_info.as_ref(){
            let manager=context.package_manager()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            manager.application_label_for_info(info)?
        }else{None};
        let name2=if root.process.process.package_count()==1{
            let manager=context.package_manager()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            manager.application_label_for_process(&root.process.process.application_label_fields())?
        }else{None};
        let process=root.process.process.process_name().to_utf16_vec();
        let (resid,name1,name2)=match(name1,name2){
            (Some(a),Some(b))=>(this.ids.activity_application,a,Some(b)),
            (None,Some(a))=>(this.ids.application_process,a,Some(Arc::new(process))),
            (Some(a),None)=>(this.ids.activity_process,a,Some(Arc::new(process))),
            (None,None)=>(this.ids.process,Arc::new(process),None)};
        let bidi=native_framework::native_bidi_formatter::BidiFormatter::get_instance()?;
        let first=bidi.unicode_wrap(Some(&name1))?.expect("nonnull original name1.toString");
        let title=if let Some(second)=name2{
            let second=bidi.unicode_wrap(Some(&second))?.expect("nonnull original name2.toString");
            native_framework::native_system_resources::resource_string_arguments(&resources,resid,&[Some(&first),Some(&second)])?
        }else{native_framework::native_system_resources::resource_string_arguments(&resources,resid,&[Some(&first)])?};
        this.base.alert().set_title(Some(title))?;
        let window=this.base.alert().dialog().window();
        if data.above_system{window.set_type(2010)?;}
        let attrs=window.attributes_reference();
        let mut title="Application Not Responding: ".to_utf16_vec();
        let fields=root.process.process.application_label_fields();
        match fields.process_name.as_ref(){Some(name)=>title.extend_from_slice(name),None=>title.extend("null".encode_utf16())}
        let old=std::mem::replace(&mut *attrs.attributes().title.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner),Some(Arc::from(title)));drop(old);
        attrs.attributes().private_flags.store(0x100|0x10,Relaxed);
        window.set_attributes(&attrs)?;
        Ok(dialog)
    }
    unsafe fn on_create(&self)->Result<(),CallbackFailure>{
        self.base.alert().on_create()?;
        let frame=self.base.alert().find_view_by_id(self.ids.custom)?
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let context=self.base.alert().dialog().context();
        WindowContext::layout_inflater(context.as_ref())?.inflate(self.ids.app_anr_dialog,
            Some({let _=frame.allocation()?;frame.clone()}),true,&native_framework::native_view::ConstructorResources::framework())?;
        let listener:Arc<dyn OnClickListener>=Arc::new(Click{
            local:self.local.get().expect("same ANR local binding").clone(),dialog:self.base.binding().clone()});
        let report=self.base.alert().find_view_by_id(self.ids.report)?
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        report.view().set_click_listener(Some(listener.clone()))?;
        let root=self.data.rooted()?;
        let receiver=root.process.process.has_error_report_receiver();
        report.view().set_visibility(if receiver{0}else{8})?;
        self.base.alert().find_view_by_id(self.ids.close)?
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .view().set_click_listener(Some(listener.clone()))?;
        self.base.alert().find_view_by_id(self.ids.wait)?
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .view().set_click_listener(Some(listener))?;
        self.base.alert().find_view_by_id(self.ids.custom_panel)?
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?.view().set_visibility(0)
    }
    fn post_action(&self,what:i32)->Result<(),CallbackFailure>{
        post_action(self.handler.get().expect("original ANR Handler"),self.base.binding(),what)
    }
    unsafe fn handle_action(&self,what:i32)->Result<(),CallbackFailure>{
        let root=self.data.rooted()?;
        let mut log=native_framework::native_metrics_logger_client::LogMaker::new(317);
        log.set_type(4).set_subtype(what);
        native_framework::native_metrics_logger_client::MetricsLogger::action(&mut log).map_err(|error|
            CallbackFailure::from_uncaught(native_framework::native_metrics_logger_client::into_uncaught(error)))?;
        let mut report=None;
        match what{
            FORCE_CLOSE=>root.errors.kill_app_at_user_request(&root.process.process)?,
            WAIT|WAIT_AND_REPORT=>root.process.owner.with_activity_manager_monitor(||{
                if what==WAIT_AND_REPORT{report=root.errors.create_app_error_intent(&root.process.process,
                    native_system_time::current_time_millis())?;}
                root.process.owner.with_process_monitor(||{
                    root.process.process.clear_not_responding_for_wait();
                    root.process.process.error_dialog_controller().clear_anr_dialogs(&root.errors.ui_handler()?)
                })?;
                root.errors.schedule_anr_service_timeout(&root.process.process)?;
                if self.data.continuous{root.errors.reschedule_anr_dialog(self.data.clone())?;}
                Ok::<_,CallbackFailure>(())
            })?,_=>{},
        }
        if let Some(report)=report{
            // The actual Context.startActivity/ActivityStarter positive
            // chain remains unpaired. No producer here can certify an
            // ActivityNotFound catch; preserve the original Native failure.
            root.errors.start_error_report(&self.context,&report)?;
        }
        self.base.binding().rooted()?.dismiss()
    }
}
fn post_action(handler:&Handler,dialog:&DialogBinding,what:i32)->Result<(),CallbackFailure>{
    let source=dialog.source_reference()?;
    let message=Message::obtain();message.set_what(what);
    message.send_to_handler_with_source(handler,&source).map(|_|())
}
impl BaseErrorDialogObject for AppNotRespondingDialog{
    fn base_error_dialog(&self)->&BaseErrorDialog{&self.base}
    fn close_dialog_action(&self)->Arc<dyn Fn()->Result<(),CallbackFailure>+Send+Sync>{
        let handler=self.handler.get().expect("original ANR Handler").clone();
        let dialog=self.base.binding().clone();Arc::new(move||post_action(&handler,&dialog,FORCE_CLOSE))
    }
}
impl DialogObject for AppNotRespondingDialog{
    fn dialog(&self)->&Dialog{self.base.alert().dialog()}
    fn declaration_name(&self)->&'static str{"com.android.server.am.AppNotRespondingDialog"}
    fn on_window_focus_changed(&self,_:bool)->Result<(),CallbackFailure>{Ok(())}
    unsafe fn on_create(&self)->Result<(),CallbackFailure>{AppNotRespondingDialog::on_create(self)}
    unsafe fn on_start(&self)->Result<(),CallbackFailure>{
        let this=self.local.get().expect("same original ANR weak Rc").borrow_on_owner().upgrade()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        self.base.on_start(&this)
    }
    unsafe fn on_stop(&self)->Result<(),CallbackFailure>{self.base.on_stop()}
    unsafe fn dispatch_key_event(&self,event:&KeyEvent)->Result<bool,CallbackFailure>{self.base.dispatch_key_event(event)}
    unsafe fn on_key_down(&self,code:i32,event:&KeyEvent)->Result<bool,CallbackFailure>{self.base.alert().on_key_down(code,event)}
    unsafe fn on_key_up(&self,code:i32,event:&KeyEvent)->Result<bool,CallbackFailure>{self.base.alert().on_key_up(code,event)}
}
struct ActionHandler{local:LooperLocalLease<Weak<AppNotRespondingDialog>>,dialog:DialogBinding}
impl native_framework::native_handler_runtime_owner::RustMessageDispatcher for ActionHandler{
    fn class_name(&self)->&'static str{"com.android.server.am.AppNotRespondingDialog$1"}
    unsafe fn handle_message(&self,message:*const c_void)->Result<(),native_framework::native_handler_runtime_owner::CallbackFailure>{
        (||{let _source=self.dialog.source_reference()?;
            let object=self.local.borrow_on_owner().upgrade().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            object.handle_action(native_framework::native_message::native_message_scalars(message).what)
        })().map_err(|error:CallbackFailure|native_framework::native_handler_runtime_owner::CallbackFailure::
            from_owned_runtime_handle(error.into_owned_handle()))
    }
}
struct Click{local:LooperLocalLease<Weak<AppNotRespondingDialog>>,dialog:DialogBinding}
impl OnClickListener for Click{
    fn source_root(&self)->Result<Option<Reference>,CallbackFailure>{self.dialog.root_independent()}
    unsafe fn on_click(&self,view:&ViewReference)->Result<(),CallbackFailure>{
        let object=self.local.borrow_on_owner().upgrade().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let what=match view.view().id(){id if id==object.ids.report=>WAIT_AND_REPORT,
            id if id==object.ids.close=>FORCE_CLOSE,id if id==object.ids.wait=>WAIT,_=>return Ok(())};
        object.post_action(what)
    }
}

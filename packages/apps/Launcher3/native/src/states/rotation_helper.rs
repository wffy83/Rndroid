// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RotationHelper. Its resident fields are shared with the original
//! UI_HELPER Handler.Callback; that worker never borrows Launcher's MAIN Rc.
use crate::{launcher::Launcher,launcher_prefs::{ALLOW_ROTATION,LauncherPrefs,PreferenceListener},
    util::display_controller::{DisplayInfoChangeListener,Info}};
use native_activity_client::{ActivitySource, ActivityTaskReference};
use native_application_client::InwardApplicationContext;
use native_handler_runtime::{CallbackFailure, Handler};
use native_message_client::{handler_with_callback, HandlerCallback, Message};
use native_shared_preferences_client::{NativeSharedPreferences, OnSharedPreferenceChange, PreferenceChangeListener};
use std::{rc::Rc, sync::{Arc, Mutex, Weak}};

#[derive(Default)]
struct State{
    activity:Option<ActivityTaskReference>,ignore_auto_rotate:bool,force_allow:bool,home_enabled:bool,
    state_handler_request:i32,transition_request:i32,state_request:i32,
    initialized:bool,destroyed:bool,last_flags:i32,
}
struct Fields{state:Mutex<State>,source:ActivitySource}
pub struct RotationHelper{
    fields:Arc<Fields>,handler:Handler,application:InwardApplicationContext,
    self_weak:Weak<Self>,
    preferences:once_cell::sync::OnceCell<Arc<PreferenceListener>>,
    // Independent declaring image, not an outward Activity self-root.
    
}
impl RotationHelper{
    pub fn allow_rotation_default_value(info:&Info)->Result<bool,CallbackFailure>{
        let density=native_display_metrics_object_client::stable_density();
        let _utilities=crate::utilities::Utilities::get()?;
        let original_smallest_width=info.current_size[0].min(info.current_size[1])as f32/(density as f32/160.0);
        Ok(original_smallest_width>=600.0)
    }
    pub unsafe fn new(activity:&Rc<Launcher>)->Result<Arc<Self>,CallbackFailure>{
        let fields=Arc::new(Fields{state:Mutex::new(State{activity:Some(activity.base.task_reference()),last_flags:-999,..State::default()}),source:activity.activity_source()?});
        let executors=crate::image::class_fields()?.executors(activity.application_context())?;
        let handler = handler_with_callback(Some(&executors.ui_helper.queue()), fields.clone(),
            activity.application_context().source_binding())?;
        Ok(Arc::new_cyclic(|same|Self{fields,handler,application:activity.application_context().clone(),
            self_weak:same.clone(),preferences:once_cell::sync::OnceCell::new()}))
    }
    fn original_activity(&self)->Result<ActivityTaskReference,CallbackFailure>{
        self.fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).activity.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    /// Same original MainThreadInitializedObject. A cached get must NOT add
    /// another getApplicationContext virtual call; the cold provider receives
    /// this same Activity's already captured Application issuer.
    fn prefs(&self)->Result<Arc<LauncherPrefs>,CallbackFailure>{
        let _activity=self.original_activity()?;
        crate::image::class_fields()?.launcher_prefs(&self.application)
    }
    fn controller(&self)->Result<Arc<crate::util::display_controller::DisplayController>,CallbackFailure>{
        crate::image::class_fields()?.display_controller(&self.application)
    }
    fn preference_listener<'a>(self:&'a Arc<Self>)->&'a Arc<PreferenceListener>{
        self.preferences.get_or_init(||{
            PreferenceListener::new(PreferenceChangeListener::new(
                Arc::downgrade(self), self.fields.source.listener_capture(), self.fields.clone(),
            ))
        })
    }
    fn set_ignore(self:&Arc<Self>,ignore:bool)->Result<(),CallbackFailure>{
        self.fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ignore_auto_rotate=ignore;
        if !ignore{
            let enabled=self.prefs()?.get(&ALLOW_ROTATION)?;
            self.fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).home_enabled=enabled;
            self.prefs()?.add_listener(self.preference_listener(),&[&ALLOW_ROTATION])?;
        }else{self.prefs()?.remove_listener(self.preference_listener(),&[&ALLOW_ROTATION])?;}
        Ok(())
    }
    pub fn initialize(self:&Arc<Self>)->Result<(),CallbackFailure>{
        let result=(||{
            {let mut state=self.fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.initialized{return Ok(());}state.initialized=true;}
            let controller=self.controller()?;
            let info=controller.get_info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.set_ignore(info.is_tablet(&info.real_bounds))?;
            controller.add_change_listener(Some(self.clone()))?;
            self.notify_change()
        })();result
    }
    pub fn destroy(self:&Arc<Self>)->Result<(),CallbackFailure>{
        let result=(||{
            {let mut state=self.fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.destroyed{return Ok(());}state.destroyed=true;}
            let listener=Some(self.clone()as Arc<dyn DisplayInfoChangeListener>);
            self.controller()?.remove_change_listener(&listener)?;
            self.prefs()?.remove_listener(self.preference_listener(),&[&ALLOW_ROTATION])?;
            let retired=self.fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).activity.take();
            drop(retired);Ok(())
        })();result
    }
    fn notify_change(&self)->Result<(),CallbackFailure>{
        let flags={
            let mut state=self.fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !state.initialized||state.destroyed{return Ok(());}
            let flags=if state.state_handler_request!=0{if state.state_handler_request==2{14}else{-1}}
                else if state.transition_request!=0{if state.transition_request==2{14}else{-1}}
                else if state.state_request==2{14}
                else if state.ignore_auto_rotate||state.state_request==1||state.home_enabled||state.force_allow{-1}else{5};
            if flags==state.last_flags{return Ok(());}state.last_flags=flags;flags
        };
        let source=self.fields.source.rooted()?;
        self.handler.send_empty_message(flags,&source).map(|_|())
    }
    pub fn set_state_handler_request(&self,request:i32)->Result<(),CallbackFailure>{
        {let mut state=self.fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.state_handler_request==request{return Ok(());}state.state_handler_request=request;}
        self.notify_change()
    }
    pub fn set_current_transition_request(&self,request:i32)->Result<(),CallbackFailure>{
        {let mut state=self.fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.transition_request==request{return Ok(());}state.transition_request=request;}
        self.notify_change()
    }
    pub fn set_current_state_request(&self,request:i32)->Result<(),CallbackFailure>{
        {let mut state=self.fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.state_request==request{return Ok(());}state.state_request=request;}
        self.notify_change()
    }
    fn preference_changed(self:&Arc<Self>)->Result<(),CallbackFailure>{
        {let state=self.fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.destroyed||state.ignore_auto_rotate{return Ok(());}}
        let result=(||{
            let old=self.fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).home_enabled;
            let enabled=self.prefs()?.get(&ALLOW_ROTATION)?;
            self.fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).home_enabled=enabled;
            if old!=enabled{self.notify_change()?;}Ok(())
        })();result
    }
}
impl DisplayInfoChangeListener for RotationHelper{
    fn on_display_info_changed(&self,_context:&native_context_sdk::Context,info:Arc<Info>,_flags:i32)
        ->Result<(),CallbackFailure>{
        if !native_handler_runtime::Looper::is_current_main_thread(){return Err(crate::boundary(
            "RotationHelper display callback outside original MAIN"));}
        let ignore=info.is_tablet(&info.real_bounds);
        let result=(||{
            if self.fields.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ignore_auto_rotate!=ignore{
                let same=self.self_weak.upgrade().ok_or_else(||crate::boundary("live RotationHelper allocation retired"))?;
                {same.set_ignore(ignore)?;}same.notify_change()?;
            }
            Ok(())
        })();result
    }
}
impl HandlerCallback for Fields {
    fn handle_message(&self, message: &Message) -> Result<bool, CallbackFailure> {
        let activity = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).activity.clone();
        if let Some(activity) = activity {
            activity.set_requested_orientation(message.scalars().what)?;
        }
        Ok(true)
    }
}
impl OnSharedPreferenceChange for RotationHelper {
    fn on_shared_preference_changed(
        self: &Arc<Self>, _preferences: &NativeSharedPreferences, _key: Option<&str>,
    ) -> Result<(), CallbackFailure> {
        self.preference_changed()
    }
}

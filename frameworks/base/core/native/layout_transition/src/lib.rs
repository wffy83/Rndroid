// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/animation/LayoutTransition.java
// Copyright (C) 2010 The Android Open Source Project

//! Original LayoutTransition's actual inactive templates, fields and first-layout gates.
//! State stays here, not in ViewGroup or the Launcher APP. Active unsupported
//! change/visibility animation branches fail at their actual branch, not as ready.
#[cfg(native_framework_libcore)]
use crate::native_interpolator_owner;
use native_application_abi::SharedReference;
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::Interpolator;
use crate::native_value_animator::PlatformObjectAnimator;
use crate::native_view::{LayoutTransitionListener,ViewReference};
use std::sync::{Arc, Mutex};
mod sdk;

/// Original transition type indices; bit masks use a different original order.
pub const CHANGE_APPEARING:i32=0;
/// Original change caused by a disappearing child.
pub const CHANGE_DISAPPEARING:i32=1;
/// Original appearing-child type.
pub const APPEARING:i32=2;
/// Original disappearing-child type.
pub const DISAPPEARING:i32=3;
/// Original generic changing type.
pub const CHANGING:i32=4;
struct Defaults {
    accel_decel:Interpolator,decel:Interpolator,
    change_in:Option<PlatformObjectAnimator>,change_out:Option<PlatformObjectAnimator>,
    change:Option<PlatformObjectAnimator>,fade_in:Option<PlatformObjectAnimator>,fade_out:Option<PlatformObjectAnimator>,
}
static DEFAULTS:Mutex<Option<Defaults>>=Mutex::new(None);
#[derive(Clone)]
struct Running { _target:ViewReference,animator:PlatformObjectAnimator }
#[allow(dead_code)]
struct Fields {
    animations:[Option<PlatformObjectAnimator>;5],durations:[i64;5],delays:[i64;5],staggers:[i64;3],
    interpolators:[Option<Interpolator>;5],types:i32,animate_parent_hierarchy:bool,stagger_delay:i64,
    pending:Vec<Running>,changing:Vec<Running>,appearing:Vec<Running>,disappearing:Vec<Running>,
    layout_change_listeners:Vec<(ViewReference,SharedReference)>,
    listeners:Option<Arc<Vec<Option<Arc<dyn LayoutTransitionListener>>>>>,
    revision:u64,
}
/// Same concrete LayoutTransition allocation. Metadata only tracks its actual
/// listener fields; it never owns Android animation/map/list values separately.
pub(crate) struct LayoutTransition {
    fields: Mutex<Fields>,
}
fn unavailable(message:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::Unsupported,message))}
fn bit(kind:i32)->i32{match kind{APPEARING=>1,DISAPPEARING=>2,CHANGE_APPEARING=>4,CHANGE_DISAPPEARING=>8,CHANGING=>16,_=>0}}
impl LayoutTransition {
    /// Original constructor, including shared class-default identity, all six
    /// real Int PVHs, clone-created animator/base/PVH arrays and real float fades.
    pub(crate) fn new()->Result<Arc<Self>,CallbackFailure>{
        let (accel_decel,decel)={
            let mut state=DEFAULTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let defaults=state.get_or_insert_with(||Defaults{
                accel_decel:native_interpolator_owner::accelerate_decelerate(),
                decel:native_interpolator_owner::shared_decelerate(1.0).into_api_owned(),
                change_in:None,change_out:None,change:None,fade_in:None,fade_out:None});
            (defaults.accel_decel.clone(),defaults.decel.clone())
        };
        let this=Arc::new(Self{fields:Mutex::new(Fields{
            animations:[None,None,None,None,None],durations:[300;5],delays:[0,300,300,0,0],staggers:[0;3],
            interpolators:[Some(decel.clone()),Some(decel.clone()),Some(accel_decel.clone()),Some(accel_decel),Some(decel.clone())],
            types:15,animate_parent_hierarchy:true,stagger_delay:0,pending:Vec::new(),changing:Vec::new(),appearing:Vec::new(),
            disappearing:Vec::new(),layout_change_listeners:Vec::new(),listeners:None,revision:0})});
        // No callback or APP target can be entered by these null-target, fresh
        // constructor setters. The same class's statics stay the only defaults.
        let mut state=DEFAULTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let defaults=state.as_mut().expect("class fields initialized before instance");
        if defaults.change_in.is_none(){
            let animation=PlatformObjectAnimator::of_int_properties(&["left","top","right","bottom","scrollX","scrollY"],0,1)?;
            defaults.change_in=Some(animation.clone());
            animation.set_duration(300)?;animation.set_start_delay(0);animation.set_interpolator(Some(decel.clone()));
            let out=animation.clone_original();defaults.change_out=Some(out.clone());
            out.set_start_delay(300);out.set_interpolator(Some(decel.clone()));
            let changing=animation.clone_original();defaults.change=Some(changing.clone());
            changing.set_start_delay(0);changing.set_interpolator(Some(decel));
            let fade=PlatformObjectAnimator::of_float_property("alpha",0.,1.)?;defaults.fade_in=Some(fade.clone());
            fade.set_duration(300)?;fade.set_start_delay(300);fade.set_interpolator(Some(defaults.accel_decel.clone()));
            let fade=PlatformObjectAnimator::of_float_property("alpha",1.,0.)?;defaults.fade_out=Some(fade.clone());
            fade.set_duration(300)?;fade.set_start_delay(0);fade.set_interpolator(Some(defaults.accel_decel.clone()));
        }
        let values=[defaults.change_in.clone(),defaults.change_out.clone(),defaults.fade_in.clone(),defaults.fade_out.clone(),defaults.change.clone()];
        drop(state);this.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).animations=values;
        Ok(this)
    }
    /// Exact original type switch; unknown transition types do nothing.
    pub fn enable_transition_type(&self,kind:i32){self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).types|=bit(kind);}
    /// Exact original type switch, not 1<<transitionType.
    pub fn disable_transition_type(&self,kind:i32){self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).types&=!bit(kind);}
    /// This changes the actual instance interpolator field, NOT the shared
    /// default animator's interpolator (which changes only when an animation runs).
    pub fn set_interpolator(&self,kind:i32,value:Option<Interpolator>){
        if (0..5).contains(&kind){let old=std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .interpolators[kind as usize],value);drop(old);}
    }
    fn update_listeners(&self,change:&dyn Fn(&mut Option<Vec<Option<Arc<dyn LayoutTransitionListener>>>>)->Result<bool,CallbackFailure>)
        ->Result<(),CallbackFailure>{
        loop{
            let (revision,current)={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.revision,fields.listeners.clone())};
            let mut listeners=match current.as_ref(){None=>None,Some(values)=>{
                let mut copied=Vec::new();copied.try_reserve_exact(values.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
                copied.extend(values.iter().cloned());Some(copied)}};
            if !change(&mut listeners)?{return Ok(());}
            let retired={let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if fields.revision!=revision{continue;}
                let retired=std::mem::replace(&mut fields.listeners,listeners.map(Arc::new));fields.revision=fields.revision.wrapping_add(1);
                retired};
            drop(retired);return Ok(());
        }
    }
    fn end_current(&self,kind:i32)->Result<(),CallbackFailure>{
        let current={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match kind{APPEARING=>fields.appearing.clone(),DISAPPEARING=>fields.disappearing.clone(),_=>fields.changing.clone()}};
        for current in &current{if kind==APPEARING||kind==DISAPPEARING{current.animator.end()?;}else{current.animator.cancel()?;}}
        let retired={let mut fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match kind{APPEARING=>std::mem::take(&mut fields.appearing),DISAPPEARING=>std::mem::take(&mut fields.disappearing),
                _=>std::mem::take(&mut fields.changing)}};drop(retired);Ok(())
    }
    pub(crate) fn is_running(&self)->bool{let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        !fields.changing.is_empty()||!fields.appearing.is_empty()||!fields.disappearing.is_empty()}
    pub(crate) fn is_changing_layout(&self)->bool{!self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).changing.is_empty()}
    pub(crate) fn cancel(&self)->Result<(),CallbackFailure>{self.end_current(CHANGING)?;self.end_current(APPEARING)?;self.end_current(DISAPPEARING)}
    pub(crate) fn cancel_type(&self,kind:i32)->Result<(),CallbackFailure>{match kind{0..=4=>self.end_current(kind),_=>Ok(())}}
    pub(crate) fn add_listener(&self,listener:Option<Arc<dyn LayoutTransitionListener>>)->Result<(),CallbackFailure>{
        self.update_listeners(&|values|{let values=values.get_or_insert_with(Vec::new);
            values.try_reserve(1).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            values.push(listener.clone());Ok(true)})
    }
    pub(crate) fn remove_listener(&self,listener:&Option<Arc<dyn LayoutTransitionListener>>)->Result<(),CallbackFailure>{
        self.update_listeners(&|values|{let Some(values)=values else{return Ok(false);};
            let same=values.iter().position(|value|match(value,listener){(None,None)=>true,(Some(a),Some(b))=>
                std::ptr::eq(Arc::as_ptr(a).cast::<()>(),Arc::as_ptr(b).cast::<()>()),_=>false});
            if let Some(index)=same{values.remove(index);Ok(true)}else{Ok(false)}})
    }
    /// # Safety
    /// The caller owns the hierarchy thread and retains both Views through callbacks.
    pub(crate) unsafe fn add_child(&self,parent:&ViewReference,_child:&ViewReference,changes:bool)->Result<(),CallbackFailure>{
        if parent.view().window_visibility()?!=0{return Ok(());}
        let types=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).types;
        if types&1!=0{self.cancel_type(DISAPPEARING)?;}
        if changes&&types&4!=0{self.cancel_type(CHANGE_APPEARING)?;self.cancel_type(CHANGING)?;}
        if types&1!=0||changes&&types&4!=0{return Err(unavailable("selected LayoutTransition appearing/change animation start is not paired"));}
        Ok(())
    }
    /// # Safety
    /// The caller owns the hierarchy thread and retains both Views through callbacks.
    pub(crate) unsafe fn remove_child(&self,parent:&ViewReference,_child:&ViewReference,changes:bool)->Result<(),CallbackFailure>{
        if parent.view().window_visibility()?!=0{return Ok(());}
        let types=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).types;
        if types&2!=0{self.cancel_type(APPEARING)?;}
        if changes&&types&8!=0{self.cancel_type(CHANGE_DISAPPEARING)?;self.cancel_type(CHANGING)?;}
        if types&2!=0||changes&&types&8!=0{return Err(unavailable("selected LayoutTransition disappearing/change animation start is not paired"));}
        Ok(())
    }
    /// # Safety
    /// The caller retains the ViewGroup on its hierarchy thread through callbacks.
    pub(crate) unsafe fn layout_change(&self,parent:&ViewReference)->Result<(),CallbackFailure>{
        if parent.view().window_visibility()?!=0{return Ok(());}
        let types=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).types;
        if types&16!=0&&!self.is_running(){
            return Err(unavailable("selected LayoutTransition CHANGING animation start is not paired"));}Ok(())
    }
}

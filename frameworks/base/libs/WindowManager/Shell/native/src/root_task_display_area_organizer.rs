// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/RootTaskDisplayAreaOrganizer.java
// Copyright (C) 2020 The Android Open Source Project

//! Original RootTaskDisplayAreaOrganizer: synchronous registration plus three executor callbacks.
use crate::sorted_map::SortedMap;
use crate::{handler_executor::{HandlerExecutor,Runnable}, shell_protolog::ShellProtoLog};
use native_application_abi::{Reference,SharedReference, SourceBinding};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_display_area_organizer_sdk::{Callbacks,DisplayAreaOrganizer,Info,InfoLoan};
use native_configuration_client::Configuration;
use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::{SurfaceControl,Transaction};
use binder::SpIBinder;
use std::{ffi::c_void,sync::{Arc,Mutex,MutexGuard,Weak}};
const TAG: &str = "RootTaskDisplayAreaOrganizer";
/// Original listener defaults; actual downstream consumers override their reached methods.
pub trait RootTaskDisplayAreaListener: Send+Sync {
    /// Original default empty appeared callback.
    fn appeared(&self,_info:&Info)->Result<(),CallbackFailure>{Ok(())}
    /// Original default empty vanished callback.
    fn vanished(&self,_info:&Info)->Result<(),CallbackFailure>{Ok(())}
    /// Original default empty info-changed callback.
    fn changed(&self,_info:&Info)->Result<(),CallbackFailure>{Ok(())}
}
struct Fields {
    infos:SortedMap<i32,Info>, leashes:SortedMap<i32,SurfaceControl>,
    listeners:SortedMap<i32,Vec<Arc<dyn RootTaskDisplayAreaListener>>>,
    contexts:SortedMap<i32,Arc<DisplayAreaContext>>,
}
/// Actual ContextWrapper and its same plain Binder token; resources stay in Framework.
pub struct DisplayAreaContext { token:SpIBinder,base:Context }
impl DisplayAreaContext {
    fn new(context:&Context,display:&native_display_client::Display)->Result<Arc<Self>,CallbackFailure>{
        // Original ContextWrapper(null), then Binder field, existing ResourcesManager singleton,
        // then attachBaseContext(createTokenContext). No WindowTokenClient is fabricated.
        let token=native_binder_constructor_sdk::new_plain_token()?;
        let base=context.create_token_context(&token,Some(display)).map_err(native_context_sdk::Error::into_callback_failure)?;
        Ok(Arc::new(Self{token,base}))
    }
    fn update(&self,new_config:&Configuration)->Result<(),CallbackFailure>{
        let resources=self.base.context_resources().map_err(native_context_sdk::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let config=resources.configuration()?;
        if config.diff(new_config)?!=0{
            let id=self.base.display_id().map_err(native_context_sdk::Error::into_callback_failure)?;
            native_resources_manager_sdk::update_resources_for_activity(&self.token,Some(new_config),id)?;
        }
        Ok(())
    }
    /// Same attached base for a downstream ContextWrapper API consumer.
    pub fn base(&self)->&Context{&self.base}
}
/// Actual Shell component; no second WM authority and no new Main queue.
pub struct RootTaskDisplayAreaOrganizer {
    fields:Mutex<Fields>,base:Mutex<Option<DisplayAreaOrganizer>>,context:InwardApplicationContext,
    executor:Arc<HandlerExecutor>,logging:Arc<ShellProtoLog>,source:SourceBinding,same:Weak<Self>,
}
struct Overrides{enclosing:Weak<RootTaskDisplayAreaOrganizer>}
impl RootTaskDisplayAreaOrganizer {
    /// Original toString reads this same SparseArray's current size.
    pub fn object_to_string(&self)->Vec<u16>{format!("{TAG}#{}",lock(&self.fields).infos.len()).encode_utf16().collect()}
    /// Original dump only writes prefix plus that original virtual.
    pub fn dump(&self,writer:&native_print_writer_output_sdk::PrintWriter<'_>,prefix:&str)->Result<(),CallbackFailure>{
        let mut text=prefix.encode_utf16().collect::<Vec<_>>();text.extend(self.object_to_string());writer.println(Some(&text))
    }
    /// Original constructor with the same GlobalRoot Context and selected Shell executor.
    pub fn new(executor:Arc<HandlerExecutor>,context:InwardApplicationContext,logging:Arc<ShellProtoLog>,
        source:SourceBinding)->Result<Arc<Self>,CallbackFailure>{
        let value=Arc::new_cyclic(|same|Self{fields:Mutex::new(Fields{infos:SortedMap::default(),leashes:SortedMap::default(),
            listeners:SortedMap::default(),contexts:SortedMap::default()}),base:Mutex::new(None),context,executor,logging,source,same:same.clone()});
        let overrides=Arc::new(Overrides{enclosing:value.same.clone()});
        let base=DisplayAreaOrganizer::new(Callbacks{object:unsafe { SharedReference::from_owned(Reference::from_raw_parts(Arc::into_raw(overrides).cast(),retain_overrides,release_overrides)) },
            root:root_overrides,appeared,vanished,changed},&value.source)?;
        *lock(&value.base)=Some(base);
        let base=lock(&value.base).as_ref().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let list=base.register(1)?;
        // Original registration return is synchronously consumed, not submitted to Executor.
        for index in (0..list.len()).rev(){
            let entry=list.get(index)?;
            value.on_appeared(entry.info(),entry.leash())?;
        }
        Ok(value)
    }
    /// Same nullable DisplayAreaContext, not a newly created context on each getter.
    pub fn context(&self,id:i32)->Option<Arc<DisplayAreaContext>>{lock(&self.fields).contexts.get(&id).cloned()}
    /// Same nullable original info.
    pub fn info(&self,id:i32)->Option<Info>{lock(&self.fields).infos.get(&id).cloned()}
    /// Original SparseArray signed ascending keys.
    pub fn display_ids(&self)->Vec<i32>{lock(&self.fields).infos.keys().copied().collect()}
    /// Original real listener registration, append before current-info replay.
    pub fn register_listener(&self,id:i32,listener:Arc<dyn RootTaskDisplayAreaListener>)->Result<(),CallbackFailure>{
        lock(&self.fields).listeners.get_or_insert_with(id, Vec::new).push(listener.clone());
        if let Some(info)=self.info(id){listener.appeared(&info)?;}Ok(())
    }
    /// Original reverse SparseArray values and first same listener removal per list.
    pub fn unregister_listener(&self,listener:&Arc<dyn RootTaskDisplayAreaListener>){
        let keys=lock(&self.fields).listeners.keys().copied().collect::<Vec<_>>();
        for key in keys.into_iter().rev(){
            let removed={let mut f=lock(&self.fields);f.listeners.get_mut(&key).and_then(|items|
                items.iter().position(|old|std::ptr::eq(Arc::as_ptr(old).cast::<()>(),Arc::as_ptr(listener).cast::<()>())).map(|at|items.remove(at)))};
            drop(removed);
        }
    }
    /// Original setPosition uses the same retained leash and supplied same Transaction.
    pub fn set_position(&self,tx:&Transaction,id:i32,x:i32,y:i32)->Result<(),CallbackFailure>{
        let leash=lock(&self.fields).leashes.get(&id).cloned().ok_or_else(||argument(
            format!("can't find display{id}").encode_utf16().collect()))?;
        tx.set_position(Some(&leash),x as f32,y as f32)
    }
    fn on_appeared(&self,info:Option<Info>,leash:Option<SurfaceControl>)->Result<(),CallbackFailure>{
        let info=info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if info.feature_id()!=1{
            let mut text="Unknown feature: ".encode_utf16().collect::<Vec<_>>();text.extend(info.feature_id().to_string().encode_utf16());
            text.extend("displayAreaInfo:".encode_utf16());text.extend(info.object_to_string()?);return Err(argument(text));
        }
        let id=info.display_id();
        if let Some(previous)=self.info(id){
            let mut text=format!("Duplicate DA for displayId: {id} displayAreaInfo:").encode_utf16().collect::<Vec<_>>();
            text.extend(info.object_to_string()?);text.extend(" mDisplayAreasInfo.get():".encode_utf16());text.extend(previous.object_to_string()?);
            return Err(argument(text));
        }
        let leash=leash.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        leash.set_unreleased_warning_call_site("RootTaskDisplayAreaOrganizer.onDisplayAreaAppeared")?;
        let old_info=lock(&self.fields).infos.insert(id,info.clone());drop(old_info);
        let old_leash=lock(&self.fields).leashes.insert(id,leash);drop(old_leash);
        self.reverse(id,|listener|listener.appeared(&info))?;
        self.apply_config(&info)
    }
    fn require_info(&self,info:Option<Info>,operation:&str)->Result<Info,CallbackFailure>{
        let info=info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;let id=info.display_id();
        if self.info(id).is_none(){
            let mut text=format!("{operation} Unknown DA displayId: {id} displayAreaInfo:").encode_utf16().collect::<Vec<_>>();
            text.extend(info.object_to_string()?);text.extend(" mDisplayAreasInfo.get():null".encode_utf16());return Err(argument(text));
        }Ok(info)
    }
    fn on_vanished(&self,info:Option<Info>)->Result<(),CallbackFailure>{
        let info=self.require_info(info,"onDisplayAreaVanished()")?;let id=info.display_id();
        let old=lock(&self.fields).infos.remove(&id);drop(old);
        let leash=lock(&self.fields).leashes.get(&id).cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        leash.release()?;
        let old=lock(&self.fields).leashes.remove(&id);drop(old);
        self.reverse(id,|listener|listener.vanished(&info))?;
        let old=lock(&self.fields).contexts.remove(&id);drop(old);Ok(())
    }
    fn on_changed(&self,info:Option<Info>)->Result<(),CallbackFailure>{
        let info=self.require_info(info,"onDisplayAreaInfoChanged()")?;let id=info.display_id();
        let old=lock(&self.fields).infos.insert(id,info.clone());drop(old);
        self.reverse(id,|listener|listener.changed(&info))?;self.apply_config(&info)
    }
    fn reverse(&self,id:i32,mut callback:impl FnMut(&dyn RootTaskDisplayAreaListener)->Result<(),CallbackFailure>)->Result<(),CallbackFailure>{
        let count=lock(&self.fields).listeners.get(&id).map_or(0,Vec::len);
        for at in (0..count).rev(){
            let listener=lock(&self.fields).listeners.get(&id).and_then(|items|items.get(at)).cloned()
                .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            callback(listener.as_ref())?;
        }Ok(())
    }
    fn apply_config(&self,info:&Info)->Result<(),CallbackFailure>{
        let id=info.display_id();
        let root=self.context.rooted()?;
        let context=Context::from_borrowed(root.as_abi());
        let display=context.display_manager().map_err(native_context_sdk::Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.get_display(id)?;
        let Some(display)=display else {
            if self.logging.task_organizer_enabled()?{
                let id=id.to_string().encode_utf16().collect::<Vec<_>>();
                self.logging.task_organizer_warn(-581313329,"The display#%d has been removed. Skip following steps",&[Some(&id)])?;
            }return Ok(());
        };
        let cached=self.context(id);
        let da=match cached{Some(value)=>value,None=>{
            let value=DisplayAreaContext::new(&context,&display)?;
            let old=lock(&self.fields).contexts.insert(id,value.clone());drop(old);value}};
        da.update(&info.configuration())
    }
}
#[derive(Clone)]
enum Event{Appeared(Option<Info>,Option<SurfaceControl>),Vanished(Option<Info>),Changed(Option<Info>)}
unsafe fn enqueue(data:*const c_void,event:Event)->Result<(),CallbackFailure>{
    let owner=(*data.cast::<Overrides>()).enclosing.upgrade().ok_or_else(retired)?;
    let executor=owner.executor.clone();
    executor.execute(Runnable::new(move||match &event{
        Event::Appeared(info,leash)=>owner.on_appeared(info.clone(),leash.clone()),
        Event::Vanished(info)=>owner.on_vanished(info.clone()),Event::Changed(info)=>owner.on_changed(info.clone())}))
}
// API: C:android.window.DisplayAreaOrganizer#<init>(java.util.concurrent.Executor)
unsafe extern "C" fn retain_overrides(data:*const c_void){Arc::increment_strong_count(data.cast::<Overrides>());}
// API: C:android.window.DisplayAreaOrganizer#<init>(java.util.concurrent.Executor)
unsafe extern "C" fn release_overrides(data:*const c_void){drop(Arc::from_raw(data.cast::<Overrides>()));}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_root(data:*const c_void){Arc::increment_strong_count(data.cast::<RootTaskDisplayAreaOrganizer>());}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_root(data:*const c_void){drop(Arc::from_raw(data.cast::<RootTaskDisplayAreaOrganizer>()));}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn root_overrides(data:*const c_void,output:*mut Reference)->*mut c_void{
    finished((||{let owner=(*data.cast::<Overrides>()).enclosing.upgrade().ok_or_else(retired)?;
        output.write(unsafe { Reference::from_raw_parts(Arc::into_raw(owner).cast(),retain_root,release_root) });Ok(())})())
}
// API: M:android.window.DisplayAreaOrganizer#onDisplayAreaAppeared(android.window.DisplayAreaInfo,android.view.SurfaceControl)
unsafe extern "C" fn appeared(data:*const c_void,info:*const InfoLoan,leash:*const Reference)->*mut c_void{
    finished(enqueue(data,Event::Appeared(info.as_ref().map(|value|Info::from_borrowed(value)),leash.as_ref().map(|value|SurfaceControl::from_reference(value)))))
}
// API: M:android.window.DisplayAreaOrganizer#onDisplayAreaVanished(android.window.DisplayAreaInfo)
unsafe extern "C" fn vanished(data:*const c_void,info:*const InfoLoan)->*mut c_void{finished(enqueue(data,Event::Vanished(info.as_ref().map(|value|Info::from_borrowed(value)))))}
// API: M:android.window.DisplayAreaOrganizer#onDisplayAreaInfoChanged(android.window.DisplayAreaInfo)
unsafe extern "C" fn changed(data:*const c_void,info:*const InfoLoan)->*mut c_void{finished(enqueue(data,Event::Changed(info.as_ref().map(|value|Info::from_borrowed(value)))))}
fn argument(text:Vec<u16>)->CallbackFailure{native_throwable_sdk::illegal_argument_message(Some(&text))}
fn retired()->CallbackFailure{CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected,"RootTaskDisplayAreaOrganizer owner retired"))}
fn finished(value:Result<(),CallbackFailure>)->*mut c_void{value.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}

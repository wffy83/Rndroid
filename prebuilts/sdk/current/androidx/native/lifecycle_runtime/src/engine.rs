// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! One original LifecycleRegistry engine for APK-local owners and the existing
//! five-C observer-free adapter. Baseline: lifecycle-runtime 2.6.0-alpha04.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub use native_androidx_lifecycle_abi::{Event,State};
pub mod view_tree;
mod state_objects;
use native_androidx_arch_core::FastSafeIterableMap;
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::{CallbackFailure,Looper};
use native_hash_map_sdk::ObjectKey;
use native_array_list_client::ResidentArrayList;
use std::{ffi::c_void,sync::{Arc,Mutex,Weak}};
pub trait LifecycleOwner:Send+Sync{
    fn lifecycle(&self)->Arc<Registry>;
    fn original_reference(self:Arc<Self>)->Reference;
    fn object_string(&self)->Result<Vec<u16>,CallbackFailure>;
}
pub trait LifecycleEventObserver:Send+Sync{
    fn on_state_changed(&self,owner:&Arc<dyn LifecycleOwner>,event:Event)->Result<(),CallbackFailure>;
    /// Same actual observer allocation. Recreator and saving gate inherit
    /// Object's identity hash/equals, not an interface envelope's address.
    fn original_reference(self: Arc<Self>) -> SharedReference;
    fn object_hash_code(&self)->i32{(self as *const Self as *const () as usize) as u32 as i32}
}
pub fn observer_reference<T: LifecycleEventObserver + 'static>(same: Arc<T>) -> SharedReference {
    // API: M:java.util.Map#put(K,V)
    unsafe extern "C" fn retain<T>(data:*const c_void){Arc::increment_strong_count(data.cast::<T>());}
    // API: M:java.util.Map#put(K,V)
    unsafe extern "C" fn release<T>(data:*const c_void){drop(Arc::from_raw(data.cast::<T>()));}
    unsafe { SharedReference::from_owned(Reference::from_raw_parts(Arc::into_raw(same).cast(), retain::<T>, release::<T>)) }
}
// API: M:java.lang.Object#equals(Object)
unsafe extern "C" fn observer_equals(data:*const c_void,other:*const Reference,equal:*mut bool)->*mut c_void{
    equal.write(other.as_ref().map_or(false,|other|other.as_ptr()==data));std::ptr::null_mut()
}
struct ObserverWithState{observer:Arc<dyn LifecycleEventObserver>,state:Mutex<State>}
impl ObserverWithState{
    fn state(&self)->State{*self.state.lock().unwrap()}
    fn dispatch(&self,owner:&Arc<dyn LifecycleOwner>,event:Event)->Result<(),CallbackFailure>{
        let next=event.target_state();{let mut state=self.state.lock().unwrap();*state=min(*state,next);}
        self.observer.on_state_changed(owner,event)?;*self.state.lock().unwrap()=next;Ok(())
    }
}
type ObserverMap=FastSafeIterableMap<ObserverWithState>;
enum Provider{Original(Weak<dyn LifecycleOwner>),LegacyObserverFree}
struct StateFields{state:State,adding:i32,handling:bool,new_event:bool}
pub struct Registry{
    provider:Provider,storage:Mutex<StateFields>,observers:Mutex<Option<Arc<ObserverMap>>>,
    parents:Option<ResidentArrayList>,
}
fn rank(state:State)->u32{state as u32}
fn min(a:State,b:State)->State{if rank(a)<rank(b){a}else{b}}
fn illegal(message:&str)->CallbackFailure{native_throwable_sdk::illegal_state_message(Some(&message.to_utf16_vec()))}
fn check_main(method:&str)->Result<(),CallbackFailure>{if Looper::is_current_main_thread(){Ok(())}else{
    Err(illegal(&format!("Method {method} must be called on the main thread")))}}
fn name(state:State)->&'static str{match state{State::Destroyed=>"DESTROYED",State::Initialized=>"INITIALIZED",
    State::Created=>"CREATED",State::Started=>"STARTED",State::Resumed=>"RESUMED"}}
fn up(state:State)->Result<Event,CallbackFailure>{match state{State::Initialized=>Ok(Event::Create),
    State::Created=>Ok(Event::Start),State::Started=>Ok(Event::Resume),_=>Err(illegal(&format!("no event up from {}",name(state))))}}
fn down(state:State)->Result<Event,CallbackFailure>{match state{State::Resumed=>Ok(Event::Pause),
    State::Started=>Ok(Event::Stop),State::Created=>Ok(Event::Destroy),_=>Err(illegal(&format!("no event down from {}",name(state))))}}
impl Registry{
    pub fn for_owner(owner:Weak<dyn LifecycleOwner>)->Result<Arc<Self>,CallbackFailure>{
        let observers=Arc::new(ObserverMap::new()?);
        let parents=ResidentArrayList::new()?;
        Ok(Arc::new(Self::new(Provider::Original(owner),Some(observers),Some(parents))))
    }
    /// Existing observer-free factory contract only. View/SavedState owners
    /// always construct for_owner and the real original map.
    pub fn legacy_observer_free()->Arc<Self>{Arc::new(Self::new(Provider::LegacyObserverFree,None,None))}
    fn new(provider:Provider,observers:Option<Arc<ObserverMap>>,parents:Option<ResidentArrayList>)->Self{
        Self{provider,parents,observers:Mutex::new(observers),storage:Mutex::new(StateFields{
            state:State::Initialized,adding:0,handling:false,new_event:false})}
    }
    pub fn current_state(&self)->State{self.storage.lock().unwrap().state}

    fn map(&self)->Arc<ObserverMap>{self.observers.lock().unwrap().as_ref().expect("actual original observer map").clone()}
    fn owner(&self)->Option<Arc<dyn LifecycleOwner>>{match &self.provider{Provider::Original(owner)=>owner.upgrade(),Provider::LegacyObserverFree=>None}}
    fn key(&self,observer:&Arc<dyn LifecycleEventObserver>)->ObjectKey{ObjectKey{
        hash:observer.object_hash_code(),object:observer.clone().original_reference().into_reference(),equals:observer_equals}}
    fn target(&self,key:&ObjectKey)->Result<State,CallbackFailure>{
        let previous=self.map().previous(key)?;
        let parents=self.parents.as_ref().expect("original mParentStates");
        let size=parents.size()?;
        let parent=if size==0{None}else{Some(unsafe{state_objects::read(parents.get_resident(size-1)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_reference())?})};
        let mut state=self.current_state();
        if let Some(previous)=previous{state=min(state,previous.value.state());}
        if let Some(parent)=parent{state=min(state,parent);}Ok(state)
    }
    fn push_parent(&self,state:State)->Result<(),CallbackFailure>{
        let value=state_objects::reference(state);
        unsafe{self.parents.as_ref().unwrap().add_resident(Some(&value),value.as_ptr() as usize as u64)?;}
        Ok(())
    }
    fn pop_parent(&self)->Result<(),CallbackFailure>{
        let parents=self.parents.as_ref().unwrap();let size=parents.size()?;
        drop(unsafe{parents.remove_resident(size.wrapping_sub(1))?});Ok(())
    }

    pub fn add_observer(self:&Arc<Self>,observer:Arc<dyn LifecycleEventObserver>)->Result<(),CallbackFailure>{
        check_main("addObserver")?;let key=self.key(&observer);
        if self.map().get(&key)?.is_some(){return Ok(());}
        let initial=if self.current_state()==State::Destroyed{State::Destroyed}else{State::Initialized};
        // This index retains the original resident observer key and its
        // identity-only equality operation.
        let (entry, inserted) = unsafe {
            self.map().put_if_absent(&key, ObserverWithState {
                observer: observer.clone(), state: Mutex::new(initial),
            })
        }?;
        if !inserted{return Ok(());}
        let Some(owner)=self.owner()else{return Ok(());};
        let result=(||{
            let reentrant={let fields=self.storage.lock().unwrap();fields.adding!=0||fields.handling};
            let mut target=self.target(&key)?;self.storage.lock().unwrap().adding+=1;
            while rank(entry.value.state())<rank(target)&&self.map().contains(&key)?{
                let state=entry.value.state();self.push_parent(state)?;
                entry.value.dispatch(&owner,up(state)?)?;self.pop_parent()?;target=self.target(&key)?;
            }
            if !reentrant{self.sync()?;}self.storage.lock().unwrap().adding-=1;Ok(())
        })();drop(entry);drop(key);drop(observer);result
    }
    pub fn remove_observer(&self,observer:&Arc<dyn LifecycleEventObserver>)->Result<(),CallbackFailure>{
        check_main("removeObserver")?;let key=self.key(observer);
        // Original remove sends no lifecycle event. Actual values retire after
        // the map's storage locks, without refreshing an unrelated support graph.
        let removed=self.map().remove(&key)?;
        drop(removed);drop(key);Ok(())
    }
    pub fn observer_count(&self)->Result<usize,CallbackFailure>{check_main("getObserverCount")?;Ok(self.map().len())}
    pub fn set_current_state(&self,state:State)->Result<(),CallbackFailure>{check_main("setCurrentState")?;self.move_to_state(state)}
    pub fn handle_event(&self,event:Event)->Result<(),CallbackFailure>{check_main("handleLifecycleEvent")?;self.move_to_state(event.target_state())}
    pub fn handle_event_code(&self,event:u32)->Result<(),CallbackFailure>{
        check_main("handleLifecycleEvent")?;
        let event=match event{0=>Event::Create,1=>Event::Start,2=>Event::Resume,3=>Event::Pause,4=>Event::Stop,5=>Event::Destroy,
            _=>return Err(native_throwable_sdk::illegal_argument_message(Some(&"ON_ANY has no target state".to_utf16_vec())))};self.move_to_state(event.target_state())
    }
    fn move_to_state(&self,next:State)->Result<(),CallbackFailure>{
        {let mut fields=self.storage.lock().unwrap();if fields.state==next{return Ok(());}
            if fields.state==State::Initialized&&next==State::Destroyed{drop(fields);
                let object=match self.owner(){Some(owner)=>String::from_utf16_lossy(&owner.object_string()?),None=>"null".into()};
                return Err(illegal(&format!("no event down from INITIALIZED in component {object}")));}
            fields.state=next;if fields.handling||fields.adding!=0{fields.new_event=true;return Ok(());}fields.handling=true;}
        self.sync()?;self.storage.lock().unwrap().handling=false;
        if self.current_state()==State::Destroyed&&!matches!(&self.provider,Provider::LegacyObserverFree){
            let replacement=Arc::new(ObserverMap::new()?);
            let old=self.observers.lock().unwrap().replace(replacement);
            drop(old);
        }Ok(())
    }
    fn synced(&self)->bool{let map=self.map();let Some(first)=map.eldest()else{return true;};
        let last=map.newest().unwrap();first.value.state()==last.value.state()&&self.current_state()==last.value.state()}
    fn sync(&self)->Result<(),CallbackFailure>{
        if matches!(&self.provider,Provider::LegacyObserverFree){return Ok(());}
        let owner=self.owner().ok_or_else(||illegal("LifecycleOwner of this LifecycleRegistry is alreadygarbage collected. It is too late to change lifecycle state."))?;
        let result=(||{
            while !self.synced(){self.storage.lock().unwrap().new_event=false;
                if self.map().eldest().map_or(false,|entry|rank(self.current_state())<rank(entry.value.state())){self.backward_pass(&owner)?;}
                let newest=self.map().newest();
                let new_event=self.storage.lock().unwrap().new_event;
                if !new_event&&newest.map_or(false,|entry|rank(self.current_state())>rank(entry.value.state())){self.forward_pass(&owner)?;}
            }self.storage.lock().unwrap().new_event=false;Ok(())})();result
    }
    fn forward_pass(&self,owner:&Arc<dyn LifecycleOwner>)->Result<(),CallbackFailure>{
        let map=self.map();let iter=map.iterator_with_additions();
        loop{if self.storage.lock().unwrap().new_event{break;}let (entry,retired)=map.next(&iter);drop(retired);
            let Some(entry)=entry else{break;};let key=self.key(&entry.value.observer);
            loop{
                let (state,new_event)={let fields=self.storage.lock().unwrap();(fields.state,fields.new_event)};
                if rank(entry.value.state())>=rank(state)||new_event||!self.map().contains(&key)?{break;}
                let state=entry.value.state();self.push_parent(state)?;
                entry.value.dispatch(owner,up(state)?)?;self.pop_parent()?;}
        }Ok(())
    }
    fn backward_pass(&self,owner:&Arc<dyn LifecycleOwner>)->Result<(),CallbackFailure>{
        let map=self.map();let iter=map.descending_iterator();
        loop{if self.storage.lock().unwrap().new_event{break;}let (entry,retired)=map.next(&iter);drop(retired);
            let Some(entry)=entry else{break;};let key=self.key(&entry.value.observer);
            loop{
                let (state,new_event)={let fields=self.storage.lock().unwrap();(fields.state,fields.new_event)};
                if rank(entry.value.state())<=rank(state)||new_event||!self.map().contains(&key)?{break;}
                let event=down(entry.value.state())?;self.push_parent(event.target_state())?;
                entry.value.dispatch(owner,event)?;self.pop_parent()?;}
        }Ok(())
    }

}

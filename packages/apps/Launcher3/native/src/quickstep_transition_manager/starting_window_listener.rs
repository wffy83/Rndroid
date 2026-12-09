// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! QTM's original nonstatic StartingWindowListener. Both its implicit outer
//! and nullable manager member resolve to the same canonical QTM owner.
use super::{lock, QuickstepTransitionManager, MAX_NUM_TASKS};
use native_application_abi::Reference;
use native_binder_constructor_sdk::LogicalBinder;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::{Arc,Weak,Mutex,atomic::{AtomicI32,Ordering}}};
type Result<T>=std::result::Result<T,CallbackFailure>;
pub struct StartingWindowListener{body:Arc<Fields>,_binder:LogicalBinder}
struct Fields{outer:Weak<QuickstepTransitionManager>,manager:Mutex<Option<Weak<QuickstepTransitionManager>>>,
    background_color:AtomicI32}
impl StartingWindowListener{
    pub unsafe fn new(owner:&Arc<QuickstepTransitionManager>)->Result<Arc<Self>>{
        let body=Arc::new(Fields{outer:Arc::downgrade(owner),manager:Mutex::new(None),background_color:AtomicI32::new(0)});
        let declaration=native_binder_constructor_abi::Declaration{object:reference(&body),source_root:Some(root)};
        let binder=unsafe { native_wm_shell_starting_window_listener::new(body.clone(),&declaration) }?;
        Ok(Arc::new(Self{body,_binder:binder}))
    }
    pub fn set_transition_manager(&self,manager:Option<&Arc<QuickstepTransitionManager>>){
        let old=std::mem::replace(&mut*self.body.manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner),manager.map(Arc::downgrade));drop(old);
    }
    pub fn binder(&self)->&LogicalBinder{&self._binder}
    pub unsafe fn background_color(&self)->Result<i32>{
        let color=self.body.background_color.load(Ordering::Relaxed);
        if color!=0{return Ok(color);}
        unsafe { self.body.outer.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?.actual_activity().with_main(|launcher|
            Ok(launcher.scrim_view()?.acquire_on_owner()?.fields().background_color() as i32)) }
    }
}
impl native_wm_shell_starting_window_listener::Listener for Fields{
    fn on_task_launching(&self, task: i32, kind: i32, color: i32) -> Result<()> {
        let manager = self.manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        manager.cache_task_start_params(task, kind, color)?;
        self.background_color.store(color, Ordering::Relaxed);
        Ok(())
    }
}

pub(super) struct TaskStartParams {
    _window_type: i32,
    _background_color: i32,
}

impl QuickstepTransitionManager {
    fn cache_task_start_params(&self, task: i32, kind: i32, color: i32) -> Result<()> {
        let mut owner = lock(&self.fields);
        let cache = owner.task_start_params.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let params = TaskStartParams { _window_type: kind, _background_color: color };
        if let Some((_, stored)) = cache.iter_mut().find(|(id, _)| *id == task) {
            // Replacing an entry preserves its original insertion position.
            *stored = params;
        } else {
            cache.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            cache.push_back((task, params));
            if cache.len() as i32 > MAX_NUM_TASKS {
                cache.pop_front();
            }
        }
        Ok(())
    }
}

fn reference(value:&Arc<Fields>)->Reference{unsafe { Reference::from_raw_parts(Arc::into_raw(value.clone()).cast(),retain,release) }}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn retain(data:*const c_void){unsafe { Arc::<Fields>::increment_strong_count(data.cast()) };}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(unsafe { Arc::<Fields>::from_raw(data.cast()) });}
// API: C:android.os.Binder#<init>()
unsafe extern "C" fn root(data:*const c_void,out:*mut Reference)->*mut c_void{crate::ffi::invoke(||{
    let outer=unsafe { (*data.cast::<Fields>()).outer.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure) }?;
    unsafe { out.write(outer.owner_backedge()?.rooted()?) };Ok(())})}

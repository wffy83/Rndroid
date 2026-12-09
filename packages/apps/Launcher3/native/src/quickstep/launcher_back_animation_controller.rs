// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original cold Back controller fields, registrations and explicit destroy.
//! Active back gestures/target animation are not synthesized by this cold path.
use crate::{launcher::Launcher,quickstep_transition_manager::QuickstepTransitionManager,
    quickstep::{transition_activity::TransitionActivity,system_ui_proxy::SystemUiProxy}};
use native_application_abi::Reference;
use native_binder_constructor_sdk::LogicalBinder;
use native_handler_runtime::{CallbackFailure,Handler};
use native_view_client::OwnerBackedge;
use std::{ffi::c_void,rc::Rc,sync::{Arc,Weak,Mutex}};
type Result<T>=std::result::Result<T,CallbackFailure>;
struct Fields{
    _matrix:native_graphics_matrix_sdk::Matrix,_start_rect:native_rect_client::Rect,
    _cancel_rect:native_geometry_client::RectF,_current_rect:native_geometry_client::RectF,
    _initial_touch:native_geometry_client::PointF,_transaction:native_surface_control_sdk::Transaction,
    progress:native_back_progress_animator_client::BackProgressAnimator,
    end_corner:f32,start_corner:f32,margin_x:i32,max_delta_y:i32,
    cancel_interpolator:Option<native_interpolator_client::Interpolator>,
    callback:Option<Arc<BackCallback>>,
    _spring_in_progress:bool,_animator_in_progress:bool,_back_progress:f32,_back_in_progress:bool,
    _scrim_alpha:f32,_overriding_status_bar:bool,
}
pub struct LauncherBackAnimationController{
    activity:TransitionActivity,same:Weak<Self>,
    _manager:Weak<QuickstepTransitionManager>,owner:once_cell::sync::OnceCell<OwnerBackedge>,fields:Mutex<Fields>,
}
pub struct BackCallback{body:Arc<CallbackFields>,binder:LogicalBinder}
struct CallbackFields{owner:Weak<LauncherBackAnimationController>,handler:Handler}
pub struct BackRunner{_body:Arc<CallbackFields>,binder:LogicalBinder}
impl LauncherBackAnimationController{
    pub unsafe fn new(launcher:&Rc<Launcher>,manager:&Arc<QuickstepTransitionManager>)->Result<Arc<Self>>{
        // Original field initializers, in declaration order, precede resource getters.
        let matrix=native_graphics_matrix_sdk::Matrix::new()?;
        let start=native_rect_client::Rect::new()?;
        let cancel=native_geometry_client::RectF::new()?;
        let current=native_geometry_client::RectF::new()?;
        let touch=native_geometry_client::PointF::new()?;
        let transaction=native_surface_control_sdk::Transaction::new()?;
        let progress=native_back_progress_animator_client::BackProgressAnimator::new()?;
        let activity=TransitionActivity::new(launcher)?;
        let this=Arc::new_cyclic(|same|Self{activity,same:same.clone(),_manager:Arc::downgrade(manager),
            owner:once_cell::sync::OnceCell::new(),fields:Mutex::new(Fields{_matrix:matrix,_start_rect:start,
                _cancel_rect:cancel,_current_rect:current,_initial_touch:touch,_transaction:transaction,progress,
                end_corner:0.0,start_corner:0.0,margin_x:0,max_delta_y:0,cancel_interpolator:None,callback:None,
                _spring_in_progress:false,_animator_in_progress:false,_back_progress:0.0,_back_in_progress:false,
                _scrim_alpha:0.0,_overriding_status_bar:false})});
        this.owner.set(OwnerBackedge::new(&this.same)).unwrap_or_else(|_|unreachable!("same Back owner"));
        let end=if native_systemui_shared::quick_step_contract::supports_rounded_corners_on_windows(&launcher.resources()?)?{
            launcher.resources()?.dimension(crate::r::SWIPE_BACK_WINDOW_CORNER_RADIUS).map_err(|e|e.into_callback_failure())?as f32
        }else{0.0};
        lock(&this.fields).end_corner=end;
        let start=unsafe { native_systemui_shared::quick_step_contract::window_corner_radius(&launcher.base.constructor_context()?) }?;
        lock(&this.fields).start_corner=start;
        let margin=launcher.resources()?.dimension(crate::r::SWIPE_BACK_WINDOW_SCALE_X_MARGIN).map_err(|e|e.into_callback_failure())?;
        lock(&this.fields).margin_x=margin;
        let delta=launcher.resources()?.dimension(crate::r::SWIPE_BACK_WINDOW_MAX_DELTA_Y).map_err(|e|e.into_callback_failure())?;
        lock(&this.fields).max_delta_y=delta;
        let interpolator=launcher.base.load_interpolator(crate::r::INTERPOLATOR_BACK_CANCEL)?;
        lock(&this.fields).cancel_interpolator=interpolator;Ok(this)
    }
    pub fn owner_backedge(&self)->Result<&OwnerBackedge>{self.owner.get().ok_or_else(native_throwable_sdk::null_pointer_failure)}
    pub unsafe fn register_back_callbacks(self:&Arc<Self>,handler:&Handler)->Result<()>{
        let body=Arc::new(CallbackFields{owner:self.same.clone(),handler:handler.clone()});
        let original_declaration=declaration(&body);
        let binder=unsafe { native_back_progress_animator_client::new_back_callback(
            &native_back_progress_animator_client::BackOverride{declaration:original_declaration,invoke:back_event},
            "com.android.quickstep.LauncherBackAnimationController$1") }?;
        let callback=Arc::new(BackCallback{body,binder});
        let old=lock(&self.fields).callback.replace(callback.clone());drop(old);
        let body=Arc::new(CallbackFields{owner:self.same.clone(),handler:handler.clone()});
        let binder=unsafe { native_remote_animation_client::new_runner(&native_remote_animation_client::RunnerOverride{
            declaration:declaration(&body),cancelled:runner_cancelled},"com.android.quickstep.LauncherBackAnimationController$2") }?;
        let runner=Arc::new(BackRunner{_body:body,binder});
        unsafe { self.activity.with_main(|launcher|SystemUiProxy::get_for_launcher(&launcher.same_instance()?)?
            .set_back_to_launcher_callback(&callback,&runner)) }
    }
    pub unsafe fn unregister_back_callbacks(&self)->Result<()>{
        let callback=lock(&self.fields).callback.clone();
        if let Some(callback)=callback{unsafe { self.activity.with_main(|launcher|
            SystemUiProxy::get_for_launcher(&launcher.same_instance()?)?.clear_back_to_launcher_callback(&callback)) }?;}
        let progress=lock(&self.fields).progress.clone();unsafe { progress.reset() }?;
        let old=lock(&self.fields).callback.take();drop(old);Ok(())
    }
}
impl BackCallback{
    pub fn same_instance(&self,other:&Self)->bool{Arc::ptr_eq(&self.body,&other.body)}
    pub fn binder(&self)->&LogicalBinder{&self.binder}
    pub fn reference(this:&Arc<Self>)->Reference{unsafe { Reference::from_raw_parts(Arc::into_raw(this.clone()).cast(),retain_callback,release_callback) }}
}
impl BackRunner{pub fn binder(&self)->&LogicalBinder{&self.binder}
    pub fn reference(this:&Arc<Self>)->Reference{unsafe { Reference::from_raw_parts(Arc::into_raw(this.clone()).cast(),retain_runner,release_runner) }}}
fn lock<T>(value:&Mutex<T>)->std::sync::MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
fn declaration(body:&Arc<CallbackFields>)->native_binder_constructor_abi::Declaration{
    native_binder_constructor_abi::Declaration{object:unsafe { Reference::from_raw_parts(Arc::into_raw(body.clone()).cast(),retain_body,release_body) },
        source_root:Some(root)}}
// API: C:android.window.IOnBackInvokedCallback.Stub#<init>()
unsafe extern "C" fn retain_body(data:*const c_void){unsafe { Arc::<CallbackFields>::increment_strong_count(data.cast()) };}
// API: C:android.window.IOnBackInvokedCallback.Stub#<init>()
unsafe extern "C" fn release_body(data:*const c_void){drop(unsafe { Arc::<CallbackFields>::from_raw(data.cast()) });}
// API: C:android.window.IOnBackInvokedCallback.Stub#<init>()
unsafe extern "C" fn retain_callback(data:*const c_void){unsafe { Arc::<BackCallback>::increment_strong_count(data.cast()) };}
// API: C:android.window.IOnBackInvokedCallback.Stub#<init>()
unsafe extern "C" fn release_callback(data:*const c_void){drop(unsafe { Arc::<BackCallback>::from_raw(data.cast()) });}
// API: C:android.view.IRemoteAnimationRunner.Stub#<init>()
unsafe extern "C" fn retain_runner(data:*const c_void){unsafe { Arc::<BackRunner>::increment_strong_count(data.cast()) };}
// API: C:android.view.IRemoteAnimationRunner.Stub#<init>()
unsafe extern "C" fn release_runner(data:*const c_void){drop(unsafe { Arc::<BackRunner>::from_raw(data.cast()) });}
// API: C:android.window.IOnBackInvokedCallback.Stub#<init>()
unsafe extern "C" fn root(data:*const c_void,out:*mut Reference)->*mut c_void{crate::ffi::invoke(||{
    let owner=unsafe { (*data.cast::<CallbackFields>()).owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure) }?;
    unsafe { out.write(owner.owner_backedge()?.rooted()?) };Ok(())})}
// API: C:android.window.IOnBackInvokedCallback.Stub#<init>()
unsafe extern "C" fn back_event(value:*const Reference,event:u32)->*mut c_void{crate::ffi::invoke(||{
    let body=unsafe { &*(*value).as_ptr().cast::<CallbackFields>() };let owner=body.owner.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let source=owner.owner_backedge()?.rooted_shared()?;
    let task=crate::util::looper_executor::Runnable::new(move||Err(crate::boundary(match event{
        3=>"active resetPositionAnimated callback is not paired",_=>"active back startTransition callback is not paired"})));
    task.post_to(&body.handler,&source)
})}
// Original anonymous runner inherits an exactly empty cancel override.
// API: C:android.view.IRemoteAnimationRunner.Stub#<init>()
unsafe extern "C" fn runner_cancelled(_value:*const Reference)->*mut c_void{std::ptr::null_mut()}

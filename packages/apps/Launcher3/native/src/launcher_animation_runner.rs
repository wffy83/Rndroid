// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original static LauncherAnimationRunner. The canonical resident fields do
//! not own their Binder facade: Adapter/RemoteTransition may keep the original
//! logical object after this local Rust facade is dropped, without a self-cycle.
use crate::quickstep_transition_manager::wallpaper_factory::WallpaperFactory;
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure,Handler};
use native_binder_constructor_sdk::LogicalBinder;
use std::{ffi::c_void,sync::{Arc,Weak,Mutex}};
type Result<T>=std::result::Result<T,CallbackFailure>;
pub struct LauncherAnimationRunner{_body:Arc<RunnerFields>,binder:LogicalBinder}
struct RunnerFields{
    handler:Handler,_start_at_front:bool,factory:Weak<WallpaperFactory>,
    result:Mutex<Option<AnimationResult>>,
}
struct AnimationResult;
impl LauncherAnimationRunner{
    pub unsafe fn new(handler:Handler,factory:&Arc<WallpaperFactory>,start_at_front:bool)->Result<Arc<Self>>{
        let body=Arc::new(RunnerFields{handler,_start_at_front:start_at_front,factory:Arc::downgrade(factory),
            result:Mutex::new(None)});
        let input=native_remote_animation_client::RunnerOverride{
            declaration:native_binder_constructor_abi::Declaration{
                object:reference(&body).into_reference(),source_root:None},
            cancelled,
        };
        let binder=unsafe { native_remote_animation_client::new_runner(&input,"com.android.launcher3.LauncherAnimationRunner") }?;
        Ok(Arc::new(Self{_body:body,binder}))
    }
    pub fn binder(&self)->&LogicalBinder{&self.binder}
    pub fn to_remote_transition(&self)->Result<LogicalBinder>{
        native_systemui_shared::remote_animation_runner_compat::wrap(&self.binder)
    }
}
impl RunnerFields{
    fn cancelled(self:&Arc<Self>)->Result<()>{
        let same = self.clone();
        let source = reference(self);
        let task=crate::util::looper_executor::Runnable::new(move||{
            if same.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some(){
                return Err(crate::boundary("active Launcher AnimationResult.finish is not paired"));
            }
            if let Some(factory)=same.factory.upgrade(){factory.on_animation_cancelled()?;}
            // The original DEFAULT_FACTORY inherits empty onAnimationCancelled.
            Ok(())
        });
        task.post_async_to(&self.handler,&source)
    }
}
fn reference(value:&Arc<RunnerFields>)->native_application_abi::SharedReference {
    unsafe { native_application_abi::SharedReference::from_owned(Reference::from_class_parts(
        Arc::into_raw(value.clone()).cast(), retain, release, REFERENCE_CLASS.identity())) }
}
// API: C:android.view.IRemoteAnimationRunner.Stub#<init>()
unsafe extern "C" fn retain(data:*const c_void){unsafe { Arc::<RunnerFields>::increment_strong_count(data.cast()) };}
// API: C:android.view.IRemoteAnimationRunner.Stub#<init>()
unsafe extern "C" fn release(data:*const c_void){drop(unsafe { Arc::<RunnerFields>::from_raw(data.cast()) });}
// API: C:android.view.IRemoteAnimationRunner.Stub#<init>()
unsafe extern "C" fn cancelled(value:*const Reference)->*mut c_void{
    crate::ffi::invoke(||{
        let value=unsafe { value.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !value.has_class(REFERENCE_CLASS.identity()){
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        unsafe { retain(value.as_ptr()) };let same=unsafe { Arc::<RunnerFields>::from_raw(value.as_ptr().cast()) };
        same.cancelled()
    })
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

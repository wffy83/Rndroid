// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WallpaperManagerService$Lifecycle. The configured constructor runs
//! only at onStart; the same authority is assigned before Binder publication.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::wallpaper::{service::WallpaperManagerService,binder_service};
use native_framework::{native_context_impl::NativeApplicationContext,
    native_activity_thread_runtime::NativeSystemActivityThread};
use native_handler_runtime::CallbackFailure;
use crate::native_system_service::{SystemService,SystemServicePhaseFailure,TargetUser};
use std::sync::{Arc,Mutex};

/// Original SystemService instance and its nullable mService field.
pub struct Lifecycle {
    context:NativeApplicationContext,activity_thread:Arc<NativeSystemActivityThread>,
    owner:Mutex<Option<Arc<WallpaperManagerService>>>,
}
impl Lifecycle {
    /// Captures the actual system Context and its same mMainThread authority;
    /// no constructor, service lookup, publication or boot phase runs here.
    pub fn new(context:NativeApplicationContext,activity_thread:Arc<NativeSystemActivityThread>)->Self {
        Self { context,activity_thread,owner:Mutex::new(None) }
    }
    fn start(&self)->Result<(),CallbackFailure> {
        let result=(|| {
            let resources=self.context.context_resources().map_err(|error|error.into_callback_failure())?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let class=resources.text(crate::wallpaper::resources::WALLPAPER_MANAGER_SERVICE_NAME)
                .map_err(|error|error.into_callback_failure())?;
            if !class.iter().copied().eq("com.android.server.wallpaper.WallpaperManagerService".encode_utf16()) {
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "Configured WallpaperManagerService class has no Native constructor")));
            }
            // Reflection's implementation shape is removed, but its real
            // InvocationTargetException/cause remains before catch(Exception).
            let owner=WallpaperManagerService::new(self.context.clone(),self.activity_thread.clone())
                .map_err(|original|native_throwable_sdk::invocation_target_exception_cause(Some(&original)))?;
            let old=self.owner.lock().unwrap().replace(owner.clone());drop(old);
            // SystemService.publishBinderService is the original ServiceManager
            // overload (allowIsolated=false, PRIORITY_DEFAULT). Its shared owner
            // catches/logs RemoteException; NDK add_service has a different policy.
            native_framework::native_framework_service_manager::add_service_original(
                &"wallpaper".to_utf16_vec(),&binder_service::new_binder(owner))
        })();
        if let Err(original)=result {
            let readout=native_throwable_sdk::borrowed_readout(&original);
            let exception=native_throwable_sdk::has_catch_membership(&original,
                native_throwable_text_abi::CatchMembership::InvocationTarget)
                ||readout.map_or(false,|value|value.operations.runtime_exception);
            // Native protocol/unknown failure and original Error are not turned
            // into an Exception merely to enter the original WTF catch.
            if !exception { return Err(original); }
            let cause=native_throwable_sdk::retained_cause(&original).ok_or_else(||original.clone())?;
            unsafe { native_framework::native_log_wtf::wtf_exception(3,"WallpaperManagerService",
                "Failed to instantiate WallpaperManagerService",cause) }
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
        }
        Ok(())
    }
    fn phase(&self,phase:i32)->Result<(),CallbackFailure> {
        let owner=self.owner.lock().unwrap().clone();
        if let Some(owner)=owner { owner.on_boot_phase(phase)?; }Ok(())
    }
    fn unlock(&self,user:i32)->Result<(),CallbackFailure> {
        let owner=self.owner.lock().unwrap().clone();
        if let Some(owner)=owner { owner.on_unlock_user(user)?; }Ok(())
    }
}
impl SystemService for Lifecycle {
    fn name(&self)->&'static str { "com.android.server.wallpaper.WallpaperManagerService$Lifecycle" }
    fn on_start(&self)->Result<(),String> { self.start().map_err(|error|error.to_string()) }
    fn on_start_typed(&self)->Result<(),SystemServicePhaseFailure> {
        self.start().map_err(SystemServicePhaseFailure::Original)
    }
    fn on_boot_phase(&self,phase:i32)->Result<(),String> { self.phase(phase).map_err(|error|error.to_string()) }
    fn on_boot_phase_typed(&self,phase:i32)->Result<(),SystemServicePhaseFailure> {
        self.phase(phase).map_err(SystemServicePhaseFailure::Original)
    }
    fn on_user_unlocking(&self,user:&TargetUser)->Result<(),String> {
        self.unlock(user.user_id() as i32).map_err(|error|error.to_string())
    }
    fn on_user_unlocking_typed(&self,user:&TargetUser)->Result<(),SystemServicePhaseFailure> {
        self.unlock(user.user_id() as i32).map_err(SystemServicePhaseFailure::Original)
    }
}

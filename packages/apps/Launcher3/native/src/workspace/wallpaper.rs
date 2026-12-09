// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Workspace's original THREAD_POOL dimension Runnable and attach/detach tail.
//! Work reads resident API state only; the queue independently retains the
//! complete constructing Workspace/Activity through run and release RETURN.
use super::Workspace;
use native_application_client::InwardApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_thread_pool_executor_client::{Task, ThreadPoolRunnable};
use native_view_client::{View, ViewCallbackSource};
use native_wallpaper_manager_client::WallpaperManagerBinding;
use std::sync::Arc;

impl Workspace{
    pub(super) fn set_wallpaper_dimension(&self,view:&View<'static>)->Result<(),CallbackFailure>{
        let activity=self.activity()?;
        // Original Executors.THREAD_POOL_EXECUTOR is evaluated before new Runnable.
        let executors=crate::image::class_fields()?.executors(activity.application_context())?;
        let workspace = view.callback_source();
        let root = workspace.retained_shared_reference().clone();
        let manager=self.wallpaper_manager.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let job=Arc::new_cyclic(|same|DimensionJob{workspace,
            manager,application:activity.application_context().clone(),
            token:native_handler_runtime::ObjectToken::new(),
            // Default Object hash belongs to this complete original allocation,
            // fixed once at construction; it is NOT the Message token's bits.
            identity_hash:(same.as_ptr() as usize as u32&0x7fff_ffff)as i32});
        let identity = job.token;
        let task = Task::with_original_runnable(job, identity, &root);
        executors.thread_pool.execute(&task).map_err(|error|{
            match error.into_uncaught(){Some(original)=>unsafe { CallbackFailure::from_uncaught(original) },
                None=>crate::boundary("ThreadPoolExecutor execute lacked its original failure carrier")}
        })
    }
    pub(crate) fn attached(&self,view:&View)->Result<(),CallbackFailure>{
        view.on_attached_to_window_super()?;
        self.wallpaper()?.set_window_token(view.window_token()?)?;
        self.compute_scroll(view)
    }
    pub(crate) fn detached(&self,view:&View)->Result<(),CallbackFailure>{
        view.on_detached_from_window_super()?;
        self.wallpaper()?.set_window_token(None)
    }
}
struct DimensionJob{workspace:ViewCallbackSource,manager:WallpaperManagerBinding,
    application:InwardApplicationContext,token:native_handler_runtime::ObjectToken,identity_hash:i32}
impl ThreadPoolRunnable for DimensionJob {
    fn run(&self)->Result<(),CallbackFailure>{
        let context = self.workspace.context()?;
        let idp=crate::image::class_fields()?.invariant_device_profile(&self.application)?;
        drop(context);
        let size=idp.default_wallpaper_size();
        let manager = self.manager.rooted()?;
        // Preserve Java || short circuit: width mismatch does not read height.
        if size[0]!=manager.desired_minimum_width()?||size[1]!=manager.desired_minimum_height()?{
            manager.suggest_desired_dimensions(size[0],size[1])?;
        }Ok(())
    }

    fn object_to_string(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        native_object_sdk::default_to_string("com.android.launcher3.Workspace$2", self.identity_hash).map(Some)
    }
}

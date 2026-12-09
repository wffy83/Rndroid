// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WallpaperManagerService constructor assignments and DisplayListener.
//! In particular, registration is before the DisplayHelper/Cropper/parser fields.

use crate::wallpaper::{service::{WallpaperManagerService,ServiceFields},display_helper::WallpaperDisplayHelper,
    data_parser::WallpaperDataParser,cropper::WallpaperCropper};
use native_framework::{native_context_impl::NativeApplicationContext,native_intent::Utf16ComponentName};
use native_framework::native_display_manager_client::DisplayListener;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::{collections::BTreeMap,sync::{Arc,Mutex,atomic::AtomicBool}};

fn text(context:&NativeApplicationContext,id:u32)->Result<Vec<u16>,CallbackFailure> {
    context.context_resources().map_err(|error|error.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?
        .text(id).map_err(|error|error.into_callback_failure())
}
struct Listener(Arc<WallpaperManagerService>);
impl DisplayListener for Listener {
    fn on_display_added(&self,_:i32)->Result<(),CallbackFailure> { Ok(()) }
    fn on_display_changed(&self,_:i32)->Result<(),CallbackFailure> { Ok(()) }
    fn on_display_removed(&self,id:i32)->Result<(),CallbackFailure> { self.0.on_display_removed(id) }
}
impl WallpaperManagerService {
    /// Construct the original authority with this Context and ActivityThread,
    /// retaining the original assignment and DisplayListener registration order.
    pub fn new(context:NativeApplicationContext,
        activity_thread:Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>)
        ->Result<Arc<Self>,CallbackFailure> {
        // Original field initializers precede the constructor body. Its final
        // fields remain unassigned until the same original statement below.
        let service=Arc::new(Self {
            context:Arc::new(context),activity_thread,issuer:OnceCell::new(),
            monitor:native_monitor_client::Monitor::new(),
            fields:Mutex::new(ServiceFields {
                system:BTreeMap::new(),lock:BTreeMap::new(),fallback:None,last:None,last_lock:None,
                default_colors:None,colors:None,keyguard:None,current_user:-10000,shutting_down:false,
                waiting_unlock:false,home_waiting_unlock:false,lock_waiting_unlock:false,
                restorecon:BTreeMap::new(),
            }),
            image:OnceCell::new(),default_component:OnceCell::new(),wm_internal:OnceCell::new(),
            pm_internal:OnceCell::new(),ipackage:OnceCell::new(),appops:OnceCell::new(),
            display_manager:OnceCell::new(),display:OnceCell::new(),cropper:OnceCell::new(),
            activity_manager:OnceCell::new(),package_monitor:OnceCell::new(),parser:OnceCell::new(),
            lockscreen_live:AtomicBool::new(false),multi_crop:AtomicBool::new(false),
        });
        service.issuer.set(Arc::downgrade(&service)).unwrap_or_else(|retired| {
            drop(retired);panic!("same original service issuer");
        });
        let context=&service.context;
        let image=Utf16ComponentName::unflatten_utf16(&text(context,crate::wallpaper::resources::IMAGE_WALLPAPER_COMPONENT)?);
        service.image.set(image).unwrap_or_else(|retired| {
            drop(retired);panic!("first constructor assignment");
        });
        let default=native_framework::native_wallpaper_manager::default_wallpaper_component(
            |id|text(context,id),|package,flags| {
                // This closure is not evaluated for the original null default
                // component. Get the SAME Context PackageManager only here.
                let manager=context.package_manager()
                    .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let package=String::from_utf16(package).map_err(|_|CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::InvalidData,"unpaired package-name projection")))?;
                manager.package_info_flags(Some(&package),flags as i64).map(|value|value.is_some())
            })?;
        service.default_component.set(default).unwrap_or_else(|retired| {
            drop(retired);panic!("first constructor assignment");
        });
        service.wm_internal.set(crate::window_manager::window_manager_local_service::WindowManagerInternal::get())
            .unwrap_or_else(|retired| { drop(retired);panic!("first constructor assignment"); });
        service.pm_internal.set(native_framework::native_package_manager_internal_client::PackageManagerInternal::get())
            .unwrap_or_else(|retired| { drop(retired);panic!("first constructor assignment"); });
        service.ipackage.set(native_framework::native_activity_thread_package_manager::get_package_manager())
            .unwrap_or_else(|retired| { drop(retired);panic!("first constructor assignment"); });
        let appops=context.appops_manager().map_err(|error|match error {
            native_framework::native_context_impl::NativeAppOpsConstructionError::Framework(status)=>
                native_framework::native_binder_failure_sdk::status_to_callback_failure(status),
            other=>CallbackFailure::new(other),
        })?;
        service.appops.set(appops).unwrap_or_else(|retired| {
            drop(retired);panic!("first constructor assignment");
        });
        let display=context.display_manager().map_err(native_framework::native_display_manager_global::creation_failure)?;
        // The Global delegate retains this original inner listener/authority.
        // Failed later constructor work does not unregister it or weaken it.
        display.register_display_listener_with_optional_handler(Arc::new(Listener(service.clone())),None)
            .map_err(native_framework::native_display_manager_global::display_query_failure)?;
        service.display_manager.set(display.clone()).unwrap_or_else(|retired| {
            drop(retired);panic!("first constructor assignment");
        });
        let helper=Arc::new(WallpaperDisplayHelper::new(display,
            service.wm_internal.get().expect("assigned constructor field").clone()));
        service.display.set(helper.clone()).unwrap_or_else(|retired| {
            drop(retired);panic!("first constructor assignment");
        });
        let cropper=Arc::new(WallpaperCropper::new(helper.clone()));
        service.cropper.set(cropper.clone()).unwrap_or_else(|retired| {
            drop(retired);panic!("first constructor assignment");
        });
        let activity=context.activity_manager()
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        service.activity_manager.set(activity).unwrap_or_else(|retired| {
            drop(retired);panic!("first constructor assignment");
        });
        // MyPackageMonitor's constructor is the same original registration owner;
        // it creates filters now but does not register or start a thread yet.
        let monitor=Arc::new(native_framework::native_package_monitor::PackageMonitorRegistration::new(
            native_framework::native_process_uid::my_uid() as u32));
        service.package_monitor.set(monitor).unwrap_or_else(|retired| {
            drop(retired);panic!("first constructor assignment");
        });
        service.fields.lock().unwrap().colors=Some(BTreeMap::new());
        let parser=Arc::new(WallpaperDataParser::new(context,helper,cropper)?);
        service.parser.set(parser).unwrap_or_else(|retired| {
            drop(retired);panic!("first constructor assignment");
        });
        service.lockscreen_live.store(native_framework::native_system_properties::get_boolean(
            "persist.wm.debug.lockscreen_live_wallpaper",false).map_err(CallbackFailure::new)?,
            std::sync::atomic::Ordering::Relaxed);
        service.multi_crop.store(native_framework::native_system_properties::get_boolean(
            "persist.wm.debug.wallpaper_multi_crop",false).map_err(CallbackFailure::new)?,
            std::sync::atomic::Ordering::Relaxed);
        service.publish_internal()?;
        Ok(service)
    }
    fn on_display_removed(&self,id:i32)->Result<(),CallbackFailure> {
        let _monitor=self.monitor.enter();
        let last=self.fields.lock().unwrap().last.clone();
        if let Some(last)=last {
            let connection=last.lock().unwrap().connection.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let target=if connection.contains_display(id) { Some(last) } else {
                let fallback=self.fields.lock().unwrap().fallback.clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let connection=fallback.lock().unwrap().connection.clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if connection.contains_display(id) { Some(fallback) } else { None }
            };
            // Original early return also skips callback-map removal.
            let Some(target)=target else { return Ok(()); };
            let connection=target.lock().unwrap().connection.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !connection.disconnect_display(id)? { return Ok(()); }
            self.display.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.remove(id);
        }
        let removed={
            let mut fields=self.fields.lock().unwrap();
            let callbacks=fields.colors.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // Representation guard ends before Binder/list destruction. The
            // original service monitor remains held, including reentrant calls.
            let mut removed=Vec::new();
            for entries in callbacks.values_mut().rev() {
                if let Some(list)=entries.remove(&id) { removed.push(list); }
            }
            removed
        };
        drop(removed);Ok(())
    }
}

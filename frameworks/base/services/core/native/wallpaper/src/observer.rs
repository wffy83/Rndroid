// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WallpaperObserver constructor, same process FileObserver callback,
//! and selected legacy wallpaper update (live-lockscreen property defaults false).
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::wallpaper::{data::{self,WallpaperRecord,SYSTEM,LOCK},service::WallpaperManagerService,reply::Reply};
use binder::{BinderFeatures,Interface};
use native_framework::native_file_observer_runtime::{self as file_observer,FileObserver,
    FileObserverCallback,FileObserverDispatch};
use native_framework::native_remote_callback::{BnRemoteCallback,IRemoteCallback};
use native_handler_runtime::CallbackFailure;
use native_file_path_client::FilePath;
use once_cell::sync::OnceCell;
use std::sync::{Arc,Weak,atomic::{AtomicI32,Ordering}};

pub(super) struct WallpaperObserver {
    owner:Weak<WallpaperManagerService>,wallpaper:Weak<std::sync::Mutex<data::WallpaperData>>,
    user:i32,directory:FilePath,source:FilePath,lock_source:FilePath,watch:FileObserver,
    identity_hash:AtomicI32,
}
struct Callback { issuer:OnceCell<Weak<WallpaperObserver>> }
struct Accepted {
    observer:Arc<WallpaperObserver>,owner:Arc<WallpaperManagerService>,wallpaper:WallpaperRecord,
}
impl Callback {
    fn accepted(&self)->Option<Arc<Accepted>> {
        let observer=self.issuer.get()?.upgrade()?;
        let owner=observer.owner.upgrade()?;
        let wallpaper=observer.wallpaper.upgrade()?;
        Some(Arc::new(Accepted { observer,owner,wallpaper }))
    }
}
impl FileObserverCallback for Callback {
    fn retain_for_dispatch(&self)->Option<Arc<dyn FileObserverDispatch>> {
        self.accepted().map(|source|source as Arc<dyn FileObserverDispatch>)
    }
}
impl FileObserverDispatch for Accepted {
    fn on_event(&self,event:u32,path:Option<&[u16]>)->Result<(),CallbackFailure> {
        self.observer.event(&self.owner,&self.wallpaper,event,path)
    }
    fn object_to_string_utf16(&self)->Result<Vec<u16>,CallbackFailure> {
        // Original inherited Object.toString: identity of this full observer
        // allocation, not an inotify descriptor, callback facade or wallpaper id.
        Ok(format!("com.android.server.wallpaper.WallpaperManagerService$WallpaperObserver@{:x}",
            native_core_oj::native_java_lang_object::identity_hash_code(&self.observer.identity_hash) as u32).to_utf16_vec())
    }
}
struct Completion { owner:Weak<WallpaperManagerService>,wallpaper:Weak<std::sync::Mutex<data::WallpaperData>> }
impl Interface for Completion {}
impl IRemoteCallback for Completion {
    fn send_result(&self,_:Option<native_framework::native_bundle_object::BundleReference>)->binder::Result<()> {
        let result=(|| {
            // This completion is an inward Connection field. Its actual call
            // occurs while the bound registration/dispatch holds the same graph.
            let owner=self.owner.upgrade().ok_or_else(retired)?;
            let wallpaper=self.wallpaper.upgrade().ok_or_else(retired)?;
            native_framework::native_log_output::debug_nullable(native_framework::native_log_output::SYSTEM,
                Some(&"WallpaperManagerService".to_utf16_vec()),
                Some(&"publish system wallpaper changed!".to_utf16_vec()))?;
            owner.notify_wallpaper_changed(&wallpaper)
        })();
        result.map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
}
fn retired()->CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
    "WallpaperObserver original publication is retired")) }
impl WallpaperObserver {
    pub fn new(owner:&Arc<WallpaperManagerService>,wallpaper:&WallpaperRecord)->Result<Arc<Self>,CallbackFailure> {
        let user=wallpaper.lock().unwrap().user_id;
        // super(FileObserver) runs before the subclass File fields and before
        // field assignment to WallpaperData. It initializes only the original
        // shared observer thread; startWatching is a separate later statement.
        let path=data::directory(user)?.absolute_file().map_err(data::path_failure)?;
        let callback=Arc::new(Callback { issuer:OnceCell::new() });
        let watch=FileObserver::new_path_with_mask(Some(path.as_utf16()),file_observer::CLOSE_WRITE|file_observer::MOVED_TO
            |file_observer::DELETE|file_observer::DELETE_SELF,callback.clone())?;
        let directory=data::directory(user)?;
        let source=data::child(&directory,data::SOURCE)?;
        let lock_source=data::child(&directory,data::LOCK_SOURCE)?;
        let observer=Arc::new(Self { owner:Arc::downgrade(owner),wallpaper:Arc::downgrade(wallpaper),
            user,directory,source,lock_source,watch,identity_hash:AtomicI32::new(0) });
        callback.issuer.set(Arc::downgrade(&observer)).unwrap_or_else(|retired| {
            drop(retired);panic!("same FileObserver constructor issuer");
        });
        Ok(observer)
    }
    pub fn start_watching(&self)->Result<(),CallbackFailure> { self.watch.start_watching() }
    pub fn stop_watching(&self) { self.watch.stop_watching(); }
    fn event(&self,owner:&Arc<WallpaperManagerService>,fallback:&WallpaperRecord,event:u32,path:Option<&[u16]>)
        ->Result<(),CallbackFailure> {
        let Some(path)=path else { return Ok(()); };
        if owner.lockscreen_live.load(Ordering::Relaxed) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "WallpaperObserver live-lockscreen migration is not implemented")));
        }
        let moved=event==file_observer::MOVED_TO;
        let written=event==file_observer::CLOSE_WRITE||moved;
        let changed=self.directory.child(Some(path)).map_err(data::path_failure)?;
        let sys=changed.as_utf16()==self.source.as_utf16();
        let lock=changed.as_utf16()==self.lock_source.as_utf16();
        let wallpaper={
            let _monitor=owner.monitor.enter();let fields=owner.fields.lock().unwrap();
            (if lock { fields.lock.get(&self.user).cloned().flatten() } else { None })
                .or_else(||fields.system.get(&self.user).cloned().flatten()).unwrap_or_else(||fallback.clone())
        };
        if moved&&lock {
            let _=native_framework::native_selinux::restorecon_file(Some(&changed))?;
            owner.notify_lock_changed()?;owner.notify_colors(&wallpaper,LOCK)?;return Ok(());
        }
        let mut colors=0;
        {
            let _monitor=owner.monitor.enter();
            if sys||lock {
                owner.notify_callbacks(&wallpaper)?;
                let needs={ let data=wallpaper.lock().unwrap();
                    data.component.is_none()||event!=file_observer::CLOSE_WRITE||data.image_pending };
                if needs&&written {
                    let _=native_framework::native_selinux::restorecon_file(Some(&changed))?;
                    if moved { owner.load_settings(self.user,true,SYSTEM|LOCK)?; }
                    crate::wallpaper::data_parser::WallpaperCropper::generate_crop(
                        owner.cropper.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.as_ref(),&wallpaper)?;
                    wallpaper.lock().unwrap().image_pending=false;
                    if sys {
                        let callback=BnRemoteCallback::new_binder(Completion { owner:Arc::downgrade(owner),
                            wallpaper:Arc::downgrade(&wallpaper) },BinderFeatures::default());
                        let image=owner.image.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
                        let _=owner.bind_component(image,true,false,&wallpaper,Some(Reply::Original(callback.as_binder())))?;
                        colors|=SYSTEM;
                    }
                    if lock||(wallpaper.lock().unwrap().which&LOCK)!=0 {
                        if !lock { let old=owner.fields.lock().unwrap().lock.remove(&self.user);drop(old); }
                        owner.notify_lock_changed()?;colors|=LOCK;
                    }
                    owner.save_settings(self.user)?;
                    if lock&&!sys { owner.notify_wallpaper_changed(&wallpaper)?; }
                }
            }
        }
        if colors!=0 { owner.notify_colors(&wallpaper,colors)?; }
        Ok(())
    }
}

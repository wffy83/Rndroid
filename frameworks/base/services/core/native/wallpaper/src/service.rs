// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WallpaperManagerService authority and selected color transactions.
//! Binder/Lifecycle constructor wiring is supplied by this same service owner,
//! not by Framework Globals or WMS's unrelated wallpaper placement controller.


#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::wallpaper::{data::{self,WallpaperRecord,SYSTEM,LOCK},data_parser::WallpaperDataParser,
    display_helper::WallpaperDisplayHelper,color_extraction};
use binder::SpIBinder;
use native_framework::{native_context_impl::NativeApplicationContext,native_intent::Utf16ComponentName,
    native_parcel_file_descriptor::{ParcelFileDescriptor, MODE_READ_ONLY},
    native_remote_callback_list::{RemoteCallbackList,BroadcastFailure}};
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_framework::{native_bitmap,native_wallpaper_colors::{WallpaperColors,
    HINT_FROM_BITMAP,HINT_SUPPORTS_DARK_TEXT,HINT_SUPPORTS_DARK_THEME}};
use once_cell::sync::OnceCell;
use std::{collections::BTreeMap,sync::{Arc,Mutex}};

pub(super) struct ServiceFields {
    // SparseArray may contain a key with null WallpaperData after a successful
    // load. Keep it distinct from a removed key; callers still use get()==null.
    pub system:BTreeMap<i32,Option<WallpaperRecord>>,
    pub lock:BTreeMap<i32,Option<WallpaperRecord>>,
    pub fallback:Option<WallpaperRecord>,
    pub last:Option<WallpaperRecord>,
    pub last_lock:Option<WallpaperRecord>,
    pub default_colors:Option<Arc<WallpaperColors>>,
    // The final Java field is assigned only after MyPackageMonitor construction.
    // Retain null during earlier constructor listener reentry, not an eager map.
    pub colors:Option<BTreeMap<i32,BTreeMap<i32,Arc<RemoteCallbackList>>>>,
    pub keyguard:Option<SpIBinder>,
    pub current_user:i32,
    pub shutting_down:bool,
    pub waiting_unlock:bool,
    pub home_waiting_unlock:bool,
    pub lock_waiting_unlock:bool,
    pub restorecon:BTreeMap<i32,bool>,
}
/// Original system_server WallpaperManagerService authority and its same state.
pub struct WallpaperManagerService {
    pub(super) context:Arc<NativeApplicationContext>,
    pub(super) activity_thread:Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
    pub(super) issuer:OnceCell<std::sync::Weak<Self>>,
    pub(super) monitor:Monitor,
    pub(super) fields:Mutex<ServiceFields>,
    // Partial constructor assignments preserve the original register-listener
    // reentry position; no Mutex spans a foreign callback or helper construction.
    pub(super) image:OnceCell<Option<Utf16ComponentName>>,
    pub(super) display:OnceCell<Arc<WallpaperDisplayHelper>>,
    pub(super) parser:OnceCell<Arc<WallpaperDataParser>>,
    pub(super) default_component:OnceCell<Option<Utf16ComponentName>>,
    pub(super) wm_internal:OnceCell<Option<Arc<crate::window_manager::window_manager_local_service::WindowManagerInternal>>>,
    pub(super) pm_internal:OnceCell<Option<native_framework::native_package_manager_internal_client::PackageManagerInternal>>,
    pub(super) ipackage:OnceCell<Option<SpIBinder>>,
    pub(super) appops:OnceCell<Option<native_framework::native_context_impl::NativeContextAppOpsManager>>,
    pub(super) display_manager:OnceCell<native_framework::native_context_impl::NativeContextDisplayManager>,
    pub(super) activity_manager:OnceCell<native_framework::native_context_impl::NativeContextActivityManager>,
    pub(super) package_monitor:OnceCell<Arc<native_framework::native_package_monitor::PackageMonitorRegistration>>,
    pub(super) cropper:OnceCell<Arc<crate::wallpaper::cropper::WallpaperCropper>>,
    pub(super) lockscreen_live:std::sync::atomic::AtomicBool,
    pub(super) multi_crop:std::sync::atomic::AtomicBool,
}
fn boundary(message:&'static str)->CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,message))
}
pub(super) fn broadcast_failure(error:BroadcastFailure)->CallbackFailure {
    match error {
        BroadcastFailure::AlreadyBroadcasting=>native_throwable_sdk::illegal_state_message(Some(
            &"beginBroadcast() called while already in a broadcast".to_utf16_vec())),
        BroadcastFailure::NotBroadcasting=>native_throwable_sdk::illegal_state_message(Some(
            &"finishBroadcast() called outside of a broadcast".to_utf16_vec())),
        BroadcastFailure::LockPoisoned=>CallbackFailure::new(error),
    }
}
pub(super) fn incoming_user(user:i32,all:bool,method:&str)->Result<i32,CallbackFailure> {
    native_framework::native_activity_manager_framework_client::handle_incoming_user(
        native_framework::native_binder_process::calling_pid(),
        native_framework::native_binder_process::calling_uid() as i32,user,all,true,Some(method),None)
        .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)
}
pub(super) fn callback_warning(message:&str,original:&CallbackFailure)->Result<(),CallbackFailure> {
    let readout=native_throwable_sdk::borrowed_readout(original).ok_or_else(||original.clone())?;
    unsafe { native_framework::native_log_output::write_exception_utf16(3,5,
        &"WallpaperManagerService".to_utf16_vec(),
        &message.to_utf16_vec(),readout) }
        .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
    Ok(())
}
pub(super) fn callback_debug(message:&str,original:&CallbackFailure)->Result<(),CallbackFailure> {
    let readout=native_throwable_sdk::borrowed_readout(original).ok_or_else(||original.clone())?;
    unsafe { native_framework::native_log_output::write_exception_utf16(3,3,
        &"WallpaperManagerService".to_utf16_vec(),
        &message.to_utf16_vec(),readout) }
        .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
    Ok(())
}
impl WallpaperManagerService {
    pub(super) fn wallpaper_id(&self, which: i32, user: i32) -> Result<i32, CallbackFailure> {
        let user = incoming_user(user, false, "getWallpaperIdForUser")?;
        if which != SYSTEM && which != LOCK {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Must specify exactly one kind of wallpaper".to_utf16_vec())));
        }
        let _monitor = self.monitor.enter();
        let data = {
            let fields = self.fields.lock().unwrap();
            let wallpapers = if which == LOCK { &fields.lock } else { &fields.system };
            wallpapers.get(&user).cloned().flatten()
        };
        Ok(data.map_or(-1, |wallpaper| wallpaper.lock().unwrap().id))
    }

    /// Original getWidthHint/getHeightHint: validate the display before the
    /// calling-user map read; a true absent/null wallpaper returns zero.
    pub fn width_hint(&self,display:i32)->Result<i32,CallbackFailure>{self.dimension_hint(display,true)}
    /// Original same-state height read, not the primary display's dimensions.
    pub fn height_hint(&self,display:i32)->Result<i32,CallbackFailure>{self.dimension_hint(display,false)}
    fn dimension_hint(&self,id:i32,width:bool)->Result<i32,CallbackFailure>{
        let _monitor=self.monitor.enter();
        let display=self.display.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !display.is_valid_display(id)?{return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Cannot find display with id={id}").to_utf16_vec())));}
        let user=(native_framework::native_binder_process::calling_uid()/100_000)as i32;
        let wallpaper=self.fields.lock().unwrap().system.get(&user).cloned().flatten();
        if wallpaper.is_none(){return Ok(0);}
        let data=display.get_or_create(id)?;
        let value={let data=data.lock().unwrap();if width{data.width}else{data.height}};Ok(value)
    }
    /// Original setDimensionHints under the same service authority/mLock.
    /// Permission, AppOps support, same cached GL limit, persistence and engine
    /// notifications retain their original order and caller Binder identity.
    pub fn set_dimension_hints(&self,width:i32,height:i32,package:Option<&str>,id:i32)
        ->Result<(),CallbackFailure>{
        const PERMISSION:&str="android.permission.SET_WALLPAPER_HINTS";
        if self.context.check_calling_or_self_permission(PERMISSION)
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?!=0{
            return Err(native_throwable_sdk::security_message(Some(&format!(
                "Access denied to process: {}, must have permission {}",
                native_framework::native_binder_process::calling_pid(),PERMISSION).to_utf16_vec())));
        }
        if !self.is_wallpaper_supported(package)?{return Ok(());}
        let width=width.min(crate::wallpaper::gl_helper::max_texture_size()?);
        let height=height.min(crate::wallpaper::gl_helper::max_texture_size()?);
        let _monitor=self.monitor.enter();
        let user=(native_framework::native_binder_process::calling_uid()/100_000)as i32;
        let wallpaper=self.source()?.wallpaper_safe(user,SYSTEM)?;
        if width<=0||height<=0{return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"width and height must be > 0".to_utf16_vec())));}
        let display=self.display.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !display.is_valid_display(id)?{return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Cannot find display with id={id}").to_utf16_vec())));}
        let dimensions=display.get_or_create(id)?;
        let changed={let mut data=dimensions.lock().unwrap();
            if width==data.width&&height==data.height{false}else{data.width=width;data.height=height;true}};
        if changed{
            if id==0{self.save_settings(user)?;}
            if self.fields.lock().unwrap().current_user!=user{return Ok(());}
            let connection=wallpaper.lock().unwrap().connection.clone();
            if let Some(connection)=connection{
                let connector=connection.get_or_create(self,id)?;
                let engine=connector.as_ref().and_then(|connector|connector.engine.lock().unwrap().clone());
                if let Some(engine)=engine{
                    match engine.set_desired_size(width,height){
                        Ok(())=>{},Err(error) if error.remote_exception=>callback_warning("Failed to set desired size",&error.original)?,
                        Err(error)=>return Err(error.original),
                    }
                    self.notify_callbacks(&wallpaper)?;
                }else if connection.fields.lock().unwrap().service.is_some(){
                    if let Some(connector)=connector{*connector.dimensions_changed.lock().unwrap()=true;}
                }
            }
        }Ok(())
    }
    /// Original package-membership, DO/PO exemption and same UserManagerInternal
    /// restriction query. Only the last query clears identity, restoring it on
    /// every return; the calling user was captured before clearance.
    pub fn is_set_wallpaper_allowed(&self, package: Option<&str>)
        -> Result<bool, CallbackFailure> {
        let manager = self.context.package_manager()
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let packages = manager.packages_for_uid(
            native_framework::native_binder_process::calling_uid() as i32)
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Arrays.asList(null) throws above; null callingPackage is not a member
        // of the PackageManager's actual, nonnull package-name records.
        if !package.map_or(false, |package| packages.iter().any(|entry| entry == package)) {
            return Ok(false);
        }
        if let Some(policy) = crate::native_device_policy_internal_client::DevicePolicyManagerInternal::get_service() {
            if policy.is_device_or_profile_owner_in_calling_user(package)? { return Ok(true); }
        }
        let calling_user = (native_framework::native_binder_process::calling_uid() / 100_000) as i32;
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        let users = native_user_manager_internal_client::UserManagerInternal::get()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(!users.has_user_restriction("no_set_wallpaper", calling_user))
    }

    /// Original public clearWallpaper entry, not the private already-cleared
    /// identity helper. Permission and both policy predicates precede incoming
    /// user resolution; notifications occur after the original mLock scope.
    pub fn clear_wallpaper_request(&self, package: Option<&str>, which: i32, user: i32)
        -> Result<(), CallbackFailure> {
        self.check_wallpaper_permission("android.permission.SET_WALLPAPER")?;
        if !self.is_wallpaper_supported(package)? || !self.is_set_wallpaper_allowed(package)? {
            return Ok(());
        }
        let user = incoming_user(user, false, "clearWallpaper")?;
        let wallpaper = {
            let _monitor = self.monitor.enter();
            self.clear_wallpaper(false, which, user, None)?;
            let fields = self.fields.lock().unwrap();
            let data = if which == LOCK { fields.lock.get(&user).cloned().flatten() } else { None };
            if which == SYSTEM || data.is_none() { fields.system.get(&user).cloned().flatten() }
            else { data }
        };
        if let Some(wallpaper) = wallpaper {
            self.notify_colors(&wallpaper, which)?;
            // The original fallback field is read only after the first color
            // notification and is not folded into a precomputed snapshot.
            let fallback = self.fields.lock().unwrap().fallback.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.notify_colors(&fallback, SYSTEM)?;
        }
        Ok(())
    }

    /// Original package/UID precondition and captured AppOpsManager query. It
    /// does not substitute the system UID for this Binder call's identity.
    pub fn is_wallpaper_supported(&self, package: Option<&str>)
        -> Result<bool, CallbackFailure> {
        let uid = native_framework::native_binder_process::calling_uid() as i32;
        let manager = self.context.package_manager()
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package_uid = manager.package_uid_for_user(package, uid / 100_000)
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        if package_uid != Some(uid) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&
                format!("Invalid package or package does not belong to uid:{uid}")
                    .to_utf16_vec())));
        }
        let appops = self.appops.get().and_then(Option::as_ref)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package = package.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        appops.unsafe_check_op_no_throw(48, uid, package)
            .map(|mode| mode == 0)
            .map_err(|error| native_framework::native_binder_failure_sdk::status_to_callback_failure(
                error.into_status()))
    }

    /// Original current-user image-component comparison under the same mLock.
    /// This is not a query of the caller's requested user's wallpaper map.
    pub fn is_static_wallpaper(&self, which: i32) -> Result<bool, CallbackFailure> {
        let _monitor = self.monitor.enter();
        let wallpaper = {
            let fields = self.fields.lock().unwrap();
            if which == LOCK { fields.lock.get(&fields.current_user).cloned().flatten() }
            else { fields.system.get(&fields.current_user).cloned().flatten() }
        };
        let Some(wallpaper) = wallpaper else { return Ok(false); };
        let image = self.image.get().and_then(Option::as_ref)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let same = wallpaper.lock().unwrap().component.as_ref() == Some(image);
        Ok(same)
    }

    /// Actual image-file query. OUT dimensions and callback registration happen
    /// before exists(), including when the established image file is absent.
    #[allow(clippy::too_many_arguments)] // Same original wire inputs plus its OUT Bundle.
    pub fn get_wallpaper_with_feature(&self, _package: Option<&str>, _feature: Option<&str>,
        callback: Option<&SpIBinder>, which: i32,
        out: Option<&native_framework::native_bundle_object::BundleReference>,
        user: i32, cropped: bool)
        -> Result<Option<Arc<ParcelFileDescriptor>>, CallbackFailure> {
        if self.context.check_calling_or_self_permission("android.permission.READ_WALLPAPER_INTERNAL")
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)? != 0 {
            // The selected privileged SystemUI caller does not enter this
            // original branch. Keep the missing StorageManager permission/
            // noted-op body explicit, never manufacture a privileged result.
            return Err(boundary("StorageManager.checkPermissionReadImages body is not paired"));
        }
        let user = incoming_user(user, false, "getWallpaper")?;
        if which != SYSTEM && which != LOCK {
            return Err(native_throwable_sdk::illegal_argument_message(Some(&
                "Must specify exactly one kind of wallpaper to read".to_utf16_vec())));
        }
        let _monitor = self.monitor.enter();
        let wallpaper = {
            let fields = self.fields.lock().unwrap();
            if which == LOCK { fields.lock.get(&user).cloned().flatten() }
            else { fields.system.get(&user).cloned().flatten() }
        };
        let Some(wallpaper) = wallpaper else { return Ok(None); };
        let dimensions = self.display.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .get_or_create(0)?;
        if let Some(out) = out {
            let width = dimensions.lock().unwrap().width;
            out.put_int(Some("width"), width)?;
            let height = dimensions.lock().unwrap().height;
            out.put_int(Some("height"), height)?;
        }
        if let Some(callback) = callback {
            let callbacks = wallpaper.lock().unwrap().callbacks.clone();
            let _ = callbacks.register(callback.clone())
                .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        }
        let file = {
            let wallpaper = wallpaper.lock().unwrap();
            if cropped { wallpaper.crop.clone() } else { wallpaper.source.clone() }
        };
        if !file.exists().map_err(data::query_failure)? { return Ok(None); }
        // Pass the File held by WallpaperData to PFD, keeping its Core owner.
        let file = unsafe { native_core_oj::native_file_sdk_owner::original_file(file.as_reference()) }?;
        match ParcelFileDescriptor::open(Some(&file), MODE_READ_ONLY) {
            Ok(descriptor) => Ok(Some(descriptor)),
            Err(error) if is_file_not_found(&error) => {
                // The file may disappear between exists() and open().
                callback_warning("Error getting wallpaper", &error)?;
                Ok(None)
            },
            Err(error) => Err(error),
        }
    }

    /// Original selected getWallpaperInfoWithFlags query. Every connection
    /// issued by this component is new_image(null WallpaperInfo,...), so its
    /// mInfo is genuinely null. Still perform the real user query, mLock and
    /// map/connection reads; do not replace a Manager IPC with a constant.
    /// Arbitrary live WallpaperInfo construction remains outside this Image
    /// authority prefix and cannot enter bind_component's accepted branch.
    pub fn wallpaper_info_is_null(&self, which: i32, user: i32)
        -> Result<bool, CallbackFailure> {
        let user = incoming_user(user, false, "getWallpaperInfo")?;
        let _monitor = self.monitor.enter();
        let wallpaper = {
            let fields = self.fields.lock().unwrap();
            if which == LOCK { fields.lock.get(&user).cloned().flatten() }
            else { fields.system.get(&user).cloned().flatten() }
        };
        let Some(wallpaper) = wallpaper else { return Ok(true); };
        let connection = wallpaper.lock().unwrap().connection.clone();
        let Some(_connection) = connection else { return Ok(true); };
        // WallpaperConnection::new_image is the sole allocating constructor;
        // its original WallpaperInfo argument is null, not missing lookup state.
        // Original permission/package-visibility queries occur ONLY after a
        // nonnull mInfo, and therefore do not run on this genuine null branch.
        Ok(true)
    }

    /// Original getter of the constructor's process/service configuration.
    pub fn is_lockscreen_live_wallpaper_enabled(&self) -> bool {
        self.lockscreen_live.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub(super) fn source(&self)->Result<Arc<Self>,CallbackFailure> {
        self.issuer.get().and_then(std::sync::Weak::upgrade)
            .ok_or_else(||boundary("WallpaperManagerService original publication is retired"))
    }
    fn find_at_display(&self,user:i32,display:i32)->Option<WallpaperRecord> {
        let fields=self.fields.lock().unwrap();
        if let Some(fallback)=&fields.fallback {
            let connection=fallback.lock().unwrap().connection.clone();
            if connection.as_ref().map_or(false,|connection|connection.contains_display(display)) {
                return Some(fallback.clone());
            }
        }
        fields.system.get(&user).cloned().flatten()
    }
    /// Original FLAG validation precedes handleIncomingUser; only selection and
    /// extraction-needed query hold mLock, never the expensive decoder.
    pub fn get_colors(&self,which:i32,user:i32,display:i32)
        ->Result<Option<Arc<WallpaperColors>>,CallbackFailure> {
        if which!=LOCK&&which!=SYSTEM {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"which should be either FLAG_LOCK or FLAG_SYSTEM".to_utf16_vec())));
        }
        let user=incoming_user(user,false,"getWallpaperColors")?;
        let (wallpaper,extract)= {
            let _monitor=self.monitor.enter();
            let wallpaper=if which==LOCK { self.fields.lock().unwrap().lock.get(&user).cloned().flatten() } else { None };
            let wallpaper=wallpaper.or_else(||self.find_at_display(user,display));
            let Some(wallpaper)=wallpaper else { return Ok(None); };
            let extract={ let fields=wallpaper.lock().unwrap();
                fields.colors.is_none()||fields.color_extracted_from_dim };
            (wallpaper,extract)
        };
        if extract { self.extract_colors(&wallpaper)?; }
        self.adjusted_colors(&wallpaper)
    }
    /// Same nested SparseArrays and callback list. The list commits before
    /// cb.asBinder/linkToDeath; a null cb throws only at that original operation.
    pub fn register_colors(&self,callback:Option<&SpIBinder>,user:i32,display:i32)
        ->Result<(),CallbackFailure> {
        let user=incoming_user(user,true,"registerWallpaperColorsCallback")?;
        let _monitor=self.monitor.enter();
        let list={ let mut fields=self.fields.lock().unwrap();
            fields.colors.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .entry(user).or_default().entry(display).or_insert_with(RemoteCallbackList::new).clone() };
        let callback=callback.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let _=list.register(callback.clone())
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(())
    }
    /// Remove the same callback Binder from the original user/display list.
    pub fn unregister_colors(&self,callback:Option<&SpIBinder>,user:i32,display:i32)
        ->Result<(),CallbackFailure> {
        let user=incoming_user(user,true,"unregisterWallpaperColorsCallback")?;
        let _monitor=self.monitor.enter();
        let list=self.callback_list(user,display)?;
        if let Some(list)=list {
            let callback=callback.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let _=list.unregister(callback)
                .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?;
        }
        Ok(())
    }
    fn callback_list(&self,user:i32,display:i32)->Result<Option<Arc<RemoteCallbackList>>,CallbackFailure> {
        Ok(self.fields.lock().unwrap().colors.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .get(&user).and_then(|displays|displays.get(&display)).cloned())
    }
    fn adjusted_colors(&self,wallpaper:&WallpaperRecord)->Result<Option<Arc<WallpaperColors>>,CallbackFailure> {
        let _monitor=self.monitor.enter();
        let (colors,dim)={ let fields=wallpaper.lock().unwrap();(fields.colors.clone(),fields.dim_amount) };
        let Some(colors)=colors else { return Ok(None); };
        if colors.hints()&HINT_FROM_BITMAP==0&&dim!=0.0 {
            let main=colors.main_colors();
            let hints=colors.hints()&!HINT_SUPPORTS_DARK_TEXT&!HINT_SUPPORTS_DARK_THEME;
            return WallpaperColors::from_primary(main.first().copied(),main.get(1).copied(),
                main.get(2).copied(),hints).map(Some);
        }
        Ok(Some(colors))
    }
    fn default_image_colors(&self,wallpaper:&WallpaperRecord)
        ->Result<Option<Arc<WallpaperColors>>,CallbackFailure> {
        let dim= {
            let _monitor=self.monitor.enter();
            if let Some(colors)=&self.fields.lock().unwrap().default_colors { return Ok(Some(colors.clone())); }
            wallpaper.lock().unwrap().dim_amount
        };
        let colors=color_extraction::extract_default_image(&self.context,dim)?;
        if let Some(colors)=&colors {
            let _monitor=self.monitor.enter();
            self.fields.lock().unwrap().default_colors=Some(colors.clone());
        }
        Ok(colors)
    }
    fn extract_colors(&self,wallpaper:&WallpaperRecord)->Result<(),CallbackFailure> {
        {
            let _monitor=self.monitor.enter();
            wallpaper.lock().unwrap().color_extracted_from_dim=false;
        }
        let fallback={ self.fields.lock().unwrap().fallback.clone() };
        if fallback.as_ref().map_or(false,|fallback|Arc::ptr_eq(fallback,wallpaper)) {
            {
                let _monitor=self.monitor.enter();
                if fallback.as_ref().unwrap().lock().unwrap().colors.is_some() { return Ok(()); }
            }
            let colors=self.default_image_colors(wallpaper)?;
            let _monitor=self.monitor.enter();
            fallback.as_ref().unwrap().lock().unwrap().colors=colors;
            return Ok(());
        }
        let (crop,default,id,dim)= {
            let _monitor=self.monitor.enter();
            let image=self.image.get().ok_or_else(||boundary("Wallpaper constructor image field is unpaired"))?
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let (component,crop,id,dim)={ let data=wallpaper.lock().unwrap();
                (data.component.clone(),data.crop.clone(),data.id,data.dim_amount) };
            let image=component.as_ref().map_or(true,|component|component==image);
            let crop_path=if image&&crop.exists().map_err(data::query_failure)? {
                Some(crop.absolute_file().map_err(data::path_failure)?)
            } else { None };
            let default=if crop_path.is_none()&&image {
                // Keep separate exists queries and their original short circuit.
                let (crop,source)={ let data=wallpaper.lock().unwrap();(data.crop.clone(),data.source.clone()) };
                !crop.exists().map_err(data::query_failure)?&&!source.exists().map_err(data::query_failure)?
            } else { false };
            (crop_path,default,id,dim)
        };
        let colors=if let Some(crop)=crop {
            match native_bitmap::Bitmap::decode_file(crop.as_utf16(),None)? {
                Some(bitmap)=> {
                    let colors=WallpaperColors::from_bitmap(&bitmap,dim)?;
                    bitmap.recycle();Some(colors)
                },None=>None,
            }
        } else if default { self.default_image_colors(wallpaper)? } else { None };
        let Some(colors)=colors else {
            color_extraction::log(5,"Cannot extract colors because wallpaper could not be read.")?;
            return Ok(());
        };
        let _monitor=self.monitor.enter();
        let current_id=wallpaper.lock().unwrap().id;
        if current_id==id {
            let user={ let mut data=wallpaper.lock().unwrap();data.colors=Some(colors);data.user_id };
            self.save_settings(user)?;
        } else { color_extraction::log(5,"Not setting primary colors since wallpaper changed")?; }
        Ok(())
    }
    pub(super) fn save_settings(&self,user:i32)->Result<(),CallbackFailure> {
        let trace=crate::native_timings_trace_and_slog::TimingsTraceAndSlog::with_tag("WallpaperManagerService")?;
        trace.trace_begin(&format!("WPMS.saveSettingsLocked-{user}"))?;
        // Caller holds original mLock; capture same record refs, then permit
        // writer reentry without retaining the representation Mutex.
        let (system,lock)={ let fields=self.fields.lock().unwrap();
            (fields.system.get(&user).cloned().flatten(),fields.lock.get(&user).cloned().flatten()) };
        self.parser.get().ok_or_else(||boundary("Wallpaper constructor parser field is unpaired"))?
            .save(user,system.as_ref(),lock.as_ref())?;
        // Original writer errors that escape do not reach traceEnd.
        trace.trace_end()
    }
    pub(super) fn notify_colors_on_display(&self,wallpaper:&WallpaperRecord,which:i32,display:i32)
        ->Result<(),CallbackFailure> {
        let (user,extract)= {
            let _monitor=self.monitor.enter();
            let user=wallpaper.lock().unwrap().user_id;
            let current=self.callback_list(user,display)?;
            let all=self.callback_list(-1,display)?;
            let empty=|list:&Option<Arc<RemoteCallbackList>>|list.as_ref()
                .map_or(true,|list|list.registered_callback_count()==0);
            if empty(&current)&&empty(&all) { return Ok(()); }
            let data=wallpaper.lock().unwrap();
            (user,data.colors.is_none()||data.color_extracted_from_dim)
        };
        if extract { self.extract_colors(wallpaper)?; }
        let colors=self.adjusted_colors(wallpaper)?;
        self.notify_color_listeners(colors.as_ref(),which,user,display)
    }
    pub(super) fn notify_colors(&self,wallpaper:&WallpaperRecord,which:i32)->Result<(),CallbackFailure> {
        let connection=wallpaper.lock().unwrap().connection.clone();
        if let Some(connection)=connection {
            connection.for_each_display(|connector|self.notify_colors_on_display(wallpaper,which,connector.display_id))
        } else { self.notify_colors_on_display(wallpaper,which,0) }
    }
    fn notify_color_listeners(&self,colors:Option<&Arc<WallpaperColors>>,which:i32,user:i32,display:i32)
        ->Result<(),CallbackFailure> {
        let (callbacks,keyguard)= {
            let _monitor=self.monitor.enter();
            let mut callbacks=Vec::new();
            let keyguard=self.fields.lock().unwrap().keyguard.clone();
            // Begin/copy/finish CURRENT first, then USER_ALL. Do not finish in
            // Drop on an allocation/unchecked escape; original has no finally.
            for list in [self.callback_list(user,display)?,self.callback_list(-1,display)?].into_iter().flatten() {
                let snapshot=list.begin_broadcast_explicit_typed().map_err(broadcast_failure)?;
                for callback in snapshot.callbacks() {
                    callbacks.try_reserve(1).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
                    callbacks.push(callback.clone());
                }
                snapshot.finish_typed().map_err(broadcast_failure)?;
            }
            (callbacks,keyguard)
        };
        for callback in callbacks {
            self.notify_one(&callback,colors,which,user,"onWallpaperColorsChanged() threw an exception")?;
        }
        if display==0 {
            if let Some(keyguard)=keyguard {
                self.notify_one(&keyguard,colors,which,user,"keyguardListener.onWallpaperColorsChanged threw an exception")?;
            }
        }
        Ok(())
    }
    fn notify_one(&self,callback:&SpIBinder,colors:Option<&Arc<WallpaperColors>>,which:i32,user:i32,message:&str)
        ->Result<(),CallbackFailure> {
        match native_framework::native_wallpaper_manager::send_colors_callback(callback,colors,which,user) {
            Ok(())=>Ok(()),
            Err(error) if error.remote_exception=>callback_warning(message,&error.failure),
            Err(error)=>Err(error.failure),
        }
    }
    pub(super) fn notify_callbacks(&self,wallpaper:&WallpaperRecord)->Result<(),CallbackFailure> {
        let callbacks=wallpaper.lock().unwrap().callbacks.clone();
        // Original begin/loop/finish is not a try/finally. An unchecked failure
        // retains the unfinished broadcast; RemoteException alone is logged.
        let snapshot=callbacks.begin_broadcast_explicit_typed().map_err(broadcast_failure)?;
        for callback in snapshot.callbacks() {
            match native_framework::native_wallpaper_manager::send_changed_callback(callback) {
                Ok(())=>{},
                Err(error) if error.remote_exception=>callback_warning(
                    "Failed to notify callbacks about wallpaper changes",&error.failure)?,
                Err(error)=>return Err(error.failure),
            }
        }
        snapshot.finish_typed().map_err(broadcast_failure)?;
        let intent=native_framework::native_intent::Intent {
            action:Some("android.intent.action.WALLPAPER_CHANGED".into()),
            extra_from_foreground_app:Some(wallpaper.lock().unwrap().from_foreground),
            ..native_framework::native_intent::Intent::default()
        };
        let user=self.fields.lock().unwrap().current_user;
        self.context.send_broadcast_as_user(intent,user,None)
    }
}

pub(super) fn is_file_not_found(error: &CallbackFailure) -> bool {
    native_throwable_sdk::borrowed_readout(error)
        .and_then(|view| unsafe { view.root() })
        .is_some_and(|value| unsafe {
            (&*value.description).class_name() == Some("java.io.FileNotFoundException")
        })
}

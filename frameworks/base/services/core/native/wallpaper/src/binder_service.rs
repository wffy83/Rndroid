// Copyright (C) 2016 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original IWallpaperManager's selected synchronous color transactions. State
//! stays on WallpaperManagerService; this Stub carries the same authority Arc.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::wallpaper::service::WallpaperManagerService;
use binder::{declare_binder_interface,BinderFeatures,Interface,SpIBinder,StatusCode};
use binder::binder_impl::{Binder,BorrowedParcel,TransactionCode,FIRST_CALL_TRANSACTION};
use native_framework::native_framework_binder_dispatch_client::{Endpoint,Transaction};
use native_framework::native_binder_failure_sdk as failure;
use native_framework::native_binder_death::proxy;
use native_framework::native_bundle_object::BundleReference;
use native_framework::native_parcel_file_descriptor::ParcelFileDescriptor;
use native_framework::native_rect::Rect;
use native_framework::native_wallpaper_manager::{set_wallpaper_file, wallpaper_id, WallpaperWriteRequest};
use native_handler_runtime::CallbackFailure;
use native_framework::native_wallpaper_colors::WallpaperColors;
use std::sync::Arc;

const DESCRIPTOR:&str="android.app.IWallpaperManager";
/// Selected original IWallpaperManager methods on the same authority Binder.
pub trait IWallpaperManager:Interface {
    /// Original static image setter, returning the writing descriptor and wallpaper ID.
    fn set_wallpaper(&self, request: WallpaperWriteRequest<'_>, extras: &BundleReference)
        -> Result<Option<Arc<ParcelFileDescriptor>>, CallbackFailure>;
    /// Original per-user wallpaper ID read.
    fn wallpaper_id(&self, which: i32, user: i32) -> Result<i32, CallbackFailure>;
    /// Original dimension setter and same display-specific hint reads.
    fn set_dimension_hints(&self,width:i32,height:i32,package:Option<&str>,display:i32)->Result<(),CallbackFailure>;
    /// Original getWidthHint.
    fn width_hint(&self,display:i32)->Result<i32,CallbackFailure>;
    /// Original getHeightHint.
    fn height_hint(&self,display:i32)->Result<i32,CallbackFailure>;
    /// Original clearWallpaper permission, policy, identity and notifications.
    fn clear_wallpaper(&self, package:Option<&str>,which:i32,user:i32)->Result<(),CallbackFailure>;
    /// Same permission/identity and OUT Bundle object of the original image-file query.
    #[allow(clippy::too_many_arguments)] // Original IWallpaperManager wire contract.
    fn get_wallpaper_with_feature(&self, package:Option<&str>,feature:Option<&str>,
        callback:Option<&SpIBinder>,which:i32,
        out:&native_framework::native_bundle_object::BundleReference,user:i32,cropped:bool)
        ->Result<Option<Arc<native_framework::native_parcel_file_descriptor::ParcelFileDescriptor>>,
            CallbackFailure>;
    /// Original WRITE_WALLPAPER AppOp, after package/UID validation.
    fn is_wallpaper_supported(&self,package:Option<&str>)->Result<bool,CallbackFailure>;
    /// Original current-user component check.
    fn is_static_wallpaper(&self,which:i32)->Result<bool,CallbackFailure>;
    /// Selected actual nullable WallpaperInfo query, before parcel projection.
    fn wallpaper_info_is_null(&self, which:i32, user:i32)->Result<bool,CallbackFailure>;
    /// Original constructor configuration getter, not client-side policy.
    fn is_lockscreen_live_enabled(&self)->Result<bool,CallbackFailure>;
    /// Query colors for the original flags, user and display.
    fn get_colors(&self,which:i32,user:i32,display:i32)->Result<Option<Arc<WallpaperColors>>,CallbackFailure>;
    /// Register the same callback Binder on its original user/display list.
    fn register_colors(&self,callback:Option<SpIBinder>,user:i32,display:i32)->Result<(),CallbackFailure>;
    /// Unregister the same callback Binder without altering queued callbacks.
    fn unregister_colors(&self,callback:Option<SpIBinder>,user:i32,display:i32)->Result<(),CallbackFailure>;
}
declare_binder_interface! {
    IWallpaperManager[DESCRIPTOR] {
        native:BnWallpaperManager(on_transact),proxy:BpWallpaperManager {},
        stability:binder::binder_impl::Stability::default(),
        framework_binder_dispatch:configure,
    }
}
struct Authority(Arc<WallpaperManagerService>);
impl Interface for Authority {}
impl IWallpaperManager for Authority {
    fn set_wallpaper(&self, request: WallpaperWriteRequest<'_>, extras: &BundleReference)
        -> Result<Option<Arc<ParcelFileDescriptor>>, CallbackFailure> {
        self.0.set_static_wallpaper(request, extras)
    }
    fn wallpaper_id(&self, which: i32, user: i32) -> Result<i32, CallbackFailure> {
        self.0.wallpaper_id(which, user)
    }
    fn set_dimension_hints(&self,width:i32,height:i32,package:Option<&str>,display:i32)->Result<(),CallbackFailure>{
        self.0.set_dimension_hints(width,height,package,display)
    }
    fn width_hint(&self,display:i32)->Result<i32,CallbackFailure>{self.0.width_hint(display)}
    fn height_hint(&self,display:i32)->Result<i32,CallbackFailure>{self.0.height_hint(display)}
    fn clear_wallpaper(&self,package:Option<&str>,which:i32,user:i32)->Result<(),CallbackFailure> {
        self.0.clear_wallpaper_request(package,which,user)
    }
    fn get_wallpaper_with_feature(&self,package:Option<&str>,feature:Option<&str>,
        callback:Option<&SpIBinder>,which:i32,
        out:&native_framework::native_bundle_object::BundleReference,user:i32,cropped:bool)
        ->Result<Option<Arc<native_framework::native_parcel_file_descriptor::ParcelFileDescriptor>>,
            CallbackFailure> {
        self.0.get_wallpaper_with_feature(package,feature,callback,which,Some(out),user,cropped)
    }
    fn is_wallpaper_supported(&self,package:Option<&str>)->Result<bool,CallbackFailure> {
        self.0.is_wallpaper_supported(package)
    }
    fn is_static_wallpaper(&self,which:i32)->Result<bool,CallbackFailure> {
        self.0.is_static_wallpaper(which)
    }
    fn wallpaper_info_is_null(&self,which:i32,user:i32)->Result<bool,CallbackFailure> {
        self.0.wallpaper_info_is_null(which,user)
    }
    fn is_lockscreen_live_enabled(&self)->Result<bool,CallbackFailure> {
        Ok(self.0.is_lockscreen_live_wallpaper_enabled())
    }
    fn get_colors(&self,which:i32,user:i32,display:i32)->Result<Option<Arc<WallpaperColors>>,CallbackFailure> {
        self.0.get_colors(which,user,display)
    }
    fn register_colors(&self,callback:Option<SpIBinder>,user:i32,display:i32)->Result<(),CallbackFailure> {
        self.0.register_colors(callback.as_ref(),user,display)
    }
    fn unregister_colors(&self,callback:Option<SpIBinder>,user:i32,display:i32)->Result<(),CallbackFailure> {
        self.0.unregister_colors(callback.as_ref(),user,display)
    }
}
impl IWallpaperManager for Binder<BnWallpaperManager> {
    fn set_wallpaper(&self, request: WallpaperWriteRequest<'_>, extras: &BundleReference)
        -> Result<Option<Arc<ParcelFileDescriptor>>, CallbackFailure> {
        self.0.set_wallpaper(request, extras)
    }
    fn wallpaper_id(&self, which: i32, user: i32) -> Result<i32, CallbackFailure> {
        self.0.wallpaper_id(which, user)
    }
    fn set_dimension_hints(&self,width:i32,height:i32,package:Option<&str>,display:i32)->Result<(),CallbackFailure>{
        self.0.set_dimension_hints(width,height,package,display)
    }
    fn width_hint(&self,display:i32)->Result<i32,CallbackFailure>{self.0.width_hint(display)}
    fn height_hint(&self,display:i32)->Result<i32,CallbackFailure>{self.0.height_hint(display)}
    fn clear_wallpaper(&self,package:Option<&str>,which:i32,user:i32)->Result<(),CallbackFailure> {
        self.0.clear_wallpaper(package,which,user)
    }
    fn get_wallpaper_with_feature(&self,package:Option<&str>,feature:Option<&str>,
        callback:Option<&SpIBinder>,which:i32,
        out:&native_framework::native_bundle_object::BundleReference,user:i32,cropped:bool)
        ->Result<Option<Arc<native_framework::native_parcel_file_descriptor::ParcelFileDescriptor>>,
            CallbackFailure> {
        self.0.get_wallpaper_with_feature(package,feature,callback,which,out,user,cropped)
    }
    fn is_wallpaper_supported(&self,package:Option<&str>)->Result<bool,CallbackFailure> {
        self.0.is_wallpaper_supported(package)
    }
    fn is_static_wallpaper(&self,which:i32)->Result<bool,CallbackFailure> {
        self.0.is_static_wallpaper(which)
    }
    fn wallpaper_info_is_null(&self,which:i32,user:i32)->Result<bool,CallbackFailure> {
        self.0.wallpaper_info_is_null(which,user)
    }
    fn is_lockscreen_live_enabled(&self)->Result<bool,CallbackFailure> {
        self.0.is_lockscreen_live_enabled()
    }
    fn get_colors(&self,which:i32,user:i32,display:i32)->Result<Option<Arc<WallpaperColors>>,CallbackFailure> {
        self.0.get_colors(which,user,display)
    }
    fn register_colors(&self,callback:Option<SpIBinder>,user:i32,display:i32)->Result<(),CallbackFailure> {
        self.0.register_colors(callback,user,display)
    }
    fn unregister_colors(&self,callback:Option<SpIBinder>,user:i32,display:i32)->Result<(),CallbackFailure> {
        self.0.unregister_colors(callback,user,display)
    }
}
// Only services.jar constructs this authority. There is no new APP service
// factory or cross-owner state; the shared Framework client keeps its proxy.
pub(super) fn new_binder(service:Arc<WallpaperManagerService>)->SpIBinder {
    BnWallpaperManager::new_binder(Authority(service),BinderFeatures::default()).as_binder()
}
impl IWallpaperManager for BpWallpaperManager {
    fn set_wallpaper(&self, request: WallpaperWriteRequest<'_>, extras: &BundleReference)
        -> Result<Option<Arc<ParcelFileDescriptor>>, CallbackFailure> {
        set_wallpaper_file(&self.binder, request, extras)
    }
    fn wallpaper_id(&self, which: i32, user: i32) -> Result<i32, CallbackFailure> {
        wallpaper_id(&self.binder, which, user).map_err(failure::status_to_callback_failure)
    }
    fn set_dimension_hints(&self,width:i32,height:i32,package:Option<&str>,display:i32)->Result<(),CallbackFailure>{
        let result=failure::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(),FIRST_CALL_TRANSACTION+11,0,true,|mut data|{
                failure::write_int(&mut data,width)?;failure::write_int(&mut data,height)?;
                failure::write_string(&mut data,package.map(str::encode_utf16).map(Iterator::collect::<Vec<_>>).as_deref())?;
                failure::write_int(&mut data,display)
            }).map_err(|error|error.failure)?;
        failure::read_exception(reply(result.parcel.as_ref())?).map_err(|error|error.failure)
    }
    fn width_hint(&self,display:i32)->Result<i32,CallbackFailure>{self.dimension_hint(FIRST_CALL_TRANSACTION+12,display)}
    fn height_hint(&self,display:i32)->Result<i32,CallbackFailure>{self.dimension_hint(FIRST_CALL_TRANSACTION+13,display)}
    fn clear_wallpaper(&self,package:Option<&str>,which:i32,user:i32)->Result<(),CallbackFailure> {
        let result=failure::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(),FIRST_CALL_TRANSACTION+9,0,true,|mut data| {
                failure::write_string(&mut data,package.map(str::encode_utf16)
                    .map(Iterator::collect::<Vec<_>>).as_deref())?;
                failure::write_int(&mut data,which)?;
                failure::write_int(&mut data,user)
            }).map_err(|error|error.failure)?;
        failure::read_exception(reply(result.parcel.as_ref())?).map_err(|error|error.failure)
    }
    fn get_wallpaper_with_feature(&self,package:Option<&str>,feature:Option<&str>,
        callback:Option<&SpIBinder>,which:i32,
        out:&native_framework::native_bundle_object::BundleReference,user:i32,cropped:bool)
        ->Result<Option<Arc<native_framework::native_parcel_file_descriptor::ParcelFileDescriptor>>,
            CallbackFailure> {
        let mut result=failure::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(),FIRST_CALL_TRANSACTION+4,0,true,|mut data| {
                failure::write_string(&mut data,package.map(str::encode_utf16)
                    .map(Iterator::collect::<Vec<_>>).as_deref())?;
                failure::write_string(&mut data,feature.map(str::encode_utf16)
                    .map(Iterator::collect::<Vec<_>>).as_deref())?;
                failure::write_strong_binder(&mut data,callback)?;
                failure::write_int(&mut data,which)?;
                failure::write_int(&mut data,user)?;
                failure::write_int(&mut data,i32::from(cropped))
            }).map_err(|error|error.failure)?;
        let parcel=result.parcel.as_mut().ok_or_else(||CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData,
                "IWallpaperManager synchronous reply is absent")))?;
        failure::read_exception(parcel.borrowed_ref()).map_err(|error|error.failure)?;
        let value=if proxy::read_int(parcel.borrowed_ref())==0 { None }
            else { Some(native_framework::native_parcel_file_descriptor::ParcelFileDescriptor::read_from_parcel(
                parcel.borrowed())?) };
        if proxy::read_int(parcel.borrowed_ref())!=0 { out.read_from_parcel(parcel.borrowed_ref())?; }
        Ok(value)
    }
    fn is_wallpaper_supported(&self,package:Option<&str>)->Result<bool,CallbackFailure> {
        let result=failure::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(),FIRST_CALL_TRANSACTION+17,0,true,|mut data| {
                failure::write_string(&mut data,package.map(str::encode_utf16)
                    .map(Iterator::collect::<Vec<_>>).as_deref())
            }).map_err(|error|error.failure)?;
        let reply=reply(result.parcel.as_ref())?;
        failure::read_exception(reply).map_err(|error|error.failure)?;
        Ok(proxy::read_int(reply)!=0)
    }
    fn is_static_wallpaper(&self,which:i32)->Result<bool,CallbackFailure> {
        let result=failure::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(),FIRST_CALL_TRANSACTION+32,0,true,|mut data|
                failure::write_int(&mut data,which)).map_err(|error|error.failure)?;
        let reply=reply(result.parcel.as_ref())?;
        failure::read_exception(reply).map_err(|error|error.failure)?;
        Ok(proxy::read_int(reply)!=0)
    }
    fn wallpaper_info_is_null(&self,which:i32,user:i32)->Result<bool,CallbackFailure> {
        let result=failure::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(),FIRST_CALL_TRANSACTION+7,0,true,|mut data| {
                failure::write_int(&mut data,which)?;
                failure::write_int(&mut data,user)
            }).map_err(|error|error.failure)?;
        let reply=reply(result.parcel.as_ref())?;
        failure::read_exception(reply).map_err(|error|error.failure)?;
        if proxy::read_int(reply)==0 { Ok(true) }
        else { Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            "nonnull WallpaperInfo CREATOR is outside selected Image connection"))) }
    }
    fn is_lockscreen_live_enabled(&self)->Result<bool,CallbackFailure> {
        let result=failure::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(),FIRST_CALL_TRANSACTION+33,0,true,|_|Ok(()))
            .map_err(|error|error.failure)?;
        let reply=reply(result.parcel.as_ref())?;
        failure::read_exception(reply).map_err(|error|error.failure)?;
        Ok(proxy::read_int(reply)!=0)
    }
    fn get_colors(&self,which:i32,user:i32,display:i32)->Result<Option<Arc<WallpaperColors>>,CallbackFailure> {
        let result=failure::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(),FIRST_CALL_TRANSACTION+21,0,true,|mut data| {
                failure::write_int(&mut data,which)?;
                failure::write_int(&mut data,user)?;
                failure::write_int(&mut data,display)
            }).map_err(|error|error.failure)?;
        let reply=reply(result.parcel.as_ref())?;
        failure::read_exception(reply).map_err(|error|error.failure)?;
        if proxy::read_int(reply)==0 { Ok(None) } else { WallpaperColors::read_from_parcel(reply).map(Some) }
    }
    fn register_colors(&self,callback:Option<SpIBinder>,user:i32,display:i32)->Result<(),CallbackFailure> {
        self.callback(FIRST_CALL_TRANSACTION+24,callback,user,display)
    }
    fn unregister_colors(&self,callback:Option<SpIBinder>,user:i32,display:i32)->Result<(),CallbackFailure> {
        self.callback(FIRST_CALL_TRANSACTION+25,callback,user,display)
    }
}
impl BpWallpaperManager {
    fn dimension_hint(&self,code:u32,display:i32)->Result<i32,CallbackFailure>{
        let result=failure::transact_with_descriptor(&self.binder,&DESCRIPTOR.to_utf16_vec(),
            code,0,true,|mut data|failure::write_int(&mut data,display)).map_err(|error|error.failure)?;
        let data=reply(result.parcel.as_ref())?;
        failure::read_exception(data).map_err(|error|error.failure)?;Ok(proxy::read_int(data))
    }
    fn callback(&self,code:u32,callback:Option<SpIBinder>,user:i32,display:i32)->Result<(),CallbackFailure> {
        let result=failure::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.to_utf16_vec(),code,0,true,|mut data| {
                failure::write_strong_binder(&mut data,callback.as_ref())?;
                failure::write_int(&mut data,user)?;
                failure::write_int(&mut data,display)
            }).map_err(|error|error.failure)?;
        failure::read_exception(reply(result.parcel.as_ref())?).map_err(|error|error.failure)
    }
}
fn reply(parcel:Option<&binder::binder_impl::Parcel>)->Result<&BorrowedParcel<'_>,CallbackFailure> {
    parcel.map(|parcel|parcel.borrowed_ref()).ok_or_else(||CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::InvalidData,"IWallpaperManager synchronous reply is absent")))
}
fn endpoint(code:TransactionCode)->Option<Endpoint> {
    let (method,trace)=match code.checked_sub(FIRST_CALL_TRANSACTION)? {
        0=>("setWallpaper","AIDL::java::IWallpaperManager::setWallpaper::server"),
        4=>("getWallpaperWithFeature","AIDL::java::IWallpaperManager::getWallpaperWithFeature::server"),
        5=>("getWallpaperIdForUser","AIDL::java::IWallpaperManager::getWallpaperIdForUser::server"),
        9=>("clearWallpaper","AIDL::java::IWallpaperManager::clearWallpaper::server"),
        11=>("setDimensionHints","AIDL::java::IWallpaperManager::setDimensionHints::server"),
        12=>("getWidthHint","AIDL::java::IWallpaperManager::getWidthHint::server"),
        13=>("getHeightHint","AIDL::java::IWallpaperManager::getHeightHint::server"),
        17=>("isWallpaperSupported","AIDL::java::IWallpaperManager::isWallpaperSupported::server"),
        32=>("isStaticWallpaper","AIDL::java::IWallpaperManager::isStaticWallpaper::server"),
        7=>("getWallpaperInfoWithFlags","AIDL::java::IWallpaperManager::getWallpaperInfoWithFlags::server"),
        33=>("isLockscreenLiveWallpaperEnabled","AIDL::java::IWallpaperManager::isLockscreenLiveWallpaperEnabled::server"),
        21=>("getWallpaperColors","AIDL::java::IWallpaperManager::getWallpaperColors::server"),
        24=>("registerWallpaperColorsCallback","AIDL::java::IWallpaperManager::registerWallpaperColorsCallback::server"),
        25=>("unregisterWallpaperColorsCallback","AIDL::java::IWallpaperManager::unregisterWallpaperColorsCallback::server"),
        _=>return None,
    };
    Some(Endpoint { binder_class:"com.android.server.wallpaper.WallpaperManagerService",
        method_name:method,transaction_code:code as i32,trace_name:Some(trace) })
}
fn on_transact(service:&dyn IWallpaperManager,code:TransactionCode,data:&BorrowedParcel<'_>,
    reply:&mut BorrowedParcel<'_>)->Result<(),StatusCode> {
    let Some(entry)=endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut dispatch=Transaction::enter(entry)?;
    let result=(||->Result<(),CallbackFailure> {
        match code-FIRST_CALL_TRANSACTION {
            0 => {
                let name = proxy::read_string16(data);
                let package = proxy::read_string16(data).map(|value| String::from_utf16_lossy(&value));
                let crop_hint = (proxy::read_int(data) != 0).then(|| Rect::read_from_parcel(data));
                let allow_backup = proxy::read_int(data) != 0;
                let extras = BundleReference::new();
                let which = proxy::read_int(data);
                let completion = proxy::read_strong_binder(data);
                let user = proxy::read_int(data);
                failure::enforce_no_data_avail(data)?;
                let descriptor = service.set_wallpaper(WallpaperWriteRequest {
                    name: name.as_deref(),
                    calling_package: package.as_deref(),
                    crop_hint,
                    allow_backup,
                    which,
                    completion: completion.as_ref(),
                    user,
                }, &extras)?;
                proxy::write_no_exception(reply).map_err(failure::status_to_callback_failure)?;
                failure::write_int(reply, i32::from(descriptor.is_some()))?;
                if let Some(descriptor) = descriptor {
                    descriptor.write_to_parcel(reply, 1)?;
                }
                failure::write_int(reply, 1)?;
                extras.write_to_parcel(reply, 1)?;
            },
            5 => {
                let which = proxy::read_int(data);
                let user = proxy::read_int(data);
                failure::enforce_no_data_avail(data)?;
                let id = service.wallpaper_id(which, user)?;
                proxy::write_no_exception(reply).map_err(failure::status_to_callback_failure)?;
                failure::write_int(reply, id)?;
            },
            11=>{
                let width=proxy::read_int(data);let height=proxy::read_int(data);
                let package=proxy::read_string16(data).map(|value|String::from_utf16_lossy(&value));
                let display=proxy::read_int(data);failure::enforce_no_data_avail(data)?;
                service.set_dimension_hints(width,height,package.as_deref(),display)?;
                proxy::write_no_exception(reply).map_err(failure::status_to_callback_failure)?;
            },
            12|13=>{
                let display=proxy::read_int(data);failure::enforce_no_data_avail(data)?;
                let value=if code==FIRST_CALL_TRANSACTION+12{service.width_hint(display)?}else{service.height_hint(display)?};
                proxy::write_no_exception(reply).map_err(failure::status_to_callback_failure)?;
                failure::write_int(reply,value)?;
            },
            9=> {
                let package=proxy::read_string16(data).map(|value|String::from_utf16_lossy(&value));
                let which=proxy::read_int(data);
                let user=proxy::read_int(data);
                failure::enforce_no_data_avail(data)?;
                service.clear_wallpaper(package.as_deref(),which,user)?;
                proxy::write_no_exception(reply).map_err(failure::status_to_callback_failure)?;
            },
            4=> {
                let package=proxy::read_string16(data).map(|value|String::from_utf16_lossy(&value));
                let feature=proxy::read_string16(data).map(|value|String::from_utf16_lossy(&value));
                let callback=proxy::read_strong_binder(data);
                let which=proxy::read_int(data);
                // AIDL's OUT argument is a new Bundle at the original read point;
                // it is not transported as an input or replaced by dimensions.
                let out=native_framework::native_bundle_object::BundleReference::new();
                let user=proxy::read_int(data);
                let cropped=proxy::read_int(data)!=0;
                failure::enforce_no_data_avail(data)?;
                let value=service.get_wallpaper_with_feature(package.as_deref(),feature.as_deref(),
                    callback.as_ref(),which,&out,user,cropped)?;
                proxy::write_no_exception(reply).map_err(failure::status_to_callback_failure)?;
                failure::write_int(reply,i32::from(value.is_some()))?;
                if let Some(value)=value { value.write_to_parcel(reply,1)?; }
                failure::write_int(reply,1)?;
                out.write_to_parcel(reply,1)?;
            },
            17=> {
                let package=proxy::read_string16(data).map(|value|String::from_utf16_lossy(&value));
                failure::enforce_no_data_avail(data)?;
                let value=service.is_wallpaper_supported(package.as_deref())?;
                proxy::write_no_exception(reply).map_err(failure::status_to_callback_failure)?;
                failure::write_int(reply,i32::from(value))?;
            },
            32=> {
                let which=proxy::read_int(data);
                failure::enforce_no_data_avail(data)?;
                let value=service.is_static_wallpaper(which)?;
                proxy::write_no_exception(reply).map_err(failure::status_to_callback_failure)?;
                failure::write_int(reply,i32::from(value))?;
            },
            7=> {
                let which=proxy::read_int(data);
                let user=proxy::read_int(data);
                failure::enforce_no_data_avail(data)?;
                if !service.wallpaper_info_is_null(which,user)? {
                    return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                        "nonnull WallpaperInfo writer is outside selected Image connection")));
                }
                proxy::write_no_exception(reply).map_err(failure::status_to_callback_failure)?;
                failure::write_int(reply,0)?;
            },
            33=> {
                failure::enforce_no_data_avail(data)?;
                let value=service.is_lockscreen_live_enabled()?;
                proxy::write_no_exception(reply).map_err(failure::status_to_callback_failure)?;
                failure::write_int(reply,i32::from(value))?;
            },
            21=> {
                let which=proxy::read_int(data);
                let user=proxy::read_int(data);
                let display=proxy::read_int(data);
                failure::enforce_no_data_avail(data)?;
                let colors=service.get_colors(which,user,display)?;
                proxy::write_no_exception(reply).map_err(failure::status_to_callback_failure)?;
                failure::write_int(reply,i32::from(colors.is_some()))?;
                if let Some(colors)=colors { colors.write_to_parcel(reply)?; }
            },
            24|25=> {
                let callback=proxy::read_strong_binder(data);
                let user=proxy::read_int(data);
                let display=proxy::read_int(data);
                failure::enforce_no_data_avail(data)?;
                if code==FIRST_CALL_TRANSACTION+24 { service.register_colors(callback,user,display)?; }
                else { service.unregister_colors(callback,user,display)?; }
                proxy::write_no_exception(reply).map_err(failure::status_to_callback_failure)?;
            },
            _=>unreachable!("selected original transaction"),
        }
        Ok(())
    })();
    if let Err(original)=result {
        // Same resident thread's live Transaction and reply cover recovery;
        // the borrowed session does not escape and finish remains success-only.
        match unsafe { failure::recover_callback_failure(dispatch.platform_session(),original,reply) } {
            Ok(Ok(()))=> { dispatch.finish(data,reply);return Ok(()); },
            Ok(Err(status))=>return Err(status),
            Err(original)=>std::panic::panic_any(original),
        }
    }
    dispatch.finish(data,reply);Ok(())
}
// API: M:android.os.Binder#onTransact(int,android.os.Parcel,android.os.Parcel,int)
extern "C" fn before_header(code:u32,_:*const std::ffi::c_void,_:*mut std::ffi::c_void,
    flags:u32,_:*mut std::ffi::c_void)->*mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(),|entry|
        native_framework::native_framework_binder_dispatch_client::preopen(entry,flags))
}
fn configure(class:binder::binder_impl::InterfaceClass) {
    native_framework::native_framework_binder_dispatch_client::install_header_hooks(class,before_header);
}

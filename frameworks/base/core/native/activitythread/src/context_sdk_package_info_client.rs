// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure PackageInfo API references. All object fields and nested ApplicationInfo
//! allocations remain in Frame, with no Package query state or Parcel stand-in.
use super::{ApplicationInfo, PackageManager};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};

/// One original PackageInfo object returned by this Context's PackageManager.
/// The separate legacy typed PackageInfo payload is not this opaque API object.
#[derive(Clone)]
pub struct PackageInfoObject(Reference);
fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
impl PackageInfoObject {
    /// Reads this same PackageInfo's original packageName field.
    pub fn package_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        // API: F:android.content.pm.PackageInfo#packageName
        unsafe extern "C" fn receive(context:*mut c_void, units:*const u16, length:usize,
            present:bool)->*mut c_void {
            if !present { return native_throwable_sdk::null_pointer_failure().into_owned_handle(); }
            let output=&mut *context.cast::<Vec<u16>>();
            if output.try_reserve_exact(length).is_err(){return native_throwable_sdk::out_of_memory_failure().into_owned_handle();}
            output.extend_from_slice(std::slice::from_raw_parts(units,length));
            std::ptr::null_mut()
        }
        let mut output=Vec::new();
        complete(unsafe { native_package_info_sdk_package_name(&self.0,
            (&mut output as *mut Vec<u16>).cast(), receive) })?;
        Ok(output)
    }
    /// Reads the original versionCode field from this same PackageInfo.
    pub fn version_code(&self)->i32 { unsafe { native_package_info_sdk_version_code(&self.0) } }
    /// Reads the original lastUpdateTime field from this same PackageInfo.
    pub fn last_update_time(&self)->i64 { unsafe { native_package_info_sdk_last_update_time(&self.0) } }
    /// Returns the same original nullable nested ApplicationInfo allocation.
    pub fn application_info(&self)->Option<ApplicationInfo> {
        let mut output=MaybeUninit::uninit(); let mut present=false;
        unsafe { native_package_info_sdk_application_info(&self.0, output.as_mut_ptr(), &mut present);
            if present { Some(ApplicationInfo::from_owned_reference(output.assume_init())) } else { None } }
    }
}
impl ApplicationInfo {
    /// Loads this original ApplicationInfo's nullable label through the same manager.
    pub fn load_label(&self,manager:Option<&PackageManager>)->Result<Option<Vec<u16>>,CallbackFailure>{
        // API: M:android.content.pm.PackageItemInfo#loadLabel(android.content.pm.PackageManager)
        unsafe extern "C" fn receive(context:*mut c_void,units:*const u16,length:usize,present:bool)->*mut c_void{
            let output=&mut *context.cast::<Option<Vec<u16>>>();
            if !present{*output=None;return std::ptr::null_mut();}
            let mut value=Vec::new();if value.try_reserve_exact(length).is_err(){
                return native_throwable_sdk::out_of_memory_failure().into_owned_handle();}
            value.extend_from_slice(std::slice::from_raw_parts(units,length));*output=Some(value);std::ptr::null_mut()
        }
        let mut output=None;
        complete(unsafe{native_application_info_sdk_load_label(self.as_reference(),
            manager.map_or(std::ptr::null(),|manager|manager.as_reference()),
            (&mut output as *mut Option<Vec<u16>>).cast(),receive)})?;Ok(output)
    }
    /// Loads this original ApplicationInfo's nullable Drawable through the same manager.
    pub fn load_icon(&self,manager:Option<&PackageManager>)->Result<Option<native_drawable_client::Drawable>,CallbackFailure>{
        let mut output=MaybeUninit::uninit();let mut present=false;
        complete(unsafe{native_application_info_sdk_load_icon(self.as_reference(),
            manager.map_or(std::ptr::null(),|manager|manager.as_reference()),output.as_mut_ptr(),&mut present)})?;
        Ok(if present{Some(unsafe{native_drawable_client::Drawable::from_value(output.assume_init())})}else{None})
    }
}
impl PackageManager {
    /// Queries an original PackageInfo object for the nullable package-name argument.
    pub fn package_info_original(&self,name:Option<&[u16]>,flags:i32)
        ->Result<PackageInfoObject,CallbackFailure>{
        let mut output=MaybeUninit::uninit();
        complete(unsafe{native_context_sdk_pm_package_info(self.as_reference(),
            name.map_or(std::ptr::null(),<[u16]>::as_ptr),name.map_or(0,<[u16]>::len),
            name.is_some(),flags,output.as_mut_ptr())})?;
        Ok(PackageInfoObject(unsafe{output.assume_init()}))
    }
    /// Queries the original installed PackageInfo objects with these flags.
    pub fn installed_package_infos(&self,flags:i32)->Result<Vec<PackageInfoObject>,CallbackFailure>{
        // API: M:android.content.pm.PackageManager#getInstalledPackages(int)
        unsafe extern "C" fn receive(context:*mut c_void,values:*const Reference,length:usize)->*mut c_void{
            let output=&mut *context.cast::<Vec<PackageInfoObject>>();
            if output.try_reserve_exact(length).is_err(){return native_throwable_sdk::out_of_memory_failure().into_owned_handle();}
            for value in std::slice::from_raw_parts(values,length){output.push(PackageInfoObject(value.clone()));}
            std::ptr::null_mut()
        }
        let mut output=Vec::new();
        complete(unsafe{native_context_sdk_pm_installed_package_infos(self.as_reference(),flags,
            (&mut output as *mut Vec<PackageInfoObject>).cast(),receive)})?;
        Ok(output)
    }
}
extern "C" {
    fn native_application_info_sdk_load_label(value:*const Reference,manager:*const Reference,context:*mut c_void,
        receive:unsafe extern "C" fn(*mut c_void,*const u16,usize,bool)->*mut c_void)->*mut c_void;
    fn native_application_info_sdk_load_icon(value:*const Reference,manager:*const Reference,output:*mut native_drawable_client::class_abi::DrawableValue,
        present:*mut bool)->*mut c_void;
    fn native_context_sdk_pm_package_info(manager:*const Reference,name:*const u16,length:usize,
        present:bool,flags:i32,output:*mut Reference)->*mut c_void;
    fn native_context_sdk_pm_installed_package_infos(manager:*const Reference,flags:i32,context:*mut c_void,
        receive:unsafe extern "C" fn(*mut c_void,*const Reference,usize)->*mut c_void)->*mut c_void;
    fn native_package_info_sdk_package_name(value:*const Reference,context:*mut c_void,
        receive:unsafe extern "C" fn(*mut c_void,*const u16,usize,bool)->*mut c_void)->*mut c_void;
    fn native_package_info_sdk_version_code(value:*const Reference)->i32;
    fn native_package_info_sdk_last_update_time(value:*const Reference)->i64;
    fn native_package_info_sdk_application_info(value:*const Reference,output:*mut Reference,present:*mut bool);
}

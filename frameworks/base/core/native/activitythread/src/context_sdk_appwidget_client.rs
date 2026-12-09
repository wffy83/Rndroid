// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppWidget APIs on opaque Framework references. No Package/provider
//! state, Binder authority or span-layout algorithm is copied into this SDK.
use super::{Context,PackageManager};
use native_application_abi::{Reference, SharedReference};
use native_context_sdk_abi::AppWidgetManagerHandle;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,mem::MaybeUninit};
type ListReceiver=unsafe extern "C" fn(*mut c_void,*const Reference,usize)->*mut c_void;
type TextReceiver=unsafe extern "C" fn(*mut c_void,*const u16,usize,bool)->*mut c_void;
extern "C"{
    fn native_context_sdk_app_widget_manager(context: *const c_void, present: *mut bool,
        output: *mut AppWidgetManagerHandle)->*mut c_void;
    fn native_context_sdk_app_widget_installed_for_profile(manager:*const Reference,profile:i32,present:bool,
        context:*mut c_void,receive:ListReceiver)->*mut c_void;
    fn native_context_sdk_app_widget_installed_for_package(manager:*const Reference,package:*const u16,length:usize,
        package_present:bool,profile:i32,profile_present:bool,context:*mut c_void,receive:ListReceiver)->*mut c_void;
    fn native_appwidget_info_sdk_provider(info:*const Reference,present:*mut bool,output:*mut Reference)->*mut c_void;
    fn native_appwidget_info_sdk_profile(info:*const Reference,output:*mut Reference,identifier:*mut i32)->*mut c_void;
    fn native_appwidget_info_sdk_parcel_copy(info:*const Reference,output:*mut Reference)->*mut c_void;
    fn native_appwidget_info_sdk_min_width(info:*const Reference,output:*mut i32)->*mut c_void;
    fn native_appwidget_info_sdk_min_height(info:*const Reference,output:*mut i32)->*mut c_void;
    fn native_appwidget_info_sdk_min_resize_width(info:*const Reference,output:*mut i32)->*mut c_void;
    fn native_appwidget_info_sdk_min_resize_height(info:*const Reference,output:*mut i32)->*mut c_void;
    fn native_appwidget_info_sdk_max_resize_width(info:*const Reference,output:*mut i32)->*mut c_void;
    fn native_appwidget_info_sdk_max_resize_height(info:*const Reference,output:*mut i32)->*mut c_void;
    fn native_appwidget_info_sdk_target_cell_width(info:*const Reference,output:*mut i32)->*mut c_void;
    fn native_appwidget_info_sdk_target_cell_height(info:*const Reference,output:*mut i32)->*mut c_void;
    fn native_appwidget_info_sdk_widget_features(info:*const Reference,output:*mut i32)->*mut c_void;
    fn native_appwidget_info_sdk_icon(info:*const Reference,output:*mut i32)->*mut c_void;
    fn native_context_sdk_app_widget_info_label(info:*const Reference,manager:*const Reference,context:*mut c_void,receive:TextReceiver)->*mut c_void;
    fn native_context_sdk_app_widget_info_description(info:*const Reference,context_payload:*const c_void,
        output:*mut c_void,receive:TextReceiver)->*mut c_void;
}
fn result(error:*mut c_void)->Result<(),CallbackFailure>{
    if error.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(error)})}
}
/// Same Context-cached AppWidgetManager API object, without copied service state.
#[derive(Clone)]pub struct AppWidgetManager(AppWidgetManagerHandle);
/// Same original AppWidgetProviderInfo allocation returned by Framework.
#[derive(Clone)]pub struct AppWidgetProviderInfo(SharedReference);
impl Context{
    /// Same original Context.getSystemService cache and nullable fetcher result.
    pub fn app_widget_manager(&self)->Result<Option<AppWidgetManager>,CallbackFailure>{
        let mut present=false;let mut output=MaybeUninit::uninit();
        result(unsafe{native_context_sdk_app_widget_manager(self.as_abi().object.as_ptr(),&mut present,output.as_mut_ptr())})?;
        Ok(if present{Some(AppWidgetManager(unsafe{output.assume_init()}))}else{None})
    }
}
// API: M:android.appwidget.AppWidgetManager#getInstalledProvidersForProfile(android.os.UserHandle), M:android.appwidget.AppWidgetManager#getInstalledProvidersForPackage(String,android.os.UserHandle)
unsafe extern "C" fn receive_list(context:*mut c_void,values:*const Reference,length:usize)->*mut c_void{
    let output=&mut *context.cast::<Vec<AppWidgetProviderInfo>>();
    if output.try_reserve_exact(length).is_err(){return native_throwable_sdk::out_of_memory_failure().into_owned_handle();}
    if length!=0{for value in std::slice::from_raw_parts(values,length){output.push(AppWidgetProviderInfo::from_callback_reference(value));}}
    std::ptr::null_mut()
}
impl AppWidgetManager{
    /// Uses the original manager returned by a Context SDK getter.
    pub fn from_sdk_handle(handle: AppWidgetManagerHandle) -> Self { Self(handle) }

    fn as_reference(&self) -> &Reference { self.0.as_reference() }

    /// Queries original installed provider objects for the nullable profile argument.
    pub fn installed_providers_for_profile(&self,profile:Option<i32>)->Result<Vec<AppWidgetProviderInfo>,CallbackFailure>{
        let mut output=Vec::new();result(unsafe{native_context_sdk_app_widget_installed_for_profile(self.as_reference(),
            profile.unwrap_or(0),profile.is_some(),(&mut output as *mut Vec<AppWidgetProviderInfo>).cast(),receive_list)})?;Ok(output)
    }
    /// Queries original providers for the nullable package and profile arguments.
    pub fn installed_providers_for_package(&self,package:Option<&[u16]>,profile:Option<i32>)
        ->Result<Vec<AppWidgetProviderInfo>,CallbackFailure>{
        let mut output=Vec::new();result(unsafe{native_context_sdk_app_widget_installed_for_package(self.as_reference(),
            package.map_or(std::ptr::null(),|p|p.as_ptr()),package.map_or(0,<[u16]>::len),package.is_some(),
            profile.unwrap_or(0),profile.is_some(),(&mut output as *mut Vec<AppWidgetProviderInfo>).cast(),receive_list)})?;Ok(output)
    }
}
impl AppWidgetProviderInfo{
    /// # Safety
    /// Same AppWidgetProviderInfo issued by this Framework API in a live Host
    /// callback. Clone its opaque reference, never reinterpret provider fields.
    pub unsafe fn from_callback_reference(value:&Reference)->Self{Self(SharedReference::from_owned(value.clone()))}
    /// Borrows this same provider-info object's canonical reference.
    pub fn as_reference(&self)->&Reference{self.0.as_reference()}
    /// Returns this info's same original nullable provider ComponentName.
    pub fn provider(&self)->Result<Option<native_component_name_sdk::ComponentName>,CallbackFailure>{
        let mut present=false;let mut output=MaybeUninit::uninit();
        result(unsafe{native_appwidget_info_sdk_provider(self.0.as_reference(),&mut present,output.as_mut_ptr())})?;
        Ok(if present{Some(unsafe{native_component_name_sdk::ComponentName::from_owned_reference(output.assume_init())})}else{None})
    }
    /// Identifier projection of the new UserHandle returned by this getProfile call.
    pub fn profile(&self)->Result<i32,CallbackFailure>{self.profile_result().map(|(_,identifier)|identifier)}
    /// Original getProfile object: fresh on each call, not a UserHandle.of result.
    pub fn profile_object(&self)->Result<native_user_handle_sdk::UserHandle,CallbackFailure>{
        self.profile_result().map(|(object,_)|object)
    }
    fn profile_result(&self)->Result<(native_user_handle_sdk::UserHandle,i32),CallbackFailure>{
        let mut object=MaybeUninit::uninit();let mut identifier=0;
        result(unsafe{native_appwidget_info_sdk_profile(self.0.as_reference(),object.as_mut_ptr(),&mut identifier)})?;
        Ok((unsafe{native_user_handle_sdk::UserHandle::from_owned_reference(object.assume_init())},identifier))
    }
    fn integer(&self,get:unsafe extern "C" fn(*const Reference,*mut i32)->*mut c_void)->Result<i32,CallbackFailure>{
        let mut output=MaybeUninit::uninit();result(unsafe{get(self.0.as_reference(),output.as_mut_ptr())})?;Ok(unsafe{output.assume_init()})
    }
    /// Reads the same original minWidth field.
    pub fn min_width(&self)->Result<i32,CallbackFailure>{self.integer(native_appwidget_info_sdk_min_width)}
    /// Reads the same original minHeight field.
    pub fn min_height(&self)->Result<i32,CallbackFailure>{self.integer(native_appwidget_info_sdk_min_height)}
    /// Reads the same original minResizeWidth field.
    pub fn min_resize_width(&self)->Result<i32,CallbackFailure>{self.integer(native_appwidget_info_sdk_min_resize_width)}
    /// Reads the same original minResizeHeight field.
    pub fn min_resize_height(&self)->Result<i32,CallbackFailure>{self.integer(native_appwidget_info_sdk_min_resize_height)}
    /// Reads the same original maxResizeWidth field.
    pub fn max_resize_width(&self)->Result<i32,CallbackFailure>{self.integer(native_appwidget_info_sdk_max_resize_width)}
    /// Reads the same original maxResizeHeight field.
    pub fn max_resize_height(&self)->Result<i32,CallbackFailure>{self.integer(native_appwidget_info_sdk_max_resize_height)}
    /// Reads the same original targetCellWidth field.
    pub fn target_cell_width(&self)->Result<i32,CallbackFailure>{self.integer(native_appwidget_info_sdk_target_cell_width)}
    /// Reads the same original targetCellHeight field.
    pub fn target_cell_height(&self)->Result<i32,CallbackFailure>{self.integer(native_appwidget_info_sdk_target_cell_height)}
    /// Reads the same original widgetFeatures flags.
    pub fn widget_features(&self)->Result<i32,CallbackFailure>{self.integer(native_appwidget_info_sdk_widget_features)}
    /// Reads the same original icon resource ID.
    pub fn icon(&self)->Result<i32,CallbackFailure>{self.integer(native_appwidget_info_sdk_icon)}
    /// Original Launcher subclass's selected writeToParcel→super(Parcel) copy.
    pub fn parcel_copy(&self)->Result<Self,CallbackFailure>{
        let mut output=MaybeUninit::uninit();result(unsafe{native_appwidget_info_sdk_parcel_copy(self.0.as_reference(),output.as_mut_ptr())})?;
        Ok(Self(unsafe{SharedReference::from_owned(output.assume_init())}))
    }
    /// Loads the original nullable label using the supplied same PackageManager.
    pub fn load_label(&self,manager:Option<&PackageManager>)->Result<Option<Vec<u16>>,CallbackFailure>{
        let mut output=None;result(unsafe{native_context_sdk_app_widget_info_label(self.0.as_reference(),
            manager.map_or(std::ptr::null(),|manager|manager.as_reference()),
            (&mut output as *mut Option<Vec<u16>>).cast(),receive_text)})?;Ok(output)
    }
    /// Loads the original nullable description through the supplied same Context.
    pub fn load_description(&self,context:&Context)->Result<Option<Vec<u16>>,CallbackFailure>{
        let mut output=None;result(unsafe{native_context_sdk_app_widget_info_description(self.0.as_reference(),context.as_abi().object.as_ptr(),
            (&mut output as *mut Option<Vec<u16>>).cast(),receive_text)})?;Ok(output)
    }
}
// API: M:android.appwidget.AppWidgetProviderInfo#loadLabel(android.content.pm.PackageManager), M:android.appwidget.AppWidgetProviderInfo#loadDescription(android.content.Context)
unsafe extern "C" fn receive_text(context:*mut c_void,units:*const u16,length:usize,present:bool)->*mut c_void{
    if !present{return std::ptr::null_mut();}
    let mut value=Vec::new();if value.try_reserve_exact(length).is_err(){return native_throwable_sdk::out_of_memory_failure().into_owned_handle();}
    if length!=0{value.extend_from_slice(std::slice::from_raw_parts(units,length));}
    *context.cast::<Option<Vec<u16>>>()=Some(value);std::ptr::null_mut()
}

impl AppWidgetProviderInfo{
    /// Reads the same original nullable configuration ComponentName.
    pub fn configure(&self)->Result<Option<native_component_name_sdk::ComponentName>,CallbackFailure>{
        extern "C"{fn native_appwidget_info_sdk_configure(value:*const Reference,present:*mut bool,
            output:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();let mut present=false;
        result(unsafe{native_appwidget_info_sdk_configure(self.0.as_reference(),&mut present,output.as_mut_ptr())})?;
        Ok(present.then(||unsafe{native_component_name_sdk::ComponentName::from_owned_reference(output.assume_init())}))
    }
    /// Reads this provider's actual original category.
    pub fn widget_category(&self)->Result<i32,CallbackFailure>{
        extern "C"{fn native_appwidget_info_sdk_widget_category(value:*const Reference,output:*mut i32)->*mut c_void;}
        self.integer(native_appwidget_info_sdk_widget_category)
    }
}

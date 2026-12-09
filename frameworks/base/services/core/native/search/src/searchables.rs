// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/search/Searchables.java
// Copyright (C) 2009 The Android Open Source Project

//! Original per-user Searchables. PM queries and Settings reads retain their
//! original owners; only this class publishes its consistent search snapshot.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_framework::native_package_client;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Result,CallbackFailure,NativeApplicationContext,BinderCallingIdentity,
    BinderTransactionContext,ComponentReference,Monitor,Mutex,Arc,lock,status,native};
use native_application_abi::Reference;
use native_core_oj::native_integer_hash_map::component_keys::ComponentMap;
use native_core_oj::native_array_list;
use std::ffi::c_void;
use native_framework::native_intent::ComponentName;
use native_framework::native_content_settings_client::NativeAppContextSettingsClient;
use native_package_client::NativePackageClient;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeSearchActivity::NativeSearchActivity;
use native_framework::native_searchable_info::SearchableInfo;

fn key(component:&Arc<ComponentName>)->Result<native_core_oj::native_integer_hash_map::component_keys::ComponentInput>{
    let original=ComponentReference::from_component(component.clone());
    unsafe{ComponentMap::key(original.as_reference(),
        &component.package_name().to_utf16_vec(),
        &component.class_name().to_utf16_vec(),component.java_hash_code())}
}
struct Published{
    _map:ComponentMap,
    _list:Arc<native_array_list::ArrayList>,_global_list:Arc<native_array_list::ArrayList>,
    // These are the ordered wire read fields of the received ResolveInfo list,
    // not a separate package cache or a replacement public List API.
    _global_activities:Option<Vec<NativeSearchActivity>>,
    current_global:Option<Arc<ComponentName>>,_web:Option<Arc<ComponentName>>,
}
pub(super) struct Searchables{
    context:NativeApplicationContext,user:i32,pm:Option<NativePackageClient>,
    monitor:Monitor,published:Mutex<Option<Published>>,
}
impl Searchables{
    pub(super) fn new(context:NativeApplicationContext,user:i32)->Result<Self>{
        // Original AppGlobals field capture, after Context/user assignments.
        let pm=NativePackageClient::process_package_manager()
            .map(NativePackageClient::from_original_binder).transpose().map_err(status)?;
        Ok(Self{context,user,pm,monitor:Monitor::new(),published:Mutex::new(None)})
    }
    fn query(&self,action:&str,package:Option<&str>,component:Option<&ComponentName>,flags:i64)
        ->Result<Option<Vec<NativeSearchActivity>>>{
        // Argument evaluation still performs the same Context resolver getter
        // for each no-data Intent.resolveTypeIfNeeded call, even for a null mPm.
        let _resolver=self.context.content_resolver().map_err(|error|CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,error)))?;
        let pm=self.pm.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match pm.search_activities(action,package,component.map(ComponentName::package_name),
            component.map(ComponentName::class_name),flags|0x0080_0000,self.user){
            Ok(value)=>Ok(Some(value)),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error)=>Ok(None),
            Err(error)=>Err(status(error)),
        }
    }
    pub(super) fn update_searchable_list(&self)->Result<()>{
        // The original three collection constructions precede Intent creation
        // and clearCallingIdentity. All algorithms stay in their CoreOj owner.
        let map=ComponentMap::new();
        let list=native_array_list::ArrayList::new();
        let global_list=native_array_list::ArrayList::new();
        let _identity=BinderCallingIdentity::clear();
        let search=self.query("android.intent.action.SEARCH",None,None,0x1000_0080)?;
        let web=self.query("android.intent.action.WEB_SEARCH",None,None,0x1000_0080)?;
        let search_count=search.as_ref().map_or(0,Vec::len);
        let web_count=web.as_ref().map_or(0,Vec::len);
        for index in 0..search_count+web_count{
            let activity=if index<search_count{&search.as_ref().expect("search count")[index]}
                else{&web.as_ref().expect("web count")[index-search_count]};
            let component=Arc::new(ComponentName::new(&activity.packageName,&activity.className));
            if map.contains_key(&key(&component)?){continue;}
            if let Some(info)=SearchableInfo::activity_metadata(&self.context,activity,self.user)?{
                let original=info.reference();
                // Both References name this same Frame object. Framework and
                // CoreOj are process-shared products; no APP payload is cast.
                let element=unsafe{native_array_list::Element::new(original.clone())};
                list.add(Some(element.clone()))?;
                let value=info.reference();
                map.put(&key(&info.search_activity)?,&value)?;
                if info.include_in_global_search{global_list.add(Some(element))?;}
            }
        }
        let mut activities=self.query("android.search.action.GLOBAL_SEARCH",None,None,0x1001_0000)?;
        if let Some(values)=activities.as_mut(){
            // Original GLOBAL_SEARCH_RANKER: system first, then the SIGNED
            // wrapped rhs.priority-lhs.priority. Equal ranks retain PM order.
            let order=native_framework::stable_destination_permutation(values.len(),&mut |left_index,right_index|{
                let lhs=&values[left_index];let rhs=&values[right_index];
                if left_index==right_index{return 0;}
                let left=lhs.applicationFlags&1!=0;let right=rhs.applicationFlags&1!=0;
                if left&&!right{-1}
                else if right&&!left{1}
                else{rhs.priority.wrapping_sub(lhs.priority)}
            })?;
            native_framework::apply_destination_permutation(order,&mut |left,right|values.swap(left,right));
        }
        let global=self.find_global(activities.as_deref())?;
        let web=self.find_web(global.as_deref())?;
        let published=Published{_map:map,_list:list,_global_list:global_list,_global_activities:activities,current_global:global,_web:web};
        let retired={let _monitor=self.monitor.enter();lock(&self.published).replace(published)};
        drop(retired);
        Ok(())
    }
    fn find_global(&self,installed:Option<&[NativeSearchActivity]>)->Result<Option<Arc<ComponentName>>>{
        // getGlobalSearchProviderSetting uses the resolver's Context user, NOT
        // this Searchables.mUserId. No duplicate Settings holder/cache is made.
        let resolver=self.context.content_resolver().map_err(|error|CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,error)))?;
        let user=resolver.context_user_id();
        let settings=NativeAppContextSettingsClient::new(resolver,user)
            .map_err(|error|error.into_callback_failure())?;
        let configured=settings.secure_string("search_global_search_activity")
            .map_err(|error|error.into_callback_failure())?;
        if let Some(configured)=configured.filter(|value|!value.is_empty()){
            if let Some(component)=ComponentName::unflatten(&configured){
                let rows=self.query("android.search.action.GLOBAL_SEARCH",None,Some(&component),0x0001_0000)?;
                if rows.as_ref().map_or(false,|rows|!rows.is_empty()){return Ok(Some(Arc::new(component)));}
            }
        }
        if let Some(first)=installed.and_then(|values|values.first()){
            return Ok(Some(Arc::new(ComponentName::new(&first.packageName,&first.className))));
        }
        warning("No global search activity found")?;Ok(None)
    }
    fn find_web(&self,global:Option<&ComponentName>)->Result<Option<Arc<ComponentName>>>{
        let Some(global)=global else{return Ok(None)};
        let rows=self.query("android.intent.action.WEB_SEARCH",Some(global.package_name()),None,0x0001_0000)?;
        if let Some(first)=rows.as_ref().and_then(|rows|rows.first()){
            return Ok(Some(Arc::new(ComponentName::new(&first.packageName,&first.className))));
        }
        warning("No web search activity found")?;Ok(None)
    }
    pub(super) fn global_search_activity(&self)->Result<Option<ComponentReference>>{
        let _monitor=self.monitor.enter();
        // LocalServices.get occurs before Binder UID/user reads, even when the
        // selected component is genuinely null. Only the actual visibility
        // method dereferences the nullable local service.
        let pm=native_package_manager_internal_client::PackageManagerInternal::get();
        let caller=BinderTransactionContext::capture().calling_uid();
        let user=(BinderTransactionContext::capture().calling_uid()/100_000) as i32;
        let component=lock(&self.published).as_ref().and_then(|value|value.current_global.clone());
        let Some(component)=component else{return Ok(None)};
        let pm=pm.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if pm.can_access_component(caller as i32,&component,user)?{
            Ok(Some(ComponentReference::from_component(component)))
        }else{Ok(None)}
    }
    pub(super) fn reference(self:&Arc<Self>)->Reference{unsafe { Reference::from_class_parts(
        Arc::into_raw(self.clone()).cast(),retain,release, REFERENCE_CLASS.identity()) }}
    pub(super) fn from_reference(value:&Reference)->Result<Arc<Self>>{
        if !value.has_class(REFERENCE_CLASS.identity()){
            return Err(native("Searchables cache value has another original issuer"));
        }
        unsafe{Arc::increment_strong_count(value.as_ptr().cast::<Self>());Ok(Arc::from_raw(value.as_ptr().cast::<Self>()))}
    }
}
// API: M:android.util.SparseArray#append(int,E)
unsafe extern "C" fn retain(value:*const c_void){Arc::increment_strong_count(value.cast::<Searchables>());}
// API: M:android.util.SparseArray#append(int,E)
unsafe extern "C" fn release(value:*const c_void){drop(Arc::from_raw(value.cast::<Searchables>()));}
fn warning(message:&str)->Result<()>{
    native_framework::native_log_output::warning_nullable(native_framework::native_log_output::MAIN,
        Some(&"Searchables".to_utf16_vec()),Some(&message.to_utf16_vec()))?;
    Ok(())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

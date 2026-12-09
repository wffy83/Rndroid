// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/SearchableInfo.java
// Copyright (C) 2007 The Android Open Source Project

//! Original SearchableInfo metadata construction, reached by Searchables refresh.
//! The Frame object keeps its original fields. It opens no suggestion session.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_context_impl::NativeApplicationContext;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::ComponentName;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeSearchActivity::NativeSearchActivity;
use native_system_resources_client::{XmlResourceParser,ClassifiedXmlResourceError};
use native_application_abi::Reference;
use native_core_oj::native_integer_hash_map::component_keys::IntegerMap;
use std::{ffi::c_void,sync::{Arc,Mutex}};
mod r{include!(concat!(env!("OUT_DIR"),"/searchable_info_resource_ids.rs"));}
type Result<T>=std::result::Result<T,CallbackFailure>;

/// Same original immutable constructor fields. The action-key map alone is lazy.
pub struct SearchableInfo{
    /// Same searchable Activity component retained by this parsed metadata object.
    pub search_activity:Arc<ComponentName>,
    _search_mode:i32,_label:i32,_hint:i32,_icon:i32,_search_button_text:i32,
    _input_type:i32,_ime_options:i32,
    /// Original searchable includeInGlobalSearch XML value, defaulting to false.
    pub include_in_global_search:bool,
    _query_after_zero_results:bool,_auto_url_detect:bool,_settings_description:i32,
    _suggest_authority:Option<Vec<u16>>,_suggest_path:Option<Vec<u16>>,
    _suggest_selection:Option<Vec<u16>>,_suggest_intent_action:Option<Vec<u16>>,
    _suggest_intent_data:Option<Vec<u16>>,_suggest_threshold:i32,
    _voice_mode:i32,_voice_language_model:i32,_voice_prompt:i32,_voice_language:i32,_voice_max_results:i32,
    _suggest_provider_package:Option<String>,
    action_keys:Mutex<Option<Arc<IntegerMap>>>,
}
struct ActionKeyInfo{key_code:i32,_query_message:Option<Vec<u16>>,
    _suggest_message:Option<Vec<u16>>,_suggest_message_column:Option<Vec<u16>>}
fn boundary(message:&'static str)->CallbackFailure{CallbackFailure::new(std::io::Error::new(
    std::io::ErrorKind::Unsupported,message))}
fn invalid(message:&str)->CallbackFailure{native_throwable_sdk::illegal_argument_message(Some(
    &message.to_utf16_vec()))}
fn log(level:i32,message:&[u16],original:Option<&CallbackFailure>)->Result<()>{
    let tag="SearchableInfo".to_utf16_vec();
    if let Some(original)=original{
        let view=native_throwable_sdk::borrowed_readout(original).filter(|view|!view.context.is_null())
            .ok_or_else(||original.clone())?;
        unsafe{crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN,level,&tag,message,view)}
            .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
    }else if level==6{crate::native_log_output::error_nullable(crate::native_log_output::MAIN,Some(&tag),Some(message))?;}
    else{crate::native_log_output::warning_nullable(crate::native_log_output::MAIN,Some(&tag),Some(message))?;}
    Ok(())
}
fn catch_message(original:&CallbackFailure)->Result<Option<Vec<u16>>>{
    let view=native_throwable_sdk::borrowed_readout(original).ok_or_else(||original.clone())?;
    let root=unsafe{view.root()}.ok_or_else(||original.clone())?;
    let description=unsafe{root.description.as_ref()}.ok_or_else(||original.clone())?;
    description.nullable_message().map(|message|message.map(<[u16]>::to_vec))
        .map_err(|code|if code==2{native_throwable_sdk::out_of_memory_failure()}else{original.clone()})
}
impl SearchableInfo{
    /// Original getActivityMetaData(Context,ActivityInfo,user). User Context and
    /// PackageManager evaluation precede the actual nullable metadata read.
    pub fn activity_metadata(context:&NativeApplicationContext,activity:&NativeSearchActivity,user:i32)
        ->Result<Option<Arc<Self>>>{
        let user_context=match context.create_package_context_as_user("system",0,user){
            Ok(context)=>context.ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            Err(error) if native_throwable_sdk::has_catch_membership(&error,
                native_throwable_sdk::CatchMembership::NameNotFound)=>{
                log(6,&format!("Couldn't create package context for user {user}").to_utf16_vec(),None)?;
                return Ok(None);
            },Err(error)=>return Err(error),
        };
        let pm=user_context.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        use native_bundle_object_client::{ProjectedMetadataScalar,ProjectedMetadataIntError,Text};
        let key="android.app.searchable";
        let scalar=activity.metadata.iter().find(|value|value.name==key).map_or(
            ProjectedMetadataScalar{present:false,kind:0,bits:0,text:Text{data:std::ptr::null(),length:0}},
            |value|ProjectedMetadataScalar{present:true,kind:value.kind,bits:value.bits,
                text:Text{data:value.text.as_ptr(),length:value.text.len()}});
        let id=native_bundle_object_client::projected_metadata_get_int(key,scalar).map_err(|error|match error{
            ProjectedMetadataIntError::Log(error)=>error,
            ProjectedMetadataIntError::InvalidCarrier(_)=>boundary("ActivityInfo metadata carrier is invalid"),
        })? as u32;
        if id==0{return Ok(None);}
        let application=activity.applicationResources.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let Some(mut xml)=pm.xml_for_resolved_application(&activity.packageName,id,application)
            .map_err(|error|error.into_callback_failure())? else{return Ok(None)};
        let component=Arc::new(ComponentName::new(&activity.packageName,&activity.className));
        let result=Self::parse(&user_context,&mut xml,component)?;
        // close is after a normal inner return (including its caught-null
        // result), not a finally that closes on every unchecked failure.
        xml.close();Ok(result)
    }
    fn parse(context:&NativeApplicationContext,xml:&mut XmlResourceParser,component:Arc<ComponentName>)
        ->Result<Option<Arc<Self>>>{
        let activity_context=match context.create_package_context_resource_only(component.package_name(),
            context.user_id() as i32){
            Ok(Some(context))=>context,
            Ok(None)=>{log(6,&format!("Package not found {}",component.package_name()).to_utf16_vec(),None)?;return Ok(None)},
            Err(error) if native_throwable_sdk::has_catch_membership(&error,native_throwable_sdk::CatchMembership::NameNotFound)=>{
                log(6,&format!("Package not found {}",component.package_name()).to_utf16_vec(),None)?;return Ok(None)
            },
            Err(error) if native_throwable_sdk::has_catch_membership(&error,native_throwable_sdk::CatchMembership::Security)=>{
                log(6,&format!("Can't make context for {}",component.package_name()).to_utf16_vec(),Some(&error))?;return Ok(None)
            },Err(error)=>return Err(error),
        };
        let mut result:Option<Arc<Self>>=None;
        loop{
            let event=match xml.next_event_typed(){
                Ok(event)=>event,
                Err(ClassifiedXmlResourceError::Parser(error))=>{
                    let error=error.into_callback_failure();
                    log(5,&format!("Reading searchable metadata for {}",component.flatten_to_short_string()).to_utf16_vec(),Some(&error))?;
                    return Ok(None);
                },
                Err(ClassifiedXmlResourceError::Resource(error))=>{
                    let error=error.into_callback_failure();
                    if native_throwable_sdk::has_catch_membership(&error,native_throwable_sdk::CatchMembership::IOException){
                        log(5,&format!("Reading searchable metadata for {}",component.flatten_to_short_string()).to_utf16_vec(),Some(&error))?;
                        return Ok(None);
                    }
                    return Err(error);
                }
            };
            if event.event_type==1{break;}
            if event.event_type!=2{continue;}
            let action=match event.name.as_deref(){
                Some("searchable")=>false,
                Some("actionkey")=>{if result.is_none(){return Ok(None);}true},
                _=>continue,
            };
            let value=if action{
                Self::action_key(&activity_context,xml).and_then(|key|{
                    let info=result.as_ref().expect("enclosing searchable exists");
                    let map={let mut keys=info.action_keys.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        keys.get_or_insert_with(||Arc::new(IntegerMap::new())).clone()};
                    #[cfg(native_framework_libcore)]
                    let boxed=crate::native_integer::value_of_reference(key.key_code)?;
                    #[cfg(not(native_framework_libcore))]
                    let boxed=native_integer_client::value_of(key.key_code)?;
                    let value=unsafe { Reference::from_raw_parts(Arc::into_raw(key.clone()).cast(),retain_action,release_action) };
                    unsafe{map.put(&boxed,key.key_code,&value)?;}
                    Ok(None)
                })
            }else{Self::construct(&activity_context,xml,component.clone()).map(Some)};
            match value{
                Ok(Some(value))=>result=Some(value),Ok(None)=>{},
                Err(error) if native_throwable_sdk::has_catch_membership(&error,native_throwable_sdk::CatchMembership::IllegalArgument)=>{
                    let mut message=format!("{} for {}: ",if action{"Invalid action key"}else{"Invalid searchable metadata"},
                        component.flatten_to_short_string()).to_utf16_vec();
                    message.extend(catch_message(&error)?.unwrap_or_else(||"null".to_utf16_vec()));
                    log(5,&message,None)?;return Ok(None);
                },Err(error)=>return Err(error),
            }
        }
        Ok(result)
    }
    fn construct(context:&NativeApplicationContext,xml:&mut XmlResourceParser,component:Arc<ComponentName>)->Result<Arc<Self>>{
        let mut a=context.obtain_styled_attributes_xml_original(xml,&r::SEARCHABLE)?;
        let search_mode=a.get_int(r::SEARCHABLE_SEARCHMODE,0)?;
        let label=a.get_resource_id_classified(r::SEARCHABLE_LABEL,0)?;
        let hint=a.get_resource_id_classified(r::SEARCHABLE_HINT,0)?;
        let icon=a.get_resource_id_classified(r::SEARCHABLE_ICON,0)?;
        let search_button_text=a.get_resource_id_classified(r::SEARCHABLE_SEARCHBUTTONTEXT,0)?;
        let input_type=a.get_int(r::SEARCHABLE_INPUTTYPE,1)?;
        let ime_options=a.get_int(r::SEARCHABLE_IMEOPTIONS,2)?;
        let include_in_global_search=a.get_boolean_classified(r::SEARCHABLE_INCLUDEINGLOBALSEARCH,false)?;
        let query_after_zero_results=a.get_boolean_classified(r::SEARCHABLE_QUERYAFTERZERORESULTS,false)?;
        let auto_url_detect=a.get_boolean_classified(r::SEARCHABLE_AUTOURLDETECT,false)?;
        let settings_description=a.get_resource_id_classified(r::SEARCHABLE_SEARCHSETTINGSDESCRIPTION,0)?;
        let suggest_authority=a.get_string_units_classified(r::SEARCHABLE_SEARCHSUGGESTAUTHORITY)?;
        let suggest_path=a.get_string_units_classified(r::SEARCHABLE_SEARCHSUGGESTPATH)?;
        let suggest_selection=a.get_string_units_classified(r::SEARCHABLE_SEARCHSUGGESTSELECTION)?;
        let suggest_intent_action=a.get_string_units_classified(r::SEARCHABLE_SEARCHSUGGESTINTENTACTION)?;
        let suggest_intent_data=a.get_string_units_classified(r::SEARCHABLE_SEARCHSUGGESTINTENTDATA)?;
        let suggest_threshold=a.get_int(r::SEARCHABLE_SEARCHSUGGESTTHRESHOLD,0)?;
        let voice_mode=a.get_int(r::SEARCHABLE_VOICESEARCHMODE,0)?;
        let voice_language_model=a.get_resource_id_classified(r::SEARCHABLE_VOICELANGUAGEMODEL,0)?;
        let voice_prompt=a.get_resource_id_classified(r::SEARCHABLE_VOICEPROMPTTEXT,0)?;
        let voice_language=a.get_resource_id_classified(r::SEARCHABLE_VOICELANGUAGE,0)?;
        let voice_max_results=a.get_int(r::SEARCHABLE_VOICEMAXRESULTS,0)?;
        a.recycle_classified()?;
        let suggest_provider_package=if let Some(authority)=suggest_authority.as_deref(){
            let authority=String::from_utf16(authority).map_err(|_|boundary("non-scalar provider authority at existing PM transport"))?;
            let pm=context.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            pm.resolve_content_provider(Some(&authority),0x1000_0000)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?.map(|info|info.packageName)
        }else{None};
        if label==0{return Err(invalid("Search label must be a resource reference."));}
        Ok(Arc::new(Self{search_activity:component,_search_mode:search_mode,_label:label,_hint:hint,_icon:icon,
            _search_button_text:search_button_text,_input_type:input_type,_ime_options:ime_options,
            include_in_global_search,_query_after_zero_results:query_after_zero_results,_auto_url_detect:auto_url_detect,
            _settings_description:settings_description,_suggest_authority:suggest_authority,_suggest_path:suggest_path,
            _suggest_selection:suggest_selection,_suggest_intent_action:suggest_intent_action,
            _suggest_intent_data:suggest_intent_data,_suggest_threshold:suggest_threshold,_voice_mode:voice_mode,
            _voice_language_model:voice_language_model,_voice_prompt:voice_prompt,_voice_language:voice_language,
            _voice_max_results:voice_max_results,_suggest_provider_package:suggest_provider_package,
            action_keys:Mutex::new(None)}))
    }
    fn action_key(context:&NativeApplicationContext,xml:&mut XmlResourceParser)->Result<Arc<ActionKeyInfo>>{
        let mut a=context.obtain_styled_attributes_xml_original(xml,&r::SEARCHABLEACTIONKEY)?;
        let key_code=a.get_int(r::SEARCHABLEACTIONKEY_KEYCODE,0)?;
        let query_message=a.get_string_units_classified(r::SEARCHABLEACTIONKEY_QUERYACTIONMSG)?;
        let suggest_message=a.get_string_units_classified(r::SEARCHABLEACTIONKEY_SUGGESTACTIONMSG)?;
        let suggest_message_column=a.get_string_units_classified(r::SEARCHABLEACTIONKEY_SUGGESTACTIONMSGCOLUMN)?;
        a.recycle_classified()?;
        if key_code==0{return Err(invalid("No keycode."));}
        if query_message.is_none()&&suggest_message.is_none()&&suggest_message_column.is_none(){
            return Err(invalid("No message information."));
        }
        Ok(Arc::new(ActionKeyInfo{key_code,_query_message:query_message,_suggest_message:suggest_message,
            _suggest_message_column:suggest_message_column}))
    }
    /// Same original object in Core ArrayList, not another serialized Info value.
    pub fn reference(self:&Arc<Self>)->Reference{unsafe { Reference::from_raw_parts(Arc::into_raw(self.clone()).cast(),retain,release) }}
}
// API: M:android.app.SearchableInfo#getSearchActivity()
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<SearchableInfo>());}
// API: M:android.app.SearchableInfo#getSearchActivity()
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<SearchableInfo>()));}
// API: M:java.util.Map#put(K,V)
unsafe extern "C" fn retain_action(data:*const c_void){Arc::increment_strong_count(data.cast::<ActionKeyInfo>());}
// API: M:java.util.Map#put(K,V)
unsafe extern "C" fn release_action(data:*const c_void){drop(Arc::from_raw(data.cast::<ActionKeyInfo>()));}

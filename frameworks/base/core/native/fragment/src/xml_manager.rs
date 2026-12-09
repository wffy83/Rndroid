// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/app/FragmentManager.java
//   Copyright (C) 2010 The Android Open Source Project

//! Original FragmentManagerImpl XML construction and live state dispatch.
//! Only its original Core ArrayList / Frame SparseArray own those collections.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{ActivityHost,FragmentHostCallback,FragmentManager,loader_boundary};
use crate::native_fragment::object::{Fragment,Host};
use native_application_abi::SharedReference;
use native_handler_runtime::CallbackFailure;
use crate::native_layout_inflater::{Factory2Transport,InflatedViewReference};
use native_system_resources_client::{XmlParserSdkView,XmlResourceParser};
use crate::native_view::object_abi::ConstructorContext;
use std::sync::{Arc,Weak};
type Result<T>=std::result::Result<T,CallbackFailure>;
fn illegal(message:Vec<u16>)->CallbackFailure{native_throwable_sdk::illegal_argument_message(Some(&message))}
fn resource_failure(mut error:native_system_resources_client::ResourceReadError)->CallbackFailure{
    match error.original.take(){
        Some(original)=>native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None=>CallbackFailure::new(error),
    }
}
fn parse_attributes(attributes:&XmlParserSdkView)->Result<XmlResourceParser>{
    XmlResourceParser::from_sdk_view(attributes.clone())
        .map_err(|_|loader_boundary("Fragment same XmlBlock parser"))
}
pub(super) struct Factory{pub(super) manager:Weak<FragmentManager>}
impl Factory2Transport for Factory{
    fn retain_source(self: Arc<Self>) -> Result<Option<SharedReference>>{
        let manager=self.manager.upgrade().ok_or_else(||loader_boundary("expired Fragment Factory2"))?;
        let parent=manager.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).parent.clone();
        if let Some(parent)=parent{
            let parent=parent.upgrade().ok_or_else(||loader_boundary("expired parent Fragment"))?;
            let parent = crate::native_fragment::sdk_owner::reference(parent)?;
            Ok(Some(unsafe { SharedReference::from_owned(parent) }))
        }else{
            let host=manager.host()?;
            let context=host.context()?;
            let actual=unsafe{crate::native_view::constructor_context::arguments(&context)}?;
            Ok(Some(unsafe { SharedReference::from_owned(actual.active_owner) }))
        }
    }
    unsafe fn on_create_view(&self,parent:Option<&crate::native_view::object_abi::View<'_>>,name:&[u16],context:&ConstructorContext,
        attributes:&XmlParserSdkView)->Result<Option<InflatedViewReference>>{
        self.manager.upgrade().ok_or_else(||loader_boundary("expired Fragment Factory2"))?
            .on_create_view(parent,name,context,attributes)
    }
}
impl FragmentManager{
    pub(super) fn host(&self)->Result<Arc<dyn Host>>{
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).host.as_ref()
            .and_then(Weak::upgrade).ok_or_else(||loader_boundary("expired original FragmentHostCallback"))
    }
    pub(super) fn find_transaction_container(&self, id: i32) -> Result<Option<crate::native_view::ViewReference>> {
        let parent = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).parent.clone();
        let Some(parent) = parent else { return self.host()?.find_container(id); };
        let view = parent.upgrade().ok_or_else(|| loader_boundary("expired parent Fragment"))?
            .rooted_view()?.ok_or_else(|| native_throwable_sdk::illegal_state_message(Some(
                crate::native_view::declaration_name!("Fragment does not have a view"))))?;
        view.find_view_by_id(id)
    }
    /// Original child attachController uses the SAME host/Handler, not another
    /// Activity host or LoaderManager map.
    pub(super) fn attach_child(&self,host:&Arc<dyn Host>,parent:&Arc<Fragment>)->Result<()>{
        {
            let mut fields=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.host=Some(Arc::downgrade(host));fields.container=Some(Arc::downgrade(host));
            fields.parent=Some(Arc::downgrade(parent));
        }
        let old_behavior=host.target_sdk()?<=25;
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .allow_old_reentrant_behavior=old_behavior;
        Ok(())
    }
    pub(super) fn private_factory(&self)->Result<crate::native_layout_inflater::ActivityFactory2Binding>{
        let source=self.factory.clone().retain_source()?.ok_or_else(||loader_boundary("Fragment factory source"))?;
        Ok(crate::native_layout_inflater::Factory2Reference::from_activity_transport(self.factory.clone(),source).inward_binding())
    }
    pub(super) fn fragment_at(&self,active:bool,index:i32)->Result<Option<Arc<Fragment>>>{
        let value=if active{
            let active=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).active.clone();
            active.map(|active|active.value_at(index)).transpose()?.flatten()
                .map(|value|unsafe{crate::native_fragment::sdk_owner::inward_acquire(value.as_reference())}).transpose()?
        }else{
            let added=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added.clone();
            added.get(index)?.map(|value|unsafe{crate::native_fragment::sdk_owner::inward_acquire(value.as_reference())}).transpose()?
        };
        Ok(value)
    }
    fn find(&self,id:Option<i32>,tag:Option<&[u16]>)->Result<Option<Arc<Fragment>>>{
        let added=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added.clone();
        for index in (0..added.size()).rev(){
            if let Some(fragment)=self.fragment_at(false,index)?{
                let fields=fragment.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let matches=id.map_or_else(||fields.tag.as_ref().map(|value|value.as_slice())==tag,
                    |id|fields.fragment_id==id);
                drop(fields);if matches{return Ok(Some(fragment));}
            }
        }
        let active=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).active.clone();
        if let Some(active)=active{
            for index in (0..active.size()).rev(){
                if let Some(fragment)=self.fragment_at(true,index as i32)?{
                    let fields=fragment.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    let matches=id.map_or_else(||fields.tag.as_ref().map(|value|value.as_slice())==tag,
                        |id|fields.fragment_id==id);
                    drop(fields);if matches{return Ok(Some(fragment));}
                }
            }
        }
        Ok(None)
    }
    unsafe fn make_active(&self,fragment:&Arc<Fragment>)->Result<()>{
        if fragment.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).index>=0{return Ok(());}
        let index={
            let mut fields=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let index=fields.next_fragment_index;fields.next_fragment_index=index.wrapping_add(1);
            index
        };
        self.assign_fragment_index(fragment,index);
        let active={
            let mut fields=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.active.get_or_insert_with(||Arc::new(crate::native_sparse_array::ResidentSparseArray::new())).clone()
        };
        let object=crate::native_fragment::sdk_owner::inward_reference(fragment.clone());
        // Frame issues/retire this typed Fragment carrier; its own original
        // fields retain any real captured declarations. The object is not code.
        active.put(index,&object)
    }
    pub(super) fn assign_fragment_index(&self, fragment: &Arc<Fragment>, index: i32) {
        let parent = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).parent.clone();
        let who = if let Some(parent) = parent.and_then(|parent| parent.upgrade()) {
            let parent = parent.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).who.clone();
            let mut who = parent.unwrap_or_else(|| "null".to_utf16_vec());
            who.extend(format!(":{index}").encode_utf16());
            who
        } else { format!("android:fragment:{index}").to_utf16_vec() };
        let mut fields = fragment.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.index = index;
        fields.who = Some(who);
    }
    pub(super) unsafe fn add_fragment(&self,fragment:&Arc<Fragment>,move_now:bool)->Result<()>{
        self.make_active(fragment)?;
        let detached=fragment.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).detached;
        if !detached{
            let added=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).added.clone();
            let contains=added.index_of(&mut |value|{
                value.map(|value|crate::native_fragment::sdk_owner::inward_acquire(value.as_reference())
                    .map(|value|Arc::ptr_eq(&value,fragment))).transpose().map(|value|value.unwrap_or(false))
            })? >=0;
            if contains{
                let mut message="Fragment already added: ".to_utf16_vec();
                message.extend(fragment.diagnostic_text());
                return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
            }
            {
                let _monitor=added.monitor().enter();
                let object=crate::native_fragment::sdk_owner::inward_reference(fragment.clone());
                added.add(Some(native_core_oj::native_array_list::Element::new(object.clone())))?;
            }
            let affects_menu = {
                let mut fields = fragment.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.added = true;
                fields.removing = false;
                fields.has_menu && fields.menu_visible
            };
            if affects_menu {
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).need_menu_invalidate = true;
            }
            if move_now{
                let next=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_state;
                fragment.move_to(next)?;
            }
        }
        Ok(())
    }
    pub(super) unsafe fn move_state(&self,next:i32,always:bool)->Result<()>{
        let (active,added)={
            let mut fields=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.host.is_none()&&next!=0{return Err(native_throwable_sdk::illegal_state_message(Some(super::NO_ACTIVITY)));}
            if !always&&fields.current_state==next{return Ok(());}
            fields.current_state=next;(fields.active.clone(),fields.added.clone())
        };
        let Some(active)=active else{return Ok(())};
        let count=added.size();
        for index in 0..count{
            if let Some(value)=added.get(index)?{
                let fragment=crate::native_fragment::sdk_owner::inward_acquire(value.as_reference())?;
                fragment.move_to(next)?;
                if next == 0 && !fragment.is_retaining() {
                    self.make_inactive(&fragment)?;
                }
            }
        }
        let count=active.size();
        for index in 0..count{
            if let Some(fragment)=self.fragment_at(true,index as i32)?{
                let should_move={let fields=fragment.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.removing||fields.detached};
                if should_move {
                    fragment.move_to(next)?;
                    if next == 0 && !fragment.is_retaining() {
                        self.make_inactive(&fragment)?;
                    }
                }
            }
        }
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).have_pending_deferred_start {
            return Err(loader_boundary("Fragment pending deferred-start transaction"));
        }
        self.dispatch_pending_menu_invalidation()
    }
    pub(super) fn make_inactive(&self,fragment:&Arc<Fragment>)->Result<()>{
        let (index,who)={let fields=fragment.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.index,fields.who.clone())};
        if index<0{return Ok(());}
        let active=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).active.clone()
            .ok_or_else(||loader_boundary("active Fragment lost original SparseArray"))?;
        active.put_null(index)?;
        self.host()?.inactivate_fragment(who.as_deref())?;
        fragment.init_state();Ok(())
    }
    /// Original Factory2 handling for the actual XML fragment tag. Other names
    /// return real null so their original next factory/constructor still runs.
    /// # Safety
    /// For fragment handling, run on this factory's original synchronous owner.
    /// Retain this invocation's Context/parser, any supplied parent and the same
    /// Activity/Fragment component sources through virtual calls and failing return.
    pub unsafe fn on_create_view(&self,parent:Option<&crate::native_view::object_abi::View<'_>>,name:&[u16],context:&ConstructorContext,
        attributes:&XmlParserSdkView)->Result<Option<InflatedViewReference>>{
        if !name.iter().copied().eq("fragment".encode_utf16()){return Ok(None);}
        let mut parser=parse_attributes(attributes)?;
        let class_attribute=parser.attributes_classified().map_err(resource_failure)?.into_iter()
            .find(|attribute|attribute.namespace.is_none()&&attribute.name=="class")
            .map(|attribute|attribute.value_classified().map_err(resource_failure)).transpose()?.flatten();
        let active=crate::native_view::constructor_context::arguments(context)?;
        let theme=active.context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut values=theme.obtain_styled_attributes_xml_classified(&mut parser,&crate::native_fragment::r::FRAGMENT,0,0)?;
        let name=match class_attribute{
            Some(value)=>Some(value.to_utf16_vec()),
            None=>values.get_string_units_classified(crate::native_fragment::r::FRAGMENT_NAME)?,
        };
        let id=values.get_resource_id_classified(crate::native_fragment::r::FRAGMENT_ID,-1)?;
        let tag=crate::native_system_resources::styled_string(&values,crate::native_fragment::r::FRAGMENT_TAG)?;
        values.recycle_classified()?;
        let container_id=match parent{
            None=>0,
            Some(parent)=>crate::native_view::ViewReference::from_borrowed_reference(parent.as_reference())
                .ok_or_else(||loader_boundary("Fragment XML parent is not original View"))?.allocation()?.get_id()?,
        };
        let name_text=name.as_deref().unwrap_or(&[]);
        if container_id==-1&&id==-1&&tag.is_none(){
            let mut message=parser.position_description()?.unwrap_or_else(||"null".to_utf16_vec());
            message.extend(": Must specify unique android:id, android:tag, or have a parent with an id for ".encode_utf16());
            message.extend(name.as_deref().unwrap_or(&[110,117,108,108]));return Err(illegal(message));
        }
        let mut fragment=if id!=-1{self.find(Some(id),None)?}else{None};
        if fragment.is_none(){if let Some(tag)=tag.as_ref(){fragment=self.find(None,Some(tag.as_slice()))?;}}
        if fragment.is_none()&&container_id!=-1{fragment=self.find(Some(container_id),None)?;}
        let host=self.host()?;
        let fragment=if let Some(fragment)=fragment{
            let in_layout=fragment.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).in_layout;
            if in_layout{
                let mut message=parser.position_description()?.unwrap_or_else(||"null".to_utf16_vec());
                message.extend(format!(": Duplicate id 0x{id:x}, tag ").encode_utf16());
                message.extend(tag.as_ref().map(|tag|tag.as_slice()).unwrap_or(&[110,117,108,108]));
                message.extend(format!(", or parent id 0x{container_id:x} with another fragment for ").encode_utf16());
                message.extend(name.as_deref().unwrap_or(&[110,117,108,108]));return Err(illegal(message));
            }
            let retaining={
                let mut fields=fragment.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.in_layout=true;fields.host=Some(Arc::downgrade(&host));fields.retaining
            };
            if !retaining{fragment.inflate(&host.context()?,attributes)?;}
            fragment
        }else{
            let fragment=host.instantiate_fragment(name_text,context)?;
            let tag=tag.clone();
            {let mut fields=fragment.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.from_layout=true;fields.fragment_id=if id!=0{id}else{container_id};
                fields.container_id=container_id;fields.tag=tag;fields.in_layout=true;
                fields.manager=Some(self.same.clone());
                fields.host=Some(Arc::downgrade(&host));}
            fragment.inflate(&host.context()?,attributes)?;
            self.add_fragment(&fragment,true)?;
            fragment
        };
        let current=self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_state;
        fragment.move_to(if current<1{1}else{current})?;
        let binding=fragment.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        let Some(binding)=binding else{
            let mut message="Fragment ".to_utf16_vec();message.extend(name_text);
            message.extend(" did not create a view.".encode_utf16());
            return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
        };
        let result=binding.rooted()?;
        let view=crate::native_view::ViewReference::from_borrowed_reference(result.borrowed_reference())
            .ok_or_else(||loader_boundary("Fragment returned original View"))?;
        if id!=0{view.view().set_id(id);}
        if view.view().tag_object()?.is_none(){
            // Original setTag uses this XML invocation's local tag, even when
            // the matched Fragment retains a different earlier mTag.
            // Retain the same immutable String data without copying its units.
            let value=tag.map(|tag| {
                crate::native_view::ViewTag::from_string(
                    native_core_oj::native_java_lang_string::value::into_sdk(tag))
            });
            view.view().set_tag(value)?;
        }
        Ok(Some(result))
    }
}
impl<Owner:ActivityHost+'static> Host for FragmentHostCallback<Owner>{
    fn invalidate_options_menu(&self) -> Result<()> {
        self.activity.invalidate_options_menu()
    }
    fn view_state_creator(&self) -> Option<&'static dyn crate::native_abs_saved_state::SavedStateCreator> {
        self.activity.view_state_creator()
    }
    fn handler(&self)->native_handler_runtime::Handler{self.handler.clone()}
    fn context(&self)->Result<ConstructorContext>{self.activity.context()}
    fn target_sdk(&self)->Result<i32>{self.activity.target_sdk()}
    fn layout_inflater(&self)->Result<Arc<crate::native_layout_inflater::LayoutInflater>>{unsafe{self.activity.layout_inflater()}}
    unsafe fn instantiate_fragment(&self,name:&[u16],context:&ConstructorContext)->Result<Arc<Fragment>>{
        self.activity.instantiate_fragment(name,context)
    }
    fn attach_fragment(&self,fragment:&Arc<Fragment>)->Result<()>{self.activity.attach_fragment(fragment)}
    fn find_container(&self, id: i32) -> Result<Option<crate::native_view::ViewReference>> {
        self.activity.find_container(id)
    }
    fn start_loaders(&self,who:&[u16],_start:bool)->Result<()>{
        let found={
            let mut fields=self.loaders.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.all_loader_managers.get_or_insert_with(Vec::new).iter().any(|(key,_)|key==who)
        };
        if found{return Err(loader_boundary("original Fragment LoaderManager doStart/doDestroy"));}
        Ok(())
    }
    fn inactivate_fragment(&self,who:Option<&[u16]>)->Result<()>{
        let found=self.loaders.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .all_loader_managers.as_ref().map_or(false,|values|
                values.iter().any(|(key,_)|Some(key.as_slice())==who));
        if found{return Err(loader_boundary("FragmentHostCallback original LoaderManager inactivation"));}
        Ok(())
    }
}

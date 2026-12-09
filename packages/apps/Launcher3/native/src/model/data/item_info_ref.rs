// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original ItemInfo subtype reference carried by model collections/bind tasks.
//! Cloning is shallow: UI and model keep the SAME row object/bitmap/Intent values.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{item_info::ItemInfo, workspace_item_info::WorkspaceItemInfo,
    folder_info::FolderInfo, launcher_app_widget_info::LauncherAppWidgetInfo, app_info::AppInfo};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub enum ItemInfoRef {
    Workspace(Arc<Mutex<WorkspaceItemInfo>>),
    Folder(Arc<Mutex<FolderInfo>>),
    Widget(Arc<Mutex<LauncherAppWidgetInfo>>),
    App(Arc<Mutex<AppInfo>>),
}
impl ItemInfoRef {
    /// Original concrete buildProto methods on this SAME row. Every virtual
    /// getter/API occurs outside the short row field loan; the result is a new
    /// immutable LauncherAtom message, not another mutable model row.
    pub fn build_proto(&self,parent:Option<&Arc<Mutex<FolderInfo>>>)
        ->Result<Arc<crate::logger::launcher_atom::ItemInfo>,native_handler_runtime::CallbackFailure>{
        use crate::logger::launcher_atom::{Item,ContainerInfo};
        if let Self::Folder(folder)=self{
            // FolderInfo's override builds FolderIcon BEFORE invoking the base
            // default builder. It does not execute ItemInfo.buildProto(parent).
            let cardinality=folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contents.len()as i32;
            let state=folder_label_state(folder);
            let label=if state==9{folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .info.title.clone()}else{None};
            let mut atom=self.default_proto()?;
            atom.item=Some(Item::FolderIcon{cardinality:Some(cardinality),label});
            atom.rank=Some(self.read(|info|info.rank));
            atom.item_attributes.push(folder_label_state(folder));
            let(container,screen,x,y)=self.read(|info|(info.container,info.screen_id,info.cell_x,info.cell_y));
            atom.container_info=Some(ContainerInfo::for_item(container,screen,x,y)?);
            return Ok(Arc::new(atom));
        }
        let mut atom=self.default_proto()?;
        let component=self.target_component()?;
        atom.item=match self.read(|info|info.item_type){
            crate::launcher_settings::ITEM_TYPE_APPLICATION=>{
                let(component,package)=match component.as_ref(){Some(component)=>(Some(component.flatten_to_short_string()?),Some(component.package_name()?)),
                    None=>(None,None)};
                Some(Item::Application{component,package})
            },
            crate::launcher_settings::ITEM_TYPE_DEEP_SHORTCUT=>{
                let(name,id)=match component.as_ref(){Some(component)=>{
                    let name=Some(component.flatten_to_short_string()?);
                    let intent=match self{Self::Workspace(item)=>item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).intent.clone(),
                        Self::App(item)=>item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).intent.clone(),_=>None};
                    let id=intent.as_ref().map(|intent|intent.get_string_extra(Some("shortcut_id"))).transpose()?.flatten();
                    (name,id)},None=>(None,None)};
                Some(Item::Shortcut{name,id})
            },
            crate::launcher_settings::ITEM_TYPE_SHORTCUT=>Some(Item::Shortcut{
                name:component.as_ref().map(|component|component.flatten_to_short_string()).transpose()?,id:None}),
            crate::launcher_settings::ITEM_TYPE_APPWIDGET=>{
                let(component,package)=match component.as_ref(){Some(component)=>(Some(component.flatten_to_short_string()?),Some(component.package_name()?)),
                    None=>(None,None)};
                Some(Item::Widget{component,package,span_x:Some(self.read(|info|info.span_x)),
                    span_y:Some(self.read(|info|info.span_y)),app_widget_id:None,features:None})
            },
            crate::launcher_settings::ITEM_TYPE_TASK=>{
                let(component,index)=match component.as_ref(){Some(component)=>
                    (Some(component.flatten_to_short_string()?),Some(self.read(|info|info.screen_id))),None=>(None,None)};
                Some(Item::Task{package:None,component,index})
            },_=>None,
        };
        if let Some(parent)=parent{
            let(screen,x,y)=self.read(|info|(info.screen_id,info.cell_x,info.cell_y));
            let(container,parent_screen,parent_x,parent_y)={let parent=parent.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (parent.info.container,parent.info.screen_id,parent.info.cell_x,parent.info.cell_y)};
            atom.container_info=Some(ContainerInfo::folder(screen,x,y,container,parent_screen,parent_x,parent_y));
        }else{
            let(container,screen,x,y)=self.read(|info|(info.container,info.screen_id,info.cell_x,info.cell_y));
            let container=ContainerInfo::for_item(container,screen,x,y)?;
            if !container.is_empty(){atom.container_info=Some(container);}
        }
        if let Self::Widget(widget)=self{
            let features=widget.lock().unwrap_or_else(std::sync::PoisonError::into_inner).widget_features;
            // super may have left the oneof unset for CUSTOM_APPWIDGET. The
            // generated getWidget default then becomes a real Widget message.
            match atom.item.as_mut(){Some(Item::Widget{features:slot,..})=>*slot=Some(features),
                _=>atom.item=Some(Item::Widget{span_x:None,span_y:None,app_widget_id:None,
                    package:None,component:None,features:Some(features)})}
            let source=widget.lock().unwrap_or_else(std::sync::PoisonError::into_inner).source_container;
            atom.item_attributes.push(match source{-105=>5,-112=>28,-113=>3,-111=>29,-104=>20,_=>0});
        }
        Ok(Arc::new(atom))
    }
    fn default_proto(&self)->Result<crate::logger::launcher_atom::ItemInfo,native_handler_runtime::CallbackFailure>{
        let mut atom=crate::logger::launcher_atom::ItemInfo::empty();
        let process_user=native_process_priority_client::my_user_handle();
        atom.is_work=Some(process_user!=self.read(|info|info.user));
        let fields=crate::image::class_fields()?;
        fields.settings_cache_statics()?;
        let settings=fields.settings_cache_no_create();
        let kids=match settings{None=>false,Some(settings)=>settings.value(fields.item_info_kids_mode_uri()?.as_ref(),0)?};
        atom.is_kids_mode=Some(kids);
        atom.rank=Some(self.read(|info|info.rank));
        Ok(atom)
    }
    /// Original ItemInfoWithIcon.newIcon on this SAME row, with short field
    /// reads on each side of the actual Drawable factory instead of a lock
    /// or copied model object spanning Android/UI calls.
    pub fn new_icon(&self, context: &native_view_client::ConstructorContext,
        flags: i32)
        -> Result<Arc<crate::icons::fast_bitmap_drawable::FastBitmapDrawable>, native_handler_runtime::CallbackFailure> {
        super::item_info_with_icon::ItemInfoWithIcon::new_icon_from_original(self, context, flags)
    }
    /// Original ItemInfo identity (ItemInfo does not override Object.equals).
    pub fn same_object(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Workspace(a), Self::Workspace(b)) => Arc::ptr_eq(a,b),
            (Self::Folder(a), Self::Folder(b)) => Arc::ptr_eq(a,b),
            (Self::Widget(a), Self::Widget(b)) => Arc::ptr_eq(a,b),
            (Self::App(a), Self::App(b)) => Arc::ptr_eq(a,b),
            _ => false,
        }
    }
    /// Original final ItemInfo.toString and this concrete class's dumpProperties.
    /// Every Android virtual getter is evaluated in its original text order;
    /// no native storage borrow spans the shared Object/Component/User APIs.
    pub fn diagnostic_text(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        let class=match self{Self::Workspace(_)=>"WorkspaceItemInfo",Self::Folder(_)=>"FolderInfo",
            Self::Widget(_)=>"LauncherAppWidgetInfo",Self::App(_)=>"AppInfo"};
        let mut output=format!("{class}(id={}",self.read(|info|info.id)).to_utf16_vec();
        output.extend(" type=".encode_utf16());
        let kind=self.read(|info|info.item_type);
        let kind=match kind{0=>"APP".into(),1=>"SHORTCUT".into(),2=>"FOLDER".into(),4=>"WIDGET".into(),
            5=>"CUSTOMWIDGET".into(),6=>"DEEPSHORTCUT".into(),7=>"TASK".into(),8=>"QSB".into(),
            10=>"APP_PAIR".into(),value=>value.to_string()};
        output.extend(kind.encode_utf16());
        output.extend(" container=".encode_utf16());
        let (container,screen,x,y)=self.read(|info|(info.container,info.screen_id,info.cell_x,info.cell_y));
        output.extend(crate::logger::launcher_atom::ContainerInfo::for_item(container,screen,x,y)?.diagnostic_text()?);
        output.extend(" targetComponent=".encode_utf16());
        append_component(&mut output,self.target_component()?.as_ref())?;
        output.extend(format!(" screen={}",self.read(|info|info.screen_id)).encode_utf16());
        output.extend(format!(" cell({},{})",self.read(|info|info.cell_x),self.read(|info|info.cell_y)).encode_utf16());
        output.extend(format!(" span({},{})",self.read(|info|info.span_x),self.read(|info|info.span_y)).encode_utf16());
        output.extend(format!(" minSpan({},{})",self.read(|info|info.min_span_x),self.read(|info|info.min_span_y)).encode_utf16());
        output.extend(format!(" rank={}",self.read(|info|info.rank)).encode_utf16());
        output.extend(" user=".encode_utf16());
        let user = self.read(|info|info.original_user().clone());
        output.extend(user.to_string_units()?);
        output.extend(" title=".encode_utf16());
        append_nullable(&mut output,self.read(|info|info.title.clone()).as_deref());
        match self{
            Self::App(item)=>{
                output.extend(" componentName=".encode_utf16());
                let component=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).component_name.clone();
                append_component(&mut output,component.as_ref())?;
            },
            Self::Widget(item)=>{
                output.extend(" providerName=".encode_utf16());
                let provider=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).provider_name.clone();
                append_component(&mut output,provider.as_ref())?;
                let id=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).app_widget_id;
                output.extend(format!(" appWidgetId={id}").encode_utf16());
            },
            Self::Folder(item)=>{
                let item=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let state=match item.info.title.as_ref(){None=>"UNLABELED",Some(title) if title.is_empty()=>"EMPTY",
                    Some(_) if item.options&8!=0=>"MANUAL",Some(_)=>"SUGGESTED"};
                output.extend(format!("; labelState={state}").encode_utf16());
            },
            Self::Workspace(_)=>{},
        }
        output.push(b')' as u16);
        Ok(output)
    }
    /// Same concrete getTargetComponent overrides, including a promise/legacy
    /// WorkspaceItemInfo's package-only empty-class fallback.
    pub fn target_component(&self)->Result<Option<native_component_name_sdk::ComponentName>,native_handler_runtime::CallbackFailure>{
        match self{
            Self::App(item)=>Ok(item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).component_name.clone()),
            Self::Widget(item)=>Ok(item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).provider_name.clone()),
            Self::Folder(_)=>self.read(Clone::clone).target_component(None),
            Self::Workspace(item)=>{
                let (info,intent,status)={let item=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    (item.icon_info.info.clone(),item.intent.clone(),item.status)};
                let component=info.target_component(intent.as_ref())?;
                if component.is_none()&&(info.item_type==crate::launcher_settings::ITEM_TYPE_SHORTCUT||status&(
                    super::workspace_item_info::FLAG_SUPPORTS_WEB_UI|super::workspace_item_info::FLAG_AUTOINSTALL_ICON|
                    super::workspace_item_info::FLAG_RESTORED_ICON)!=0){
                    let package=intent.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.get_package()?;
                    package.map(|package|native_component_name_sdk::ComponentName::new(Some(&package),
                        Some(&crate::icons::base_icon_cache::EMPTY_CLASS_NAME.to_utf16_vec()))).transpose()
                }else{Ok(component)}
            },
        }
    }
    /// Short field borrow only. Consumers must finish this projection before
    /// calling a Framework/API, UI callback or another model operation.
    pub fn read<T>(&self, read: impl FnOnce(&ItemInfo) -> T) -> T {
        match self {
            Self::Workspace(item) => read(&item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info),
            Self::Folder(item) => read(&item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info),
            Self::Widget(item) => read(&item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info),
            Self::App(item) => read(&item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info),
        }
    }
    pub fn id(&self) -> i32 { self.read(|info| info.id) }
    /// Same original base-field update on this subtype allocation. As with
    /// read, the borrow cannot span Android calls, callbacks or retirement.
    pub fn write<T>(&self, write: impl FnOnce(&mut ItemInfo) -> T) -> T {
        match self {
            Self::Workspace(item) => write(&mut item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info),
            Self::Folder(item) => write(&mut item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info),
            Self::Widget(item) => write(&mut item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).info),
            Self::App(item) => write(&mut item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info.info),
        }
    }
}
fn folder_label_state(folder:&Arc<Mutex<FolderInfo>>)->i32{
    let folder=folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    match folder.info.title.as_ref(){None=>11,Some(title)if title.is_empty()=>12,
        Some(_)if folder.options&8!=0=>10,Some(_)=>9}
}
fn append_nullable(output:&mut Vec<u16>,text:Option<&[u16]>){
    match text{Some(text)=>output.extend_from_slice(text),None=>output.extend("null".encode_utf16())}
}
fn append_component(output:&mut Vec<u16>,component:Option<&native_component_name_sdk::ComponentName>)
    ->Result<(),native_handler_runtime::CallbackFailure>{
    match component{Some(component)=>output.extend(component.diagnostic_text()?),None=>output.extend("null".encode_utf16())}
    Ok(())
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected LauncherAtom.ContainerInfo messages from launcher_atom.proto.
//! Concrete schema values and their original Java-lite hash/text behavior,
//! not a generic protobuf engine, reflection registry or logging DTO.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Concrete selected schema message; nullable optional fields preserve proto2
/// presence, and the oneof is not a copied ItemInfo model row.
#[derive(Clone)]
pub struct ItemInfo {
    pub item: Option<Item>,
    pub rank: Option<i32>,
    pub is_work: Option<bool>,
    pub container_info: Option<Arc<ContainerInfo>>,
    pub item_attributes: Vec<i32>,
    pub is_kids_mode: Option<bool>,
}
#[derive(Clone)]
pub enum Item {
    Application { package: Option<Vec<u16>>, component: Option<Vec<u16>> },
    Task { package: Option<Vec<u16>>, component: Option<Vec<u16>>, index: Option<i32> },
    Shortcut { name: Option<Vec<u16>>, id: Option<Vec<u16>> },
    Widget { span_x: Option<i32>, span_y: Option<i32>, app_widget_id: Option<i32>,
        package: Option<Vec<u16>>, component: Option<Vec<u16>>, features: Option<i32> },
    FolderIcon { cardinality: Option<i32>, label:Option<Vec<u16>> },
}
impl ItemInfo {
    pub fn empty() -> Self { Self { item: None, rank: None, is_work: None,
        container_info: None, item_attributes: Vec::new(), is_kids_mode: None } }
    /// AppEventProducer.getContainer uses Widget's original default 1×1 even
    /// when the oneof is an application/task/shortcut rather than a Widget.
    pub fn prediction_location(&self) -> Vec<u16> {
        let (span_x, span_y) = match &self.item {
            Some(Item::Widget { span_x, span_y, .. }) => (span_x.unwrap_or(1), span_y.unwrap_or(1)),
            _ => (1, 1),
        };
        self.container_info.as_ref().map_or_else(Vec::new,
            |container| container.prediction_location(span_x, span_y))
    }
    /// Original PredictionHelper.isTrackedForHotseatPrediction(LauncherAtom.ItemInfo).
    pub fn is_tracked_for_hotseat_prediction(&self) -> bool {
        self.container_info.as_ref().map_or(false, |container| match container.container {
            Container::Hotseat { .. } => true,
            Container::Workspace { page_index, .. } | Container::WorkspacePage { page_index } => page_index == 0,
            _ => false,
        })
    }
    /// Original PredictionHelper.isTrackedForWidgetPrediction(LauncherAtom.ItemInfo).
    pub fn is_tracked_for_widget_prediction(&self) -> bool {
        matches!(self.item, Some(Item::Widget { .. }))
            && self.container_info.as_ref().map_or(false, |container| {
                matches!(container.container, Container::Workspace { .. } | Container::WorkspacePage { .. })
            })
    }
    pub fn item_case(&self)->i32{match self.item{
        None=>0,Some(Item::Application{..})=>1,Some(Item::Task{..})=>2,
        Some(Item::Shortcut{..})=>3,Some(Item::Widget{..})=>4,Some(Item::FolderIcon{..})=>9,
    }}
    pub fn hash_code(&self)->i32{
        let mut hash=0;
        if self.item_case()<=4{if let Some(item)=&self.item{hash=fold(hash,item.hash_code());}}
        hash=fold(hash,self.rank.unwrap_or(0));
        hash=fold(hash,boolean_hash(self.is_work.unwrap_or(false)));
        hash=fold(hash,self.container_info.as_ref().map_or(37,|container|container.hash_code()));
        if let Some(item@Item::FolderIcon{..})=&self.item{hash=fold(hash,item.hash_code());}
        // Original IntArrayList.hashCode, not a Rust Hash value.
        hash=fold(hash,self.item_attributes.iter().fold(1i32,|hash,value|
            hash.wrapping_mul(31).wrapping_add(*value)));
        hash=fold(hash,boolean_hash(self.is_kids_mode.unwrap_or(false)));
        fold(hash,empty_unknown_fields_hash())
    }
    pub fn diagnostic_text(&self)->Result<Vec<u16>,CallbackFailure>{
        let mut text="# ".to_utf16_vec();
        text.extend(native_object_sdk::default_to_string(
            "com.android.launcher3.logger.LauncherAtom$ItemInfo",self.hash_code())?);
        // Actual MessageLiteToString getter order, not schema/tag order.
        if let Some(item@Item::Application{..})=&self.item{item.text(&mut text,0)?;}
        if let Some(container)=&self.container_info{message(&mut text,0,"container_info",|text|
            container.text_body(text,2))?;}
        if let Some(item@Item::FolderIcon{..})=&self.item{item.text(&mut text,0)?;}
        if let Some(value)=self.is_kids_mode{scalar(&mut text,0,"is_kids_mode",value);}
        if let Some(value)=self.is_work{scalar(&mut text,0,"is_work",value);}
        for attribute in &self.item_attributes{enum_attribute(&mut text,0,*attribute)?;}
        if let Some(value)=self.rank{scalar(&mut text,0,"rank",value);}
        if let Some(item@Item::Shortcut{..})=&self.item{item.text(&mut text,0)?;}
        if let Some(item@Item::Task{..})=&self.item{item.text(&mut text,0)?;}
        if let Some(item@Item::Widget{..})=&self.item{item.text(&mut text,0)?;}
        Ok(text)
    }
    pub fn package_name(&self)->Option<&[u16]>{match &self.item{
        Some(Item::Application{package,..}|Item::Task{package,..}|Item::Widget{package,..})=>Some(package.as_deref().unwrap_or(&[])),
        Some(Item::Shortcut{name,..})=>Some(name.as_deref().unwrap_or(&[])),_=>None,
    }}
    pub fn component_name(&self)->Option<&[u16]>{match &self.item{
        Some(Item::Application{component,..}|Item::Task{component,..}|Item::Widget{component,..})=>Some(component.as_deref().unwrap_or(&[])),
        Some(Item::Shortcut{name,..})=>Some(name.as_deref().unwrap_or(&[])),_=>None,
    }}
    pub fn widget_spans(&self)->[i32;2]{match &self.item{
        Some(Item::Widget{span_x,span_y,..})=>[span_x.unwrap_or(1),span_y.unwrap_or(1)],_=>[1,1],
    }}
    pub fn features(&self)->i32{match self.item{Some(Item::Widget{features,..})=>features.unwrap_or(0),_=>0}}
    pub fn cardinality(&self)->i32{
        // getCardinality switches on the container before consulting the
        // FolderIcon default message. This selected container's own field is
        // unset, even if a FolderIcon happens to be the ItemInfo oneof.
        if self.container_info.as_ref().map_or(false,|container|
            matches!(container.container,Container::PredictedHotseat{..})){return 0;}
        match self.item{Some(Item::FolderIcon{cardinality,..})=>cardinality.unwrap_or(0),_=>0}
    }
    pub fn page_id(&self)->i32{match self.item{Some(Item::Task{index,..})=>index.unwrap_or(0),
        _=>self.container_info.as_ref().map_or(-2,|container|container.page_id())}}
    pub fn attributes_bytes(&self)->Vec<u8>{
        let mut bytes=Vec::new();for value in &self.item_attributes{
            bytes.push(8);let mut value=i64::from(*value)as u64;
            while value>=128{bytes.push(value as u8|128);value>>=7;}bytes.push(value as u8);
        }bytes
    }
}

pub struct ContainerInfo{container:Container}
enum Container{
    Empty,
    Workspace{page_index:i32,grid_x:i32,grid_y:i32},
    WorkspacePage{page_index:i32},
    Hotseat{index:i32},
    PredictedHotseat{index:i32},
    Folder{page_index:i32,grid_x:i32,grid_y:i32,parent:FolderParent},
    EmptyMessage(&'static str),
}
#[derive(Clone,Copy)]
enum FolderParent{Empty,Workspace{page:i32,x:i32,y:i32},Hotseat{index:i32}}
impl ContainerInfo{
    /// Original new WorkspaceContainer.Builder().setPageIndex only: the
    /// default -1 grid values participate in getters/hash, not field presence.
    pub fn workspace_page(page_index:i32)->Arc<Self>{Arc::new(Self{container:Container::WorkspacePage{page_index}})}
    pub(crate) fn empty()->Self{Self{container:Container::Empty}}
    pub fn is_empty(&self)->bool{matches!(self.container,Container::Empty)}
    pub fn folder(screen:i32,x:i32,y:i32,parent_container:i32,parent_screen:i32,parent_x:i32,parent_y:i32)->Arc<Self>{
        let parent=match parent_container{-101|-103=>FolderParent::Hotseat{index:parent_screen},
            -100=>FolderParent::Workspace{page:parent_screen,x:parent_x,y:parent_y},_=>FolderParent::Empty};
        Arc::new(Self{container:Container::Folder{page_index:screen,grid_x:x,grid_y:y,parent}})
    }
    pub fn grid(&self,parent:bool)->[i32;2]{match self.container{
        Container::Workspace{grid_x,grid_y,..}=>[grid_x,grid_y],
        Container::Folder{grid_x,grid_y,parent:outer,..}=>if !parent{[grid_x,grid_y]}else{
            match outer{FolderParent::Workspace{x,y,..}=>[x,y],_=>[-1,-1]}},_=>[-1,-1],
    }}
    pub fn page_id(&self)->i32{match self.container{
        Container::Workspace{page_index,..}|Container::WorkspacePage{page_index}|Container::Folder{page_index,..}=>page_index,
        Container::Hotseat{index}|Container::PredictedHotseat{index}=>index,_=>-2,
    }}
    pub fn parent_page_id(&self)->i32{match self.container{
        Container::Folder{parent:FolderParent::Workspace{page,..},..}=>page,
        Container::Folder{parent:FolderParent::Hotseat{index},..}=>index,
        Container::Workspace{page_index,..}|Container::WorkspacePage{page_index}=>page_index,_=>-2,
    }}
    pub fn hierarchy(&self)->i32{match self.container{
        Container::Empty=>0,Container::Workspace{..}|Container::WorkspacePage{..}=>1,Container::Hotseat{..}=>2,
        Container::Folder{parent,..}=>100+match parent{FolderParent::Empty=>0,FolderParent::Workspace{..}=>4,FolderParent::Hotseat{..}=>5},
        Container::PredictedHotseat{..}=>10,Container::EmptyMessage(name)=>match name{
            "all_apps_container"=>400,"widgets_container"=>5,"prediction_container"=>6,
            "shortcuts_container"=>8,"settings_container"=>9,"task_switcher_container"=>11,
            "wallpapers_container"=>13,"extended_containers"=>300,_=>0},
    }}
    fn prediction_location(&self, span_x: i32, span_y: i32) -> Vec<u16> {
        match &self.container {
            Container::Workspace { page_index, grid_x, grid_y } =>
                format!("workspace/{page_index}/[{grid_x},{grid_y}]/[{span_x},{span_y}]").to_utf16_vec(),
            Container::WorkspacePage{page_index}=>format!("workspace/{page_index}/[-1,-1]/[{span_x},{span_y}]").to_utf16_vec(),
            Container::Hotseat { index } => format!("hotseat/{index}/[{index},0]/[1,1]").to_utf16_vec(),
            Container::PredictedHotseat { .. } => "predictions/hotseat".to_utf16_vec(),
            Container::EmptyMessage("task_switcher_container") => "task-switcher".to_utf16_vec(),
            Container::EmptyMessage("all_apps_container") => "all-apps".to_utf16_vec(),
            Container::EmptyMessage("prediction_container") => "predictions".to_utf16_vec(),
            Container::EmptyMessage("shortcuts_container") => "deep-shortcuts".to_utf16_vec(),
            Container::Folder { parent, .. } => match parent {
                FolderParent::Workspace { page, x, y } =>
                    format!("folder/workspace/{page}/[{x},{y}]/[1,1]").to_utf16_vec(),
                FolderParent::Hotseat { index } =>
                    format!("folder/hotseat/{index}/[{index},0]/[1,1]").to_utf16_vec(),
                FolderParent::Empty => "folder".to_utf16_vec(),
            },
            Container::EmptyMessage("search_result_container") => "search-results".to_utf16_vec(),
            _ => Vec::new(),
        }
    }
    /// Original ItemInfo.getContainerInfo. Each builder path is a fresh
    /// message; only the original getDefaultInstance uses the class's singleton.
    pub fn for_item(container:i32,screen:i32,x:i32,y:i32)->Result<Arc<Self>,CallbackFailure>{
        let value=match container{
            -100=>Container::Workspace{page_index:screen,grid_x:x,grid_y:y},
            -101=>Container::Hotseat{index:screen},
            -103=>Container::PredictedHotseat{index:screen},
            -104=>Container::EmptyMessage("all_apps_container"),
            -105=>Container::EmptyMessage("widgets_container"),
            -102=>Container::EmptyMessage("prediction_container"),
            -107=>Container::EmptyMessage("shortcuts_container"),
            -108=>Container::EmptyMessage("settings_container"),
            -109=>Container::EmptyMessage("task_switcher_container"),
            -114=>Container::EmptyMessage("wallpapers_container"),
            value if value<=-200=>Container::EmptyMessage("extended_containers"),
            _=>return Ok(crate::image::class_fields()?.launcher_atom_default_container_info()),
        };
        Ok(Arc::new(Self{container:value}))
    }
    /// GeneratedMessageLite.hashCode delegates to MessageSchema. Concrete
    /// declared scalar fields are folded in tag order even when absent;
    /// oneof messages are folded only for the selected case. These messages
    /// come from builders, so UnknownFieldSetLite is the real empty instance.
    pub fn hash_code(&self)->i32{
        let nested=match self.container{
            Container::Empty=>return empty_unknown_fields_hash(),
            Container::Workspace{page_index,grid_x,grid_y}=>
                fold(fold(fold(page_index,grid_x),grid_y),empty_unknown_fields_hash()),
            Container::WorkspacePage{page_index}=>fold(fold(fold(page_index,-1),-1),empty_unknown_fields_hash()),
            Container::Hotseat{index}=>fold(index,empty_unknown_fields_hash()),
            // Cardinality is absent, but the original scalar field's stored
            // default participates in MessageSchema.hashCode before unknowns.
            Container::PredictedHotseat{index}=>fold(fold(index,0),empty_unknown_fields_hash()),
            Container::Folder{page_index,grid_x,grid_y,parent}=>{
                let mut hash=fold(fold(page_index,grid_x),grid_y);
                match parent{FolderParent::Empty=>{},FolderParent::Workspace{page,x,y}=>
                    hash=fold(hash,fold(fold(fold(page,x),y),empty_unknown_fields_hash())),
                    FolderParent::Hotseat{index}=>hash=fold(hash,fold(index,empty_unknown_fields_hash()))}
                fold(hash,empty_unknown_fields_hash())
            },
            // Wallpapers has one unset int32; all other selected empty
            // messages have only absent oneofs/no fields. Both start at zero.
            Container::EmptyMessage(_)=>empty_unknown_fields_hash(),
        };
        fold(nested,empty_unknown_fields_hash())
    }
    /// Original MessageLiteToString selected getters in lexicographic order.
    /// The leading Object text uses this message's REAL virtual hashCode,
    /// through the shared CoreOj Object implementation, not an APP pointer.
    pub fn diagnostic_text(&self)->Result<Vec<u16>,CallbackFailure>{
        let mut text="# ".to_utf16_vec();
        text.extend(native_object_sdk::default_to_string(
            "com.android.launcher3.logger.LauncherAtom$ContainerInfo",self.hash_code())?);
        self.text_body(&mut text,0)?;
        Ok(text)
    }
    fn text_body(&self,text:&mut Vec<u16>,indent:usize)->Result<(),CallbackFailure>{
        match self.container{
            Container::Empty=>{},
            Container::Workspace{page_index,grid_x,grid_y}=>message(text,indent,"workspace",|text|{
                scalar(text,indent+2,"grid_x",grid_x);scalar(text,indent+2,"grid_y",grid_y);
                scalar(text,indent+2,"page_index",page_index);Ok(())})?,
            Container::WorkspacePage{page_index}=>message(text,indent,"workspace",|text|{
                scalar(text,indent+2,"page_index",page_index);Ok(())})?,
            Container::Hotseat{index}=>message(text,indent,"hotseat",|text|{scalar(text,indent+2,"index",index);Ok(())})?,
            Container::PredictedHotseat{index}=>message(text,indent,"predicted_hotseat_container",|text|{
                scalar(text,indent+2,"index",index);Ok(())})?,
            Container::Folder{page_index,grid_x,grid_y,parent}=>message(text,indent,"folder",|text|{
                scalar(text,indent+2,"grid_x",grid_x);scalar(text,indent+2,"grid_y",grid_y);
                if let FolderParent::Hotseat{index}=parent{message(text,indent+2,"hotseat",|text|{
                    scalar(text,indent+4,"index",index);Ok(())})?;}
                scalar(text,indent+2,"page_index",page_index);
                if let FolderParent::Workspace{page,x,y}=parent{message(text,indent+2,"workspace",|text|{
                    scalar(text,indent+4,"grid_x",x);scalar(text,indent+4,"grid_y",y);scalar(text,indent+4,"page_index",page);Ok(())})?;}
                Ok(())})?,
            Container::EmptyMessage(name)=>message(text,indent,name,|_|Ok(()))?,
        }
        Ok(())
    }
}
fn boolean_hash(value:bool)->i32{if value{1231}else{1237}}
fn string_hash(value:&Option<Vec<u16>>)->i32{native_string_factory_sdk::hash_code(value.as_deref().unwrap_or(&[]))}
impl Item{
    fn hash_code(&self)->i32{
        let hash=match self{
            Self::Application{package,component}=>fold(string_hash(package),string_hash(component)),
            Self::Task{package,component,index}=>fold(fold(string_hash(package),string_hash(component)),index.unwrap_or(0)),
            Self::Shortcut{name,id}=>fold(string_hash(name),string_hash(id)),
            Self::Widget{span_x,span_y,app_widget_id,package,component,features}=>
                fold(fold(fold(fold(fold(span_x.unwrap_or(1),span_y.unwrap_or(1)),app_widget_id.unwrap_or(0)),
                    string_hash(package)),string_hash(component)),features.unwrap_or(0)),
            Self::FolderIcon{cardinality,label}=>fold(fold(fold(cardinality.unwrap_or(0),0),0),string_hash(label)),
        };fold(hash,empty_unknown_fields_hash())
    }
    fn text(&self,text:&mut Vec<u16>,indent:usize)->Result<(),CallbackFailure>{
        let name=match self{Self::Application{..}=>"application",Self::Task{..}=>"task",
            Self::Shortcut{..}=>"shortcut",Self::Widget{..}=>"widget",Self::FolderIcon{..}=>"folder_icon"};
        message(text,indent,name,|text|{let i=indent+2;
            match self{
                Self::Application{package,component}=>{string_field(text,i,"component_name",component)?;string_field(text,i,"package_name",package)?;},
                Self::Task{package,component,index}=>{string_field(text,i,"component_name",component)?;
                    if let Some(value)=index{scalar(text,i,"index",value);}string_field(text,i,"package_name",package)?;},
                Self::Shortcut{name,id}=>{string_field(text,i,"shortcut_id",id)?;string_field(text,i,"shortcut_name",name)?;},
                Self::Widget{span_x,span_y,app_widget_id,package,component,features}=>{
                    if let Some(value)=app_widget_id{scalar(text,i,"app_widget_id",value);}
                    string_field(text,i,"component_name",component)?;string_field(text,i,"package_name",package)?;
                    if let Some(value)=span_x{scalar(text,i,"span_x",value);}
                    if let Some(value)=span_y{scalar(text,i,"span_y",value);}
                    if let Some(value)=features{scalar(text,i,"widget_features",value);}
                },Self::FolderIcon{cardinality,label}=>{if let Some(value)=cardinality{scalar(text,i,"cardinality",value);}
                    string_field(text,i,"label_info",label)?;},
            }Ok(())})
    }
}
fn prefix(text:&mut Vec<u16>,indent:usize,name:&str){text.push(10);text.extend(std::iter::repeat(32).take(indent));text.extend(name.encode_utf16());}
fn scalar(text:&mut Vec<u16>,indent:usize,name:&str,value:impl std::fmt::Display){
    prefix(text,indent,name);text.extend(format!(": {value}").encode_utf16());
}
fn message(text:&mut Vec<u16>,indent:usize,name:&str,body:impl FnOnce(&mut Vec<u16>)->Result<(),CallbackFailure>)
    ->Result<(),CallbackFailure>{
    prefix(text,indent,name);text.extend(" {".encode_utf16());body(text)?;
    text.push(10);text.extend(std::iter::repeat(32).take(indent));text.push(125);Ok(())
}
fn string_field(text:&mut Vec<u16>,indent:usize,name:&str,value:&Option<Vec<u16>>)->Result<(),CallbackFailure>{
    let Some(value)=value else{return Ok(());};prefix(text,indent,name);text.extend(": \"".encode_utf16());
    for byte in native_string_factory_sdk::utf8_bytes(value)?{
        match byte{7=>text.extend("\\a".encode_utf16()),8=>text.extend("\\b".encode_utf16()),9=>text.extend("\\t".encode_utf16()),
            10=>text.extend("\\n".encode_utf16()),11=>text.extend("\\v".encode_utf16()),12=>text.extend("\\f".encode_utf16()),
            13=>text.extend("\\r".encode_utf16()),34=>text.extend("\\\"".encode_utf16()),39=>text.extend("\\'".encode_utf16()),
            92=>text.extend("\\\\".encode_utf16()),32..=126=>text.push(u16::from(byte)),
            byte=>{text.push(92);text.push(u16::from(b'0'+((byte>>6)&3)));
                text.push(u16::from(b'0'+((byte>>3)&7)));text.push(u16::from(b'0'+(byte&7)));}}
    }text.push(34);Ok(())
}
fn enum_attribute(text:&mut Vec<u16>,indent:usize,value:i32)->Result<(),CallbackFailure>{
    // Finite actual Folder/Widget buildProto producers; unknown enum numbers
    // are never created by these concrete builders.
    let name=match value{0=>"UNKNOWN",3=>"PINITEM",5=>"WIDGETS",9=>"SUGGESTED_LABEL",10=>"MANUAL_LABEL",
        11=>"UNLABELED",12=>"EMPTY_LABEL",20=>"ALL_APPS_SEARCH_RESULT_WIDGETS",28=>"WIDGETS_BOTTOM_TRAY",
        29=>"WIDGETS_TRAY_PREDICTION",_=>return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,"Unpaired: non-selected LauncherAtom Attribute text")))};
    scalar(text,indent,"item_attributes",name);
    Ok(())
}
fn fold(hash:i32,value:i32)->i32{hash.wrapping_mul(53).wrapping_add(value)}
fn empty_unknown_fields_hash()->i32{
    // Original UnknownFieldSetLite.hashCode: count=0, empty tags/objects each
    // hash to 17. Do not substitute Rust Hash or an allocation identity.
    17_i32.wrapping_mul(31).wrapping_add(0).wrapping_mul(31)
        .wrapping_add(17).wrapping_mul(31).wrapping_add(17)
}

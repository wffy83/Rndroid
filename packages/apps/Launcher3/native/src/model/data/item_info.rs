// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher3's original ItemInfo fields and virtual-value projection.
//! This APP owns the mutable model values; Context, Intent API and pixels remain shared.
use native_component_name_sdk::ComponentName;
use native_intent_sdk::Intent;
use native_handler_runtime::CallbackFailure;

pub const NO_ID: i32 = -1;
pub const NO_MATCHING_ID: i32 = i32::MIN;
/// Language-level owned field value: one original immutable UserHandle plus its
/// identifier fact. Preparation happens before borrowing any mutable model row.
#[derive(Clone)]
pub struct ItemUser { object: native_user_handle_sdk::UserHandle, identifier: i32 }
impl ItemUser {
    /// Reads the identifier from this SAME original object, never from an independent id.
    pub fn new(object: native_user_handle_sdk::UserHandle) -> Result<Self, CallbackFailure> {
        let identifier = object.identifier()?;
        Ok(Self { object, identifier })
    }
    /// Borrows the original Android field object, not a fresh of() result.
    pub fn object(&self) -> &native_user_handle_sdk::UserHandle { &self.object }
    /// Immutable value projection used by the existing APP keys.
    pub fn identifier(&self) -> i32 { self.identifier }
}

/// Original ItemInfo base fields. original_user is the one strong Android user field.
/// user is only that immutable object's identifier projection for existing APP value keys.
/// Titles retain nullable UTF-16, including unpaired surrogate values.
#[derive(Clone)]
pub struct ItemInfo {
    pub id: i32,
    pub item_type: i32,
    pub animation_type: i32,
    pub container: i32,
    pub screen_id: i32,
    pub cell_x: i32,
    pub cell_y: i32,
    pub span_x: i32,
    pub span_y: i32,
    pub min_span_x: i32,
    pub min_span_y: i32,
    pub rank: i32,
    pub title: Option<Vec<u16>>,
    pub content_description: Option<Vec<u16>>,
    pub user: i32,
    original_user: ItemUser,
    component_name: Option<ComponentName>,
}
impl ItemInfo {
    /// Base ItemInfo.buildProto for the real StatsCompatLogger DEFAULT_ITEM_INFO.
    /// The ordinary model subtype dispatch remains ItemInfoRef::build_proto.
    pub(crate) fn build_non_actionable_proto(&self)
        ->Result<std::sync::Arc<crate::logger::launcher_atom::ItemInfo>,CallbackFailure>{
        if self.item_type != -1{return Err(crate::boundary("base StatsLogger ItemInfo subtype outside selected default"));}
        let mut atom=crate::logger::launcher_atom::ItemInfo::empty();
        atom.is_work=Some(native_process_priority_client::my_user_handle()!=self.user);
        let fields=crate::image::class_fields()?;
        fields.settings_cache_statics()?;
        let cache=fields.settings_cache_no_create();
        let kids=match cache{None=>false,Some(cache)=>cache.value(fields.item_info_kids_mode_uri()?.as_ref(),0)?};
        atom.is_kids_mode=Some(kids);atom.rank=Some(self.rank);
        let _component=self.target_component(None)?;
        let container=crate::logger::launcher_atom::ContainerInfo::for_item(self.container,self.screen_id,self.cell_x,self.cell_y)?;
        if !container.is_empty(){atom.container_info=Some(container);}
        Ok(std::sync::Arc::new(atom))
    }
    pub(crate) fn initialize_class() -> Result<(), CallbackFailure> {
        crate::image::class_fields()?.item_info_kids_mode_uri()?;
        Ok(())
    }
    pub fn new(process_user: i32) -> Result<Self, CallbackFailure> {
        Self::initialize_class()?;
        // Original Process.myUserHandle -> UserHandle.of(getUserId(myUid())).
        // This occurs once in the original constructor, never in a text getter.
        let original_user = ItemUser::new(native_user_handle_sdk::UserHandle::of(process_user)?)?;
        let user = original_user.identifier();
        Ok(Self { id: NO_ID, item_type: 0, animation_type: 0, container: NO_ID,
            screen_id: -1, cell_x: -1, cell_y: -1, span_x: 1, span_y: 1,
            min_span_x: 1, min_span_y: 1, rank: 0, title: None,
            content_description: None, user, original_user, component_name: None })
    }
    /// Same original user object; identifier reads never reconstruct a UserHandle.
    pub fn original_user(&self) -> &native_user_handle_sdk::UserHandle { self.original_user.object() }
    /// Commits an already prepared same-object field/projection without any API call.
    /// The caller retires the old value after releasing the model row borrow.
    pub fn set_user(&mut self, user: ItemUser) -> ItemUser {
        let identifier = user.identifier();
        let retired = std::mem::replace(&mut self.original_user, user);
        self.user = identifier;
        retired
    }

    /// Original copyFrom stores the source object's virtual getTargetComponent result.
    /// The caller supplies that result from the same source, not a component re-resolution.
    pub fn copy_from(&mut self, info: &Self, target_component: Option<ComponentName>) {
        self.id = info.id;
        self.title = info.title.clone();
        self.cell_x = info.cell_x;
        self.cell_y = info.cell_y;
        self.span_x = info.span_x;
        self.span_y = info.span_y;
        self.min_span_x = info.min_span_x;
        self.min_span_y = info.min_span_y;
        self.rank = info.rank;
        self.screen_id = info.screen_id;
        self.item_type = info.item_type;
        self.animation_type = info.animation_type;
        self.container = info.container;
        let retired_user = self.set_user(info.original_user.clone());
        self.content_description = info.content_description.clone();
        self.component_name = target_component;
        drop(retired_user);
    }

    pub fn target_component(&self, intent: Option<&Intent>) -> Result<Option<ComponentName>, CallbackFailure> {
        let component = intent.map(Intent::get_component).transpose()?.flatten();
        Ok(component.or_else(|| self.component_name.clone()))
    }

    /// Same original priority: component package before Intent's optional package.
    pub fn target_package(&self, intent: Option<&Intent>) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let component = self.target_component(intent)?;
        match component {
            Some(component) => component.package_name().map(Some),
            None => intent.map(Intent::get_package).transpose().map(Option::flatten),
        }
    }
}

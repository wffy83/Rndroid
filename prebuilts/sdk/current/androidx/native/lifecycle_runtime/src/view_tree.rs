// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ViewTreeLifecycleOwner's keyed tag and View-parent traversal.
//! The key is the merged AAR R.id.view_tree_lifecycle_owner, supplied by the
//! original APK resource wrapper. No Activity fallback or owner cache exists.
use crate::LifecycleOwner;
use native_handler_runtime::CallbackFailure;
use native_view_client::{KeyedTag, View, ViewTagClass};
use std::{rc::Rc, sync::Arc};

/// One interface facet, strongly retaining the same concrete Owner Arc. This
/// envelope's address is never used as the Android owner's identity/hashCode.
struct TagFacet{owner:Arc<dyn LifecycleOwner>}
pub struct OwnerTag(KeyedTag);
impl OwnerTag{
    pub fn new(owner:Arc<dyn LifecycleOwner>)->Self{
        Self(OWNER_TAG.tag(Rc::new(TagFacet { owner })))
    }
}
/// A get result holds the exact old tag's source until its Owner Arc has retired.
pub struct OwnerValue{owner:Arc<dyn LifecycleOwner>,_loan:KeyedTag}
impl OwnerValue{pub fn owner(&self)->&Arc<dyn LifecycleOwner>{&self.owner}}
/// The original safe `as? LifecycleOwner` ignores a tag of another class and
/// continues up the real View parent chain. It never substitutes an Activity.
pub fn get(view:&View,key:i32)->Result<Option<OwnerValue>,CallbackFailure>{
    let mut current=view.clone();
    loop{
        if let Some(loan)=current.get_keyed_tag(key)?{
            if let Some(facet)=OWNER_TAG.borrow(&loan){
                let owner=facet.owner.clone();
                return Ok(Some(OwnerValue{owner,_loan:loan}));
            }
        }
        let parent=current.parent()?.map(|parent|parent.as_view()).transpose()?.flatten();
        match parent{Some(parent)=>current=parent.into_view(),None=>return Ok(None)}
    }
}
/// Original ViewTreeLifecycleOwner.set; both AndroidX tags may store the SAME
/// OwnerTag facet. The original keyed tag owns actual data, with no field publisher.
pub fn set(view:&View,key:i32,owner:Option<&OwnerTag>)->Result<(),CallbackFailure>{
    view.set_keyed_tag(key, owner.map(|owner| &owner.0))
}

static OWNER_TAG: ViewTagClass<TagFacet> = ViewTagClass::new();

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ShortcutUtil's stateless supportsShortcuts predicate, used by the
//! same PackageUserKey update and Popup consumer. It creates no shortcut state.
use crate::model::data::item_info_ref::ItemInfoRef;
pub fn supports_shortcuts(info:&ItemInfoRef)->bool{
    let (loading,disabled)=match info{
        ItemInfoRef::Workspace(item)=>{let item=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (item.status&3!=0&&item.status&8==0,item.icon_info.is_disabled())},
        ItemInfoRef::App(item)=>{let item=item.lock().unwrap_or_else(std::sync::PoisonError::into_inner);(false,item.icon_info.is_disabled())},
        _=>(false,false),
    };
    !loading&&!disabled&&(info.read(|info|info.item_type)==0
        ||(info.read(|info|info.item_type)==6&&matches!(info,ItemInfoRef::Workspace(_))))
}

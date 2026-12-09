// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! View tags retain the actual model row and its concrete ItemInfo declaration.
use crate::model::data::{
    app_info::AppInfo, folder_info::FolderInfo, item_info_ref::ItemInfoRef,
    launcher_app_widget_info::LauncherAppWidgetInfo, workspace_item_info::WorkspaceItemInfo,
};
use native_view_client::{ViewTag, ViewTagClass};
use std::sync::Mutex;

static WORKSPACE: ViewTagClass<Mutex<WorkspaceItemInfo>> = ViewTagClass::new();
static APP: ViewTagClass<Mutex<AppInfo>> = ViewTagClass::new();
static FOLDER: ViewTagClass<Mutex<FolderInfo>> = ViewTagClass::new();
static WIDGET: ViewTagClass<Mutex<LauncherAppWidgetInfo>> = ViewTagClass::new();

pub fn value(item: ItemInfoRef) -> ViewTag {
    match item {
        ItemInfoRef::Workspace(value) => WORKSPACE.shared_tag(value),
        ItemInfoRef::App(value) => APP.shared_tag(value),
        ItemInfoRef::Folder(value) => FOLDER.shared_tag(value),
        ItemInfoRef::Widget(value) => WIDGET.shared_tag(value),
    }
}

pub fn read(tag: &ViewTag) -> Option<ItemInfoRef> {
    WORKSPACE.clone_shared(tag).map(ItemInfoRef::Workspace)
        .or_else(|| APP.clone_shared(tag).map(ItemInfoRef::App))
        .or_else(|| FOLDER.clone_shared(tag).map(ItemInfoRef::Folder))
        .or_else(|| WIDGET.clone_shared(tag).map(ItemInfoRef::Widget))
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FolderInfo's same-object workspace membership (not copies of rows).
use super::{item_info::ItemInfo, workspace_item_info::WorkspaceItemInfo};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};

pub trait FolderListener: Send + Sync {
    fn on_add(&self, item: Arc<Mutex<WorkspaceItemInfo>>, rank: i32)
        -> Result<(), CallbackFailure>;
    fn on_items_changed(&self, animate: bool) -> Result<(), CallbackFailure>;
}

pub struct FolderInfo {
    pub info: ItemInfo,
    pub options: i32,
    pub contents: Vec<Arc<Mutex<WorkspaceItemInfo>>>,
    pub suggested_folder_names:Option<Arc<Mutex<crate::folder::folder_name_infos::FolderNameInfos>>>,
    listeners: Vec<Option<Arc<dyn FolderListener>>>,
}
impl FolderInfo {
    pub fn new(process_user: i32) -> Result<Self, CallbackFailure> {
        let mut info = ItemInfo::new(process_user)?;
        info.item_type = crate::launcher_settings::ITEM_TYPE_FOLDER;
        Ok(Self { info, options: 0, contents: Vec::new(), suggested_folder_names:None,listeners: Vec::new() })
    }

    pub fn add_listener(&mut self, listener: Option<Arc<dyn FolderListener>>) {
        self.listeners.push(listener);
    }

    pub fn remove_listener(folder: &Arc<Mutex<Self>>, listener: &Option<Arc<dyn FolderListener>>) {
        let retired = {
            let mut fields = lock(folder);
            fields.listeners.iter().position(|candidate| same_listener(candidate, listener))
                .map(|index| fields.listeners.remove(index))
        };
        drop(retired);
    }

    /// Original add(item, contents.size(), animate). The list mutation is
    /// committed before callbacks. Every loop rechecks the actual listener list,
    /// just like Java's indexed for loop, without holding a Rust loan over it.
    pub fn add(folder: &Arc<Mutex<Self>>, item: Arc<Mutex<WorkspaceItemInfo>>, animate: bool)
        -> Result<(), CallbackFailure> {
        let rank = {
            let mut fields = lock(folder);
            let rank = fields.contents.len() as i32;
            fields.contents.push(item.clone());
            rank
        };
        let mut index = 0;
        loop {
            let listener = {
                let fields = lock(folder);
                if index >= fields.listeners.len() { break; }
                fields.listeners[index].clone()
            };
            listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .on_add(item.clone(), rank)?;
            index += 1;
        }
        Self::items_changed(folder, animate)
    }

    pub fn items_changed(folder: &Arc<Mutex<Self>>, animate: bool)
        -> Result<(), CallbackFailure> {
        let mut index = 0;
        loop {
            let listener = {
                let fields = lock(folder);
                if index >= fields.listeners.len() { break; }
                fields.listeners[index].clone()
            };
            listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .on_items_changed(animate)?;
            index += 1;
        }
        Ok(())
    }
}
fn same_listener(a: &Option<Arc<dyn FolderListener>>, b: &Option<Arc<dyn FolderListener>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::as_ptr(a).cast::<()>() == Arc::as_ptr(b).cast::<()>(),
        (None, None) => true,
        _ => false,
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

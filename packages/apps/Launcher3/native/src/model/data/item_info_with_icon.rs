// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ItemInfoWithIcon, including the two independent installation flags.
use super::item_info::ItemInfo;
use crate::icons::bitmap_info::BitmapInfo;
use std::sync::Arc;

pub const FLAG_DISABLED_SAFEMODE: i32 = 1;
pub const FLAG_DISABLED_NOT_AVAILABLE: i32 = 1 << 1;
pub const FLAG_DISABLED_SUSPENDED: i32 = 1 << 2;
pub const FLAG_DISABLED_QUIET_USER: i32 = 1 << 3;
pub const FLAG_DISABLED_BY_PUBLISHER: i32 = 1 << 4;
pub const FLAG_DISABLED_LOCKED_USER: i32 = 1 << 5;
pub const FLAG_SYSTEM_YES: i32 = 1 << 6;
pub const FLAG_SYSTEM_NO: i32 = 1 << 7;
pub const FLAG_SYSTEM_MASK: i32 = FLAG_SYSTEM_YES | FLAG_SYSTEM_NO;
pub const FLAG_ADAPTIVE_ICON: i32 = 1 << 8;
pub const FLAG_ICON_BADGED: i32 = 1 << 9;
pub const FLAG_INSTALL_SESSION_ACTIVE: i32 = 1 << 10;
pub const FLAG_INCREMENTAL_DOWNLOAD_ACTIVE: i32 = 1 << 11;
pub const FLAG_DISABLED_VERSION_LOWER: i32 = 1 << 12;
const FLAG_SHOW_DOWNLOAD_PROGRESS_MASK: i32 = FLAG_INSTALL_SESSION_ACTIVE | FLAG_INCREMENTAL_DOWNLOAD_ACTIVE;
pub const FLAG_DISABLED_MASK: i32 = FLAG_DISABLED_SAFEMODE | FLAG_DISABLED_NOT_AVAILABLE
    | FLAG_DISABLED_SUSPENDED | FLAG_DISABLED_QUIET_USER | FLAG_DISABLED_BY_PUBLISHER
    | FLAG_DISABLED_LOCKED_USER | FLAG_DISABLED_VERSION_LOWER;

#[derive(Clone)]
pub struct ItemInfoWithIcon {
    pub info: ItemInfo,
    pub bitmap: Arc<BitmapInfo>,
    pub runtime_status_flags: i32,
    progress_level: i32,
}
impl ItemInfoWithIcon {
    /// Original superclass user initialization precedes the subclass bitmap field read.
    /// The closure only evaluates the same LOW_RES_INFO, not a substitute bitmap.
    pub fn new(process_user: i32, low_res_info: impl FnOnce() -> Result<Arc<BitmapInfo>, native_handler_runtime::CallbackFailure>) -> Result<Self, native_handler_runtime::CallbackFailure> {
        let info=ItemInfo::new(process_user)?;
        let bitmap=low_res_info()?;
        Ok(Self { info, bitmap,
            runtime_status_flags: 0, progress_level: 100 })
    }
    pub fn is_disabled(&self) -> bool { self.runtime_status_flags & FLAG_DISABLED_MASK != 0 }
    /// Same original BitmapInfo virtual factory, followed by disabled state on
    /// the returned SAME FastBitmapDrawable; the XML receiver is not replaced.
    pub fn new_icon_from_original(item: &super::item_info_ref::ItemInfoRef,
        context: &native_view_client::ConstructorContext,
        flags: i32)
        -> Result<Arc<crate::icons::fast_bitmap_drawable::FastBitmapDrawable>, native_handler_runtime::CallbackFailure> {
        let bitmap = original_icon_field(item, |info| info.bitmap.clone())?;
        let drawable = bitmap.new_icon(context, flags)?;
        // Read the SAME row again after newIcon's actual Android calls. A
        // detached ItemInfo clone would miss a real reentrant disabled update.
        let disabled = original_icon_field(item, Self::is_disabled)?;
        drawable.set_is_disabled(disabled)?;
        Ok(drawable)
    }
    pub fn using_low_res_icon(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.bitmap.is_low_res()
    }
    pub fn is_app_startable(&self) -> bool {
        self.runtime_status_flags & FLAG_INSTALL_SESSION_ACTIVE == 0
            && (self.runtime_status_flags & FLAG_INCREMENTAL_DOWNLOAD_ACTIVE != 0 || self.progress_level == 100)
    }
    pub fn progress_level(&self) -> i32 {
        if self.runtime_status_flags & FLAG_SHOW_DOWNLOAD_PROGRESS_MASK != 0 { self.progress_level }
        else { 100 }
    }
    /// Original PackageInstallInfo states: installed=0, installing=1,
    /// installed-downloading=2, failed=3. No clamping/extra progress policy is introduced.
    pub fn set_progress_level(&mut self, progress: i32, status: i32) {
        match status {
            1 => {
                self.progress_level = progress;
                if progress < 100 { self.runtime_status_flags |= FLAG_INSTALL_SESSION_ACTIVE; }
                else { self.runtime_status_flags &= !FLAG_INSTALL_SESSION_ACTIVE; }
            }
            2 => {
                self.progress_level = progress;
                self.runtime_status_flags &= !FLAG_INSTALL_SESSION_ACTIVE;
                if progress < 100 { self.runtime_status_flags |= FLAG_INCREMENTAL_DOWNLOAD_ACTIVE; }
                else { self.runtime_status_flags &= !FLAG_INCREMENTAL_DOWNLOAD_ACTIVE; }
            }
            _ => {
                self.progress_level = if status == 0 { 100 } else { 0 };
                self.runtime_status_flags &= !FLAG_INSTALL_SESSION_ACTIVE;
                self.runtime_status_flags &= !FLAG_INCREMENTAL_DOWNLOAD_ACTIVE;
            }
        }
    }
}
fn original_icon_field<T>(item: &super::item_info_ref::ItemInfoRef,
    read: impl FnOnce(&ItemInfoWithIcon) -> T) -> Result<T, native_handler_runtime::CallbackFailure> {
    use super::item_info_ref::ItemInfoRef;
    match item {
        ItemInfoRef::App(item) => Ok(read(&item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info)),
        ItemInfoRef::Workspace(item) => Ok(read(&item.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon_info)),
        _ => Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidInput, "NativeBoundary: actual ItemInfoWithIcon receiver required"))),
    }
}

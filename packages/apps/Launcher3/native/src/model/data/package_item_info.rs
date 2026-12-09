// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original PackageItemInfo widget-tray entry. Equality/hash involve only its
//! package/user/category; icon/title changes remain on the same original row.
use super::item_info_with_icon::ItemInfoWithIcon;
use crate::icons::bitmap_info::BitmapInfo;
use native_handler_runtime::CallbackFailure;

pub struct PackageItemInfo {
    pub icon_info: ItemInfoWithIcon,
    pub package_name: Vec<u16>,
    pub widget_category: i32,
}
impl PackageItemInfo {
    fn original_base() -> Result<ItemInfoWithIcon, CallbackFailure> {
        super::item_info::ItemInfo::initialize_class()?;
        ItemInfoWithIcon::new(native_process_priority_client::my_user_handle(), BitmapInfo::low_res_info)
    }
    pub fn new(package_name: Vec<u16>, widget_category: i32, user: &native_user_handle_sdk::UserHandle) -> Result<Self, CallbackFailure> {
        let mut icon_info = Self::original_base()?;
        let user = super::item_info::ItemUser::new(user.clone())?;
        let retired = icon_info.info.set_user(user);
        drop(retired);
        icon_info.info.item_type = -1;
        Ok(Self { icon_info, package_name, widget_category })
    }
    /// Original clone does NOT copy the mutable base title/bitmap/status fields.
    pub fn clone_original(&self) -> Result<Self, CallbackFailure> {
        Self::new(self.package_name.clone(), self.widget_category, self.icon_info.info.original_user())
    }
}

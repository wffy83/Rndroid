// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! GraphicsStats' same Context-cached AppOps and PackageManager calls.
use super::{NativeContextAppOpsManager,NativeContextPackageManager};
impl NativeContextAppOpsManager{
    /// Nullable original String reaches the actual AppOps checkPackage owner.
    pub fn check_package_string(&self,uid:i32,package:Option<&str>)
        ->Result<(),native_appops_framework_client::QueryError>{
        self.client.check_package_string(uid,package)
    }
}
impl NativeContextPackageManager{
    /// Same PackageInfo cache and original explicit user, not Context's user.
    /// Only the original NameNotFound outcome is represented by None.
    pub fn package_info_original_as_user(&self,package:Option<&[u16]>,flags:i64,user:i32)
        ->binder::Result<Option<std::sync::Arc<crate::native_package_framework_cache::OriginalPackageInfo>>>{
        crate::native_package_framework_cache::package_info_original_utf16(package,user,flags)
    }
}

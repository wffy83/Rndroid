// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original android.content.pm.PackageStats mutable value. Not a storage
//! authority, replacement stats DTO, or AppSearch-private field snapshot.
use std::sync::Arc;
/// All original fields survive augmentation of the SAME data_size member.
#[derive(Clone)]
pub struct PackageStats {
    /// Nullable original immutable String; copy construction retains its identity.
    pub package_name: Option<Arc<Vec<u16>>>,
    /// Original userHandle, not inferred from package or caller UID later.
    pub user_handle: i32,
    /// Original internal APK/code bytes.
    pub code_size: i64,
    /// Original internal data bytes, augmented using Java long wrapping arithmetic.
    pub data_size: i64,
    /// Original internal cache bytes.
    pub cache_size: i64,
    /// Original external code bytes.
    pub external_code_size: i64,
    /// Original external data bytes.
    pub external_data_size: i64,
    /// Original external cache bytes.
    pub external_cache_size: i64,
    /// Original external media bytes.
    pub external_media_size: i64,
    /// Original external OBB bytes.
    pub external_obb_size: i64,
}
impl PackageStats {
    /// Original explicit-user constructor and zero-valued long field initializers.
    /// The unused process-user/Parcel/API paths are not silently supplied here.
    pub fn for_user(package_name: Option<Arc<Vec<u16>>>, user_handle: i32) -> Self {
        Self { package_name, user_handle, code_size: 0, data_size: 0, cache_size: 0,
            external_code_size: 0, external_data_size: 0, external_cache_size: 0,
            external_media_size: 0, external_obb_size: 0 }
    }
}

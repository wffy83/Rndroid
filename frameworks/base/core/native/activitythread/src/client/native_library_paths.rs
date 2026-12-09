// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native-library facts from the existing Package/AMS transport. No Java classpaths,
//! ClassLoader names/objects, DEX, namespace state or code cache are represented here.
use native_content_aidl::aidl::android::content::nativecontent::NativeLibraryNamespaceInfo::NativeLibraryNamespaceInfo as Wire;
/// Immutable same-generation Package/ABI inputs for the native library loader.
/// Each String/Vec owns its value buffer until this receipt's final release. The carrier
/// grants no authority itself; only the existing validated Package/AMS bind may supply it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NativeLibraryNamespaceInfo {
    /// Package-owned targetSdkVersion native input.
    pub target_sdk: i32,
    /// Package-owned systemApp native input.
    pub system_app: bool,
    /// Package-owned updatedSystemApp native input.
    pub updated_system_app: bool,
    /// Package-owned vendor native input.
    pub vendor: bool,
    /// Package-owned product native input.
    pub product: bool,
    /// Package-owned librarySearchPaths native input.
    pub library_search_paths: Vec<String>,
    /// Package-owned dataDir native input.
    pub data_dir: String,
    /// Package-owned nativeSharedLibraries native input.
    pub native_shared_libraries: Vec<String>,
}
impl NativeLibraryNamespaceInfo {
    /// Transports the same already-authorized values through the original Binder.
    pub fn to_wire(&self) -> Wire {
        Wire {
            targetSdkVersion: self.target_sdk,
            systemApp: self.system_app,
            updatedSystemApp: self.updated_system_app,
            vendor: self.vendor,
            product: self.product,
            librarySearchPaths: self.library_search_paths.clone(),
            dataDir: self.data_dir.clone(),
            nativeSharedLibraries: self.native_shared_libraries.clone(),
        }
    }
    /// Decodes the Package receipt, rejecting absent native-library configuration.
    pub fn from_wire(wire: &Wire) -> Result<Self, String> {
        if wire.librarySearchPaths.is_empty() {
            return Err("Package native-library facts missing".into());
        }
        Ok(Self {
            target_sdk: wire.targetSdkVersion,
            system_app: wire.systemApp,
            updated_system_app: wire.updatedSystemApp,
            vendor: wire.vendor,
            product: wire.product,
            library_search_paths: wire.librarySearchPaths.clone(),
            data_dir: wire.dataDir.clone(),
            native_shared_libraries: wire.nativeSharedLibraries.clone(),
        })
    }
}

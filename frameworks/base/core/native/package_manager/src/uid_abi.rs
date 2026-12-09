// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Package Binder's name-only UID query, with borrowed Parcel bytes and status.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_client;
pub use native_context_abi::StatusRef;
use std::ffi::c_void;
pub const DESCRIPTOR: &str = "com.android.server.pm.nativepackage.INativePackageManager";
// Reserved manual offsets on the same published Package Binder. The generated
// INativePackageManager AIDL explicitly assigns every other method ID, so an
// appended method cannot silently reuse these original Parcelable/UTF-16 slots.
pub const QUERY_APPLICATION_PROPERTY: u32 = binder::binder_impl::FIRST_CALL_TRANSACTION + 59;
// Original isProtectedBroadcast(String), retaining nullable UTF-16.
pub const IS_PROTECTED_BROADCAST: u32 = binder::binder_impl::FIRST_CALL_TRANSACTION + 60;
// Original getPropertyAsUser(application), retaining its Property Parcelable.
pub const GET_APPLICATION_PROPERTY: u32 = binder::binder_impl::FIRST_CALL_TRANSACTION + 61;
pub type Complete = unsafe extern "C" fn(*mut c_void, StatusRef, *const u8, usize);
#[repr(C)]
pub struct LocalPackage {
    // Same-cohort platform-only Rust call on the same original PMS interface.
    // This slot is not a new C export or an APP ABI; all table readers build together.
    pub query_application_property: unsafe fn(*mut c_void, Option<&[u16]>)
        -> native_package_manager_reference::ApplicationPropertyQueryReference,
    // Original same-process asInterface, on the one published Binder identity.
    pub direct_interface: unsafe fn(binder::SpIBinder) -> binder::Strong<dyn
        native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
        INativePackageManager::INativePackageManager>,
    // Same-cohort required Rust call on this exact PMS object, not an APP C ABI.
    pub is_protected_broadcast: unsafe fn(*mut c_void, Option<&[u16]>) -> binder::Result<bool>,
    // Same PMS object and original result; nullable strings retain their UTF-16 domain.
    pub get_application_property: unsafe fn(*mut c_void, Option<&[u16]>, Option<&[u16]>, i32)
        -> native_package_manager_reference::ApplicationPropertyQueryReference,
}

/// Local interface of the actually published PMS Binder, when available.
pub fn local_interface(binder: &binder::SpIBinder) -> Option<binder::Strong<dyn
    native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    INativePackageManager::INativePackageManager>> {
    let local = native_framework_binder_client::LocalInterface::query(binder, DESCRIPTOR)?;
    Some(unsafe { (local.table::<LocalPackage>().direct_interface)(binder.clone()) })
}

/// Same original Package asInterface on the supplied endpoint.
pub fn from_original_binder(binder: binder::SpIBinder) -> Result<binder::Strong<dyn
    native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    INativePackageManager::INativePackageManager>, binder::StatusCode> {
    match local_interface(&binder) {
        Some(local) => Ok(local),
        None => binder::FromIBinder::try_from(binder),
    }
}

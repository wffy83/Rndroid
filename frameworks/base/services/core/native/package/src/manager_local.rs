// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PMS PackageManagerLocalImpl, distinct from its PackageManagerInternal local service.
use std::sync::{Arc, RwLock};
#[cfg(not(native_services_image))]
use std::ffi::c_void;
#[cfg(not(native_services_image))]
use native_package_manager_local_client::{
    PackageEntry, PackageManagerLocalTable, SnapshotResult, SnapshotTable, SnapshotView, StatusRef,
};
#[cfg(native_services_image)]
const NAME: &str = "com.android.server.pm.PackageManagerLocal";

pub struct PackageManagerLocalImpl {
    computer: RwLock<Option<super::PackageSnapshotAuthority>>,
}
impl PackageManagerLocalImpl {
    pub(crate) fn install_computer(&self, computer: super::PackageSnapshotAuthority) {
        *self.computer.write().expect("PMS Computer field") = Some(computer);
    }
}
#[cfg(native_services_image)]
impl PackageManagerLocalImpl {
    pub(crate) fn get() -> Option<Arc<Self>> {
        crate::native_local_manager_registry::get_typed_manager(NAME)
    }

    pub(crate) fn unfiltered_snapshot(&self) -> binder::Result<super::appops_consumer::PackageAppOpsBootSnapshot> {
        let computer = self.computer.read().expect("PMS Computer field").clone().ok_or_else(|| {
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("PackageManagerService Computer is null"))
        })?;
        computer.appops_boot_snapshot().map_err(|message| {
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(&message))
        })
    }
}

#[cfg(not(native_services_image))]
unsafe extern "C" fn packages(context: *mut c_void, entry: PackageEntry, output: *mut c_void) {
    let snapshot = &*context.cast::<super::appops_consumer::PackageAppOpsBootSnapshot>();
    for state in snapshot.package_states() {
        entry(
            output,
            state.package_name().as_ptr(),
            state.package_name().len(),
            state.app_id(),
        );
    }
}
#[cfg(not(native_services_image))]
unsafe extern "C" fn close(context: *mut c_void) {
    drop(Box::from_raw(
        context.cast::<super::appops_consumer::PackageAppOpsBootSnapshot>(),
    ));
}
#[cfg(not(native_services_image))]
static SNAPSHOT: SnapshotTable = SnapshotTable {
    packages,
    release: close,
};
#[cfg(not(native_services_image))]
unsafe extern "C" fn unfiltered(
    context: *mut c_void,
    receive: SnapshotResult,
    output: *mut c_void,
) {
    let owner = &*context.cast::<PackageManagerLocalImpl>();
    let computer = owner.computer.read().expect("PMS Computer field").clone();
    let result = match computer {
        Some(computer) => computer.appops_boot_snapshot().map_err(|message| {
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(&message))
        }),
        None => Err(binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER,
            Some("PackageManagerService Computer is null"),
        )),
    };
    match result {
        Ok(snapshot) => receive(
            output,
            SnapshotView {
                context: Box::into_raw(Box::new(snapshot)).cast(),
                table: &SNAPSHOT,
            },
            StatusRef::OK,
        ),
        Err(error) => receive(
            output,
            SnapshotView {
                context: std::ptr::null_mut(),
                table: std::ptr::null(),
            },
            StatusRef::borrow(&error),
        ),
    }
}
#[cfg(not(native_services_image))]
unsafe extern "C" fn release(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<PackageManagerLocalImpl>()));
}
#[cfg(not(native_services_image))]
static TABLE: PackageManagerLocalTable = PackageManagerLocalTable { unfiltered };
pub(crate) fn publish() -> Result<Arc<PackageManagerLocalImpl>, String> {
    let owner = Arc::new(PackageManagerLocalImpl {
        computer: RwLock::new(None),
    });
    #[cfg(native_services_image)]
    crate::native_local_manager_registry::add_typed_manager(NAME, owner.clone())
        .map_err(|error| error.to_string())?;
    #[cfg(not(native_services_image))]
    unsafe {
        native_package_manager_local_client::publish(
            Arc::into_raw(owner.clone()).cast_mut().cast(),
            &TABLE,
            release,
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(owner)
}

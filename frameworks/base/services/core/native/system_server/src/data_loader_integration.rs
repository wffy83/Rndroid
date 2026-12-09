// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Zero-state joins for DataLoaderManager's Package and ActiveServices owner edges.

use binder::SpIBinder;
use crate::native_activity_manager_service::{
    NativeSystemServiceActiveServicesRoute, NativeSystemServiceBindingCallbacks,
    NativeSystemServiceBindingRequest,
};
use crate::native_data_loader::{
    DataLoaderComponentName, DataLoaderDiagnostics, DataLoaderPackageCaller,
    DataLoaderPackageResolver, DataLoaderServiceBindRequest, DataLoaderServiceBindingCallbacks,
    DataLoaderServiceBindingEffects,
};
use native_framework::native_intent::ComponentName;
use crate::native_package_install_effects::PackageInstallNativeLibraryEffects;
use crate::native_package_installer::IncrementalServiceHandle;
use crate::native_package_service::dataloader_consumer::PackageDataLoaderResolver;
use crate::native_package_state::abi::{CxxNativeLibraryHelper, NativeLibraryEffects};
use crate::native_storage_process::packageinstaller_stage::PackageInstallerStageIncremental;
use std::collections::BTreeMap;
use std::ffi::{c_char, CString};
use std::path::Path;
use std::sync::Arc;

extern "C" {
    fn Incremental_IncrementalService_Start(handle: *mut u64) -> i32;
    fn Incremental_IncrementalService_OnSystemReady(handle: u64) -> i32;
    fn Incremental_IncrementalService_RmPackageDir(handle: u64, code_path: *const c_char) -> i32;
    fn Incremental_IncrementalService_ConfigureNativeBinaries(
        handle: u64,
        apk_full_path: *const c_char,
        lib_dir_relative_path: *const c_char,
        abi: *const c_char,
        extract_native_libs: u8,
    ) -> i32;
    fn Incremental_IncrementalService_WaitForNativeBinariesExtraction(
        handle: u64,
        final_code_path: *const c_char,
    ) -> i32;
    fn Incremental_IncrementalService_Release(handle: u64) -> i32;
}

/// Lifecycle token for AOSP's mature C++ IncrementalService owner. The C++ service owns its
/// Binder, persistence and workers; Integration owns only SystemServer's start/ready/release
/// token and never mirrors Incremental state.
pub struct IncrementalServiceOwner {
    handle: IncrementalServiceHandle,
}

impl IncrementalServiceOwner {
    pub fn start() -> Result<Self, String> {
        let mut handle = 0_u64;
        let status = unsafe { Incremental_IncrementalService_Start(&mut handle) };
        if status != 0 {
            return Err(format!("IncrementalService start returned status {status}"));
        }
        if handle == 0 {
            return Err("IncrementalService start returned an invalid lifecycle token".to_owned());
        }
        Ok(Self {
            handle: IncrementalServiceHandle(handle),
        })
    }

    pub fn handle(&self) -> IncrementalServiceHandle {
        self.handle
    }

    /// SystemServer's original post-phase-600 edge. The former JNI entry discarded the
    /// owner's boolean result, so a repeated ready notification is not a startup failure.
    pub fn on_system_ready(&self) -> Result<(), String> {
        match unsafe { Incremental_IncrementalService_OnSystemReady(self.handle.0) } {
            0 | -114 => Ok(()),
            status => Err(format!("IncrementalService system-ready handle failed: {status}")),
        }
    }

    pub fn package_installer_stage_cleanup(&self) -> Arc<dyn PackageInstallerStageIncremental> {
        Arc::new(IncrementalPackageStageCleanup {
            handle: self.handle,
        })
    }

    /// Returns Package's narrow ABI-effect projection over this exact IncrementalService owner.
    pub fn package_native_library_effects(&self) -> Arc<dyn PackageInstallNativeLibraryEffects> {
        Arc::new(IncrementalPackageNativeLibraryEffects {
            handle: self.handle,
            regular: CxxNativeLibraryHelper,
        })
    }
}

struct IncrementalPackageNativeLibraryEffects {
    handle: IncrementalServiceHandle,
    regular: CxxNativeLibraryHelper,
}

impl NativeLibraryEffects for IncrementalPackageNativeLibraryEffects {
    fn prepare_directory(&self, path: &Path) -> Result<(), String> {
        self.regular.prepare_directory(path)
    }

    fn copy_native_binaries(
        &self,
        apk_path: &Path,
        destination: &Path,
        abi: &str,
        extract_native_libs: bool,
        debuggable: bool,
    ) -> Result<(), String> {
        self.regular.copy_native_binaries(
            apk_path,
            destination,
            abi,
            extract_native_libs,
            debuggable,
        )
    }

    fn configure_incremental_native_binaries(
        &self,
        apk_path: &Path,
        relative_lib_dir: &Path,
        abi: &str,
        extract_native_libs: bool,
    ) -> Result<(), String> {
        let apk_path = c_path(apk_path, "Incremental APK path")?;
        let relative_lib_dir = c_path(relative_lib_dir, "Incremental native-library directory")?;
        let abi =
            CString::new(abi).map_err(|_| "Incremental ABI contains an embedded NUL".to_owned())?;
        let status = unsafe {
            Incremental_IncrementalService_ConfigureNativeBinaries(
                self.handle.0,
                apk_path.as_ptr(),
                relative_lib_dir.as_ptr(),
                abi.as_ptr(),
                u8::from(extract_native_libs),
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(format!(
                "IncrementalService configureNativeBinaries returned status {status}"
            ))
        }
    }
}

impl PackageInstallNativeLibraryEffects for IncrementalPackageNativeLibraryEffects {
    fn ensure_ready(&self, requires_incremental: bool) -> Result<(), String> {
        if requires_incremental && self.handle.0 == 0 {
            Err("IncrementalService lifecycle token is invalid".to_owned())
        } else {
            Ok(())
        }
    }

    fn effects(&self) -> &dyn NativeLibraryEffects {
        self
    }

    fn wait_for_incremental_extraction(
        &self,
        final_code_paths: &BTreeMap<i32, String>,
    ) -> Result<(), String> {
        for (session_id, final_code_path) in final_code_paths {
            let final_code_path = CString::new(final_code_path.as_str()).map_err(|_| {
                format!(
                    "Incremental final code path for session {session_id} contains an embedded NUL"
                )
            })?;
            let status = unsafe {
                Incremental_IncrementalService_WaitForNativeBinariesExtraction(
                    self.handle.0,
                    final_code_path.as_ptr(),
                )
            };
            if status != 0 {
                return Err(format!(
                    "IncrementalService waitForNativeBinariesExtraction for session {session_id} returned status {status}"
                ));
            }
        }
        Ok(())
    }
}

fn c_path(path: &Path, label: &str) -> Result<CString, String> {
    let path = path
        .to_str()
        .ok_or_else(|| format!("{label} is not UTF-8"))?;
    CString::new(path).map_err(|_| format!("{label} contains an embedded NUL"))
}

struct IncrementalPackageStageCleanup {
    handle: IncrementalServiceHandle,
}

impl PackageInstallerStageIncremental for IncrementalPackageStageCleanup {
    fn cleanup_stage_before_remove(&self, canonical_path: &str) {
        let Ok(path) = CString::new(canonical_path) else {
            log::warn!("IncrementalManager: failed to remove code path containing NUL");
            return;
        };
        let status =
            unsafe { Incremental_IncrementalService_RmPackageDir(self.handle.0, path.as_ptr()) };
        if status != 0 {
            // API-34 IncrementalManager.rmPackageDir catches IOException and logs; PackageInstaller
            // continues with its stage-directory removal.
            log::warn!(
                "IncrementalManager: failed to remove code path {:?}: status {}",
                canonical_path,
                status
            );
        }
    }
}

impl Drop for IncrementalServiceOwner {
    fn drop(&mut self) {
        let status = unsafe { Incremental_IncrementalService_Release(self.handle.0) };
        if status != 0 {
            log::error!("IncrementalService release returned status {status}");
        }
    }
}

/// The existing system_server Slog edge. It owns no queue or lifecycle state.
pub struct SystemServerDataLoaderDiagnostics;

impl DataLoaderDiagnostics for SystemServerDataLoaderDiagnostics {
    fn info(&self, message: &str) {
        log::info!("DataLoaderManager: {message}");
    }

    fn error(&self, message: &str) {
        log::error!("DataLoaderManager: {message}");
    }
}

/// Package remains the sole component/visibility authority. Every invocation delegates to its
/// live resolver; this bridge retains no component or caller decision.
pub struct DataLoaderPackageResolverBridge {
    package: Arc<PackageDataLoaderResolver>,
}

impl DataLoaderPackageResolverBridge {
    pub fn new(package: Arc<PackageDataLoaderResolver>) -> Self {
        Self { package }
    }
}

impl DataLoaderPackageResolver for DataLoaderPackageResolverBridge {
    fn resolve_data_loader_service(
        &self,
        requested: &DataLoaderComponentName,
        caller: DataLoaderPackageCaller,
    ) -> Result<Option<DataLoaderComponentName>, String> {
        self.package
            .resolve_data_loader_service(
                &requested.package_name,
                &requested.class_name,
                caller.uid,
                caller.user_id,
            )
            .map(|resolved| {
                resolved.map(|component| DataLoaderComponentName {
                    package_name: component.package_name().to_owned(),
                    class_name: component.class_name().to_owned(),
                })
            })
    }
}

/// D03's one reusable system-service route remains the connection and ActiveServices owner.
/// DataLoaderManager retains its own generation/FSM and HandlerThread.
pub struct DataLoaderActiveServicesBridge {
    route: Arc<NativeSystemServiceActiveServicesRoute>,
}

impl DataLoaderActiveServicesBridge {
    pub fn new(route: Arc<NativeSystemServiceActiveServicesRoute>) -> Self {
        Self { route }
    }
}

impl DataLoaderServiceBindingEffects for DataLoaderActiveServicesBridge {
    fn bind_data_loader_service(
        &self,
        request: DataLoaderServiceBindRequest,
        callbacks: Arc<dyn DataLoaderServiceBindingCallbacks>,
    ) -> Result<bool, String> {
        self.route.bind(
            NativeSystemServiceBindingRequest {
                connection_id: request.connection_id,
                component: ComponentName::new(
                    request.component.package_name,
                    request.component.class_name,
                ),
                user_id: request.user_id,
                auto_create: request.auto_create,
            },
            Arc::new(DataLoaderConnectionCallbacks { callbacks }),
        )
    }

    fn unbind_data_loader_service(&self, connection_id: u64) -> Result<(), String> {
        self.route.unbind(connection_id)
    }
}

struct DataLoaderConnectionCallbacks {
    callbacks: Arc<dyn DataLoaderServiceBindingCallbacks>,
}

impl NativeSystemServiceBindingCallbacks for DataLoaderConnectionCallbacks {
    fn on_service_connected(&self, component: &ComponentName, endpoint: &SpIBinder) {
        Arc::clone(&self.callbacks)
            .on_service_connected(data_loader_component(component), endpoint.clone());
    }

    fn on_service_disconnected(&self, component: &ComponentName) {
        Arc::clone(&self.callbacks).on_service_disconnected(data_loader_component(component));
    }

    fn on_binding_died(&self, component: &ComponentName) {
        Arc::clone(&self.callbacks).on_binding_died(data_loader_component(component));
    }

    fn on_null_binding(&self, component: &ComponentName) {
        Arc::clone(&self.callbacks).on_null_binding(data_loader_component(component));
    }
}

fn data_loader_component(component: &ComponentName) -> DataLoaderComponentName {
    DataLoaderComponentName {
        package_name: component.package_name().to_owned(),
        class_name: component.class_name().to_owned(),
    }
}

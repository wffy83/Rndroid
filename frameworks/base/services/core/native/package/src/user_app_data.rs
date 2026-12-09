// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppDataHelper.reconcileAppsData for the actual UserManager before-start/unlock consumer.
//! Context/Storage/Environment retain their original authorities; there is no D05 attachment,
//! copied key/volume state, mandatory internal volume, or persistence-writer readiness gate.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use app_data::{BootAppDataCreateResult, InstallerFailure, UserAppDataCreateFailure};
use critical_info::log_critical_info;
use native_file_path_client::{FilePath, OperationError};

pub(super) struct AppDataContext {
    pub context: native_framework::native_context_impl::NativeApplicationContext,
    pub executor: HandlerExecutor,
    pub runtime_abis: Arc<BootRuntimeAbiFacts>,
}

fn boundary(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message.into()))
}
fn file_failure(error: OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn warn(message: &str) {
    native_framework::native_log_output::warning(
        native_framework::native_log_output::SYSTEM, "PackageManager", message);
}
fn catch_installer(result: Result<(), InstallerFailure>, operation: &str)
    -> Result<(), CallbackFailure> {
    match result {
        Ok(()) => Ok(()),
        Err(error) if error.is_installer_exception() => {
            warn(&format!("{operation}: {error}"));
            Ok(())
        }
        Err(error) => Err(CallbackFailure::new(error)),
    }
}

impl PackageSnapshotAuthority {
    /// Original Context service query followed by one install-lock scope per selected volume.
    pub fn user_reconcile_apps_data(&self, user_id: i32, flags: i32, migrate: bool)
        -> Result<(), CallbackFailure> {
        let context = self.user_app_data_context.as_ref().ok_or_else(||
            boundary("Native Package fixture was constructed without the PMS Context"))?;
        // The existing constructor seam retains its opaque Native error; it does not become
        // an InstallerException or a false empty volume list. A real cached null throws here.
        let storage = context.context.storage_manager(context.executor.clone())
            .map_err(boundary)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        for volume in storage.writable_private_volumes()? {
            let uuid = volume.fs_uuid();
            self.with_install_lock(|| self.reconcile_user_volume(
                context, uuid.as_deref(), user_id, flags, migrate))?;
        }
        Ok(())
    }

    fn reconcile_user_volume(&self, context: &AppDataContext, uuid: Option<&str>, user_id: i32,
        flags: i32, migrate: bool) -> Result<(), CallbackFailure> {
        native_framework::native_log_output::verbose(native_framework::native_log_output::SYSTEM,
            "PackageManager", &format!("reconcileAppsData for {uuid:?} u{user_id} 0x{flags:x} migrateAppData={migrate}"));
        let user = u32::try_from(user_id).map_err(|_| boundary("negative AppData user"))?;
        let data = PackageDataOwner::native();
        match data.cleanup_invalid_package_dirs(uuid, user, flags) {
            Ok(()) => (),
            Err(error) if error.is_installer_exception() =>
                log_critical_info(5, &format!("Failed to cleanup deleted dirs: {error}"))?,
            Err(error) => return Err(CallbackFailure::new(error)),
        }

        // Environment directory construction precedes snapshotComputer, as in API 34.
        let environment = native_framework::AndroidUserStorageEnvironment::
            from_process_environment().map_err(boundary)?;
        let roots = environment.user_storage_directory_roots(uuid).map_err(boundary)?;
        let ce = directory_file(&roots.data_user_ce().join(user_id.to_string()))?;
        let de = directory_file(&roots.data_user_de().join(user_id.to_string()))?;
        // One immutable Computer for BOTH CE and DE validation and package selection. No
        // Package field guard is held over filesystem, Storage or installd callbacks.
        let snapshot = self.snapshot.read()
            .map_err(|_| boundary("Package snapshot read lock poisoned"))?.clone();
        if flags & STORAGE_CE != 0 {
            if native_framework::native_storage_manager::is_file_encrypted()?
                && !native_framework::native_storage_manager_client::is_user_key_unlocked(user_id)? {
                return Err(native_throwable_sdk::runtime_exception_message(Some(
                    &format!("Yikes, someone asked us to reconcile CE storage while {user_id} was still locked; this would have caused massive data loss!")
                        .to_utf16_vec())));
            }
            reconcile_directories(&data, &snapshot, &ce, uuid, user, STORAGE_CE)?;
        }
        if flags & STORAGE_DE != 0 {
            reconcile_directories(&data, &snapshot, &de, uuid, user, STORAGE_DE)?;
        }

        const TRACE_PACKAGE_MANAGER: u64 = 1 << 18;
        native_framework::native_trace_client::trace_begin(TRACE_PACKAGE_MANAGER,
            Some("prepareAppDataAndMigrate"));
        let result = self.prepare_reconciled_packages(&data, &snapshot, context, uuid,
            AppDataPrepareUser { user_id: user, storage_flags: flags, instant_app: false }, migrate);
        // Java's explicit traceEnd is reached only after executeBatchLI returns normally.
        let prepared_count = result?;
        native_framework::native_trace_client::trace_end(TRACE_PACKAGE_MANAGER);
        native_framework::native_log_output::verbose(native_framework::native_log_output::SYSTEM,
            "PackageManager", &format!("reconcileAppsData finished {prepared_count} packages"));
        Ok(())
    }

    fn prepare_reconciled_packages(&self, data: &PackageDataOwner, snapshot: &PackageSnapshot,
        context: &AppDataContext, uuid: Option<&str>, user: AppDataPrepareUser, migrate: bool)
        -> Result<usize, CallbackFailure> {
        let mut pending = Vec::new();
        let mut prepared_count = 0;
        for (name, setting) in snapshot.settings.packages_in_array_map_order() {
            if setting.volume_uuid() != uuid { continue; }
            // Original getVolumePackages includes unscanned settings. Null getPkg is a warning
            // and skip, never a reason to destroy this package's retained directories.
            let Some(record) = snapshot.packages.package(name) else {
                warn(&format!("Odd, missing scanned package {name}"));
                continue;
            };
            let state = snapshot.user_states.state(user.user_id, name).ok_or_else(||
                boundary(format!("Package user state missing for {name} u{}", user.user_id)))?;
            if !state.installed { continue; }
            prepared_count += 1;
            let manifest = snapshot.manifests.as_ref().and_then(|all| all.package(name))
                .ok_or_else(|| boundary(format!("Native parsed Package manifest missing for {name}")))?;
            let native_library_path_32 = match (setting.native_library_path(), setting.primary_cpu_abi()) {
                (Some(root), Some(abi)) if !context.runtime_abis.is_64_bit_abi(abi)
                    .map_err(CallbackFailure::new)? => {
                    let root = PathBuf::from(root);
                    Some(if Path::new(setting.code_path()).extension().and_then(|ext| ext.to_str()) == Some("apk") {
                        root
                    } else {
                        root.join(context.runtime_abis.instruction_set_for_abi(abi)
                            .map_err(CallbackFailure::new)?)
                    })
                }
                _ => None,
            };
            // prepareAppDataLeaf reads the current PMS setting's seInfo/user state under mLock,
            // after the Computer selected its package; neither field guard spans IPC.
            let (seinfo, instant_app) = {
                let live = self.snapshot.read().map_err(|_| boundary("Package snapshot read lock poisoned"))?;
                let live_record = live.packages.package(name).ok_or_else(||
                    boundary(format!("Native Package setting disappeared for {name}")))?;
                let live_state = live.user_states.state(user.user_id, name).ok_or_else(||
                    boundary(format!("Native Package user state missing for {name}")))?;
                (live_record.seinfo.clone(), live_state.instant_app)
            };
            let package = AppDataPackage {
                volume_uuid: setting.volume_uuid().map(str::to_owned), package_name: name.to_owned(),
                app_id: record.app_id(), seinfo,
                target_sdk_version: manifest.target_sdk_version,
                uses_sdk_libraries: !manifest.uses_sdk_libraries.is_empty(), native_library_path_32,
                no_app_data_storage: manifest.no_app_data_storage,
            };
            let user = AppDataPrepareUser { instant_app, ..user };
            let request = data.boot_app_data_request(package.clone(), user).map_err(CallbackFailure::new)?;
            let do_migrate = migrate && setting.is_system();
            if let Some(request) = request {
                pending.push((request, do_migrate, manifest.default_to_device_protected_storage));
            } else if do_migrate {
                // completedFuture(null).thenRun is synchronous at this original enqueue point.
                self.migrate_reconciled_package(data, &package, user.user_id,
                    manifest.default_to_device_protected_storage)?;
            }
        }

        // Installer.Batch: a single request list, ordered chunks <=256, callbacks completed in
        // result order. A whole-IPC InstallerException leaves remaining futures uncompleted.
        for chunk in pending.chunks(256) {
            let requests: Vec<_> = chunk.iter().map(|(request, _, _)| request.clone()).collect();
            let results = match data.execute_boot_app_data_chunk(&requests) {
                Ok(results) => results,
                Err(error) => {
                    catch_installer(Err(error.into_installer_failure()), "Failed to execute pending operations")?;
                    break;
                }
            };
            for ((request, do_migrate, default_to_de), result) in chunk.iter().zip(&results) {
                let completed = self.complete_reconciled_create(data, request, result)?;
                if completed && *do_migrate && self.migrate_reconciled_package(
                    data, &request.package, request.user.user_id, *default_to_de)? {
                    match data.execute_boot_app_data_chunk(std::slice::from_ref(request)) {
                        Ok(second) => {
                            if let Some(result) = second.first() {
                                self.complete_reconciled_create(data, request, result)?;
                            }
                        }
                        Err(error) => catch_installer(Err(error.into_installer_failure()),
                            "Failed to execute pending operations")?,
                    }
                }
            }
        }
        Ok(prepared_count)
    }

    fn migrate_reconciled_package(&self, data: &PackageDataOwner, package: &AppDataPackage,
        user: u32, default_to_de: bool) -> Result<bool, CallbackFailure> {
        if native_framework::native_storage_manager::is_file_encrypted()? { return Ok(false); }
        let target = if default_to_de { STORAGE_DE } else { STORAGE_CE };
        match data.migrate_app_data(package.volume_uuid.as_deref(), &package.package_name, user, target) {
            Err(InstallerFailure::Error(_)) => return Ok(false),
            Ok(()) => (),
            Err(error) if error.is_installer_exception() =>
                log_critical_info(5, &format!("Failed to migrate {}: {error}", package.package_name))?,
            Err(error) => return Err(CallbackFailure::new(error)),
        }
        Ok(true)
    }

    fn complete_reconciled_create(&self, data: &PackageDataOwner,
        request: &BootAppDataCreateRequest, result: &BootAppDataCreateResult)
        -> Result<bool, CallbackFailure> {
        match self.complete_reconciled_callback(data, request, result) {
            // CompletableFuture.whenComplete captures real Throwable from this callback.
            // Unknown Native failures do not acquire that class by being returned as Err.
            Err(error) if callback_throwable(&error) => Ok(false),
            result => result,
        }
    }

    fn complete_reconciled_callback(&self, data: &PackageDataOwner,
        request: &BootAppDataCreateRequest, result: &BootAppDataCreateResult)
        -> Result<bool, CallbackFailure> {
        let name = &request.package.package_name;
        let user = request.user.user_id;
        let old_inode = if result.exception_code != 0 {
            log_critical_info(5, &format!("Failed to create app data for {name}, but trying to recover: {}",
                result.exception_message))?;
            self.snapshot.read().map_err(|_| boundary("Package snapshot read lock poisoned"))?
                .user_states.state(user, name).map_or(0, |state| state.ce_data_inode)
        } else { 0 };
        let inode = match data.complete_user_app_data_create(request, result, old_inode) {
            Ok(inode) => inode,
            // whenComplete captures actual Error in its dependent future. That callback stops,
            // and the batch still completes later results. No migration thenRun is invoked.
            Err(UserAppDataCreateFailure::Installer(InstallerFailure::Error(_))) => return Ok(false),
            Err(UserAppDataCreateFailure::Installer(error)) => return Err(CallbackFailure::new(error)),
            Err(UserAppDataCreateFailure::Critical(error)) => return Err(error),
        };
        if request.user.storage_flags & STORAGE_CE != 0 {
            let Some(inode) = inode else {
                // Original null Long unboxing fails this dependent future, not Batch.execute.
                return Ok(false);
            };
            if inode != -1 {
                self.mutation_lock.with_lock(|| {
                    let mut snapshot = self.snapshot.write()
                        .map_err(|_| boundary("Package snapshot write lock poisoned"))?;
                    let states = snapshot.user_states.registry_mut(user).ok_or_else(||
                        boundary(format!("Package user {user} disappeared during AppData callback")))?;
                    let mut state = states.state(name);
                    state.ce_data_inode = inode;
                    states.set_state(name.clone(), state).map_err(CallbackFailure::new)?;
                    snapshot.on_computer_state_changed();
                    Ok::<(), CallbackFailure>(())
                })?;
            }
            if let Some(path) = &request.package.native_library_path_32 {
                if directory_file(path)?.exists().map_err(|error| file_failure(error.into()))? {
                    match data.link_user_app_data_contents(request, path) {
                        Ok(()) => (),
                        Err(error) if error.is_installer_exception() => warn(&format!(
                            "Failed to link native for {name}: {error}")),
                        Err(InstallerFailure::Error(_)) => return Ok(false),
                        Err(error) => return Err(CallbackFailure::new(error)),
                    }
                }
            }
        }
        // A recovered inode is published, but the original failed first future remains failed.
        Ok(result.exception_code == 0)
    }
}

fn callback_throwable(error: &CallbackFailure) -> bool {
    native_throwable_sdk::is_exception(error)
        || native_throwable_sdk::borrowed_readout(error).map_or(false, |readout|
            !readout.context.is_null() && (readout.operations.java_error || readout.operations.thread_death))
}

fn directory_file(path: &Path) -> Result<FilePath, CallbackFailure> {
    let text = path.to_str().ok_or_else(|| boundary("Environment pathname is not UTF-8"))?;
    FilePath::new(Some(&text.to_utf16_vec()))
        .map_err(|error| file_failure(error.into()))
}

fn reconcile_directories(data: &PackageDataOwner, snapshot: &PackageSnapshot, root: &FilePath,
    uuid: Option<&str>, user: u32, flag: i32) -> Result<(), CallbackFailure> {
    // listFilesOrEmpty converts only a real null list. Policy/Error/unknown Native failures
    // retain their actual producer and never become an empty directory or a delete decision.
    let files = root.list_files().map_err(|error| file_failure(error.into()))?.unwrap_or_default();
    for file in files {
        let units = file.name();
        // A malformed UTF-16 filename cannot denote a valid parsed Android package name; keep
        // the exact File value alive through the decision and the Binder String8 conversion.
        let name = String::from_utf16(units).map_err(CallbackFailure::new)?;
        let reason = if let Some(setting) = snapshot.settings.package(&name) {
            if setting.volume_uuid() != uuid {
                Some(format!("Package {name} found on unknown volume {}; expected volume {}",
                    uuid.unwrap_or("null"), setting.volume_uuid().unwrap_or("null")))
            } else {
                let state = snapshot.user_states.state(user, &name).ok_or_else(||
                    boundary(format!("Native Package user state missing for {name} u{user}")))?;
                if !state.installed { Some(format!("Package {name} not installed for user {user}")) }
                else if snapshot.packages.package(&name).is_some() {
                    let manifest = snapshot.manifests.as_ref().and_then(|all| all.package(&name))
                        .ok_or_else(|| boundary(format!("Native parsed Package manifest missing for {name}")))?;
                    manifest.no_app_data_storage.then(|| format!("Package {name} shouldn't have storage"))
                } else { None }
            }
        } else { Some(format!("Package {name} is unknown")) };
        if let Some(reason) = reason {
            // Each reason above is the original assertPackageStorageValid's
            // exact PackageManagerException.ofInternalError branch. Its sole
            // catch reader here is inherited Throwable.toString, not a class
            // inferred from a diagnostic or an SDK Throwable being synthesized.
            log_critical_info(5, &format!("Destroying {} due to: com.android.server.pm.PackageManagerException: {reason}",
                String::from_utf16_lossy(file.as_utf16())))?;
            match data.destroy_invalid_package_data(uuid, &name, user, flag) {
                Ok(()) => (),
                Err(error) if error.is_installer_exception() =>
                    log_critical_info(5, &format!("Failed to destroy: {error}"))?,
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
    }
    Ok(())
}

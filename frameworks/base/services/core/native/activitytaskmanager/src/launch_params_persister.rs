// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/LaunchParamsPersister.java
// Copyright (C) 2018 The Android Open Source Project

//! TaskSupervisor's one LaunchParamsPersister and its user-unlock CE restore prefix.
//!
//! Every mutable access occurs below the original ATMS global monitor. The short Rust mutex
//! only supplies interior mutability and is never held across Package, File, XML or queue calls.

#[cfg(native_services_image)]
use native_framework::native_integer;
#[cfg(not(native_services_image))]
use native_integer_client as native_integer;
#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_activity_task_manager::system_ready::{ActivityTaskManagerPackageListRegistration,
    ActivityTaskManagerPackageRemovedObserver};
use crate::native_activity_task_manager::{ActivityTaskGlobal, ActivityTaskMonitorGuard};
use file_stream::FileInputStream;
use native_file_path_client::{FilePath, OperationError, PathError, QueryError};
use native_framework::native_intent::Utf16ComponentName;
use native_framework::native_rect::Rect;
use crate::native_wm_persister_queue::{PersisterQueue, WriteQueueItem};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_throwable_sdk as throwable;
use native_framework::native_xml::{Event, ResolvedReader};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

const TAG: &str = "LaunchParamsPersister";
const FOLDER: &str = "launch_params";
const SUFFIX: &[u16] = &[b'.' as u16, b'x' as u16, b'm' as u16, b'l' as u16];

/// File/owner failures before the per-file `catch (Exception)` in loadLaunchParams.
#[derive(Debug)]
pub enum LaunchParamsError {
    /// Same original parser/stream/Throwable, retaining its source through dispatch.
    Original(CallbackFailure),
    /// Shared Environment owner could not resolve the Android data directory.
    Environment(native_framework::native_environment_root::Failure),
    /// Shared Java File path construction failed.
    Path(PathError),
    /// The original File query failed before the per-file recovery catch.
    Query(QueryError),
    /// The constructor-created persister has not received its PackageList.
    PackageListUnavailable,
    /// The existing CE directory yielded a null File.listFiles result.
    NullFileList,
}

impl std::fmt::Display for LaunchParamsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Original(error) => error.fmt(f),
            Self::Environment(error) => write!(f, "Environment data path: {error}"),
            Self::Path(error) => write!(f, "LaunchParams File path: {error}"),
            Self::Query(error) => write!(f, "LaunchParams File query: {error}"),
            Self::PackageListUnavailable => f.write_str("LaunchParamsPersister.mPackageList is null"),
            Self::NullFileList => f.write_str("LaunchParams folder.listFiles returned null"),
        }
    }
}
impl std::error::Error for LaunchParamsError {}
impl LaunchParamsError {
    /// Transfers the actual producer readout without turning unknown failures into Exception.
    pub(in crate::native_activity_task_manager) fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Original(error) => error,
            Self::Environment(error) => match error.into_uncaught() {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(error) => CallbackFailure::new(error),
            },
            Self::Path(error) => file_failure(OperationError::Path(error)),
            Self::Query(error) => file_failure(OperationError::FileSystem(error)),
            Self::PackageListUnavailable | Self::NullFileList => throwable::null_pointer_failure(),
        }
    }
}
impl From<PathError> for LaunchParamsError {
    fn from(error: PathError) -> Self { Self::Path(error) }
}
impl From<QueryError> for LaunchParamsError {
    fn from(error: QueryError) -> Self { Self::Query(error) }
}

#[derive(Default)]
#[allow(dead_code)] // Restored values are consumed by LaunchParamsController's later task lookup.
struct PersistableLaunchParams {
    bounds: Rect,
    display_unique_id: Option<Vec<u16>>,
    windowing_mode: i32,
    window_layout_affinity: Option<Vec<u16>>,
    timestamp: i64,
}
struct State {
    // PackageList is a copy-in-time name array. The registration retains that same PMS wrapper
    // and observer identity; no fresh Package lookup occurs when a user unlocks.
    package_names: Option<Vec<Vec<u16>>>,
    registration: Option<Box<dyn ActivityTaskManagerPackageListRegistration>>,
    // SparseArray<ArrayMap> ordering: users sorted, components in insertion/file-list order.
    records: BTreeMap<i32, Vec<(Utf16ComponentName, PersistableLaunchParams)>>,
    // The original affinity map is NOT cleared by onCleanupUser or package removal.
    affinities: Vec<(Vec<u16>, Vec<Utf16ComponentName>)>,
}

/// Immediate value read from the original restored per-user map. This is not another cache:
/// LaunchParamsController resolves its nullable display against the live Root after the borrow.
pub(in crate::native_activity_task_manager) struct PersistedLaunchParams {
    pub(in crate::native_activity_task_manager) bounds: Rect,
    pub(in crate::native_activity_task_manager) display_unique_id: Option<Vec<u16>>,
    pub(in crate::native_activity_task_manager) windowing_mode: i32,
}

/// The constructor-created persister retained by the same TaskSupervisor.
pub(in crate::native_activity_task_manager) struct LaunchParamsPersister {
    queue: Arc<PersisterQueue>,
    global: Arc<ActivityTaskGlobal>,
    state: Mutex<State>,
}

impl LaunchParamsPersister {
    pub(in crate::native_activity_task_manager) fn get_launch_params(&self, _guard: &ActivityTaskMonitorGuard<'_>,
        name: Option<&Utf16ComponentName>, user_id: i32, affinity: Option<&[u16]>)
        -> Option<PersistedLaunchParams> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let records = state.records.get(&user_id)?;
        let mut selected = name.and_then(|name| records.iter()
            .find(|(component, _)| component == name).map(|(_, params)| params));
        if let Some(affinity) = affinity {
            if let Some((_, candidates)) = state.affinities.iter()
                .find(|(existing, _)| existing.as_slice() == affinity) {
                for candidate in candidates {
                    let Some((_, params)) = records.iter()
                        .find(|(component, _)| component == candidate) else { continue; };
                    if selected.map_or(true, |current| params.timestamp > current.timestamp) {
                        selected = Some(params);
                    }
                }
            }
        }
        let selected = selected?;
        Some(PersistedLaunchParams { bounds: selected.bounds,
            display_unique_id: selected.display_unique_id.clone(),
            windowing_mode: selected.windowing_mode })
    }

    pub(in crate::native_activity_task_manager) fn new(queue: Arc<PersisterQueue>, global: Arc<ActivityTaskGlobal>) -> Arc<Self> {
        Arc::new(Self { queue, global, state: Mutex::new(State {
            package_names: None, registration: None, records: BTreeMap::new(),
            affinities: Vec::new(),
        }) })
    }

    pub(in crate::native_activity_task_manager) fn package_observer(self: &Arc<Self>)
        -> Arc<dyn ActivityTaskManagerPackageRemovedObserver> {
        Arc::new(PackageObserver { persister: Arc::clone(self) })
    }

    /// Original onSystemReady's mPackageList assignment at the Package getPackageList return.
    pub(in crate::native_activity_task_manager) fn install_package_list(&self, _guard: &ActivityTaskMonitorGuard<'_>,
        names: Vec<String>, registration: Box<dyn ActivityTaskManagerPackageListRegistration>) {
        let names = names.into_iter().map(|name| name.to_utf16_vec()).collect();
        let old = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.package_names = Some(names);
            state.registration.replace(registration)
        };
        drop(old);
    }

    /// Original onCleanupUser only removes the user entry, retaining affinity entries and the
    /// PackageList observer. No file delete or queue item occurs at this Lifecycle callback.
    pub(in crate::native_activity_task_manager) fn on_cleanup_user(&self, _guard: &ActivityTaskMonitorGuard<'_>, user_id: i32) {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
            .records.remove(&user_id);
    }

    /// Original onUnlockUser: check directory before reading PackageList, materialize the
    /// entire File.listFiles array, then commit the empty user map before scanning entries.
    /// Valid records survive a later malformed file; cleanup uses the same writer queue.
    pub(in crate::native_activity_task_manager) fn on_unlock_user(&self, _guard: &ActivityTaskMonitorGuard<'_>, user_id: i32)
        -> Result<(), LaunchParamsError> {
        let folder = launch_params_folder(user_id)?;
        if !folder.is_directory()? {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, TAG,
                &format!("Didn't find launch param folder for user {user_id}"));
            return Ok(());
        }
        let packages = self.state.lock().unwrap_or_else(|error| error.into_inner())
            .package_names.clone().ok_or(LaunchParamsError::PackageListUnavailable)?;
        let files = folder.list_files()?.ok_or(LaunchParamsError::NullFileList)?;
        self.state.lock().unwrap_or_else(|error| error.into_inner())
            .records.insert(user_id, Vec::with_capacity(files.len()));
        let mut files_to_delete = Vec::new();
        for file in files {
            if !file.is_file()? {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("{} is not a file.", String::from_utf16_lossy(file.as_utf16())));
                continue;
            }
            let mut current = file;
            let mut name = current.name().to_vec();
            if !name.ends_with(SUFFIX) {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Unexpected params file name: {}", String::from_utf16_lossy(&name)));
                files_to_delete.push(current);
                continue;
            }
            if let Some(index) = name.iter().position(|unit| *unit == u16::from(b'_')) {
                if name[index + 1..].contains(&u16::from(b'_')) {
                    files_to_delete.push(current);
                    continue;
                }
                for unit in &mut name { if *unit == u16::from(b'_') { *unit = u16::from(b'-'); } }
                let renamed = folder.child(Some(&name))?;
                if current.rename_to(&renamed)? {
                    current = renamed;
                } else {
                    files_to_delete.push(current);
                    continue;
                }
            }
            let mut component = name[..name.len() - SUFFIX.len()].to_vec();
            for unit in &mut component { if *unit == u16::from(b'-') { *unit = u16::from(b'/'); } }
            let Some(component) = Utf16ComponentName::unflatten_utf16(&component) else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Unexpected file name: {}", String::from_utf16_lossy(&name)));
                files_to_delete.push(current);
                continue;
            };
            if !packages.iter().any(|package| package.as_slice() == component.package_utf16()) {
                files_to_delete.push(current);
                continue;
            }
            let restored = restore(&current, |params| {
                    let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                    let entries = state.records.get_mut(&user_id).expect("user map inserted before scan");
                    if let Some((_, existing)) = entries.iter_mut().find(|(name, _)| name == &component) {
                        *existing = params;
                    } else {
                        entries.push((component.clone(), params));
                    }
                    let affinity = entries.iter().find(|(name, _)| name == &component)
                        .and_then(|(_, params)| params.window_layout_affinity.clone());
                    if let Some(affinity) = affinity {
                        match state.affinities.iter_mut().find(|(key, _)| key == &affinity) {
                            Some((_, components)) if !components.contains(&component) => components.push(component.clone()),
                            Some(_) => {},
                            None => state.affinities.push((affinity, vec![component.clone()])),
                        }
                    }
                });
            match restored {
                Ok(()) => {},
                Err(error) if throwable::is_exception(&error) => {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                        &format!("Failed to restore launch params for {:?}: {error}", component));
                    files_to_delete.push(current);
                }
                Err(error) => return Err(LaunchParamsError::Original(error)),
            }
        }
        if !files_to_delete.is_empty() {
            self.queue.add_item(Arc::new(CleanUpComponentQueueItem { files: files_to_delete }), true);
        }
        Ok(())
    }
}

struct CleanUpComponentQueueItem { files: Vec<FilePath> }
impl WriteQueueItem for CleanUpComponentQueueItem {
    fn process(&self) -> Result<(), CallbackFailure> {
        for file in &self.files {
            if !file.delete().map_err(|error|
                file_failure(OperationError::FileSystem(error)))? {
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Failed to delete {}", String::from_utf16_lossy(file.as_utf16())));
            }
        }
        Ok(())
    }
}

struct PackageObserver {
    persister: Arc<LaunchParamsPersister>,
}
impl ActivityTaskManagerPackageRemovedObserver for PackageObserver {
    fn on_package_removed(&self, _package_name: &str, _uid: i32) -> Result<(), String> {
        let _guard = self.persister.global.enter_monitor();
        Err("LaunchParamsPersister.removeRecordForPackage queue cleanup is unfinished".to_owned())
    }
}

fn launch_params_folder(user_id: i32) -> Result<FilePath, LaunchParamsError> {
    let root = native_framework::native_environment_root::data_path().map_err(LaunchParamsError::Environment)?;
    let mut folder = FilePath::new(Some(root))?;
    for child in ["system_ce".to_owned(), user_id.to_string(), FOLDER.to_owned()] {
        folder = folder.child(Some(&child.to_utf16_vec()))?;
    }
    Ok(folder)
}

fn file_failure(error: OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn stream_failure(error: file_stream::Error) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn xml_failure(error: std::io::Error) -> CallbackFailure {
    match native_framework::native_xml::into_uncaught(error) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}

// The map/affinity publication is INSIDE try-with-resources, before close. A failed close
// therefore leaves the successfully restored map prefix and also queues the file for cleanup
// only if the primary actual Throwable is an Exception. Unknown/Native/Error never delete it.
fn restore(file: &FilePath, publish: impl FnOnce(PersistableLaunchParams))
    -> Result<(), CallbackFailure> {
    read_persister_xml(file.as_utf16(), |parser| {
        let mut params = PersistableLaunchParams::default();
        loop {
            match parser.next_event().map_err(xml_failure)? {
                Event::Start(element) if element.name == "launch_params" => {
                    for attribute in element.attributes {
                        match attribute.name.as_str() {
                            "display_unique_id" => params.display_unique_id = attribute.value.as_utf16(),
                            "windowing_mode" => params.windowing_mode =
                                native_integer::parse_int(attribute.value.as_utf16().as_deref())?,
                            "bounds" => {
                                if let Some(bounds) = Rect::unflatten_from_string(
                                    attribute.value.as_string().as_deref())
                                    ? {
                                    params.bounds = bounds;
                                }
                            }
                            "window_layout_affinity" => params.window_layout_affinity =
                                attribute.value.as_utf16(),
                            _ => {},
                        }
                    }
                    params.timestamp = file.last_modified().map_err(|error|
                        file_failure(OperationError::FileSystem(error)))?;
                }
                Event::Start(element) => {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                        TAG, &format!("Unexpected tag name: {}", element.name));
                }
                Event::End { .. } | Event::EndDocument => break,
                Event::Text(_) => {},
            }
        }
        publish(params);
        Ok(())
    })
}

/// Task and launch-parameter XML both use the original stream and throwable
/// suppression rules. The reader borrows the same open FileInputStream.
pub(super) fn read_persister_xml(
    path: &[u16],
    read: impl FnOnce(&mut ResolvedReader) -> Result<(), CallbackFailure>,
) -> Result<(), CallbackFailure> {
    let input = FileInputStream::open(path).map_err(stream_failure)?;
    let result = (|| {
        let mut parser = ResolvedReader::resolve_pull_parser(&input).map_err(xml_failure)?;
        read(&mut parser)
    })();
    let close = input.close().map_err(stream_failure);
    match (result, close) {
        (Err(primary), Err(close)) => {
            let readout = throwable::borrowed_readout(&primary);
            let cause = readout.and_then(|_| throwable::retained_cause(&close));
            if let (Some(readout), Some(cause)) = (readout, cause) {
                let suppression = unsafe { throwable::add_suppressed(readout, cause) };
                match suppression {
                    Ok(()) => Err(primary),
                    Err(error) => Err(error),
                }
            } else {
                // No real Throwable/suppression owner exists for an opaque Native failure.
                // Preserve both original failures, explicitly WITHOUT Exception membership.
                Err(CallbackFailure::new(UnclassifiedClose { primary, close }))
            }
        },
        (Err(primary), Ok(())) => Err(primary),
        (Ok(_), Err(close)) => Err(close),
        (Ok(()), Ok(())) => Ok(()),
    }
}

#[derive(Debug)]
struct UnclassifiedClose { primary: CallbackFailure, close: CallbackFailure }
impl std::fmt::Display for UnclassifiedClose {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "{} (unclassified close failure retained: {})", self.primary, self.close)
    }
}
impl std::error::Error for UnclassifiedClose {}

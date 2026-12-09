// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageManager's Android 14 clean-shutdown edge.
//!
//! `PackageManagerService.shutdown()` is invoked synchronously by `ShutdownThread`. This module
//! owns that Package call boundary and Package's usage/package-list persistence on the retained
//! Package Handlers. It does not own Power sequencing or PackageWatchdog observer state.

#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::activity_manager_consumer::ActivityManagerPermissionGidSource;
use super::restrictions_persistence::PackageRestrictionsPersistence;
use super::settings_persistence::PackageSettingsPersistence;
use super::{PackageMutationLock, PackageSnapshot};
use native_framework::native_atomic_file::{open_atomic_read, start_atomic_write};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{
    Handler, MessageOptions, ObjectToken, TypedEventDispatcher, TypedHandler,
};
use crate::native_package_state::settings::PackageSettingsRegistry;
use crate::native_package_state::package_list::{JournalFailure, journal_callback_failure};
use native_framework::native_handler_runtime::CallbackFailure;
use crate::native_user_client::UserSnapshotAuthority;
use std::collections::BTreeMap;
#[cfg(test)]
use std::fs;
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, Weak};

const PACKAGE_USAGE_FILE: &str = "package-usage.list";
const PACKAGE_USAGE_MAGIC_V1: &str = "PACKAGE_USAGE__VERSION_1";
pub const NOTIFY_PACKAGE_USE_REASONS_COUNT: usize = 8;
const WRITE_PACKAGE_LIST: i32 = 19;
const WRITE_SETTINGS_DELAY_MILLIS: u64 = 10_000;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Process-local edge to the independent PackageWatchdog authority.
/// `write_now` must hold Watchdog's own lock, cancel its retained delayed-save callback, prune
/// observers and synchronously save only when its live observer registry is non-empty.
pub trait PackageWatchdogShutdownEndpoint: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn write_now(&self) -> Result<(), String>;
}

/// Package-owned persistence operation performed by `PackageManagerService.shutdown()`.
pub trait PackageShutdownPersistence: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn write_usage_and_flush_pending_settings(&self) -> Result<(), JournalFailure>;
}

pub struct PackageManagerShutdownDependencies {
    pub package_watchdog: Arc<dyn PackageWatchdogShutdownEndpoint>,
    pub persistence: Arc<dyn PackageShutdownPersistence>,
}

pub struct NativePackageManagerShutdownEndpoint {
    package_watchdog: Arc<dyn PackageWatchdogShutdownEndpoint>,
    persistence: Arc<dyn PackageShutdownPersistence>,
}

impl NativePackageManagerShutdownEndpoint {
    pub fn new(dependencies: PackageManagerShutdownDependencies) -> Arc<Self> {
        Arc::new(Self {
            package_watchdog: dependencies.package_watchdog,
            persistence: dependencies.persistence,
        })
    }

    pub fn ensure_ready(&self) -> Result<(), String> {
        let mut failures = Vec::new();
        collect_failure(
            "PackageWatchdog",
            self.package_watchdog.ensure_ready(),
            &mut failures,
        );
        collect_failure(
            "Package persistence",
            self.persistence.ensure_ready(),
            &mut failures,
        );
        finish_failures(
            "PackageManager shutdown dependencies are not ready",
            failures,
        )
    }

    /// CompilerStats, DexManager package-dex usage and DynamicCodeLogger are absent because D02
    /// classifies those ART/DEX-runtime mechanisms as not applicable to this Native-only product.
    pub fn shutdown(&self) -> Result<(), CallbackFailure> {
        let mut failures = Vec::new();
        collect_failure(
            "PackageWatchdog",
            self.package_watchdog.write_now(),
            &mut failures,
        );
        match self.persistence.write_usage_and_flush_pending_settings() {
            Ok(()) => (),
            Err(JournalFailure::Original(error)) => return Err(error),
            Err(JournalFailure::Diagnostic(error)) => failures.push(format!("Package persistence: {error}")),
        }
        finish_failures("PackageManager shutdown failed", failures)
            .map_err(|error| JournalFailure::from(error).into_callback_failure())
    }
}

#[derive(Clone, Debug)]
pub(crate) struct PackageUsageHistory {
    loaded: bool,
    historical_available: bool,
    by_package: BTreeMap<String, [i64; NOTIFY_PACKAGE_USE_REASONS_COUNT]>,
}

impl Default for PackageUsageHistory {
    fn default() -> Self {
        Self {
            loaded: false,
            historical_available: true,
            by_package: BTreeMap::new(),
        }
    }
}

impl PackageUsageHistory {
    pub(crate) fn load(
        system_dir: impl AsRef<Path>,
        settings: &PackageSettingsRegistry,
    ) -> io::Result<Self> {
        let path = system_dir.as_ref().join(PACKAGE_USAGE_FILE);
        let mut history = Self {
            loaded: true,
            historical_available: true,
            by_package: BTreeMap::new(),
        };
        let input = match open_atomic_read(&path) {
            Ok(input) => input,
            Err(error) if native_framework::native_atomic_file::is_file_not_found(&error) => {
                history.historical_available = false;
                return Ok(history);
            }
            Err(error) if !native_framework::native_atomic_file::is_io_error(&error) => return Err(error),
            Err(error) => {
                log::warn!("failed to open Package usage history: {error}");
                return Ok(history);
            }
        };
        if let Err(error) = history.read_internal(input, settings) {
            if !native_framework::native_atomic_file::is_io_error(&error) {
                return Err(error);
            }
            log::warn!("failed to read Package usage history: {error}");
        }
        Ok(history)
    }

    fn read_internal(
        &mut self,
        input: impl io::Read,
        settings: &PackageSettingsRegistry,
    ) -> io::Result<()> {
        let mut input = BufReader::new(input);
        let Some(first_line) = read_line(&mut input)? else {
            return Ok(());
        };
        if first_line == PACKAGE_USAGE_MAGIC_V1 {
            while let Some(line) = read_line(&mut input)? {
                self.read_v1_line(settings, &line)?;
            }
        } else {
            self.read_v0_line(settings, &first_line)?;
            while let Some(line) = read_line(&mut input)? {
                self.read_v0_line(settings, &line)?;
            }
        }
        Ok(())
    }

    fn read_v0_line(&mut self, settings: &PackageSettingsRegistry, line: &str) -> io::Result<()> {
        let tokens = line.split(' ').collect::<Vec<_>>();
        if tokens.len() != 2 {
            return Err(invalid_data(format!(
                "failed to parse {line:?} as package-timestamp pair"
            )));
        }
        if settings.package(tokens[0]).is_none() {
            return Ok(());
        }
        let timestamp = parse_timestamp(tokens[1])?;
        self.by_package.insert(
            tokens[0].to_owned(),
            [timestamp; NOTIFY_PACKAGE_USE_REASONS_COUNT],
        );
        Ok(())
    }

    fn read_v1_line(&mut self, settings: &PackageSettingsRegistry, line: &str) -> io::Result<()> {
        let tokens = line.split(' ').collect::<Vec<_>>();
        if tokens.len() != NOTIFY_PACKAGE_USE_REASONS_COUNT + 1 {
            return Err(invalid_data(format!(
                "failed to parse {line:?} as package timestamp array"
            )));
        }
        if settings.package(tokens[0]).is_none() {
            return Ok(());
        }
        let times = self.by_package.entry(tokens[0].to_owned()).or_default();
        for (reason, token) in tokens[1..].iter().enumerate() {
            times[reason] = parse_timestamp(token)?;
        }
        Ok(())
    }

    pub(crate) fn ensure_ready(&self) -> Result<(), String> {
        self.loaded
            .then_some(())
            .ok_or_else(|| "Package usage history has not completed boot restore".to_owned())
    }

    pub(crate) fn historical_available(&self) -> bool {
        self.historical_available
    }

    /// Mirrors `PackageStateUnserialized.getLatestPackageUseTimeInMills()` over the one
    /// Package-owned usage array.  InstantAppRegistry uses this value while ordering installed
    /// instant-app eviction candidates; absence has the same zero timestamp as AOSP's fresh
    /// transient state.
    pub(crate) fn latest_use_time_millis(&self, package_name: &str) -> i64 {
        self.by_package
            .get(package_name)
            .and_then(|times| times.iter().copied().max())
            .unwrap_or(0)
    }

    pub(crate) fn notify(
        &mut self,
        settings: &PackageSettingsRegistry,
        package_name: &str,
        reason: usize,
        time_millis: i64,
    ) -> Result<bool, String> {
        if reason >= NOTIFY_PACKAGE_USE_REASONS_COUNT {
            return Err(format!("invalid Package usage reason {reason}"));
        }
        if settings.package(package_name).is_none() {
            return Ok(false);
        }
        self.by_package.entry(package_name.to_owned()).or_default()[reason] = time_millis;
        Ok(true)
    }

    fn write_now(
        &self,
        system_dir: &Path,
        settings: &PackageSettingsRegistry,
    ) -> Result<(), String> {
        let path = system_dir.join(PACKAGE_USAGE_FILE);
        let (output, _) = start_atomic_write(&path)
            .map_err(|error| format!("start Package usage AtomicFile: {error}"))?;
        let mut output = BufWriter::new(output);
        if let Err(error) = set_package_usage_permissions(&path) {
            // Non-errno policy failure is not PackageUsage's IOException catch. Do not
            // flush abandoned buffered bytes or delete .new as a second local protocol.
            drop(output.into_parts().0);
            return Err(format!("set Package usage file metadata: {error}"));
        }
        let result = (|| -> io::Result<()> {
            writeln!(output, "{PACKAGE_USAGE_MAGIC_V1}")?;
            for (package_name, _) in settings.packages_in_array_map_order() {
                let Some(times) = self.by_package.get(package_name) else {
                    continue;
                };
                if times.iter().all(|time| *time == 0) {
                    continue;
                }
                write!(output, "{package_name}")?;
                for time in times {
                    write!(output, " {time}")?;
                }
                writeln!(output)?;
            }
            output.flush()?;
            Ok(())
        })();
        // Preserve the original flush-on-success only; BufWriter's Drop must not retry a
        // failed write before AtomicFile sync/close/failWrite.
        let output = output.into_parts().0;
        if let Err(error) = result {
            if native_framework::native_atomic_file::is_io_error(&error) {
                native_framework::native_atomic_file::fail_atomic_write(&path, &output)
                    .map_err(|error| error.to_string())?;
            }
            return Err(format!("write Package usage AtomicFile: {error}"));
        }
        native_framework::native_atomic_file::finish_atomic_write(&path, &output)
            .map_err(|error| format!("finish Package usage AtomicFile: {error}"))
    }
}

#[derive(Clone, Copy)]
enum PackageListEvent {
    Write,
}

struct PackageListDispatcher {
    inner: Weak<PackageListPersistenceInner>,
}

impl TypedEventDispatcher<PackageListEvent> for PackageListDispatcher {
    fn dispatch(&self, event: PackageListEvent) {
        self.try_dispatch(event).expect("PackageHandler packages.list failure");
    }
    fn try_dispatch(&self, event: PackageListEvent) -> Result<(), CallbackFailure> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(());
        };
        match event {
            PackageListEvent::Write => {
                let _ = inner
                    .events
                    .handler()
                    .remove_messages_with_token(WRITE_PACKAGE_LIST, Some(inner.owner_token));
                if let Err(error) = inner.write_now_locked_by_owner() {
                    match error {
                        JournalFailure::Original(error) => return Err(error),
                        JournalFailure::Diagnostic(error) => log::error!("unable to write delayed packages.list: {error}"),
                    }
                }
            }
        }
        Ok(())
    }
}

struct PackageListPersistenceInner {
    snapshot: Weak<RwLock<PackageSnapshot>>,
    mutation_lock: PackageMutationLock,
    system_dir: PathBuf,
    events: TypedHandler<PackageListEvent>,
    owner_token: ObjectToken,
    live_sources: Mutex<Option<PackageListLiveSources>>,
}

#[derive(Clone)]
struct PackageListLiveSources {
    users: UserSnapshotAuthority,
    permission_gids: Weak<dyn ActivityManagerPermissionGidSource>,
}

impl PackageListPersistenceInner {
    fn write_now_locked(&self) -> Result<(), JournalFailure> {
        let sources = lock_unpoisoned(&self.live_sources)
            .clone()
            .ok_or_else(|| "Package list User/Permission sources are not attached".to_owned())?;
        let create_context = crate::native_package_state::package_list::PackagesListCreateContext::begin(&self.system_dir)
            .map_err(|error| JournalFailure::Original(journal_callback_failure(error)))?;
        let user_ids = {
            let _identity = BinderCallingIdentity::clear();
            sources.users.queried_user_ids(true, true)?
        };
        let permission_gids = sources
            .permission_gids
            .upgrade()
            .ok_or_else(|| "Package list Permission GID owner was released".to_owned())?;
        let snapshot = self
            .snapshot
            .upgrade()
            .ok_or_else(|| "Package snapshot authority was released".to_owned())?;
        let (mut packages, names) = {
            let snapshot = snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            (
                snapshot.packages.clone(),
                snapshot
                    .settings
                    .packages_in_array_map_order()
                    .map(|(name, _)| name.to_owned())
                    .collect::<Vec<_>>(),
            )
        };
        // Keep the PMS mutation lock, but do not hold the snapshot lock while consulting
        // Permission (which itself consults User). No cached GIDs are reused for this write.
        for name in &names {
            let Some(mut record) = packages.package(name).cloned() else { continue; };
            record.gids.clear();
            for user_id in &user_ids {
                let uid = user_id
                    .checked_mul(crate::native_package_state::package_list::PER_USER_RANGE)
                    .and_then(|base| base.checked_add(record.app_id()))
                    .ok_or_else(|| format!("Android UID overflow deriving GIDs for {name}"))?;
                record
                    .gids
                    .extend(permission_gids.permission_gids_for_uid(uid)?);
            }
            packages.upsert(record).map_err(|error| error.to_string())?;
        }
        packages.write_journaled_in_settings_order(&create_context, &names)
            .map_err(|error| JournalFailure::Original(journal_callback_failure(error)))?;
        drop(create_context);
        snapshot
            .write()
            .map_err(|_| "Package snapshot write lock poisoned".to_owned())?
            .packages = packages;
        Ok(())
    }

    fn write_now_locked_by_owner(&self) -> Result<(), JournalFailure> {
        self.mutation_lock.with_lock(|| self.write_now_locked())
    }
}

#[derive(Clone)]
pub(crate) struct PackageListPersistence {
    inner: Arc<PackageListPersistenceInner>,
}

impl PackageListPersistence {
    pub(crate) fn new(
        snapshot: &Arc<RwLock<PackageSnapshot>>,
        mutation_lock: PackageMutationLock,
        package_handler: &Handler,
        system_dir: impl AsRef<Path>,
    ) -> Result<Self, String> {
        let system_dir = system_dir.as_ref();
        if system_dir.as_os_str().is_empty() {
            return Err("Package list system directory is empty".to_owned());
        }
        let inner = Arc::new_cyclic(|weak| PackageListPersistenceInner {
            snapshot: Arc::downgrade(snapshot),
            mutation_lock,
            system_dir: system_dir.to_path_buf(),
            events: package_handler.typed(Arc::new(PackageListDispatcher {
                inner: weak.clone(),
            })),
            owner_token: ObjectToken::new(),
            live_sources: Mutex::new(None),
        });
        Ok(Self { inner })
    }

    pub(crate) fn schedule(&self) -> Result<(), String> {
        if self.has_pending_write() {
            return Ok(());
        }
        self.inner
            .events
            .send_delayed(
                PackageListEvent::Write,
                WRITE_SETTINGS_DELAY_MILLIS,
                MessageOptions {
                    what: WRITE_PACKAGE_LIST,
                    object_token: Some(self.inner.owner_token),
                    ..MessageOptions::default()
                },
            )
            .map_err(|error| format!("PackageHandler rejected packages.list write: {error}"))
    }

    pub(crate) fn attach_live_sources(
        &self,
        users: UserSnapshotAuthority,
        permission_gids: &Arc<dyn ActivityManagerPermissionGidSource>,
    ) -> Result<(), String> {
        let mut sources = lock_unpoisoned(&self.inner.live_sources);
        if sources.is_some() {
            return Err("Package list live sources already attached".to_owned());
        }
        *sources = Some(PackageListLiveSources {
            users,
            permission_gids: Arc::downgrade(permission_gids),
        });
        Ok(())
    }

    pub(crate) fn write_now(&self) -> Result<(), JournalFailure> {
        self.inner.write_now_locked_by_owner()
    }

    fn ensure_ready(&self) -> Result<(), String> {
        self.inner
            .snapshot
            .upgrade()
            .ok_or_else(|| "Package snapshot authority was released".to_owned())?;
        Ok(())
    }

    fn has_pending_write(&self) -> bool {
        self.inner
            .events
            .handler()
            .has_messages(WRITE_PACKAGE_LIST, Some(self.inner.owner_token))
    }
}

pub(crate) struct NativePackageShutdownPersistence {
    snapshot: Weak<RwLock<PackageSnapshot>>,
    mutation_lock: PackageMutationLock,
    usage: Arc<Mutex<PackageUsageHistory>>,
    settings: PackageSettingsPersistence,
    restrictions: PackageRestrictionsPersistence,
    package_list: PackageListPersistence,
    system_dir: PathBuf,
}

impl NativePackageShutdownPersistence {
    pub(crate) fn new(
        snapshot: &Arc<RwLock<PackageSnapshot>>,
        mutation_lock: PackageMutationLock,
        usage: Arc<Mutex<PackageUsageHistory>>,
        settings: PackageSettingsPersistence,
        restrictions: PackageRestrictionsPersistence,
        package_list: PackageListPersistence,
        system_dir: impl AsRef<Path>,
    ) -> Arc<Self> {
        Arc::new(Self {
            snapshot: Arc::downgrade(snapshot),
            mutation_lock,
            usage,
            settings,
            restrictions,
            package_list,
            system_dir: system_dir.as_ref().to_path_buf(),
        })
    }
}

impl PackageShutdownPersistence for NativePackageShutdownPersistence {
    fn ensure_ready(&self) -> Result<(), String> {
        let mut failures = Vec::new();
        if self.snapshot.upgrade().is_none() {
            failures.push("Package snapshot authority was released".to_owned());
        }
        collect_failure(
            "usage",
            lock_unpoisoned(&self.usage).ensure_ready(),
            &mut failures,
        );
        collect_failure("settings", self.settings.ensure_ready(), &mut failures);
        collect_failure(
            "restrictions",
            self.restrictions.ensure_ready(),
            &mut failures,
        );
        collect_failure(
            "packages.list",
            self.package_list.ensure_ready(),
            &mut failures,
        );
        finish_failures("Package persistence is not ready", failures)
    }

    fn write_usage_and_flush_pending_settings(&self) -> Result<(), JournalFailure> {
        // Domain is a sibling authority. Snapshot it before the PMS monitor, then commit those
        // immutable fragments only if Package's real queue tokens require a full Settings write.
        let prepared_settings = self.settings.prepare_shutdown_write();
        self.mutation_lock.with_lock(|| -> Result<(), JournalFailure> {
            let snapshot = self
                .snapshot
                .upgrade()
                .ok_or_else(|| "Package snapshot authority was released".to_owned())?;
            let snapshot = snapshot
                .read()
                .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
            let mut failures = Vec::new();
            collect_failure(
                "package usage",
                lock_unpoisoned(&self.usage).write_now(&self.system_dir, &snapshot.settings),
                &mut failures,
            );
            let settings_pending = self.settings.has_pending_write();
            let restrictions_pending = self.restrictions.has_pending_write();
            let package_list_pending = self.package_list.has_pending_write();
            drop(snapshot);

            if settings_pending || restrictions_pending || package_list_pending {
                match &prepared_settings {
                    Ok(domain_fragments) => {
                        match self.settings.write_prepared_locked(domain_fragments) {
                            Ok(()) => (),
                            Err(JournalFailure::Original(error)) => return Err(JournalFailure::Original(error)),
                            Err(JournalFailure::Diagnostic(error)) => failures.push(format!("global settings: {error}")),
                        }
                    }
                    Err(error) => {
                        failures.push(format!("prepare DomainVerification settings: {error}"))
                    }
                }
                // The shared Settings.writeLPr(sync=true) tail writes packages.list once,
                // synchronously writes restrictions, and schedules runtime permissions.
                // Do not append a second derived pass or force runtime persistence synchronous.
            }
            finish_failures("Package shutdown persistence failed", failures).map_err(Into::into)
        })
    }
}

fn read_line(input: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut bytes = Vec::new();
    let count = input.read_until(b'\n', &mut bytes)?;
    if count == 0 {
        return Ok(None);
    }
    if bytes.last() != Some(&b'\n') {
        return Err(invalid_data("unexpected EOF in Package usage history"));
    }
    bytes.pop();
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|error| invalid_data(format!("Package usage history is not UTF-8: {error}")))
}

fn parse_timestamp(token: &str) -> io::Result<i64> {
    token
        .parse()
        .map_err(|_| invalid_data(format!("failed to parse {token:?} as a timestamp")))
}

fn invalid_data(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn set_package_usage_permissions(authoritative_path: &Path) -> io::Result<()> {
    let path = authoritative_path
        .to_str()
        .ok_or_else(|| invalid_data("Package usage path is not a Unicode string"))?;
    // PackageUsage.java changes the BASE pathname after buffering the .new stream. It does
    // not fchmod/fchown the new fd or apply packages.list's SELinux labeling protocol.
    let _ = native_framework::native_file_utils::set_permissions(
        &path.to_utf16_vec(),
        0o640,
        1000,
        1032,
    )
    .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    Ok(())
}

fn collect_failure(label: &str, result: Result<(), String>, failures: &mut Vec<String>) {
    if let Err(error) = result {
        failures.push(format!("{label}: {error}"));
    }
}

fn finish_failures(prefix: &str, failures: Vec<String>) -> Result<(), String> {
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!("{prefix}: {}", failures.join("; ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    fn package_settings() -> PackageSettingsRegistry {
        PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.one" codePath="/data/app/one/base.apk"
                    publicFlags="0" privateFlags="0" userId="10040"/>
                <package name="com.example.two" codePath="/data/app/two/base.apk"
                    publicFlags="0" privateFlags="0" userId="10041"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap()
    }

    fn temporary_directory(label: &str) -> PathBuf {
        let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "native-package-shutdown-{label}-{}-{serial}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        path
    }

    #[derive(Default)]
    struct FakeWatchdog {
        readiness: Mutex<VecDeque<Result<(), String>>>,
        writes: Mutex<VecDeque<Result<(), String>>>,
        calls: Arc<Mutex<Vec<&'static str>>>,
    }

    impl PackageWatchdogShutdownEndpoint for FakeWatchdog {
        fn ensure_ready(&self) -> Result<(), String> {
            lock_unpoisoned(&self.readiness)
                .pop_front()
                .unwrap_or(Ok(()))
        }

        fn write_now(&self) -> Result<(), String> {
            lock_unpoisoned(&self.calls).push("watchdog");
            lock_unpoisoned(&self.writes).pop_front().unwrap_or(Ok(()))
        }
    }

    #[derive(Default)]
    struct FakePersistence {
        readiness: Mutex<VecDeque<Result<(), String>>>,
        writes: Mutex<VecDeque<Result<(), String>>>,
        calls: Arc<Mutex<Vec<&'static str>>>,
    }

    impl PackageShutdownPersistence for FakePersistence {
        fn ensure_ready(&self) -> Result<(), String> {
            lock_unpoisoned(&self.readiness)
                .pop_front()
                .unwrap_or(Ok(()))
        }

        fn write_usage_and_flush_pending_settings(&self) -> Result<(), JournalFailure> {
            lock_unpoisoned(&self.calls).push("persistence");
            lock_unpoisoned(&self.writes).pop_front().unwrap_or(Ok(()))
                .map_err(JournalFailure::from)
        }
    }

    fn endpoint(
        watchdog: Arc<FakeWatchdog>,
        persistence: Arc<FakePersistence>,
    ) -> Arc<NativePackageManagerShutdownEndpoint> {
        NativePackageManagerShutdownEndpoint::new(PackageManagerShutdownDependencies {
            package_watchdog: watchdog,
            persistence,
        })
    }

    #[test]
    fn shutdown_preserves_source_order_and_repeats_without_a_latch() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let watchdog = Arc::new(FakeWatchdog {
            calls: calls.clone(),
            ..FakeWatchdog::default()
        });
        let persistence = Arc::new(FakePersistence {
            calls: calls.clone(),
            ..FakePersistence::default()
        });
        let endpoint = endpoint(watchdog, persistence);

        endpoint.shutdown().unwrap();
        endpoint.shutdown().unwrap();

        assert_eq!(
            lock_unpoisoned(&calls).as_slice(),
            ["watchdog", "persistence", "watchdog", "persistence"]
        );
    }

    #[test]
    fn shutdown_attempts_both_owners_and_reports_every_failure() {
        let watchdog = Arc::new(FakeWatchdog::default());
        lock_unpoisoned(&watchdog.writes).push_back(Err("observer write failed".to_owned()));
        let persistence = Arc::new(FakePersistence::default());
        lock_unpoisoned(&persistence.writes).push_back(Err("settings write failed".to_owned()));
        let endpoint = endpoint(watchdog, persistence);

        assert_eq!(
            endpoint.shutdown().unwrap_err().to_string(),
            "PackageManager shutdown failed: PackageWatchdog: observer write failed; Package persistence: settings write failed"
        );
    }

    #[test]
    fn readiness_checks_all_dependencies_and_is_not_latched() {
        let watchdog = Arc::new(FakeWatchdog::default());
        lock_unpoisoned(&watchdog.readiness).extend([Err("not composed".to_owned()), Ok(())]);
        let persistence = Arc::new(FakePersistence::default());
        lock_unpoisoned(&persistence.readiness)
            .extend([Err("usage unavailable".to_owned()), Ok(())]);
        let endpoint = endpoint(watchdog, persistence);

        assert_eq!(
            endpoint.ensure_ready().unwrap_err(),
            "PackageManager shutdown dependencies are not ready: PackageWatchdog: not composed; Package persistence: usage unavailable"
        );
        endpoint.ensure_ready().unwrap();
    }

    #[test]
    fn usage_v0_upgrade_and_v1_atomic_round_trip_preserve_reason_slots() {
        let directory = temporary_directory("usage");
        fs::write(
            directory.join(PACKAGE_USAGE_FILE),
            b"com.example.one 41\nunknown.package 99\n",
        )
        .unwrap();
        let settings = package_settings();
        let mut history = PackageUsageHistory::load(&directory, &settings).unwrap();

        assert!(history.historical_available());
        assert_eq!(
            history.by_package["com.example.one"],
            [41; NOTIFY_PACKAGE_USE_REASONS_COUNT]
        );
        assert!(!history.by_package.contains_key("unknown.package"));
        history
            .notify(&settings, "com.example.one", 3, 1234)
            .unwrap();
        history.write_now(&directory, &settings).unwrap();

        let restored = PackageUsageHistory::load(&directory, &settings).unwrap();
        assert_eq!(restored.by_package["com.example.one"][3], 1234);
        assert_eq!(restored.by_package["com.example.one"][2], 41);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn missing_usage_file_is_ready_but_reports_no_historical_data() {
        let directory = temporary_directory("missing-usage");
        let history = PackageUsageHistory::load(&directory, &package_settings()).unwrap();
        history.ensure_ready().unwrap();
        assert!(!history.historical_available());
        fs::remove_dir_all(directory).unwrap();
    }
}

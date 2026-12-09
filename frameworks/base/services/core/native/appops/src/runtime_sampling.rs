// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 runtime AppOps access-message sampling owner.
//!
//! Package enumeration and resampling run as typed events on the ActivityManager foreground
//! Handler. The seven-day historical filter is submitted through the existing shared
//! AsyncTask-equivalent boundary. Reporting itself remains synchronous under AppOps state.

use super::{
    lock_unpoisoned, AppOpsActivityManagerQueueError, AppOpsActivityManagerQueueHandle,
    AppOpsOperationClock, AppOpsRuntimeMessageCollector,
    AppOpsRuntimeSamplingEventSink, SystemAppOpsOperationClock,
};
use crate::native_appops_state::NUM_OPS;
use std::collections::BTreeSet;
use std::fmt;
use std::sync::{Arc, Mutex};

/// API-34 delay before initial package resampling and rarely-used history initialization.
pub const RARELY_USED_PACKAGES_INITIALIZATION_DELAY_MILLIS: u64 = 300_000;
/// Statsd default sampling strategy.
pub const SAMPLING_STRATEGY_DEFAULT: i32 = 0;
/// Uniform package and uniformly chosen starting-op strategy.
pub const SAMPLING_STRATEGY_UNIFORM: i32 = 1;
/// Newly installed or seven-day rarely-used package strategy.
pub const SAMPLING_STRATEGY_RARELY_USED: i32 = 2;
/// First-minutes-of-boot package strategy.
pub const SAMPLING_STRATEGY_BOOT_TIME_SAMPLING: i32 = 3;
/// Uniform package and all-op strategy.
pub const SAMPLING_STRATEGY_UNIFORM_OPS: i32 = 4;

const OP_NONE: i32 = -1;
const CONFIG_VALIDITY_MILLIS: i64 = 60 * 60 * 1_000;

/// Native value projection of API-34 `RuntimeAppOpAccessMessage`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsRuntimeAccessMessage {
    /// UID whose runtime access was sampled.
    pub uid: u32,
    /// Exact API-34 app-op code.
    pub code: u32,
    /// Resolved package name.
    pub package_name: String,
    /// Canonical attribution tag.
    pub attribution_tag: Option<String>,
    /// Client message or synchronous stack trace.
    pub message: String,
    /// Sampling strategy active when this message won the reservoir.
    pub sampling_strategy: i32,
}

/// Native value projection of API-34 `MessageSamplingConfig`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppOpsSamplingConfig {
    /// Sampled op code, or `OP_NONE` when all ops should report.
    pub sampled_op_code: i32,
    /// Accepted left-circular distance from the sampled op.
    pub acceptable_left_distance: u32,
    /// API-34 wall-clock expiration value one hour after report time.
    pub expiration_time_millis: i64,
}

/// PackageManager facts queried by AppOps' ActivityManager Handler.
pub trait AppOpsRuntimeSamplingEnvironment: Send + Sync {
    /// Returns current-user packages requesting at least one dangerous permission, in
    /// PackageManager order. Owner/readiness failures are not an empty sampling population.
    fn sampling_target_package_names(&self) -> Result<Vec<String>, String>;

    /// Implements `shouldCollectNotes` for the historical runtime-op query.
    fn should_collect_notes(&self, code: u32) -> Result<bool, String>;
}

/// HistoricalRegistry/AsyncTask boundary used by the initial seven-day rare-package filter.
pub trait AppOpsRarelyUsedPackagesInitializer: Send + Sync {
    /// Asynchronously removes candidates with matching seven-day self/trusted-proxied history,
    /// then invokes `completion` on the shared AsyncTask-equivalent executor.
    fn initialize_rarely_used_packages(
        &self,
        candidates: Vec<String>,
        runtime_app_ops: Box<dyn FnOnce() -> Result<Vec<u32>, String> + Send>,
        completion: Box<dyn Fn(AppOpsRarelyUsedPackages) + Send + Sync>,
    ) -> Result<(), String>;
}


/// The original candidates ArraySet retained by Consumer and assigned to the service field.
/// Cloning shares the set; it must not copy its contents at callback completion.
pub type AppOpsRarelyUsedPackages = Arc<Mutex<BTreeSet<String>>>;

/// Randomness corresponding to Java `ThreadLocalRandom` calls.
pub trait AppOpsRuntimeSamplingRandom: Send + Sync {
    /// Uniform float in `[0, 1)`.
    fn next_float(&self) -> f32;
    /// Uniform integer in `0..upper_bound`.
    fn next_bounded(&self, upper_bound: u32) -> u32;
}

/// Process random source backed by the narrow thread-local bridge, with the same ranges as
/// `ThreadLocalRandom` used by AOSP AppOpsService.
pub struct SystemAppOpsRuntimeSamplingRandom;

impl AppOpsRuntimeSamplingRandom for SystemAppOpsRuntimeSamplingRandom {
    fn next_float(&self) -> f32 {
        unsafe { native_appops_random_float() }
    }

    fn next_bounded(&self, upper_bound: u32) -> u32 {
        unsafe { native_appops_random_uniform(upper_bound) }
    }
}

#[derive(Default)]
struct SamplingState {
    sampled_package: Option<String>,
    sampled_app_op_code: i32,
    acceptable_left_distance: u32,
    messages_collected_count: f32,
    rarely_used_packages: AppOpsRarelyUsedPackages,
    sampling_strategy: i32,
    collected_message: Option<AppOpsRuntimeAccessMessage>,
    diagnostics: Vec<AppOpsRuntimeSamplingDiagnostic>,
}

/// Non-fatal sampling diagnostic retained by AppOpsService.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsRuntimeSamplingDiagnostic {
    /// A post-collection resampling event could not reach the AMS owner queue.
    ActivityManagerQueueRejected(AppOpsActivityManagerQueueError),
    /// The shared historical/AsyncTask boundary rejected initialization.
    RarelyUsedInitializationRejected(String),
}

/// Sampling owner construction failure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsRuntimeSamplingError {
    /// The AMS owner queue already had a sampling owner.
    Binding(String),
    /// The initial five-minute Handler event could not be scheduled.
    ActivityManagerQueue(AppOpsActivityManagerQueueError),
}

impl fmt::Display for AppOpsRuntimeSamplingError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Binding(error) => formatter.write_str(error),
            Self::ActivityManagerQueue(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for AppOpsRuntimeSamplingError {}

/// AppOps runtime-message sampling authority.
pub struct AppOpsRuntimeSampling {
    monitor: Arc<native_monitor_client::Monitor>,
    state: Mutex<SamplingState>,
    activity_manager_queue: AppOpsActivityManagerQueueHandle,
    environment: Arc<dyn AppOpsRuntimeSamplingEnvironment>,
    rarely_used_initializer: Arc<dyn AppOpsRarelyUsedPackagesInitializer>,
    clock: Arc<dyn AppOpsOperationClock>,
    random: Arc<dyn AppOpsRuntimeSamplingRandom>,
    initialization_delay_millis: u64,
}

impl AppOpsRuntimeSampling {
    /// Attaches the owner to the existing ActivityManager foreground-priority Looper. The host
    /// invokes [`Self::system_ready`] at the matching AppOps lifecycle edge; no thread or executor
    /// is created here.
    pub fn attach(
        mode_owner: &super::AppOpsModeOwner,
        activity_manager_queue: AppOpsActivityManagerQueueHandle,
        environment: Arc<dyn AppOpsRuntimeSamplingEnvironment>,
        rarely_used_initializer: Arc<dyn AppOpsRarelyUsedPackagesInitializer>,
    ) -> Result<Arc<Self>, AppOpsRuntimeSamplingError> {
        Self::attach_with_dependencies(
            mode_owner.transaction_gate(),
            activity_manager_queue,
            environment,
            rarely_used_initializer,
            Arc::new(SystemAppOpsOperationClock::new()),
            Arc::new(SystemAppOpsRuntimeSamplingRandom),
            RARELY_USED_PACKAGES_INITIALIZATION_DELAY_MILLIS,
        )
    }

    fn attach_with_dependencies(
        monitor: Arc<native_monitor_client::Monitor>,
        activity_manager_queue: AppOpsActivityManagerQueueHandle,
        environment: Arc<dyn AppOpsRuntimeSamplingEnvironment>,
        rarely_used_initializer: Arc<dyn AppOpsRarelyUsedPackagesInitializer>,
        clock: Arc<dyn AppOpsOperationClock>,
        random: Arc<dyn AppOpsRuntimeSamplingRandom>,
        initialization_delay_millis: u64,
    ) -> Result<Arc<Self>, AppOpsRuntimeSamplingError> {
        let owner = Arc::new(Self {
            monitor,
            state: Mutex::new(SamplingState {
                sampled_app_op_code: OP_NONE,
                sampling_strategy: SAMPLING_STRATEGY_DEFAULT,
                ..SamplingState::default()
            }),
            activity_manager_queue: activity_manager_queue.clone(),
            environment,
            rarely_used_initializer,
            clock,
            random,
            initialization_delay_millis,
        });
        let sink: Arc<dyn AppOpsRuntimeSamplingEventSink> = owner.clone();
        activity_manager_queue
            .bind_runtime_sampling_sink(Arc::downgrade(&sink))
            .map_err(|error| AppOpsRuntimeSamplingError::Binding(error.to_owned()))?;
        Ok(owner)
    }

    /// Posts the API-34 five-minute initialization only when AppOps reaches `systemReady`.
    /// Construction merely binds the sink, matching `AppOpsService` construction ordering.
    pub fn system_ready(&self) -> Result<(), AppOpsRuntimeSamplingError> {
        // Original postDelayed is unconditional and ignores false; it neither deduplicates
        // repeated systemReady calls nor holds the AppOps monitor while posting.
        match self.activity_manager_queue.enqueue_runtime_sampling_initialization(self.initialization_delay_millis) {
            Ok(()) | Err(AppOpsActivityManagerQueueError::QueueClosed) => Ok(()),
            Err(error) => Err(AppOpsRuntimeSamplingError::ActivityManagerQueue(error)),
        }
    }

    /// Implements synchronous `reportRuntimeAppOpAccessMessageAndGetConfig` after the Binder
    /// facade has converted the SyncNotedAppOp operation. As in Java, the reporting Binder UID is
    /// authoritative and this API does not reverify package ownership.
    pub fn report_runtime_access_message_and_get_config(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
        attribution_tag: Option<&str>,
        message: &str,
    ) -> AppOpsSamplingConfig {
        let _monitor = self.monitor.enter();
        let mut state = lock_unpoisoned(&self.state);
        self.switch_package_if_boot_time_or_rarely_used(&mut state, package_name);
        if state.sampled_package.as_deref() != Some(package_name) {
            return AppOpsSamplingConfig {
                sampled_op_code: OP_NONE,
                acceptable_left_distance: 0,
                expiration_time_millis: self.config_expiration_time(),
            };
        }
        self.report_locked(
            &mut state,
            uid,
            package_name,
            code,
            attribution_tag,
            message,
        );
        AppOpsSamplingConfig {
            sampled_op_code: state.sampled_app_op_code,
            acceptable_left_distance: state.acceptable_left_distance,
            expiration_time_millis: self.config_expiration_time(),
        }
    }

    /// Implements `collectRuntimeAppOpAccessMessage` after the Binder facade has enforced the
    /// system/instrumentation caller rule and `GET_APP_OPS_STATS`.
    pub fn collect_after_caller_verification(&self) -> Option<AppOpsRuntimeAccessMessage> {
        let result = {
            let _monitor = self.monitor.enter();
            lock_unpoisoned(&self.state).collected_message.take()
        };
        if let Err(error) = self
            .activity_manager_queue
            .enqueue_runtime_sampling_resample()
        {
            if error != AppOpsActivityManagerQueueError::QueueClosed {
                lock_unpoisoned(&self.state).diagnostics
                    .push(AppOpsRuntimeSamplingDiagnostic::ActivityManagerQueueRejected(error));
            }
        }
        result
    }

    /// PackageManager observer hook for a newly added sampling target.
    pub fn on_sampling_target_package_added(&self, package_name: &str) {
        let _monitor = self.monitor.enter();
        let state = lock_unpoisoned(&self.state);
        lock_unpoisoned(&state.rarely_used_packages).insert(package_name.to_owned());
    }

    /// Drains non-fatal post-publication diagnostics.
    pub fn drain_diagnostics(&self) -> Vec<AppOpsRuntimeSamplingDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.state).diagnostics)
    }

    fn report_async_locked(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
        attribution_tag: Option<&str>,
        message: &str,
    ) {
        let _monitor = self.monitor.enter();
        let mut state = lock_unpoisoned(&self.state);
        self.switch_package_if_boot_time_or_rarely_used(&mut state, package_name);
        if state.sampled_package.as_deref() != Some(package_name) {
            return;
        }
        self.report_locked(
            &mut state,
            uid,
            package_name,
            code,
            attribution_tag,
            message,
        );
    }

    fn report_locked(
        &self,
        state: &mut SamplingState,
        uid: u32,
        package_name: &str,
        code: u32,
        attribution_tag: Option<&str>,
        message: &str,
    ) {
        let new_left_distance = left_circular_distance(
            i32::try_from(code).unwrap_or(i32::MAX),
            state.sampled_app_op_code,
            i32::try_from(NUM_OPS).unwrap_or(i32::MAX),
        ) as u32;
        if state.acceptable_left_distance < new_left_distance
            && state.sampling_strategy != SAMPLING_STRATEGY_UNIFORM_OPS
        {
            return;
        }
        if state.acceptable_left_distance > new_left_distance
            && state.sampling_strategy != SAMPLING_STRATEGY_UNIFORM_OPS
        {
            state.acceptable_left_distance = new_left_distance;
            state.messages_collected_count = 0.0;
        }
        state.messages_collected_count += 1.0;
        if self.random.next_float() <= 1.0 / state.messages_collected_count {
            state.collected_message = Some(AppOpsRuntimeAccessMessage {
                uid,
                code,
                package_name: package_name.to_owned(),
                attribution_tag: attribution_tag.map(str::to_owned),
                message: message.to_owned(),
                sampling_strategy: state.sampling_strategy,
            });
        }
    }

    fn switch_package_if_boot_time_or_rarely_used(
        &self,
        state: &mut SamplingState,
        package_name: &str,
    ) {
        if state.sampled_package.is_none() {
            if self.random.next_float() < 0.5 {
                state.sampling_strategy = SAMPLING_STRATEGY_BOOT_TIME_SAMPLING;
                self.resample_app_op_for_package(state, package_name, true);
            }
        } else {
            let was_rarely_used = lock_unpoisoned(&state.rarely_used_packages).remove(package_name);
            if was_rarely_used && self.random.next_float() < 0.5 {
                state.sampling_strategy = SAMPLING_STRATEGY_RARELY_USED;
                self.resample_app_op_for_package(state, package_name, true);
            }
        }
    }

    fn get_package_list_and_resample(&self) -> Result<Vec<String>, String> {
        let packages = self.environment.sampling_target_package_names()?;
        self.resample_package_and_app_op(&packages);
        Ok(packages)
    }

    fn resample_package_and_app_op(&self, packages: &[String]) {
        let _monitor = self.monitor.enter();
        if packages.is_empty() {
            return;
        }
        let mut state = lock_unpoisoned(&self.state);
        let pick_op = self.random.next_float() < 0.5;
        state.sampling_strategy = if pick_op {
            SAMPLING_STRATEGY_UNIFORM
        } else {
            SAMPLING_STRATEGY_UNIFORM_OPS
        };
        let package_index = self
            .random
            .next_bounded(u32::try_from(packages.len()).unwrap_or(u32::MAX));
        let package_index = usize::try_from(package_index).unwrap_or(0) % packages.len();
        self.resample_app_op_for_package(&mut state, &packages[package_index], pick_op);
    }

    fn resample_app_op_for_package(
        &self,
        state: &mut SamplingState,
        package_name: &str,
        pick_op: bool,
    ) {
        state.messages_collected_count = 0.0;
        state.sampled_app_op_code = if pick_op {
            i32::try_from(self.random.next_bounded(NUM_OPS)).unwrap_or(OP_NONE)
        } else {
            OP_NONE
        };
        state.acceptable_left_distance = NUM_OPS - 1;
        state.sampled_package = Some(package_name.to_owned());
    }

    fn initialize_rarely_used_packages(self: &Arc<Self>) -> Result<(), String> {
        // Original ArraySet construction happens AFTER weighted package selection, not before.
        let candidates = unique_in_order(self.get_package_list_and_resample()?);
        let environment = self.environment.clone();
        let runtime_app_ops = Box::new(move || (0..NUM_OPS)
            .map(|code| {
                environment
                    .should_collect_notes(code)
                    .map(|collect| (code, collect))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(|ops| ops.into_iter().filter_map(|(code, collect)| collect.then_some(code)).collect()));
        let owner = self.clone();
        let consumer_monitor = native_monitor_client::Monitor::default();
        self
            .rarely_used_initializer
            .initialize_rarely_used_packages(
                candidates,
                runtime_app_ops,
                Box::new(move |filtered_candidates| {
                    // Original Consumer captures AppOps strongly. Its synchronized(this)
                    // is the Consumer object, NOT AppOpsService's monitor.
                    let _consumer_monitor = consumer_monitor.enter();
                    let mut state = lock_unpoisoned(&owner.state);
                    if !Arc::ptr_eq(&filtered_candidates, &state.rarely_used_packages) {
                        let existing = lock_unpoisoned(&state.rarely_used_packages).clone();
                        lock_unpoisoned(&filtered_candidates).extend(existing);
                    }
                    state.rarely_used_packages = filtered_candidates;
                }),
            )
    }

    fn config_expiration_time(&self) -> i64 {
        self.clock
            .wall_time_millis()
            .saturating_add(CONFIG_VALIDITY_MILLIS)
    }
}

impl AppOpsRuntimeMessageCollector for AppOpsRuntimeSampling {
    fn report_async_runtime_access_message(
        &self,
        uid: u32,
        package_name: &str,
        code: u32,
        attribution_tag: Option<&str>,
        message: &str,
    ) {
        self.report_async_locked(uid, package_name, code, attribution_tag, message);
    }
}

impl AppOpsRuntimeSamplingEventSink for AppOpsRuntimeSampling {
    fn initialize_runtime_sampling(self: Arc<Self>) -> Result<(), String> {
        self.initialize_rarely_used_packages()
    }

    fn resample_runtime_sampling(&self) -> Result<(), String> {
        self.get_package_list_and_resample().map(|_| ())
    }
}

fn left_circular_distance(from: i32, to: i32, size: i32) -> i32 {
    (to + size - from) % size
}

fn unique_in_order(values: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    values
        .into_iter()
        .filter(|value| seen.insert(value.clone()))
        .collect()
}

extern "C" {
    fn native_appops_random_uniform(upper_bound: u32) -> u32;
    fn native_appops_random_float() -> f32;
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::AppOpsActivityManagerQueue;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
    use std::thread;

    struct TestClock {
        wall: AtomicI64,
        elapsed: AtomicU64,
    }

    impl TestClock {
        fn new(wall: i64) -> Self {
            Self {
                wall: AtomicI64::new(wall),
                elapsed: AtomicU64::new(0),
            }
        }
    }

    impl AppOpsOperationClock for TestClock {
        fn wall_time_millis(&self) -> i64 {
            self.wall.load(Ordering::SeqCst)
        }

        fn elapsed_realtime_millis(&self) -> u64 {
            self.elapsed.load(Ordering::SeqCst)
        }
    }

    struct SequenceRandom {
        floats: Mutex<VecDeque<f32>>,
        bounded: Mutex<VecDeque<u32>>,
    }

    impl SequenceRandom {
        fn new(floats: &[f32], bounded: &[u32]) -> Self {
            Self {
                floats: Mutex::new(floats.iter().copied().collect()),
                bounded: Mutex::new(bounded.iter().copied().collect()),
            }
        }
    }

    impl AppOpsRuntimeSamplingRandom for SequenceRandom {
        fn next_float(&self) -> f32 {
            lock_unpoisoned(&self.floats)
                .pop_front()
                .expect("missing deterministic sampling float")
        }

        fn next_bounded(&self, upper_bound: u32) -> u32 {
            let value = lock_unpoisoned(&self.bounded)
                .pop_front()
                .expect("missing deterministic bounded sample");
            assert!(value < upper_bound);
            value
        }
    }

    struct Environment {
        packages: Mutex<Vec<String>>,
        query_threads: Mutex<Vec<thread::ThreadId>>,
        runtime_codes: BTreeSet<u32>,
    }

    impl AppOpsRuntimeSamplingEnvironment for Environment {
        fn sampling_target_package_names(&self) -> Result<Vec<String>, String> {
            lock_unpoisoned(&self.query_threads).push(thread::current().id());
            Ok(lock_unpoisoned(&self.packages).clone())
        }

        fn should_collect_notes(&self, code: u32) -> Result<bool, String> {
            Ok(self.runtime_codes.contains(&code))
        }
    }

    type PendingInitialization = (Vec<String>, Vec<u32>,
        Arc<dyn Fn(AppOpsRarelyUsedPackages) + Send + Sync>, AppOpsRarelyUsedPackages);

    #[derive(Default)]
    struct Initializer {
        pending: Mutex<Option<PendingInitialization>>,
    }

    impl AppOpsRarelyUsedPackagesInitializer for Initializer {
        fn initialize_rarely_used_packages(
            &self,
            candidates: Vec<String>,
            runtime_app_ops: Box<dyn FnOnce() -> Result<Vec<u32>, String> + Send>,
            completion: Box<dyn Fn(AppOpsRarelyUsedPackages) + Send + Sync>,
        ) -> Result<(), String> {
            let shared_candidates = Arc::new(Mutex::new(candidates.iter().cloned().collect()));
            *lock_unpoisoned(&self.pending) = Some((candidates, runtime_app_ops()?, completion.into(), shared_candidates));
            Ok(())
        }
    }

    fn environment(packages: &[&str], runtime_codes: &[u32]) -> Arc<Environment> {
        Arc::new(Environment {
            packages: Mutex::new(packages.iter().map(|value| (*value).to_owned()).collect()),
            query_threads: Mutex::new(Vec::new()),
            runtime_codes: runtime_codes.iter().copied().collect(),
        })
    }

    #[test]
    fn closest_left_distance_and_reservoir_sampling_match_api34() {
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let env = environment(&["target.pkg"], &[]);
        let initializer = Arc::new(Initializer::default());
        // Resample: uniform, package 0, op 10. Reports: accept code 8, reject code 7 without a
        // random draw, then accept closer code 9 and replace the reservoir.
        let random = Arc::new(SequenceRandom::new(&[0.25, 0.0, 0.0], &[0, 10]));
        let owner = AppOpsRuntimeSampling::attach_with_dependencies(
            Arc::new(native_monitor_client::Monitor::default()),
            queue.handle(),
            env,
            initializer,
            Arc::new(TestClock::new(5_000)),
            random,
            60_000,
        )
        .unwrap();
        owner.resample_package_and_app_op(&["target.pkg".to_owned()]);

        let first = owner.report_runtime_access_message_and_get_config(
            10_001,
            "target.pkg",
            8,
            Some("camera"),
            "distance-two",
        );
        assert_eq!(
            first,
            AppOpsSamplingConfig {
                sampled_op_code: 10,
                acceptable_left_distance: 2,
                expiration_time_millis: 3_605_000,
            }
        );
        owner.report_async_runtime_access_message(10_001, "target.pkg", 7, None, "too-far");
        owner.report_async_runtime_access_message(10_001, "target.pkg", 9, None, "distance-one");
        assert_eq!(lock_unpoisoned(&owner.state).messages_collected_count, 1.0);

        let collected = owner.collect_after_caller_verification().unwrap();
        assert_eq!(collected.message, "distance-one");
        assert_eq!(collected.sampling_strategy, SAMPLING_STRATEGY_UNIFORM);
        assert!(owner.collect_after_caller_verification().is_none());
    }

    #[test]
    fn collect_posts_each_resample_to_ams_and_uniform_ops_accepts_every_code() {
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let env = environment(&["one.pkg", "two.pkg"], &[]);
        let initializer = Arc::new(Initializer::default());
        // Direct setup chooses uniform-ops/package 0. Two queued collect resamples then choose
        // uniform/package 1/op 26 followed by uniform-ops/package 0.
        let random = Arc::new(SequenceRandom::new(
            &[0.75, 0.0, 0.25, 0.75],
            &[0, 1, 26, 0],
        ));
        let owner = AppOpsRuntimeSampling::attach_with_dependencies(
            Arc::new(native_monitor_client::Monitor::default()),
            queue.handle(),
            env.clone(),
            initializer,
            Arc::new(TestClock::new(8_000)),
            random,
            60_000,
        )
        .unwrap();
        owner.resample_package_and_app_op(&["one.pkg".to_owned(), "two.pkg".to_owned()]);
        owner.report_async_runtime_access_message(10_001, "one.pkg", 135, None, "all-ops");
        assert_eq!(
            lock_unpoisoned(&owner.state)
                .collected_message
                .as_ref()
                .unwrap()
                .message,
            "all-ops"
        );

        owner.collect_after_caller_verification();
        owner.collect_after_caller_verification();
        assert_eq!(lock_unpoisoned(&env.query_threads).len(), 0);
        assert_eq!(queue.dispatch_ready().unwrap(), 2);
        assert_eq!(lock_unpoisoned(&env.query_threads).len(), 2);
        assert_eq!(
            lock_unpoisoned(&owner.state).sampled_package.as_deref(),
            Some("one.pkg")
        );
        assert_eq!(
            lock_unpoisoned(&owner.state).sampling_strategy,
            SAMPLING_STRATEGY_UNIFORM_OPS
        );
    }
}

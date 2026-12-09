// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/StagingManager.java
// Copyright (C) 2018 The Android Open Source Project

//! Production StagingManager edge consumed by PackageInstaller's boot restore gate.
//!
//! PackageInstaller owns the recovered session graph and persistence. This adapter owns only the
//! lifetime of one in-flight restore invocation: it invokes NativeStagingManager once for the
//! complete batch, serializes the resulting Package installs exactly as API 34 does, and releases
//! the one completion fence after every root has an authoritative outcome.

use crate::native_package_install_effects::PackageStagedRestoreInstallEndpoint;
use crate::native_package_installer::{
    InstallCompletion, PackageInstallerStagingEffectsSource, SessionSetWork, StageLease,
    StagedSessionRestoreBatch, StagedSessionRestoreBatchEntry, StagedSessionRestoreBatchResult,
    StagedSessionRestoreOutcome, StagedSessionRestoreTerminalAction,
};
use crate::native_staging_manager::{
    NativeStagingManager, StagedResumeToken, StagingManagerTerminalAction, INSTALL_APEX,
    INSTALL_FAILED_INTERNAL_ERROR,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

type BatchCompletion =
    Box<dyn FnOnce(Result<StagedSessionRestoreBatchResult, String>) + Send + 'static>;

struct ResumeEntry {
    token: StagedResumeToken,
    entry: StagedSessionRestoreBatchEntry,
}

struct RestoreBatchRuntime {
    generation: u64,
    manager: Arc<NativeStagingManager>,
    package_install: PackageStagedRestoreInstallEndpoint,
    resumes: VecDeque<ResumeEntry>,
    outcomes: Vec<StagedSessionRestoreOutcome>,
    terminal_action: StagedSessionRestoreTerminalAction,
    in_flight_root: Option<i32>,
    completion: Option<BatchCompletion>,
}

/// The sole production adapter from PackageInstaller's recovered batch to StagingManager.
pub struct NativeStagingManagerPackageInstallerAdapter {
    manager: Arc<NativeStagingManager>,
    package_install: Mutex<Option<PackageStagedRestoreInstallEndpoint>>,
}

impl NativeStagingManagerPackageInstallerAdapter {
    /// Binds the one StagingManager authority to Package's matching staged install endpoint.
    pub fn new(
        manager: Arc<NativeStagingManager>,
        package_install: PackageStagedRestoreInstallEndpoint,
    ) -> Arc<Self> {
        let adapter = Self::new_for_boot_restore(manager);
        adapter
            .attach_package_install(package_install)
            .expect("fresh StagingManager adapter accepts Package install attachment");
        adapter
    }

    /// Constructs the adapter for an empty recovered batch. Package's staged-install endpoint is
    /// attached only before a real non-empty batch can execute.
    pub fn new_for_boot_restore(manager: Arc<NativeStagingManager>) -> Arc<Self> {
        Arc::new(Self {
            manager,
            package_install: Mutex::new(None),
        })
    }

    /// Attaches Package's one staged-install endpoint before a non-empty recovered batch.
    pub fn attach_package_install(
        &self,
        package_install: PackageStagedRestoreInstallEndpoint,
    ) -> Result<(), String> {
        let mut slot = self
            .package_install
            .lock()
            .map_err(|_| "StagingManager Package-install attachment lock is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("StagingManager Package-install endpoint was already attached".to_owned());
        }
        *slot = Some(package_install);
        Ok(())
    }

    fn package_install(&self) -> Result<PackageStagedRestoreInstallEndpoint, String> {
        self.package_install
            .lock()
            .map_err(|_| "StagingManager Package-install attachment lock is poisoned".to_owned())?
            .as_ref()
            .cloned()
            .ok_or_else(|| "StagingManager Package-install endpoint is not attached".to_owned())
    }

    fn restore_batch(
        &self,
        batch: StagedSessionRestoreBatch,
        completion: BatchCompletion,
    ) -> Result<(), String> {
        let generation = batch.generation;
        let mut session_sets = Vec::with_capacity(batch.entries.len());
        let mut observer_sets = BTreeMap::new();
        for entry in batch.entries {
            let root_id = validate_batch_entry(&entry)?;
            if observer_sets
                .insert(root_id, entry.no_kill_observers)
                .is_some()
            {
                return Err(format!(
                    "StagingManager recovered batch {generation} repeats root {root_id}"
                ));
            }
            session_sets.push(entry.sessions);
        }

        if batch.boot.boot_completed {
            completion(Ok(StagedSessionRestoreBatchResult {
                generation,
                outcomes: session_sets
                    .into_iter()
                    .map(
                        |sessions| StagedSessionRestoreOutcome::BootCompletedUnchanged {
                            root_session_id: sessions.root_session_id,
                        },
                    )
                    .collect(),
                terminal_action: StagedSessionRestoreTerminalAction::None,
            }));
            return Ok(());
        }

        self.manager
            .ensure_restore_ready(!session_sets.is_empty())?;
        if !session_sets.is_empty() {
            self.package_install()?.ensure_ready()?;
        }
        let plan = self
            .manager
            .restore_sessions(&session_sets, batch.boot.is_device_upgrading)?;
        let mut entries = BTreeMap::new();
        for sessions in session_sets {
            let root_id = sessions.root_session_id;
            let no_kill_observers = observer_sets.remove(&root_id).ok_or_else(|| {
                format!("StagingManager lost observer capabilities for root {root_id}")
            })?;
            entries.insert(
                root_id,
                StagedSessionRestoreBatchEntry {
                    sessions,
                    no_kill_observers,
                },
            );
        }

        let mut outcomes = Vec::with_capacity(entries.len());
        let mut classified = BTreeSet::new();
        for failure in plan.failures {
            if !entries.contains_key(&failure.session_id) || !classified.insert(failure.session_id)
            {
                return Err(format!(
                    "StagingManager returned an invalid failure root {} for batch {generation}",
                    failure.session_id
                ));
            }
            outcomes.push(StagedSessionRestoreOutcome::Failed {
                root_session_id: failure.session_id,
                error_code: failure.error_code,
                message: failure.message,
            });
        }
        for root_session_id in plan.reverify_after_boot_completed {
            if !entries.contains_key(&root_session_id) || !classified.insert(root_session_id) {
                return Err(format!(
                    "StagingManager returned an invalid deferred root {root_session_id} for batch {generation}"
                ));
            }
            outcomes.push(StagedSessionRestoreOutcome::DeferredVerification { root_session_id });
        }

        let terminal_action = map_terminal_action(plan.terminal_action);
        if terminal_action != StagedSessionRestoreTerminalAction::None {
            if !plan.resumes.is_empty() {
                return Err(format!(
                    "StagingManager returned resumable roots after terminal action in batch {generation}"
                ));
            }
            for root_session_id in entries.keys().copied() {
                if classified.insert(root_session_id) {
                    outcomes.push(StagedSessionRestoreOutcome::TerminalActionUnchanged {
                        root_session_id,
                    });
                }
            }
            completion(Ok(StagedSessionRestoreBatchResult {
                generation,
                outcomes,
                terminal_action,
            }));
            return Ok(());
        }

        let mut resumes = VecDeque::new();
        for token in plan.resumes {
            let root_id = token.session_id();
            if !classified.insert(root_id) {
                return Err(format!(
                    "StagingManager repeated recovered root {root_id} in batch {generation}"
                ));
            }
            let entry = entries
                .remove(&root_id)
                .ok_or_else(|| format!("StagingManager returned unknown resume root {root_id}"))?;
            resumes.push_back(ResumeEntry { token, entry });
        }
        let missing = entries
            .keys()
            .filter(|root_id| !classified.contains(root_id))
            .copied()
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            return Err(format!(
                "StagingManager batch {generation} omitted roots {missing:?}"
            ));
        }

        if resumes.is_empty() {
            completion(Ok(StagedSessionRestoreBatchResult {
                generation,
                outcomes,
                terminal_action,
            }));
            return Ok(());
        }
        let runtime = Arc::new(Mutex::new(RestoreBatchRuntime {
            generation,
            manager: Arc::clone(&self.manager),
            package_install: self.package_install()?,
            resumes,
            outcomes,
            terminal_action,
            in_flight_root: None,
            completion: Some(completion),
        }));
        drive_batch(runtime)
    }
}

impl PackageInstallerStagingEffectsSource for NativeStagingManagerPackageInstallerAdapter {
    fn on_system_ready(&self) -> Result<(), String> {
        self.manager.system_ready()
    }

    fn ensure_restore_ready(&self, has_staged_roots: bool) -> Result<(), String> {
        self.manager.ensure_restore_ready(has_staged_roots)?;
        if has_staged_roots {
            self.package_install()?.ensure_ready()?;
        }
        Ok(())
    }

    fn shutdown(&self) -> Result<(), String> {
        self.manager.shutdown();
        Ok(())
    }

    fn restore_staged_sessions(
        &self,
        batch: StagedSessionRestoreBatch,
        completion: BatchCompletion,
    ) -> Result<(), String> {
        self.restore_batch(batch, completion)
    }

    fn on_boot_completed(&self, deferred_session_ids: Vec<i32>) -> Result<Vec<i32>, String> {
        self.manager.on_boot_completed()?;
        self.manager
            .on_boot_completed_broadcast(deferred_session_ids)
    }

    fn abort_staged_session(
        &self,
        session_id: i32,
        _stages: Vec<StageLease>,
    ) -> Result<(), String> {
        self.manager.abort_committed_session_by_id(session_id)
    }
}

fn validate_batch_entry(entry: &StagedSessionRestoreBatchEntry) -> Result<i32, String> {
    let root = entry
        .sessions
        .sessions
        .first()
        .ok_or_else(|| "StagingManager received an empty recovered root".to_owned())?;
    if root.session_id != entry.sessions.root_session_id || root.session_id <= 0 {
        return Err("StagingManager recovered entry does not start with its root".to_owned());
    }
    Ok(root.session_id)
}

fn map_terminal_action(action: StagingManagerTerminalAction) -> StagedSessionRestoreTerminalAction {
    match action {
        StagingManagerTerminalAction::None => StagedSessionRestoreTerminalAction::None,
        StagingManagerTerminalAction::AbortRequested => {
            StagedSessionRestoreTerminalAction::AbortRequested
        }
        StagingManagerTerminalAction::RebootRequested => {
            StagedSessionRestoreTerminalAction::RebootRequested
        }
    }
}

fn drive_batch(runtime: Arc<Mutex<RestoreBatchRuntime>>) -> Result<(), String> {
    let (manager, package_install, resume) = {
        let mut state = runtime
            .lock()
            .map_err(|_| "StagingManager restore-batch lock is poisoned".to_owned())?;
        if state.in_flight_root.is_some() {
            return Ok(());
        }
        let Some(resume) = state.resumes.pop_front() else {
            drop(state);
            complete_batch(runtime, Ok(()));
            return Ok(());
        };
        state.in_flight_root = Some(resume.token.session_id());
        (
            Arc::clone(&state.manager),
            state.package_install.clone(),
            resume,
        )
    };

    let root_id = resume.token.session_id();
    if let Err(failure) = manager.prepare_resume(&resume.token, &resume.entry.sessions) {
        finish_root(
            runtime,
            resume.token,
            Err((failure.error_code, failure.message)),
        );
        return Ok(());
    }
    let mut apex_completion = match manager.applied_apex_install_completion(&resume.entry.sessions)
    {
        Ok(installed) => installed,
        Err(message) => {
            finish_root(
                runtime,
                resume.token,
                Err((INSTALL_FAILED_INTERNAL_ERROR, message)),
            );
            return Ok(());
        }
    };
    let projection = match apk_projection(&resume.entry.sessions) {
        Ok(projection) => projection,
        Err(message) => {
            finish_root(
                runtime,
                resume.token,
                Err((INSTALL_FAILED_INTERNAL_ERROR, message)),
            );
            return Ok(());
        }
    };

    let Some(projection) = projection else {
        finish_root(
            runtime,
            resume.token,
            Ok(InstallCompletion {
                sessions: apex_completion,
                pending_no_kill_observer_session_ids: Vec::new(),
            }),
        );
        return Ok(());
    };
    let projection_ids = projection
        .sessions
        .iter()
        .map(|session| session.session_id)
        .collect::<BTreeSet<_>>();
    let observers = resume
        .entry
        .no_kill_observers
        .into_iter()
        .filter(|observer| projection_ids.contains(&observer.session_id()))
        .collect::<Vec<_>>();
    let token_slot = Arc::new(Mutex::new(Some(resume.token)));
    let callback_runtime = Arc::clone(&runtime);
    let callback_token = Arc::clone(&token_slot);
    let result = package_install.install_staged_session(
        projection,
        observers,
        Box::new(move |result| {
            let token = match callback_token.lock() {
                Ok(mut slot) => slot.take(),
                Err(_) => {
                    complete_batch(
                        callback_runtime,
                        Err("StagingManager Package callback token lock is poisoned".to_owned()),
                    );
                    return;
                }
            };
            let Some(token) = token else {
                complete_batch(
                    callback_runtime,
                    Err(format!("Package completed staged root {root_id} more than once")),
                );
                return;
            };
            let result = result.map(|mut completion| {
                completion.sessions.append(&mut apex_completion);
                completion
            });
            finish_root(callback_runtime, token, result);
        }),
    );
    if let Err(message) = result {
        let token = token_slot
            .lock()
            .map_err(|_| "StagingManager Package rejection token lock is poisoned".to_owned())?
            .take();
        if let Some(token) = token {
            finish_root(
                runtime,
                token,
                Err((
                    INSTALL_FAILED_INTERNAL_ERROR,
                    format!("Package rejected staged root {root_id}: {message}"),
                )),
            );
        }
    }
    Ok(())
}

fn finish_root(
    runtime: Arc<Mutex<RestoreBatchRuntime>>,
    token: StagedResumeToken,
    result: Result<InstallCompletion, (i32, String)>,
) {
    let root_id = token.session_id();
    let manager = match runtime.lock() {
        Ok(state) => Arc::clone(&state.manager),
        Err(_) => {
            complete_batch(
                Arc::clone(&runtime),
                Err("StagingManager restore-batch lock is poisoned".to_owned()),
            );
            return;
        }
    };
    let (outcome, terminal_action) = match result {
        Ok(completion) => match manager.finish_resume(token, true) {
            Ok(()) => (
                StagedSessionRestoreOutcome::Applied {
                    root_session_id: root_id,
                    completion,
                },
                StagedSessionRestoreTerminalAction::None,
            ),
            Err(failure) => (
                StagedSessionRestoreOutcome::Failed {
                    root_session_id: failure.session_id,
                    error_code: failure.error_code,
                    message: failure.message,
                },
                StagedSessionRestoreTerminalAction::None,
            ),
        },
        Err((error_code, message)) => {
            let failed = match manager.fail_resume_with_terminal_action(token, error_code, &message)
            {
                Ok(failed) => failed,
                Err(error) => {
                    complete_batch(runtime, Err(error));
                    return;
                }
            };
            (
                StagedSessionRestoreOutcome::Failed {
                    root_session_id: failed.failure.session_id,
                    error_code: failed.failure.error_code,
                    message: failed.failure.message,
                },
                map_terminal_action(failed.terminal_action),
            )
        }
    };

    let mut discarded = Vec::new();
    {
        let mut state = match runtime.lock() {
            Ok(state) => state,
            Err(_) => {
                complete_batch(
                    Arc::clone(&runtime),
                    Err("StagingManager restore-batch lock is poisoned".to_owned()),
                );
                return;
            }
        };
        if state.in_flight_root.take() != Some(root_id) {
            drop(state);
            complete_batch(
                runtime,
                Err(format!(
                    "Package completed non-current staged root {root_id}"
                )),
            );
            return;
        }
        state.outcomes.push(outcome);
        if terminal_action != StagedSessionRestoreTerminalAction::None {
            state.terminal_action = terminal_action;
            while let Some(resume) = state.resumes.pop_front() {
                state
                    .outcomes
                    .push(StagedSessionRestoreOutcome::TerminalActionUnchanged {
                        root_session_id: resume.token.session_id(),
                    });
                discarded.push(resume.token);
            }
        }
    }
    for token in discarded {
        if let Err(error) = manager.discard_resume_after_terminal_action(token) {
            complete_batch(runtime, Err(error));
            return;
        }
    }
    if terminal_action != StagedSessionRestoreTerminalAction::None {
        complete_batch(runtime, Ok(()));
    } else if let Err(error) = drive_batch(Arc::clone(&runtime)) {
        complete_batch(runtime, Err(error));
    }
}

fn complete_batch(runtime: Arc<Mutex<RestoreBatchRuntime>>, result: Result<(), String>) {
    let (completion, batch_result) = match runtime.lock() {
        Ok(mut state) => {
            let Some(completion) = state.completion.take() else {
                return;
            };
            let batch_result = result.map(|()| StagedSessionRestoreBatchResult {
                generation: state.generation,
                outcomes: std::mem::take(&mut state.outcomes),
                terminal_action: state.terminal_action,
            });
            (completion, batch_result)
        }
        Err(_) => return,
    };
    completion(batch_result);
}

/// `PackageInstallerSession.createInstallingSession` excludes APEX leaves and keeps the synthetic
/// multi-package root only when at least one APK child remains.
fn apk_projection(sessions: &SessionSetWork) -> Result<Option<SessionSetWork>, String> {
    let root = sessions
        .sessions
        .first()
        .ok_or_else(|| "empty staged session set".to_owned())?;
    if !root.params.multiPackage {
        return if root.params.installFlags & INSTALL_APEX != 0 {
            Ok(None)
        } else {
            Ok(Some(sessions.clone()))
        };
    }
    let apk_children = sessions
        .sessions
        .iter()
        .skip(1)
        .filter(|session| session.params.installFlags & INSTALL_APEX == 0)
        .cloned()
        .collect::<Vec<_>>();
    if apk_children.is_empty() {
        return Ok(None);
    }
    let mut projected_root = root.clone();
    projected_root.params.installFlags &= !INSTALL_APEX;
    projected_root.child_session_ids = apk_children
        .iter()
        .map(|session| session.session_id)
        .collect();
    let mut projected = Vec::with_capacity(apk_children.len() + 1);
    projected.push(projected_root);
    projected.extend(apk_children);
    Ok(Some(SessionSetWork {
        root_session_id: sessions.root_session_id,
        sessions: projected,
    }))
}

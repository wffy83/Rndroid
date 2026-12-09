// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! LockPatternChecker.checkCredential on the shared Framework AsyncTask serial executor.

use crate::keyguard_security_model::SecurityMode;
use native_application_abi::SourceBinding;
use native_async_task_executor::{AsyncTask, AsyncTaskSubclass};
use native_handler_runtime::{runnable_abi::SharedRunnable, CallbackFailure, CallbackToken, RunnableAction};
use native_lock_pattern_utils_constructor::{CredentialCheck, LockPatternUtils};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use zeroize::Zeroizing;

pub(crate) trait OnCheckCallback: Send + Sync {
    fn on_early_matched(&self) -> Result<(), CallbackFailure>;
    fn on_checked(&self, user: i32, result: &CredentialCheck) -> Result<(), CallbackFailure>;
    fn on_cancelled(&self) -> Result<(), CallbackFailure>;
}

struct Pending {
    input: Option<CheckInput>,
    callback: Option<Arc<dyn OnCheckCallback>>,
    cancelled: bool,
}

struct CheckInput {
    utils: Arc<LockPatternUtils>,
    credential: Zeroizing<Vec<u8>>,
}

struct Attempt {
    source: SourceBinding,
    user: i32,
    kind: i32,
    pending: Mutex<Pending>,
}

impl Attempt {
    fn lock(&self) -> MutexGuard<'_, Pending> { self.pending.lock().unwrap_or_else(PoisonError::into_inner) }
}

/// The UI can retire its attempt without holding the Framework AsyncTask result message.
pub(crate) struct CredentialCheckTask(Arc<Attempt>);

impl CredentialCheckTask {
    /// Called on MAIN when the entered credential, user, or bouncer is retired.
    /// An already entered LockSettings call runs to completion.
    pub(crate) fn cancel(&self) {
        let input = {
            let mut pending = self.0.lock();
            if pending.callback.is_none() { return; }
            pending.cancelled = true;
            pending.input.take()
        };
        drop(input);
    }
}

impl Drop for CredentialCheckTask {
    fn drop(&mut self) { self.cancel(); }
}

pub(crate) fn check_credential(utils: Arc<LockPatternUtils>, source: SourceBinding,
    mode: SecurityMode, user: i32, credential: Zeroizing<Vec<u8>>, callback: Arc<dyn OnCheckCallback>,
) -> Result<CredentialCheckTask, CallbackFailure> {
    let kind = match mode {
        SecurityMode::Pattern => 1,
        SecurityMode::Pin => 3,
        SecurityMode::Password => 4,
        _ => return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"LockPatternChecker requires a device credential".encode_utf16().collect::<Vec<_>>()))),
    };
    let application = source.rooted_shared().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let attempt = Arc::new(Attempt { source, user, kind,
        pending: Mutex::new(Pending { input: Some(CheckInput { utils, credential }),
            callback: Some(callback), cancelled: false }) });
    let task = AsyncTask::new(attempt.clone(), &application)?;
    task.execute(None)?;
    Ok(CredentialCheckTask(attempt))
}

impl RunnableAction for Attempt {
    fn run(&self) -> Result<(), CallbackFailure> {
        let callback = {
            let pending = self.lock();
            if pending.cancelled { None } else { pending.callback.clone() }
        };
        // Only the final LockSettings result authorizes the unlock.
        callback.map_or(Ok(()), |callback| callback.on_early_matched())
    }
}

impl AsyncTaskSubclass for Attempt {
    type Params = ();
    type Output = CredentialCheck;

    fn do_in_background(
        self: &Arc<Self>, _params: Option<&Self::Params>,
    ) -> Result<Option<Arc<Self::Output>>, CallbackFailure> {
        let input = self.lock().input.take();
        let Some(input) = input else { return Ok(None); };
        let source = self.source.rooted_shared().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let progress = SharedRunnable::new(self.clone(), CallbackToken::new(), &[]);
        let result = input.utils.check_credential(self.kind, &input.credential, self.user, Some((&progress, &source)));
        drop(input);
        result.map(|value| Some(Arc::new(value)))
    }

    fn on_post_execute(&self, output: Option<Arc<Self::Output>>) -> Result<(), CallbackFailure> {
        let (callback, cancelled) = {
            let mut state = self.lock();
            (state.callback.take(), state.cancelled)
        };
        let Some(callback) = callback else { return Ok(()); };
        if cancelled {
            return callback.on_cancelled();
        }
        let result = output.as_deref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        callback.on_checked(self.user, result)
    }
}

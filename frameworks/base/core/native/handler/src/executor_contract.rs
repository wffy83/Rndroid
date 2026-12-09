// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Handler.java
// Copyright (C) 2006 The Android Open Source Project

//! Original Executor task placement with the same Handler queue and failure.
use super::{CallbackFailure, HandlerExecutor};
use std::{fmt, sync::Arc};

/// One process-local task accepted by Android's shared `Executor` contract.
pub type ExecutorTask = Box<dyn FnOnce() + Send + 'static>;

/// Folded observable failure of `Executor.execute`.
#[derive(Clone, Debug)]
pub struct ExecutorError {
    diagnostic: String,
    original: Option<Arc<CallbackFailure>>,
}

impl ExecutorError {
    /// Creates a rejection while retaining the underlying executor's diagnostic.
    pub fn rejected(message: impl Into<String>) -> Self {
        Self { diagnostic: message.into(), original: None }
    }

    /// Retains the same failure from the actual Executor, without classifying its description.
    pub fn from_callback_failure(failure: CallbackFailure) -> Self {
        Self { diagnostic: failure.to_string(), original: Some(Arc::new(failure)) }
    }

    /// Transfers the original failure, not a String-reconstructed exception or a new stack.
    pub fn into_callback_failure(mut self) -> CallbackFailure {
        match self.original.take() {
            Some(original) => Arc::try_unwrap(original).unwrap_or_else(|original| (*original).clone()),
            None => CallbackFailure::new(self),
        }
    }
}
impl PartialEq for ExecutorError {
    fn eq(&self, other: &Self) -> bool {
        self.diagnostic == other.diagnostic && match (&self.original, &other.original) {
            (None, None) => true,
            (Some(left), Some(right)) => Arc::ptr_eq(left, right),
            _ => false,
        }
    }
}
impl Eq for ExecutorError {}

impl fmt::Display for ExecutorError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "executor rejected task: {}", self.diagnostic)
    }
}

impl std::error::Error for ExecutorError {}

/// Native process-shared form of `java.util.concurrent.Executor`.
///
/// This is only the task-placement contract. Concrete AOSP executors retain their own queue,
/// thread-population, rejection, and lifecycle policy.
pub trait Executor: Send + Sync + 'static {
    /// Executes or enqueues one task according to the concrete executor's policy.
    fn execute(&self, task: ExecutorTask) -> Result<(), ExecutorError>;
}

impl Executor for HandlerExecutor {
    fn execute(&self, task: ExecutorTask) -> Result<(), ExecutorError> {
        self.execute_fallible_original(move || { task(); Ok(()) })
            .map_err(ExecutorError::from_callback_failure)
    }
}

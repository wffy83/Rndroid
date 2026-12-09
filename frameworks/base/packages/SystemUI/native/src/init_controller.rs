// Copyright (C) 2018 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original SystemUI InitController, owned by the same SysUIComponent.
use crate::pending_tasks_container::Runnable;
use native_handler_runtime::CallbackFailure;
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};
use std::sync::atomic::{AtomicBool, Ordering};

pub struct InitController {
    tasks_executed: AtomicBool,
    tasks: Mutex<VecDeque<Runnable>>,
}
impl Default for InitController {
    fn default() -> Self { Self::new() }
}
impl InitController {
    pub fn new() -> Self {
        Self { tasks_executed: AtomicBool::new(false), tasks: Mutex::new(VecDeque::new()) }
    }
    pub fn add_post_init_task(&self, task: Runnable) -> Result<(), CallbackFailure> {
        if self.tasks_executed.load(Ordering::Relaxed) {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"post init tasks have already been executed!".encode_utf16().collect::<Vec<_>>())));
        }
        lock(&self.tasks).push_back(task);
        Ok(())
    }
    pub fn execute_post_init_tasks(&self) -> Result<(), CallbackFailure> {
        loop {
            // Original remove(0) commits BEFORE run. Callback may append another
            // task, which the next live read must see; no snapshot or field guard
            // is carried through run or destruction of its captured owners.
            let task = lock(&self.tasks).pop_front();
            match task {
                Some(task) => task()?,
                None => break,
            }
        }
        // Not a finally: after failure the popped task stays removed, pending
        // tasks stay registered and the original executed flag is still false.
        self.tasks_executed.store(true, Ordering::Relaxed);
        Ok(())
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

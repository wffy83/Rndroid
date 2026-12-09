// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BlockGuard's original thread-local and process-wide policy selection.
//! StrictMode owns the published Android policies and their behavior.
use crate::native_strictmode_runtime::block_guard::{AndroidThreadPolicy, vm_path_access};
use native_block_guard_abi::{Failure, Operation};
use std::{cell::RefCell, marker::PhantomData, rc::Rc, sync::{Arc, Mutex}};

thread_local! {
    static THREAD: RefCell<Option<Arc<AndroidThreadPolicy>>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy)]
pub(crate) enum VmPolicy { Lax, Android }
static VM: Mutex<VmPolicy> = Mutex::new(VmPolicy::Lax);

pub(crate) fn current_thread_policy() -> Option<Arc<AndroidThreadPolicy>> {
    THREAD.with(|slot| slot.borrow().clone())
}

pub(crate) fn set_thread_policy(policy: Option<Arc<AndroidThreadPolicy>>) {
    let old = THREAD.with(|slot| slot.replace(policy));
    drop(old);
}

pub(crate) fn set_vm_policy(policy: VmPolicy) {
    *VM.lock().unwrap() = policy;
}

/// Temporarily installs the original thread's LAX policy and restores its saved policy.
pub(crate) struct ThreadPolicyScope {
    previous: Option<Arc<AndroidThreadPolicy>>,
    _owner: PhantomData<Rc<()>>,
}

impl ThreadPolicyScope {
    pub(crate) fn lax() -> Self {
        Self {
            previous: THREAD.with(|slot| slot.replace(None)),
            _owner: PhantomData,
        }
    }
}

impl Drop for ThreadPolicyScope {
    fn drop(&mut self) { set_thread_policy(self.previous.take()); }
}

pub(crate) fn thread_operation(operation: Operation) -> Failure {
    current_thread_policy().map_or_else(Failure::success, |policy| policy.on_operation(operation))
}

pub(crate) fn path_operation(path: Option<&[u16]>) -> Failure {
    let policy = *VM.lock().unwrap();
    match (policy, path) {
        (VmPolicy::Android, Some(path)) => vm_path_access(path),
        _ => Failure::success(),
    }
}

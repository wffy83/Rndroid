// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original pooled ViewRef linked objects, including the SAME ViewRef Runnable
//! and its one cached capture callback. Nodes own their actual View and next
//! values directly; the accepted Runnable supplies its WindowListener/code owner.
use super::{lock, missing, WindowListener};
use native_application_abi::SharedReference;
use native_handler_runtime::{CallbackFailure, CallbackToken, RunnableAction, runnable_abi::SharedRunnable};
use native_view_client::ViewCaptureRead;
use std::sync::{Arc, Mutex, Weak};
// Original immutable binary name; never used as object/class identity.
static VIEW_REF_NAME: &[u16] = &[99, 111, 109, 46, 97, 110, 100, 114, 111, 105, 100, 46, 97, 112, 112, 46, 118, 105, 101, 119, 99, 97, 112, 116, 117, 114, 101, 46, 86, 105, 101, 119, 67, 97, 112, 116, 117, 114, 101, 36, 86, 105, 101, 119, 82, 101, 102];

pub(crate) struct CaptureCallback { window: Weak<WindowListener> }
impl CaptureCallback {
    pub(crate) fn new(window: &Arc<WindowListener>) -> Arc<Self> {
        Arc::new(Self { window: Arc::downgrade(window) })
    }
    fn accept(&self, start: &Arc<ViewRef>, admitted_source: &SharedReference) -> Result<(), CallbackFailure> {
        let window = self.window.upgrade().ok_or_else(missing)?;
        window.capture_view_properties_bg(start, admitted_source)
    }
}
#[derive(Default)]
struct References {
    view: Option<ViewCaptureRead>, next: Option<Arc<ViewRef>>, callback: Option<Arc<CaptureCallback>>,
}
#[derive(Clone, Copy, Default)]
struct Primitives { child_count: i32, choreographer_time_nanos: i64 }
pub(crate) struct ViewRef {
    references: Mutex<References>,
    primitives: Mutex<Primitives>,
    token: CallbackToken,
}
impl ViewRef {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self { references: Mutex::new(References::default()),
            primitives: Mutex::new(Primitives::default()), token: CallbackToken::new() })
    }
    pub(crate) fn next(&self) -> Option<Arc<Self>> { lock(&self.references).next.clone() }
    pub(crate) fn set_next(&self, next: Option<&Arc<Self>>) {
        let old = std::mem::replace(&mut lock(&self.references).next, next.cloned());
        drop(old);
    }
    /// Only MAIN tree capture stores a View already accepted by its original
    /// getter. Worker transfer consumes that SAME physical lease; it never
    /// derives another whole field graph or upgrades a weak capture.
    pub(crate) fn set_view(&self, view: Option<ViewCaptureRead>) {
        let old = std::mem::replace(&mut lock(&self.references).view, view);
        drop(old);
    }
    /// Original `View view=this.view; this.view=null`, before property reads.
    pub(crate) fn take_view(&self) -> Option<ViewCaptureRead> { lock(&self.references).view.take() }
    pub(crate) fn view_hash_code(&self) -> Result<i32, CallbackFailure> {
        let view = lock(&self.references).view.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        view.identity_hash_code()
    }
    pub(crate) fn child_count(&self) -> i32 { lock(&self.primitives).child_count }
    pub(crate) fn set_child_count(&self, count: i32) { lock(&self.primitives).child_count = count; }
    pub(crate) fn choreographer_time_nanos(&self) -> i64 { lock(&self.primitives).choreographer_time_nanos }
    pub(crate) fn set_choreographer_time_nanos(&self, time: i64) { lock(&self.primitives).choreographer_time_nanos = time; }
    pub(crate) fn set_callback(&self, callback: &Arc<CaptureCallback>) {
        let old = lock(&self.references).callback.replace(callback.clone());
        drop(old);
    }
    // The queued envelope keeps this callback's actual WindowListener alive.
    // Original run clears the field before accept, including on callback failure.
    fn run(self: &Arc<Self>, admitted_source: &SharedReference) -> Result<(), CallbackFailure> {
        let callback = lock(&self.references).callback.take();
        let result = match &callback {
            Some(callback) => callback.accept(self, admitted_source), None => Ok(()),
        };
        result
    }
    pub(crate) fn runnable(self: &Arc<Self>, owner_root: SharedReference)
        -> SharedRunnable<'static> {
        SharedRunnable::new(Arc::new(RunLoan { node: self.clone(), owner_root }),
            self.token, VIEW_REF_NAME)
    }
}

// The node and captured View values retire before the accepted Window source.
struct RunLoan { node: Arc<ViewRef>, owner_root: SharedReference }
impl RunnableAction for RunLoan {
    fn run(&self) -> Result<(), CallbackFailure> { self.node.run(&self.owner_root) }
}

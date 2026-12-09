/*
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */

/*
 * This file is available under and governed by the GNU General Public
 * License version 2 only, as published by the Free Software Foundation.
 * However, the following notice accompanied the original version of this
 * file:
 *
 * Written by Doug Lea with assistance from members of JCP JSR-166
 * Expert Group and released to the public domain, as explained at
 * http://creativecommons.org/publicdomain/zero/1.0/
 */

//! Original CompletableFuture completion/get and normal Void join for non-ForkJoin callers.
//! Native consumers can carry exceptional outcomes in their typed result.
//! The reached AndroidFuture/AppSearch completion stages share these same result
//! and completion-stack fields. There is no added executor or timeout thread.
#[cfg(target_os = "android")]
pub mod stage;
#[cfg(native_framework_libcore)]
mod failed;
#[cfg(native_framework_libcore)]
pub use failed::{FailedFuture, failed_future};
#[cfg(native_framework_libcore)]
use crate::native_system_time::nano_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client::nano_time;
use native_thread_client::{interrupted, park, park_nanos, Thread};
use std::sync::{Arc, Mutex, MutexGuard};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
struct Signaller {
    thread: Mutex<Option<Thread>>,
}
impl Signaller {
    fn fire(&self) {
        let thread = lock(&self.thread).take();
        if let Some(thread) = thread {
            thread.unpark();
        }
    }
}
struct State<T> {
    result: Option<Arc<T>>,
    stack: Option<Box<CompletionEntry>>,
}
impl<T> Drop for State<T> {
    fn drop(&mut self) {
        // Original Completion.next nodes leave the same owner one at a time,
        // not by native recursive destruction of an unbounded linked list.
        while let Some(mut node) = self.stack.take() { self.stack = node.next.take(); }
    }
}
enum Completion {
    Signaller(Arc<Signaller>),
    Action(Box<dyn ActionNode>),
}
impl Completion {
    fn is_live(&self) -> bool {
        match self {
            Self::Signaller(waiter) => lock(&waiter.thread).is_some(),
            Self::Action(_) => true,
        }
    }
}
trait ActionNode: Send {
    fn fire(self: Box<Self>, mode: i32) -> Option<CompletionStack>;
}
struct Action<T, F> {
    source: std::sync::Weak<Mutex<State<T>>>,
    function: F,
}
impl<T: Send + Sync + 'static,
    F: FnOnce(Arc<T>, i32) -> Option<CompletionStack> + Send> ActionNode for Action<T, F> {
    fn fire(self: Box<Self>, mode: i32) -> Option<CompletionStack> {
        let Self { source, function } = *self;
        let source = source.upgrade().expect("popped original Completion.src remains rooted");
        let value = lock(&source).result.clone().expect("postComplete only fires a done source");
        function(value, mode)
    }
}

/// Type erasure of CompletableFuture<?>'s original postComplete traversal,
/// wholly within this owner. This refers to the SAME result/stack allocation;
/// it adds no work queue, Runtime registry, executor or thread-local manager.
#[derive(Clone)]
pub(crate) struct CompletionStack(Arc<dyn StackOwner>);
trait StackOwner: Send + Sync {
    fn pop(&self, source: CompletionStack) -> Option<(Box<CompletionEntry>, bool)>;
    fn push(&self, node: Box<CompletionEntry>);
    #[cfg(target_os = "android")]
    fn has_stack(&self) -> bool;
}
struct CompletionEntry {
    node: Completion,
    // Original Completion.next, not another work queue. Already allocated
    // nodes transfer between stacks without Vec growth or a new allocation.
    next: Option<Box<CompletionEntry>>,
    // Popping supplies the real original source root before transferring the
    // SAME node to the root stack. Pending inward membership has no strong
    // source->node->source cycle. No allocation occurs in postComplete.
    source: Option<CompletionStack>,
}
impl CompletionEntry {
    fn is_live(&self) -> bool {
        self.node.is_live()
    }
    fn fire(mut self, mode: i32) -> Option<CompletionStack> {
        debug_assert!(self.next.is_none());
        let source = self.source.take();
        let Self { node, .. } = self;
        let result = match node {
            Completion::Signaller(waiter) => { waiter.fire(); None },
            Completion::Action(action) => action.fire(mode),
        };
        drop(source); // only after the original tryFire/postFire returns
        result
    }
}
impl<T: Send + Sync + 'static> StackOwner for Mutex<State<T>> {
    fn pop(&self, source: CompletionStack) -> Option<(Box<CompletionEntry>, bool)> {
        let mut state = lock(self);
        state.result.as_ref()?;
        let mut node = state.stack.take()?;
        state.stack = node.next.take();
        if node.source.is_none() { node.source = Some(source); }
        Some((node, state.stack.is_some()))
    }
    fn push(&self, mut node: Box<CompletionEntry>) {
        let mut state = lock(self);
        node.next = state.stack.take();
        state.stack = Some(node);
    }
    #[cfg(target_os = "android")]
    fn has_stack(&self) -> bool {
        let state = lock(self);
        state.result.is_some() && state.stack.is_some()
    }
}
impl CompletionStack {
    fn same_owner(&self, other: &Self) -> bool {
        // The actual State allocation is the source identity. The compiler's
        // duplicated trait vtable is neither part of that identity nor a fact.
        std::ptr::eq(Arc::as_ptr(&self.0) as *const (), Arc::as_ptr(&other.0) as *const ())
    }
    fn post_complete(&self) {
        let root = self.clone();
        let mut current = root.clone();
        loop {
            let (node, remains) = match current.0.pop(current.clone()) {
                Some(node) => node,
                None if !current.same_owner(&root) => { current = root.clone(); continue; },
                None => return,
            };
            if remains && !current.same_owner(&root) {
                root.0.push(node);
                continue;
            }
            current = (*node).fire(-1).unwrap_or_else(|| root.clone());
        }
    }
}

/// Per-instance shared completion. Successful gets retain the same result identity, including
/// when T is Option and the original completion value is null; dropping a handle is not cancel.
pub struct CompletableFuture<T> {
    state: Arc<Mutex<State<T>>>,
}
impl<T> Clone for CompletableFuture<T> {
    fn clone(&self) -> Self {
        Self {
            state: self.state.clone(),
        }
    }
}
impl<T: Send + Sync + 'static> Default for CompletableFuture<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// Wait failures, separate from the producer's typed completion value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GetError {
    /// The current thread's interrupt flag was consumed while waiting.
    Interrupted,
    /// No result was observed before the monotonic deadline.
    Timeout,
}
impl std::fmt::Display for GetError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(match self {
            Self::Interrupted => "future wait interrupted",
            Self::Timeout => "future wait timed out",
        })
    }
}
impl std::error::Error for GetError {}

impl CompletableFuture<()> {
    /// Original join/waitingGet(false) for a normally completed Void barrier, as used by
    /// UsbService.Lifecycle. Interruption never completes or fails this barrier; consumed
    /// interruptions are restored on return. A failed producer leaves it incomplete.
    /// This type exposes no cancellation/exceptional completion or CompletionStage methods.
    pub fn join(&self) {
        match self.waiting_get(false) {
            Ok(_) => (),
            Err(_) => unreachable!("non-interruptible untimed waitingGet"),
        }
    }
}

impl<T: Send + Sync + 'static> CompletableFuture<T> {
    /// Original initially incomplete future, without creating any executor or thread.
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                result: None,
                stack: None,
            })),
        }
    }
    /// Original completeValue CAS followed by postComplete even after a failed
    /// CAS. A reentrant second complete can drain the still-resident nodes.
    pub fn complete(&self, value: T) -> bool {
        let changed = self.internal_complete(value);
        self.post_complete();
        changed
    }
    /// Original internalComplete/completeValue used by UniCompletion.tryFire;
    /// its dependent traversal belongs to postFire, not a recursive complete.
    pub(crate) fn internal_complete(&self, value: T) -> bool {
        let mut state = lock(&self.state);
        if state.result.is_some() { return false; }
        state.result = Some(Arc::new(value));
        true
    }
    fn completion_stack(&self) -> CompletionStack { CompletionStack(self.state.clone()) }
    pub(crate) fn post_complete(&self) { self.completion_stack().post_complete(); }
    #[cfg(target_os = "android")]
    pub(crate) fn post_fire(&self, mode: i32) -> Option<CompletionStack> {
        let stack = self.completion_stack();
        if !stack.0.has_stack() { return None; }
        if mode < 0 { Some(stack) } else { stack.post_complete(); None }
    }
    /// Current result field, without waiting or testing the interrupt flag.
    pub fn current_result(&self) -> Option<Arc<T>> { lock(&self.state).result.clone() }
    /// Original direct action enrollment, retaining the same result/stack.
    pub fn push_completion(&self, action: impl FnOnce(Arc<T>) + Send + 'static) {
        self.push_completion_nested(move |value, _mode| { action(value); None });
    }
    /// UniCompletion.tryFire's original mode and dependent postFire result.
    /// A node already popped by another completer is claimed exactly once by
    /// moving its FnOnce; no callback runs under the Native field borrow.
    pub(crate) fn push_completion_nested(&self,
        action: impl FnOnce(Arc<T>, i32) -> Option<CompletionStack> + Send + 'static) {
        let mut action = Some(action);
        let ready = {
            let mut state = lock(&self.state);
            match &state.result {
                Some(value) => Some(Arc::clone(value)),
                None => {
                    let node = Box::new(CompletionEntry {
                        node: Completion::Action(Box::new(Action {
                            source: Arc::downgrade(&self.state), function: action.take().unwrap() })),
                        next: state.stack.take(), source: None });
                    state.stack = Some(node);
                    None
                },
            }
        };
        if let Some(value) = ready {
            if let Some(dependent) = action.expect("ready original completion")(value, 0) {
                dependent.post_complete();
            }
        }
    }
    /// Original postFire(a,mode): pending nodes store only an inward reference
    /// to their own source, avoiding an unreachable source->node->source cycle.
    /// A popped Action carries the real source root until this method returns.
    #[cfg(target_os = "android")]
    pub(crate) fn source_post_fire(&self)
        -> impl Fn(i32) + Send + Sync + 'static {
        let source = Arc::downgrade(&self.state);
        move |mode| {
            if let Some(state) = source.upgrade() {
                let source = Self { state };
                if mode < 0 { source.clean_stack(); }
                else { source.post_complete(); }
            }
        }
    }
    fn clean_stack(&self) {
        let mut state = lock(&self.state);
        let mut unlinked = false;
        while state.stack.as_ref().map_or(false, |entry| !entry.is_live()) {
            let mut node = state.stack.take().expect("dead original head");
            state.stack = node.next.take();
            unlinked = true;
        }
        if unlinked { return; }
        // Original cleanStack removes at most the first interior dead node.
        let mut cursor = &mut state.stack;
        while let Some(node) = cursor {
            if node.next.as_ref().map_or(false, |next| !next.is_live()) {
                let mut dead = node.next.take().expect("dead original interior node");
                node.next = dead.next.take();
                break;
            }
            cursor = &mut node.next;
        }
    }
    /// Original get/waitingGet(true), without a second timeout or executor. The ready fast
    /// path leaves interruption untouched. Once parked, a result observed before the consumed
    /// interrupt wins and restores that interrupt, unlike timedGet's interrupt-first loop.
    pub fn get(&self) -> Result<Arc<T>, GetError> {
        self.waiting_get(true)
    }
    fn waiting_get(&self, interruptible: bool) -> Result<Arc<T>, GetError> {
        if let Some(result) = lock(&self.state).result.clone() {
            return Ok(result);
        }
        if interruptible && interrupted() {
            return Err(GetError::Interrupted);
        }
        let mut signaller: Option<Arc<Signaller>> = None;
        let mut queued = false;
        let mut was_interrupted = false;
        let result = loop {
            if let Some(result) = lock(&self.state).result.clone() {
                break Ok(result);
            }
            if signaller.is_none() {
                signaller = Some(Arc::new(Signaller {
                    thread: Mutex::new(Some(Thread::current())),
                }));
            } else if !queued {
                let mut state = lock(&self.state);
                if state.result.is_none() {
                    let node = Box::new(CompletionEntry { node: Completion::Signaller(signaller.as_ref().unwrap().clone()),
                        next: state.stack.take(), source: None });
                    state.stack = Some(node);
                    queued = true;
                }
            } else if interruptible && was_interrupted {
                break Err(GetError::Interrupted);
            } else {
                let waiter = signaller.as_ref().unwrap();
                loop {
                    if interrupted() {
                        was_interrupted = true;
                    }
                    if (interruptible && was_interrupted) || lock(&waiter.thread).is_none() {
                        break;
                    }
                    park(Arc::as_ptr(waiter) as usize as u64);
                }
            }
        };
        if let Some(waiter) = signaller {
            lock(&waiter.thread).take();
            if result.is_err() {
                self.clean_stack();
            } else if was_interrupted {
                // Original self-interrupt never invokes an external I/O blocker callback.
                let failure = Thread::current().interrupt();
                debug_assert!(failure.payload.is_null());
            }
        }
        if result.is_ok() { self.post_complete(); }
        result
    }

    /// Original TimeUnit.MILLISECONDS.toNanos saturation before timed get.
    pub fn get_timeout_millis(&self, millis: i64) -> Result<Arc<T>, GetError> {
        self.get_timeout_nanos(millis.saturating_mul(1_000_000))
    }
    /// Original timedGet ordering: ready fast path does not clear interruption; once waiting,
    /// interruption is checked before result, and result before timeout. A timeout neither
    /// cancels the producer nor consumes a later completion. Only actual signallers are retained.
    pub fn get_timeout_nanos(&self, mut nanos: i64) -> Result<Arc<T>, GetError> {
        if let Some(result) = lock(&self.state).result.clone() {
            return Ok(result);
        }
        let d = nano_time().wrapping_add(nanos);
        let deadline = if d == 0 { 1 } else { d };
        let mut signaller: Option<Arc<Signaller>> = None;
        let mut queued = false;
        let mut was_interrupted = false;
        let result = loop {
            if was_interrupted || interrupted() {
                break Err(GetError::Interrupted);
            }
            if let Some(result) = lock(&self.state).result.clone() {
                break Ok(result);
            }
            if nanos <= 0 {
                break Err(GetError::Timeout);
            }
            if signaller.is_none() {
                signaller = Some(Arc::new(Signaller {
                    thread: Mutex::new(Some(Thread::current())),
                }));
            } else if !queued {
                let mut state = lock(&self.state);
                if state.result.is_none() {
                    let node = Box::new(CompletionEntry { node: Completion::Signaller(signaller.as_ref().unwrap().clone()),
                        next: state.stack.take(), source: None });
                    state.stack = Some(node);
                    queued = true;
                }
            } else {
                let waiter = signaller.as_ref().unwrap();
                // Signaller.isReleasable checks and consumes interrupt before deadline/thread.
                loop {
                    if interrupted() {
                        was_interrupted = true;
                    }
                    if was_interrupted {
                        break;
                    }
                    if nanos <= 0 {
                        break;
                    }
                    nanos = deadline.wrapping_sub(nano_time());
                    if nanos <= 0 || lock(&waiter.thread).is_none() {
                        break;
                    }
                    park_nanos(Arc::as_ptr(waiter) as usize as u64, nanos);
                }
            }
        };
        if let Some(waiter) = signaller {
            lock(&waiter.thread).take();
            if result.is_err() {
                self.clean_stack();
            }
        }
        if result.is_ok() { self.post_complete(); }
        result
    }
}

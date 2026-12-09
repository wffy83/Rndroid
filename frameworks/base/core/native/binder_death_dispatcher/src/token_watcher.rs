// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/TokenWatcher.java
//   Copyright (C) 2007 The Android Open Source Project

//! Complete core/java/android/os/TokenWatcher.java. Binder identity, recipient, original
//! Handler and its one notification identity remain owned by this watcher, never a service.
//! The original WeakHashMap's Death.token strongly retains its own weak key: those keys cannot
//! expire while entries remain. Native therefore keeps that real strong member directly and
//! removes only the Death-to-watcher backedge; there is no replacement GC or weak-key protocol.
use binder::SpIBinder;
use native_binder_death::BinderDeathRecipient;
use native_handler_runtime::{
    CallbackFailure, CallbackToken, Handler, HandlerError, MessageOptions, TypedEventDispatcher,
};
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
type Result<T> = std::result::Result<T, CallbackFailure>;
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn oom() -> CallbackFailure {
    native_throwable_sdk::out_of_memory_failure()
}
fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}
/// Real original token plus its owner-issued virtual diagnostic. binder / member / same
/// canonical IBinder / final token holder. text / member / same actual toString override /
/// final token holder. Neither a descriptor nor an arbitrary wrapper supplies a class fact.
#[derive(Clone)]
pub struct Token {
    binder: SpIBinder,
    text: Arc<dyn Fn() -> Result<Option<Vec<u16>>> + Send + Sync>,
}
impl Token {
    /// The original allocating owner pairs its exact Binder and virtual toString. This is a
    /// typed Native method projection, not another Object hierarchy or Binder identity.
    pub fn new(
        binder: SpIBinder,
        text: Arc<dyn Fn() -> Result<Option<Vec<u16>>> + Send + Sync>,
    ) -> Self {
        Self { binder, text }
    }
    /// Actual original Binder identity for release/cleanup; cloning never issues another ID.
    pub fn binder(&self) -> &SpIBinder {
        &self.binder
    }
}
/// Original two abstract methods; an override must supply both. A pending notification holds
/// the complete same subclass/source through callback RETURN and queue retirement.
pub trait TokenWatcherDispatch: Send + Sync {
    /// First active token, called on the exact constructor Handler's Looper.
    fn acquired(&self) -> Result<()>;
    /// Last released token, called on that same Handler's Looper.
    fn released(&self) -> Result<()>;
}
trait Binding: Send + Sync {
    fn select(&self) -> Option<Arc<dyn TokenWatcherDispatch>>;
}
/// owner / inward method binding / weak complete-subclass upgrade / base retirement.
struct OwnerBinding<T, F> {
    owner: F,
    _type: std::marker::PhantomData<fn() -> T>,
}
impl<T: TokenWatcherDispatch + 'static, F: Fn() -> Option<Arc<T>> + Send + Sync> Binding
    for OwnerBinding<T, F>
{
    fn select(&self) -> Option<Arc<dyn TokenWatcherDispatch>> {
        (self.owner)().map(|owner| owner as Arc<dyn TokenWatcherDispatch>)
    }
}
/// token / member / exact original Binder and virtual text / successful unlink or final cleanup;
/// tag / member / nullable caller UTF-16 / Death retirement;
/// watcher / backedge / same enclosing watcher without original GC cycle / Death retirement;
/// native / member / exact link/unlink recipient identity / Death retirement.
struct Death {
    token: Mutex<Option<Token>>,
    tag: Option<Arc<[u16]>>,
    watcher: Weak<Inner>,
    native: BinderDeathRecipient,
}
impl Death {
    fn died(&self) -> Result<()> {
        let token = lock(&self.token).clone();
        if let (Some(watcher), Some(token)) = (self.watcher.upgrade(), token) {
            watcher.cleanup(Some(token.binder()), false)?;
        }
        Ok(())
    }
}
impl Drop for Death {
    fn drop(&mut self) {
        // Last Native holder has no business callback to perform. Exact Binder/recipient
        // resource retirement is infallible at this lower owner boundary; explicit close /
        // release already returned every original Log/unlink failure to its actual caller.
        let token = self
            .token
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(token) = token {
            self.native.retire_registration(token.binder());
        }
    }
}
struct State {
    tokens: Vec<Arc<Death>>,
    modification: u32,
    notification: i32,
    acquired: bool,
}
/// tokens / member / actual strong Death values and therefore same live Binder keys /
/// cleanup/release/binderDied/explicit owner close;
/// handler / member / constructor's same nullable Handler/queue / watcher retirement;
/// binding / inward projection / original subclass without self capture / watcher retirement;
/// tag / member / original nullable-fallback UTF-16 / watcher retirement.
/// gate is this owner's original mTokens serialization domain. Native recursion permits
/// Binder/diagnostic reentry; short storage borrows end before every external operation.
struct Inner {
    gate: ReentrantMutex<()>,
    state: Mutex<State>,
    handler: Option<Handler>,
    binding: Arc<dyn Binding>,
    tag: Arc<[u16]>,
    task: CallbackToken,
}
/// watcher / queued external loan / exact base and callback identity / dispatch/cancel/reject;
/// source / queued external loan / complete original subclass / same Message retirement.
struct Notification {
    watcher: Arc<Inner>,
    source: Arc<dyn TokenWatcherDispatch>,
}
struct NotificationTask;
impl TypedEventDispatcher<Notification> for NotificationTask {
    fn dispatch(&self, notification: Notification) {
        if let Err(original) = self.try_dispatch(notification) {
            unsafe {
                native_thread_client::report_uncaught(original.into_uncaught());
            }
        }
    }
    fn try_dispatch(&self, notification: Notification) -> Result<()> {
        let value = {
            let _gate = notification.watcher.gate.lock();
            let mut state = lock(&notification.watcher.state);
            let value = state.notification;
            state.notification = -1;
            value
        };
        match value {
            1 => notification.source.acquired(),
            0 => notification.source.released(),
            _ => Ok(()),
        }
    }
}
impl Inner {
    fn notify_locked(self: &Arc<Self>, on: bool) -> Result<()> {
        let value = i32::from(on);
        let pending = lock(&self.state).notification;
        if pending == -1 {
            lock(&self.state).notification = value;
            // Java sets mNotificationQueue before dereferencing mHandler, so a failed post
            // keeps that value and does not commit the caller's later mAcquired assignment.
            let handler = self
                .handler
                .as_ref()
                .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
            let source = self.binding.select().ok_or_else(|| {
                CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "TokenWatcher notification lost its live complete source",
                ))
            })?;
            match handler.typed(Arc::new(NotificationTask)).send(
                Notification {
                    watcher: self.clone(),
                    source,
                },
                MessageOptions {
                    callback_token: Some(self.task),
                    ..MessageOptions::default()
                },
            ) {
                Ok(()) | Err(HandlerError::QueueClosed) => {} // original post(false) is ignored
                Err(HandlerError::CallbackFailed(original)) => return Err(original),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        } else if pending != value {
            lock(&self.state).notification = -1;
            let handler = self
                .handler
                .as_ref()
                .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
            handler.remove_callbacks(self.task, None);
        }
        Ok(())
    }
    fn cleanup(self: &Arc<Self>, token: Option<&SpIBinder>, unlink: bool) -> Result<()> {
        let _gate = self.gate.lock();
        let removed = {
            let mut state = lock(&self.state);
            token
                .and_then(|token| {
                    state.tokens.iter().position(|death| {
                        lock(&death.token)
                            .as_ref()
                            .is_some_and(|entry| entry.binder == *token)
                    })
                })
                .map(|index| {
                    state.modification = state.modification.wrapping_add(1);
                    state.tokens.remove(index)
                })
        };
        if unlink {
            if let Some(death) = &removed {
                let token = lock(&death.token).clone();
                if let Some(token) = token {
                    death.native.unlink(token.binder()).map_err(|error| {
                        native_binder_death::failure::status_to_callback_failure(
                            error.unlink_exception_status(),
                        )
                    })?;
                    let retired = lock(&death.token).take();
                    drop(retired);
                }
            }
        }
        let release = {
            let state = lock(&self.state);
            state.tokens.is_empty() && state.acquired
        };
        if release {
            self.notify_locked(false)?;
            lock(&self.state).acquired = false;
        }
        drop(removed);
        Ok(())
    }
}
/// Same original TokenWatcher base. Native owners retain it with their complete subclass and
/// explicitly release tokens at the original owner boundary. GC's implicit unreachable-graph
/// retention is replaced by the weak Death backedge. Final leaked-Death diagnostics/cleanup
/// require an explicit Result-capable owner retirement; no Drop error is logged and discarded.
/// Local lifetime difference: original Death.finalize could warn/release on FinalizerDaemon
/// after unreachable-graph GC. Native owners call close at teardown to retain that diagnostic /
/// error / Handler-notification behavior. Last Death Drop only retires the same mature Binder
/// registration; it issues no warning or business notification. No current Native owner yet
/// exposes its public acquire/release ingress (WMS/UpdateLock remain separate migrations).
/// UserTokenWatcher delegates its per-user lifetime and explicit close to this same owner.
#[derive(Clone)]
pub struct TokenWatcher(Arc<Inner>);
impl TokenWatcher {
    /// Original constructor and its field initializers. A null Handler is stored unchanged;
    /// null tag becomes the fixed original "TokenWatcher" text.
    pub fn new<T: TokenWatcherDispatch + 'static>(
        handler: Option<Handler>,
        tag: Option<&[u16]>,
        owner: impl Fn() -> Option<Arc<T>> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Inner {
            gate: ReentrantMutex::new(()),
            state: Mutex::new(State {
                tokens: Vec::new(),
                modification: 0,
                notification: -1,
                acquired: false,
            }),
            handler,
            binding: Arc::new(OwnerBinding {
                owner,
                _type: std::marker::PhantomData,
            }),
            tag: Arc::from(tag.unwrap_or(&units("TokenWatcher"))),
            task: CallbackToken::new(),
        }))
    }
    /// Original acquire: contains -> old size -> link -> put -> notify -> acquired publication.
    /// Only linkToDeath's checked RemoteException is caught; other original failures escape.
    pub fn acquire(&self, token: Option<&Token>, tag: Option<Arc<[u16]>>) -> Result<()> {
        let _gate = self.0.gate.lock();
        if let Some(token) = token {
            if lock(&self.0.state).tokens.iter().any(|death| {
                lock(&death.token)
                    .as_ref()
                    .is_some_and(|old| old.binder == token.binder)
            }) {
                return Ok(());
            }
        }
        let old_size = lock(&self.0.state).tokens.len();
        let watcher = Arc::downgrade(&self.0);
        let death = Arc::new_cyclic(|death: &Weak<Death>| {
            let callback = death.clone();
            Death {
                token: Mutex::new(token.cloned()),
                tag,
                watcher,
                native: BinderDeathRecipient::new_fallible(move |_| {
                    if let Some(death) = callback.upgrade() {
                        death.died()?;
                    }
                    Ok(())
                }),
            }
        });
        let token = token.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        if let Err(error) = death.native.link(token.binder()) {
            if error.is_remote_failure() {
                return Ok(());
            }
            return Err(native_binder_death::failure::status_to_callback_failure(
                error.original_link_exception_status(),
            ));
        }
        {
            let mut state = lock(&self.0.state);
            state.tokens.try_reserve(1).map_err(|_| oom())?;
            // A reentrant link may have changed the table; original put replaces that key.
            if let Some(index) = state.tokens.iter().position(|old| {
                lock(&old.token)
                    .as_ref()
                    .is_some_and(|old| old.binder == token.binder)
            }) {
                let retired = std::mem::replace(&mut state.tokens[index], death.clone());
                drop(state);
                drop(retired);
            } else {
                state.tokens.push(death);
                state.modification = state.modification.wrapping_add(1);
            }
        }
        if old_size == 0 && !lock(&self.0.state).acquired {
            self.0.notify_locked(true)?;
            lock(&self.0.state).acquired = true;
        }
        Ok(())
    }
    /// Original cleanup, including the removed-table prefix when unlink throws.
    pub fn cleanup(&self, token: Option<&SpIBinder>, unlink: bool) -> Result<()> {
        self.0.cleanup(token, unlink)
    }
    /// Original release is cleanup(token,true), including repeated-release behavior.
    pub fn release(&self, token: Option<&SpIBinder>) -> Result<()> {
        self.cleanup(token, true)
    }
    /// Original acquired flag under the same mTokens domain (not derived from current size).
    pub fn is_acquired(&self) -> bool {
        let _gate = self.0.gate.lock();
        let value = lock(&self.0.state).acquired;
        value
    }
    fn dump_internal(&self) -> Result<Vec<Vec<u16>>> {
        let _gate = self.0.gate.lock();
        let (count, expected) = {
            let state = lock(&self.0.state);
            (state.tokens.len(), state.modification)
        };
        let mut output = Vec::new();
        output.try_reserve_exact(count + 1).map_err(|_| oom())?;
        output.push(units(&format!("Token count: {count}")));
        for index in 0..count {
            let death = {
                let state = lock(&self.0.state);
                if state.modification != expected {
                    return Err(native_throwable_sdk::concurrent_modification_failure());
                }
                state.tokens[index].clone()
            };
            let token = lock(&death.token).clone();
            let mut line = units(&format!("[{index}] "));
            line.extend_from_slice(death.tag.as_deref().unwrap_or(&units("null")));
            line.extend(units(" - "));
            if let Some(token) = token {
                line.extend((token.text)()?.unwrap_or_else(|| units("null")));
            } else {
                line.extend(units("null"));
            }
            output.push(line);
        }
        Ok(output)
    }
    /// Original dump(): compute complete lines under token serialization, then Log.i outside.
    pub fn dump(&self) -> Result<()> {
        for line in self.dump_internal()? {
            crate::native_log_output::info_nullable(
                crate::native_log_output::MAIN,
                Some(&self.0.tag),
                Some(&line),
            )?;
        }
        Ok(())
    }
    /// Original dump(PrintWriter). The actual writer's println operation/error stays with it;
    /// all lines are computed before the first write and no token lock spans output.
    pub fn dump_to(&self, println: Option<&mut dyn FnMut(&[u16]) -> Result<()>>) -> Result<()> {
        let lines = self.dump_internal()?;
        let println = println.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
        for line in lines {
            println(&line)?;
        }
        Ok(())
    }
    /// Result-capable replacement for leaked Death.finalize at the original owner's explicit
    /// retirement. Warning precedes release, a failure keeps its original committed prefix,
    /// and the caller must retry remaining entries before ending its legitimate ownership.
    pub fn close(&self) -> Result<()> {
        loop {
            let death = {
                let _gate = self.0.gate.lock();
                lock(&self.0.state).tokens.first().cloned()
            };
            let Some(death) = death else {
                return Ok(());
            };
            let token = lock(&death.token).clone();
            if let Some(token) = token {
                let mut message = units("cleaning up leaked reference: ");
                message.extend_from_slice(death.tag.as_deref().unwrap_or(&units("null")));
                crate::native_log_output::warning_nullable(
                    crate::native_log_output::MAIN,
                    Some(&self.0.tag),
                    Some(&message),
                )?;
                self.release(Some(token.binder()))?;
            }
        }
    }
}

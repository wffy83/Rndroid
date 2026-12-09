// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original multi-user wrapper around the shared android.os.TokenWatcher owner.
//! The map owns each user's watcher. An accepted notification owns this wrapper and the
//! complete callback source until retirement; the inward source selectors remain weak.
#[cfg(target_os = "android")]
use native_framework::native_binder_death_dispatcher;

use binder::SpIBinder;
pub use native_binder_death_dispatcher::token_watcher::Token;
use native_binder_death_dispatcher::token_watcher::{TokenWatcher, TokenWatcherDispatch};
use native_handler_runtime::{CallbackFailure, Handler};
use native_monitor_client::Monitor;
use std::sync::{Arc, Mutex};

type Result<T> = std::result::Result<T, CallbackFailure>;
type CallbackSource = dyn Fn() -> Option<Arc<dyn UserTokenWatcherCallback>> + Send + Sync;

/// Original callback, invoked on the constructor's Handler without watcher locks.
pub trait UserTokenWatcherCallback: Send + Sync + 'static {
    /// Receives the user's acquired-state notification on the retained Handler.
    fn acquired(&self, user_id: i32) -> Result<()>;
    /// Receives the user's released-state notification before its empty watcher is removed.
    fn released(&self, user_id: i32) -> Result<()>;
}

struct UserNotification {
    owner: Arc<UserTokenWatcher>,
    callback: Arc<dyn UserTokenWatcherCallback>,
    user_id: i32,
}
impl TokenWatcherDispatch for UserNotification {
    fn acquired(&self) -> Result<()> { self.callback.acquired(self.user_id) }
    fn released(&self) -> Result<()> {
        self.callback.released(self.user_id)?;
        let _monitor = self.owner.watchers_monitor.enter();
        // Lookup after the callback: it can synchronously acquire another token.
        if self.owner.watcher(self.user_id).map_or(false, |watcher| !watcher.is_acquired()) {
            let mut watchers = self.owner.watchers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Ok(index) = watchers.binary_search_by_key(&self.user_id, |(user, _)| *user) {
                watchers.remove(index);
            }
        }
        Ok(())
    }
}

/// One original SparseArray, ordered by user ID. Binder recipients, token identity,
/// cancellation and pending notifications remain solely in the shared TokenWatcher.
pub struct UserTokenWatcher {
    callback: Arc<CallbackSource>,
    handler: Handler,
    tag: Vec<u16>,
    watchers_monitor: Monitor,
    watchers: Mutex<Vec<(i32, TokenWatcher)>>,
}
impl UserTokenWatcher {
    /// The callback's actual constructor owner supplies its inward selector. Notification
    /// acceptance upgrades it into the same complete source, without a map backedge cycle.
    pub fn new(callback: impl Fn() -> Option<Arc<dyn UserTokenWatcherCallback>> + Send + Sync + 'static,
        handler: Handler, tag: String) -> Arc<Self> {
        Arc::new(Self { callback: Arc::new(callback), handler, tag: tag.encode_utf16().collect(),
            watchers_monitor: Monitor::new(), watchers: Mutex::new(Vec::with_capacity(1)) })
    }

    fn watcher(&self, user_id: i32) -> Option<TokenWatcher> {
        let watchers = self.watchers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        watchers.binary_search_by_key(&user_id, |(user, _)| *user).ok()
            .map(|index| watchers[index].1.clone())
    }

    /// Lazily creates the user's shared watcher and acquires the original Binder token.
    /// Token validation, death registration and notification failures retain Core semantics.
    pub fn acquire(self: &Arc<Self>, token: Option<&Token>, tag: Option<Arc<[u16]>>, user_id: i32) -> Result<()> {
        let _monitor = self.watchers_monitor.enter();
        let watcher = if let Some(watcher) = self.watcher(user_id) { watcher } else {
            let weak = Arc::downgrade(self);
            let watcher = TokenWatcher::new(Some(self.handler.clone()), Some(&self.tag), move || {
                let owner = weak.upgrade()?;
                let callback = (owner.callback)()?;
                Some(Arc::new(UserNotification { owner, callback, user_id }))
            });
            let mut watchers = self.watchers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = watchers.binary_search_by_key(&user_id, |(user, _)| *user).unwrap_err();
            watchers.insert(index, (user_id, watcher.clone()));
            watcher
        };
        watcher.acquire(token, tag)
    }

    /// Releases the Binder token in the user's existing watcher; an absent user is a no-op.
    /// Last-token notification and death-recipient cleanup remain with the shared watcher.
    pub fn release(&self, token: Option<&SpIBinder>, user_id: i32) -> Result<()> {
        let _monitor = self.watchers_monitor.enter();
        if let Some(watcher) = self.watcher(user_id) { watcher.release(token)?; }
        Ok(())
    }

    /// Returns whether the user currently has an acquired token, or false without a watcher.
    pub fn is_acquired(&self, user_id: i32) -> bool {
        let _monitor = self.watchers_monitor.enter();
        self.watcher(user_id).map_or(false, |watcher| watcher.is_acquired())
    }

    /// Original dump lines with the one-space IndentingPrintWriter prefix. The callback
    /// retains the real PrintWriter's print/println and failure operations.
    pub fn dump_to(&self, print: &mut dyn FnMut(&[u16], bool) -> Result<()>) -> Result<()> {
        let _monitor = self.watchers_monitor.enter();
        let mut index = 0;
        loop {
            let entry = self.watchers.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned();
            let Some((user, watcher)) = entry else { break; };
            if watcher.is_acquired() {
                print(&"User ".encode_utf16().collect::<Vec<_>>(), false)?;
                print(&user.to_string().encode_utf16().collect::<Vec<_>>(), false)?;
                print(&[u16::from(b':')], true)?;
                watcher.dump_to(Some(&mut |line| {
                    let mut indented = vec![u16::from(b' ')];
                    indented.extend_from_slice(line);
                    print(&indented, true)
                }))?;
            }
            index += 1;
        }
        Ok(())
    }

    /// Explicit retirement uses the shared owner while callback sources remain live.
    /// Failure preserves the completed prefix; the caller retries before retiring tokens.
    pub fn close(&self) -> Result<()> {
        let _monitor = self.watchers_monitor.enter();
        let watchers = self.watchers.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter().map(|(_, watcher)| watcher.clone()).collect::<Vec<_>>();
        for watcher in watchers { watcher.close()?; }
        Ok(())
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ShortcutService's two original constructor listener arrays.
//! The existing aggregate observer is not one of these registrations. Original ordered
//! mutation producers and their real ShortcutPackage Message.obj roots remain a separate
//! unpaired delivery boundary; state diffs or token-only messages must not stand in for them.

use super::{lock, ShortcutAuthority};
use crate::native_shortcut_state::model::ShortcutInfo;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original ShortcutServiceInternal.addListener consumer.
pub trait ShortcutPackageListener: Send + Sync {
    fn shortcut_changed(&self, package: &str, user: u32) -> Result<(), CallbackFailure>;
}

/// Original LauncherApps.ShortcutChangeCallback, distinct from the invalidation listener.
pub trait ShortcutChangeCallback: Send + Sync {
    fn shortcuts_added_or_updated(&self, package: &str, shortcuts: &[ShortcutInfo], user: u32)
        -> Result<(), CallbackFailure>;
    fn shortcuts_removed(&self, package: &str, shortcuts: &[ShortcutInfo], user: u32)
        -> Result<(), CallbackFailure>;
}

impl ShortcutAuthority {
    /// Same original mLock and strong list; no host-side mirror or weak observer substitution.
    pub fn add_listener(&self, listener: Arc<dyn ShortcutPackageListener>) {
        let _owner = self.owner_lock.enter();
        lock(&self.state).package_listeners.push(listener);
    }

    /// The second original constructor registration remains a distinct strong list.
    pub fn add_shortcut_change_callback(&self, callback: Arc<dyn ShortcutChangeCallback>) {
        let _owner = self.owner_lock.enter();
        lock(&self.state).shortcut_change_callbacks.push(callback);
    }
}

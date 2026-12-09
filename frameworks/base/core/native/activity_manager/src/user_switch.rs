// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original UserSwitchObserver defaults and SynchronousUserSwitchObserver's finally reply.
//! No Handler, dispatch queue, user state or observer registry belongs to this Framework object.
use binder::{BinderFeatures, Interface, Strong};
use native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::{
    INativeUserSwitchObserver::{BnNativeUserSwitchObserver, INativeUserSwitchObserver},
    INativeUserSwitchReply::INativeUserSwitchReply,
};
use std::sync::Arc;

/// Methods inherited from UserSwitchObserver retain its no-op defaults; only the synchronous
/// onUserSwitching implementation is required from the concrete Android consumer.
pub trait SynchronousUserSwitchCallbacks: Send + Sync + 'static {
    /// Invoked directly by the Binder callback, without a new Handler hop.
    fn on_user_switching(&self, user: i32) -> binder::Result<()>;
    /// Original UserSwitchObserver default.
    fn on_before_user_switching(&self, _user: i32) -> binder::Result<()> { Ok(()) }
    /// Original UserSwitchObserver default.
    fn on_user_switch_complete(&self, _user: i32) -> binder::Result<()> { Ok(()) }
    /// Original UserSwitchObserver default, overridden by Power's ForegroundProfileObserver.
    fn on_foreground_profile_switch(&self, _user: i32) -> binder::Result<()> { Ok(()) }
    /// Original UserSwitchObserver default.
    fn on_locked_boot_complete(&self, _user: i32) -> binder::Result<()> { Ok(()) }
}

struct Observer(Arc<dyn SynchronousUserSwitchCallbacks>);
impl Interface for Observer {}
impl INativeUserSwitchObserver for Observer {
    fn r#onBeforeUserSwitching(&self, user: i32) -> binder::Result<()> {
        self.0.on_before_user_switching(user)
    }
    fn r#onUserSwitching(&self, user: i32, reply: Option<&Strong<dyn INativeUserSwitchReply>>)
        -> binder::Result<()> {
        let result = self.0.on_user_switching(user);
        // Java finally: reply runs even when the callback throws. A reply failure supersedes
        // the earlier callback error; a successful reply does not swallow that earlier error.
        if let Some(reply) = reply { reply.acknowledge()?; }
        result
    }
    fn r#onUserSwitchComplete(&self, user: i32) -> binder::Result<()> {
        self.0.on_user_switch_complete(user)
    }
    fn r#onForegroundProfileSwitch(&self, user: i32) -> binder::Result<()> {
        self.0.on_foreground_profile_switch(user)
    }
    fn r#onLockedBootComplete(&self, user: i32) -> binder::Result<()> {
        self.0.on_locked_boot_complete(user)
    }
}

/// Creates the original callback Binder. The caller separately registers it with ActivityManager;
/// construction neither looks up AMS nor invents user-start/readiness prerequisites.
pub fn synchronous_observer(callbacks: Arc<dyn SynchronousUserSwitchCallbacks>)
    -> Strong<dyn INativeUserSwitchObserver> {
    BnNativeUserSwitchObserver::new_binder(Observer(callbacks), BinderFeatures::default())
}

// Copyright (C) 2014 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original Recents CommandQueue recipient backed by OverviewProxyRecentsImpl.
use crate::{
    command_queue::{CommandCallback, CommandQueue},
    concurrency::executor_impl::{ExecutorImpl, Runnable},
    overview_proxy_service::OverviewProxyService,
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::{Context, Error};
use native_handler_runtime::CallbackFailure;
use native_systemui_overview_wire::OverviewEvent;
use std::sync::{Arc, Weak};

/// Original lazy CentralSurfaces and ActivityStarter edges used to dismiss Keyguard.
pub trait RecentsKeyguard: Send + Sync {
    fn is_showing(&self) -> Result<bool, CallbackFailure>;
    fn execute_runnable_dismissing_keyguard(&self, runnable: Arc<Runnable>,
        dismiss_shade: bool, after_keyguard_gone: bool, deferred: bool) -> Result<(), CallbackFailure>;
}

struct OverviewProxyRecentsImpl {
    overview: Arc<OverviewProxyService>,
    executor: Arc<ExecutorImpl>,
    keyguard: Arc<dyn RecentsKeyguard>,
}

impl OverviewProxyRecentsImpl {
    fn toggle(&self) -> Result<(), CallbackFailure> {
        if self.overview.proxy().is_none() { return Ok(()); }
        if self.keyguard.is_showing()? {
            let overview = Arc::downgrade(&self.overview);
            let executor = self.executor.clone();
            self.keyguard.execute_runnable_dismissing_keyguard(Runnable::new(move || {
                let overview = overview.clone();
                executor.execute(Runnable::new(move || {
                    if let Some(overview) = overview.upgrade() { Self::send_toggle(&overview)?; }
                    Ok(())
                }))
            }), true, false, true)
        } else {
            Self::send_toggle(&self.overview)
        }
    }

    fn send_toggle(overview: &OverviewProxyService) -> Result<(), CallbackFailure> {
        if overview.send(OverviewEvent::Toggle)? { overview.notify_toggle_recents()?; }
        Ok(())
    }
}

pub struct Recents {
    context: InwardApplicationContext,
    implementation: OverviewProxyRecentsImpl,
    queue: Weak<CommandQueue>,
}

impl Recents {
    pub(crate) fn start(context: InwardApplicationContext, queue: &Arc<CommandQueue>,
        overview: Arc<OverviewProxyService>, executor: Arc<ExecutorImpl>,
        keyguard: Arc<dyn RecentsKeyguard>) -> Result<Arc<Self>, CallbackFailure> {
        let recents = Arc::new(Self { context, queue: Arc::downgrade(queue),
            implementation: OverviewProxyRecentsImpl { overview, executor, keyguard } });
        queue.add_callback(recents.clone())?;
        Ok(recents)
    }

    fn is_user_setup(&self) -> Result<bool, CallbackFailure> {
        let root = self.context.rooted()?;
        let context = Context::from_borrowed(root.as_abi());
        let resolver = context.content_resolver().map_err(Error::into_callback_failure)?.resolver_client();
        Ok(native_settings_app_sdk::global_int(&resolver, "device_provisioned", 0)? != 0
            && native_settings_app_sdk::secure_int_for_user(&resolver, "user_setup_complete", 0,
                context.registration_user_id())? != 0)
    }

    pub fn destroy(self: &Arc<Self>) {
        if let Some(queue) = self.queue.upgrade() {
            let callback: Arc<dyn CommandCallback> = self.clone();
            queue.remove_callback(&callback);
        }
    }
}

impl CommandCallback for Recents {
    fn show_recent_apps(&self, from_alt_tab: bool) -> Result<(), CallbackFailure> {
        if self.is_user_setup()? {
            self.implementation.overview.send(OverviewEvent::Show { from_alt_tab })?;
        }
        Ok(())
    }

    fn hide_recent_apps(&self, from_alt_tab: bool, from_home: bool) -> Result<(), CallbackFailure> {
        if self.is_user_setup()? {
            self.implementation.overview.send(OverviewEvent::Hide { from_alt_tab, from_home })?;
        }
        Ok(())
    }

    fn toggle_recent_apps(&self) -> Result<(), CallbackFailure> {
        if self.is_user_setup()? { self.implementation.toggle()?; }
        Ok(())
    }
}

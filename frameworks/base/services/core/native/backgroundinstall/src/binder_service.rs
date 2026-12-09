// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native Binder transport and publication state for BackgroundInstallControlService.

#[cfg(native_services_image)]
use native_framework::native_binder_process;

use crate::runtime::NativeBackgroundInstallRuntime;
use crate::system_server::{
    BackgroundInstallBinderCaller, BackgroundInstallPackageEventSubscription,
    BackgroundInstallUsageEventSubscription,
};
use binder::{BinderFeatures, ExceptionCode, Interface, Status, Strong};
use native_background_install_control_aidl::aidl::com::android::server::pm::nativebackgroundinstall::INativeBackgroundInstallControl::{
    BnNativeBackgroundInstallControl, INativeBackgroundInstallControl,
};
use native_binder_process::BinderTransactionContext;
use std::sync::{Arc, Mutex, MutexGuard};

/// Publication/source-subscription lifecycle belonging only to this SystemService instance.
///
/// Java creates the UsageStats listener in the constructor and installs the PackageList observer
/// only after `publishBinderService` in onStart.  The Native host records those two edges rather
/// than probing ServiceManager or pretending source attachment has happened.
pub(crate) struct BackgroundInstallLifecycle {
    state: Mutex<BackgroundInstallLifecycleState>,
}

struct BackgroundInstallLifecycleState {
    binder_released: bool,
    published: bool,
    shutting_down: bool,
    package_subscription: Option<Box<dyn BackgroundInstallPackageEventSubscription>>,
    usage_subscription: Option<Box<dyn BackgroundInstallUsageEventSubscription>>,
}

impl BackgroundInstallLifecycle {
    pub(crate) fn new(
        usage_subscription: Box<dyn BackgroundInstallUsageEventSubscription>,
    ) -> Self {
        Self {
            state: Mutex::new(BackgroundInstallLifecycleState {
                binder_released: false,
                published: false,
                shutting_down: false,
                package_subscription: None,
                usage_subscription: Some(usage_subscription),
            }),
        }
    }

    pub(crate) fn release_binder_for_publication(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        if state.shutting_down {
            return Err("BackgroundInstallControlService shutdown has begun".to_owned());
        }
        if state.binder_released {
            return Err(
                "BackgroundInstallControlService Binder was released for publication more than once"
                    .to_owned(),
            );
        }
        state.binder_released = true;
        Ok(())
    }

    pub(crate) fn mark_published(&self) -> Result<(), String> {
        let mut state = self.lock()?;
        if state.shutting_down {
            return Err("BackgroundInstallControlService shutdown has begun".to_owned());
        }
        if !state.binder_released {
            return Err(
                "BackgroundInstallControlService publication completed before Binder release"
                    .to_owned(),
            );
        }
        if state.published {
            return Err(
                "BackgroundInstallControlService publication completed more than once".to_owned(),
            );
        }
        state.published = true;
        Ok(())
    }

    pub(crate) fn install_package_subscription(
        &self,
        subscription: Box<dyn BackgroundInstallPackageEventSubscription>,
    ) -> Result<(), String> {
        let mut state = self.lock()?;
        if state.shutting_down {
            drop(state);
            let _ = subscription.unregister();
            return Err("BackgroundInstallControlService shutdown has begun".to_owned());
        }
        if !state.published {
            drop(state);
            let _ = subscription.unregister();
            return Err(
                "BackgroundInstallControlService PackageList observer attached before Binder publication"
                    .to_owned(),
            );
        }
        if state.package_subscription.is_some() {
            drop(state);
            let _ = subscription.unregister();
            return Err(
                "BackgroundInstallControlService PackageList observer attached more than once"
                    .to_owned(),
            );
        }
        state.package_subscription = Some(subscription);
        Ok(())
    }

    /// A published Binder may be called during the narrow AOSP interval before the following
    /// PackageList attachment completes.  Publication is an external ServiceManager fact, so BIC
    /// only rejects calls after native host teardown; it must not turn a source-attachment error
    /// into a second, owner-local readiness gate.
    pub(crate) fn require_active(&self) -> Result<(), String> {
        let state = self.lock()?;
        if state.shutting_down {
            return Err("BackgroundInstallControlService shutdown has begun".to_owned());
        }
        Ok(())
    }

    /// Source attachment remains ordered after Binder publication even though Binder callers do
    /// not wait for it.  This is only a host-side ordering assertion, not a query readiness gate.
    pub(crate) fn require_published(&self) -> Result<(), String> {
        let state = self.lock()?;
        if state.shutting_down {
            return Err("BackgroundInstallControlService shutdown has begun".to_owned());
        }
        if !state.published {
            return Err(
                "BackgroundInstallControlService PackageList observer attached before Binder publication"
                    .to_owned(),
            );
        }
        Ok(())
    }

    pub(crate) fn begin_shutdown(
        &self,
    ) -> Result<
        (
            Option<Box<dyn BackgroundInstallPackageEventSubscription>>,
            Option<Box<dyn BackgroundInstallUsageEventSubscription>>,
        ),
        String,
    > {
        let mut state = self.lock()?;
        if state.shutting_down {
            return Ok((None, None));
        }
        state.shutting_down = true;
        Ok((
            state.package_subscription.take(),
            state.usage_subscription.take(),
        ))
    }

    fn lock(&self) -> Result<MutexGuard<'_, BackgroundInstallLifecycleState>, String> {
        self.state
            .lock()
            .map_err(|_| "BackgroundInstallControlService lifecycle lock poisoned".to_owned())
    }
}

pub(crate) struct NativeBackgroundInstallControlService {
    runtime: Arc<NativeBackgroundInstallRuntime>,
    lifecycle: Arc<BackgroundInstallLifecycle>,
}

impl NativeBackgroundInstallControlService {
    pub(crate) fn from_runtime(
        runtime: Arc<NativeBackgroundInstallRuntime>,
        lifecycle: Arc<BackgroundInstallLifecycle>,
    ) -> Self {
        Self { runtime, lifecycle }
    }

    pub(crate) fn into_binder(self) -> Strong<dyn INativeBackgroundInstallControl> {
        BnNativeBackgroundInstallControl::new_binder(self, BinderFeatures::default())
    }
}

impl Interface for NativeBackgroundInstallControlService {}

impl INativeBackgroundInstallControl for NativeBackgroundInstallControlService {
    fn r#getBackgroundInstalledPackageNames(
        &self,
        flags: i64,
        user_id: i32,
    ) -> binder::Result<Vec<String>> {
        self.lifecycle.require_active().map_err(illegal_state)?;
        // API-34 BinderService does not call clearCallingIdentity or add a service-local
        // permission check.  The live Package query therefore receives this original caller.
        let transaction = BinderTransactionContext::capture();
        let caller = BackgroundInstallBinderCaller {
            uid: i32::try_from(transaction.calling_uid())
                .map_err(|_| illegal_state("Binder UID outside Android signed range"))?,
            pid: transaction.calling_pid(),
        };
        self.runtime
            .get_background_installed_package_names(caller, flags, user_id)
            .map_err(illegal_state)
    }
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct CountingUsageSubscription(Arc<AtomicUsize>);

    impl BackgroundInstallUsageEventSubscription for CountingUsageSubscription {
        fn unregister(self: Box<Self>) -> Result<(), String> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    struct CountingPackageSubscription(Arc<AtomicUsize>);

    impl BackgroundInstallPackageEventSubscription for CountingPackageSubscription {
        fn unregister(self: Box<Self>) -> Result<(), String> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    fn lifecycle() -> (BackgroundInstallLifecycle, Arc<AtomicUsize>) {
        let usage_unregistrations = Arc::new(AtomicUsize::new(0));
        (
            BackgroundInstallLifecycle::new(Box::new(CountingUsageSubscription(
                usage_unregistrations.clone(),
            ))),
            usage_unregistrations,
        )
    }

    #[test]
    fn package_attachment_failure_does_not_create_a_binder_readiness_gate() {
        let (lifecycle, _) = lifecycle();

        // ServiceManager publication is external to the Binder object.  A caller can reach the
        // real service after the host receives this Binder but before it records the following
        // PackageList registration.
        lifecycle.release_binder_for_publication().unwrap();
        assert!(lifecycle.require_active().is_ok());
        lifecycle.mark_published().unwrap();

        // Represent a failed register_package_event_listener call by not installing a token.
        // The published authority remains active and a later, real source token can attach.
        assert!(lifecycle.require_active().is_ok());
        let first_token_unregistrations = Arc::new(AtomicUsize::new(0));
        lifecycle
            .install_package_subscription(Box::new(CountingPackageSubscription(
                first_token_unregistrations.clone(),
            )))
            .unwrap();
        assert_eq!(first_token_unregistrations.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn duplicate_attach_is_released_and_shutdown_still_closes_both_sources() {
        let (lifecycle, usage_unregistrations) = lifecycle();
        lifecycle.release_binder_for_publication().unwrap();
        lifecycle.mark_published().unwrap();

        let first_token_unregistrations = Arc::new(AtomicUsize::new(0));
        lifecycle
            .install_package_subscription(Box::new(CountingPackageSubscription(
                first_token_unregistrations.clone(),
            )))
            .unwrap();

        let rejected_token_unregistrations = Arc::new(AtomicUsize::new(0));
        assert!(lifecycle
            .install_package_subscription(Box::new(CountingPackageSubscription(
                rejected_token_unregistrations.clone(),
            )))
            .is_err());
        assert_eq!(rejected_token_unregistrations.load(Ordering::SeqCst), 1);

        let (package_subscription, usage_subscription) = lifecycle.begin_shutdown().unwrap();
        package_subscription.unwrap().unregister().unwrap();
        usage_subscription.unwrap().unregister().unwrap();
        assert_eq!(first_token_unregistrations.load(Ordering::SeqCst), 1);
        assert_eq!(usage_unregistrations.load(Ordering::SeqCst), 1);
        assert!(lifecycle.require_active().is_err());
    }
}

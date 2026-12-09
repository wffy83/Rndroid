// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 SystemServer composition for the one PlatformCompat authority.
//!
//! Android publishes both PlatformCompat Binder names during bootstrap, before PackageManager and
//! ActivityManager complete. This owner preserves that early ABI boundary, then makes final
//! SystemServer readiness depend on the real later Package/User, AppOps and AMS
//! projections. It owns no state from those authorities and creates no thread.

use super::{
    CompatAuthority, CompatError, CompatPackageLifecycleConsumer, CompatPackageSource,
    CompatProcessControl, CompatUsageStatsSource,
    NativePlatformCompatBinderService, NativePlatformCompatService, PLATFORM_COMPAT_NATIVE_SERVICE,
    PLATFORM_COMPAT_SERVICE, SettingsProviderCompatFactsSource,
};
use binder::Strong;
use native_platform_compat_aidl::aidl::com::android::server::compat::nativecompat::INativePlatformCompat::INativePlatformCompat;
use std::sync::Arc;

/// AOSP's externally observable service-manager registration order.
pub const PLATFORM_COMPAT_PUBLICATION_ORDER: [&str; 2] =
    [PLATFORM_COMPAT_SERVICE, PLATFORM_COMPAT_NATIVE_SERVICE];

/// Exact late dependencies of Android 14 PlatformCompat.
///
/// Every projection is narrow and stays owned by its original authority. The host supplies no
/// replacement state, fallback or worker here.
pub struct NativePlatformCompatSystemServerDependencies {
    pub package_source: Arc<dyn CompatPackageSource>,
    pub process_control: Arc<dyn CompatProcessControl>,
    pub usage_stats_source: Arc<dyn CompatUsageStatsSource>,
}

/// The Rust Binder endpoint that the host registers as `platform_compat`.
#[derive(Clone)]
pub struct NativePlatformCompatPublishedBinders {
    pub platform_compat: Strong<dyn INativePlatformCompat>,
}

/// Retained PlatformCompat authority and its two API-34 Binder surfaces.
///
/// `published_binders` is intentionally usable at AOSP's early bootstrap phase. In contrast,
/// [`Self::final_runtime_readiness`] is the gate for system-server readiness and Package's
/// lifecycle hookup after the authoritative state owners have restored.
pub struct NativePlatformCompatSystemServerComposition {
    authority: Arc<CompatAuthority>,
    platform_compat: Strong<dyn INativePlatformCompat>,
    platform_compat_native: NativePlatformCompatService,
    native_abi_published: bool,
    late_sources_attached: bool,
}

impl NativePlatformCompatSystemServerComposition {
    /// Constructs both Binder endpoints without registering either one with ServiceManager.
    ///
    /// This is the PlatformCompat bootstrap phase from `SystemServer.startBootstrapServices`.
    /// The production authority already retains its original Context/PermissionEnforcer.
    /// Later owner facts are resolved only by operations that actually consume them.
    pub fn compose_for_system_server(authority: Arc<CompatAuthority>) -> Result<Self, CompatError> {
        let platform_compat =
            NativePlatformCompatBinderService::new(Arc::clone(&authority)).into_binder();
        let platform_compat_native = NativePlatformCompatService::new(Arc::clone(&authority))?;
        Ok(Self {
            authority,
            platform_compat,
            platform_compat_native,
            native_abi_published: false,
            late_sources_attached: false,
        })
    }

    /// Returns the early `platform_compat` Binder in AOSP registration order.
    pub fn published_binders(&self) -> NativePlatformCompatPublishedBinders {
        NativePlatformCompatPublishedBinders {
            platform_compat: self.platform_compat.clone(),
        }
    }

    /// Publishes the existing C++ `IPlatformCompatNative` ABI after the host has registered
    /// `platform_compat`. This deliberately preserves AOSP's early publication timing.
    pub fn publish_native_abi(&mut self) -> Result<(), CompatError> {
        if self.native_abi_published {
            return Err(CompatError::Failed(
                "PlatformCompat native ABI was already published".to_owned(),
            ));
        }
        self.platform_compat_native.publish()?;
        self.native_abi_published = true;
        Ok(())
    }

    /// Attaches the real Package, AppOps and AMS projections once their own AOSP
    /// construction phases have completed. No source can be replaced after this point.
    pub fn attach_late_runtime_sources(
        &mut self,
        dependencies: NativePlatformCompatSystemServerDependencies,
    ) -> Result<(), CompatError> {
        if self.late_sources_attached {
            return Err(CompatError::Failed(
                "PlatformCompat late runtime sources are already attached".to_owned(),
            ));
        }
        let NativePlatformCompatSystemServerDependencies {
            package_source,
            process_control,
            usage_stats_source,
        } = dependencies;
        self.authority.attach_production_sources(
            package_source,
            process_control,
            usage_stats_source,
        )?;
        self.late_sources_attached = true;
        Ok(())
    }

    /// Re-evaluates persisted raw overrides after Package/User restoration and before final
    /// SystemServer readiness. It may run only after the late Package projection is attached.
    pub fn reconcile_package_overrides_after_restore(&self) -> Result<(), CompatError> {
        if !self.late_sources_attached {
            return Err(CompatError::NotReady(
                "late Package projection is not attached".to_owned(),
            ));
        }
        self.authority.reconcile_package_overrides_after_restore()
    }

    /// Returns Package's one-way lifecycle callback after bootstrap reconciliation.
    pub fn package_lifecycle_consumer(
        &self,
    ) -> Result<Arc<dyn CompatPackageLifecycleConsumer>, CompatError> {
        self.final_runtime_readiness()?;
        let authority = Arc::clone(&self.authority);
        let consumer: Arc<dyn CompatPackageLifecycleConsumer> = authority;
        Ok(consumer)
    }

    /// Returns the owner-local raw change gate used by the SettingsProvider V2 image.
    ///
    /// Integration may obtain this only after it registered the public `platform_compat` Binder,
    /// successfully published `platform_compat_native`, attached every late owner source, and
    /// reconciled persisted Package overrides. The returned source holds the exact authority and
    /// performs no Binder lookup or Settings policy.
    pub fn settings_provider_compat_facts_source(
        &self,
    ) -> Result<SettingsProviderCompatFactsSource, CompatError> {
        if !self.native_abi_published {
            return Err(CompatError::NotReady(
                "PlatformCompat publication is incomplete".to_owned(),
            ));
        }
        self.final_runtime_readiness()?;
        Ok(SettingsProviderCompatFactsSource::new(Arc::clone(
            &self.authority,
        )))
    }

    /// Checks the graph needed before SystemServer declares its later boot phase ready.
    pub fn final_runtime_readiness(&self) -> Result<(), CompatError> {
        if !self.late_sources_attached {
            return Err(CompatError::NotReady(
                "late PlatformCompat runtime sources are not attached".to_owned(),
            ));
        }
        self.authority.ensure_runtime_dependencies_ready()
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DefaultPermissionGrantPolicy's original nullable provider references, under its mLock.
//! Registration retains callbacks, not their results. Their original owners must register them;
//! an absent registration is not evidence that the corresponding owner has no packages.

use super::NativeDefaultPermissionGrantPolicy;
use std::sync::Arc;

/// Original PackagesProvider.getPackages(userId), distinguishing null from an empty array.
pub type DefaultPermissionPackagesProvider = dyn Fn(u32)
    -> binder::Result<Option<Vec<String>>> + Send + Sync;

/// Original SyncAdapterPackagesProvider.getPackages(authority,userId).
pub type DefaultPermissionSyncAdapterProvider = dyn Fn(&str, u32)
    -> binder::Result<Option<Vec<String>>> + Send + Sync;

/// The seven independent PackagesProvider slots in the original policy.
#[derive(Clone, Copy)]
pub enum DefaultPermissionPackagesProviderKind {
    Location,
    LocationExtra,
    VoiceInteraction,
    Sms,
    Dialer,
    SimCallManager,
    UseOpenWifi,
}

#[derive(Clone, Default)]
pub(super) struct ProviderReferences {
    pub location: Option<Arc<DefaultPermissionPackagesProvider>>,
    pub location_extra: Option<Arc<DefaultPermissionPackagesProvider>>,
    pub voice_interaction: Option<Arc<DefaultPermissionPackagesProvider>>,
    pub sms: Option<Arc<DefaultPermissionPackagesProvider>>,
    pub dialer: Option<Arc<DefaultPermissionPackagesProvider>>,
    pub sim_call_manager: Option<Arc<DefaultPermissionPackagesProvider>>,
    pub use_open_wifi: Option<Arc<DefaultPermissionPackagesProvider>>,
    pub sync_adapter: Option<Arc<DefaultPermissionSyncAdapterProvider>>,
}

impl NativeDefaultPermissionGrantPolicy {
    pub(in crate::native_permission_manager) fn set_packages_provider(&self, kind: DefaultPermissionPackagesProviderKind,
        provider: Option<Arc<DefaultPermissionPackagesProvider>>) -> Result<(), String> {
        let previous = {
            let mut state = self.state.lock()
                .map_err(|_| "Default permission policy lock poisoned".to_owned())?;
            use DefaultPermissionPackagesProviderKind::*;
            let slot = match kind {
                Location => &mut state.providers.location,
                LocationExtra => &mut state.providers.location_extra,
                VoiceInteraction => &mut state.providers.voice_interaction,
                Sms => &mut state.providers.sms,
                Dialer => &mut state.providers.dialer,
                SimCallManager => &mut state.providers.sim_call_manager,
                UseOpenWifi => &mut state.providers.use_open_wifi,
            };
            std::mem::replace(slot, provider)
        };
        // Dropping an old Native callback may release owner resources or re-enter a service.
        // Do not run that destruction under mLock or introduce a Handler hop for registration.
        drop(previous);
        Ok(())
    }

    pub(in crate::native_permission_manager) fn set_sync_adapter_packages_provider(&self,
        provider: Option<Arc<DefaultPermissionSyncAdapterProvider>>) -> Result<(), String> {
        let previous = {
            let mut state = self.state.lock()
                .map_err(|_| "Default permission policy lock poisoned".to_owned())?;
            std::mem::replace(&mut state.providers.sync_adapter, provider)
        };
        drop(previous);
        Ok(())
    }
}

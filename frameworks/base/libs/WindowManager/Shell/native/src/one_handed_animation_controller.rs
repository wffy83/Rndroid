// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original constructor: empty animator HashMap, actual surface helper and interpolator.
//! Animator production is not part of constructor/ShellInit and is not implemented here.
use crate::one_handed_surface_transaction_helper::OneHandedSurfaceTransactionHelper;
use native_context_sdk::Context;
use native_task_organizer_sdk::WindowContainerToken;
use native_handler_runtime::CallbackFailure;
use native_hash_map_sdk::ResidentHashMap;
use std::sync::Arc;

/// Original class's implicit empty constructor, not a Frame interpolator copy.
pub struct OneHandedInterpolator;
/// Same original constructor fields; empty state is not a successful animator fallback.
pub struct OneHandedAnimationController {
    _map: ResidentHashMap,
    _surface_helper: Arc<OneHandedSurfaceTransactionHelper>,
    _interpolator: Arc<OneHandedInterpolator>,
}
impl OneHandedAnimationController {
    /// Empty HashMap field initialization precedes the helper's actual resource reads.
    pub fn new(context: &Context) -> Result<Arc<Self>, CallbackFailure> {
        // The paired Core SDK constructs its original HashMap header; only
        // this SDK lease, not the shared algorithm, belongs to the APP image.
        let map = ResidentHashMap::new()?;
        let helper = OneHandedSurfaceTransactionHelper::new(context)?;
        let interpolator = Arc::new(OneHandedInterpolator);
        Ok(Arc::new(Self { _map: map, _surface_helper: helper, _interpolator: interpolator }))
    }
    /// Original reset's remove on this SAME animator map. Its key hash is the
    /// actual WindowContainerToken Binder hash, including when the table is
    /// empty. No animator has been produced by the constructor/startup path.
    pub fn remove_for_reset(&self, token: Option<&WindowContainerToken>)
        -> Result<(), CallbackFailure> {
        let animator = self._map.remove(token.map(WindowContainerToken::as_reference),
            || token.expect("nonnull key invokes hashCode").hash_code())?;
        if animator.is_some() {
            // A future real producer must pair the original isRunning/cancel
            // calls here. Do not treat a present animator as absent or consumed.
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "NativeDiagnostic: OneHanded produced Animator isRunning/cancel is not migrated")));
        }
        Ok(())
    }
}

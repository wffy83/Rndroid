// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original createWallpaperOpenRunner anonymous RemoteAnimationFactory. The
//! runner has a WeakReference to this SAME object; QTM owns its strong field.
use super::QuickstepTransitionManager;

use native_handler_runtime::CallbackFailure;
use std::sync::{Arc,Weak};
pub struct WallpaperFactory{
    pub(super) owner:Weak<QuickstepTransitionManager>,
    pub(super) from_unlock:bool,
    
}
impl WallpaperFactory{
    pub fn new(owner:&Arc<QuickstepTransitionManager>,from_unlock:bool)->Result<Arc<Self>,CallbackFailure>{
        Ok(Arc::new(Self{owner:Arc::downgrade(owner),from_unlock}))
    }
    /// Original interface default method, not a dropped Binder cancellation.
    pub fn on_animation_cancelled(&self)->Result<(),CallbackFailure>{Ok(())}
}

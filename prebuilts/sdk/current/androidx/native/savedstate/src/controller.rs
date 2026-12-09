// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use crate::{
    illegal_state, lock, owner::acquire, recreator::Recreator, SavedStateRegistry,
    SavedStateRegistryOwner,
};
use native_androidx_lifecycle_engine::{LifecycleEventObserver, State};
use native_bundle_object_client::Bundle;
use native_handler_runtime::CallbackFailure;
use std::{
    sync::{Arc, Mutex, Weak},
};

pub struct SavedStateRegistryController {
    owner: Weak<dyn SavedStateRegistryOwner>,
    registry: Arc<SavedStateRegistry>,
    attached: Mutex<bool>,
}
impl SavedStateRegistryController {
    /// Constructs the original registry before the controller is attached.
    pub fn create(owner:Weak<dyn SavedStateRegistryOwner>)->Arc<Self>{
        let registry=SavedStateRegistry::new();
        Arc::new(Self{owner,registry,attached:Mutex::new(false)})
    }
    pub fn saved_state_registry(&self) -> Arc<SavedStateRegistry> {
        self.registry.clone()
    }
    pub fn perform_attach(&self) -> Result<(), CallbackFailure> {
        let owner = acquire(&self.owner)?;
        self.attach_with_owner(&owner)
    }
    fn attach_with_owner(&self, owner: &Arc<dyn SavedStateRegistryOwner>) -> Result<(), CallbackFailure> {
        let lifecycle = owner.lifecycle();
        if lifecycle.current_state() != State::Initialized {
            return Err(illegal_state(
                "Restarter must be created only during owner's initialization stage",
            ));
        }
        // Preserve the two original independent registration operations. A
        // later failure does not remove an earlier Recreator or saving gate.
        let recreator: Arc<dyn LifecycleEventObserver> =
            Recreator::new(self.owner.clone());
        lifecycle.add_observer(recreator)?;
        self.registry.perform_attach(&lifecycle)?;
        *lock(&self.attached) = true;
        Ok(())
    }
    pub fn perform_restore(&self, saved_state: Option<&Bundle>) -> Result<(), CallbackFailure> {
        let owner = acquire(&self.owner)?;
        let attached = *lock(&self.attached);
        if !attached {
            self.attach_with_owner(&owner)?;
        }
        let lifecycle = owner.lifecycle();
        if (lifecycle.current_state() as u32) >= (State::Started as u32) {
            return Err(illegal_state(&format!(
                "performRestore cannot be called when owner is {}",
                state_name(lifecycle.current_state())
            )));
        }
        self.registry.perform_restore(saved_state)
    }
}
fn state_name(state: State) -> &'static str {
    match state {
        State::Destroyed => "DESTROYED",
        State::Initialized => "INITIALIZED",
        State::Created => "CREATED",
        State::Started => "STARTED",
        State::Resumed => "RESUMED",
    }
}

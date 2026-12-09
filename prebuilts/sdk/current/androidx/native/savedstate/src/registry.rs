// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use crate::{illegal_state, lock, unpaired};
use native_androidx_arch_core::SafeIterableMap;
use native_androidx_lifecycle_engine::{Event, LifecycleEventObserver, LifecycleOwner, Registry};
use native_bundle_object_client::Bundle;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

/// Original provider contract; this cold path registers no providers and does
/// not perform saving or recreate classes. No provider result is synthesized.
pub trait SavedStateProvider: Send + Sync {
    fn save_state(&self) -> Result<Bundle, CallbackFailure>;
}
struct State {
    // Same original arch-core constructor/owner as LifecycleRegistry. Only
    // new/field hold is selected here; this exposes no usize-key operation as
    // an implementation of the original future String-key provider operations.
    _components: SafeIterableMap<Arc<dyn SavedStateProvider>>,
    attached: bool,
    restored_state: Option<Bundle>,
    is_restored: bool,
    _recreator_provider: Option<Arc<dyn SavedStateProvider>>,
    is_allowing_saving_state: bool,
}
pub struct SavedStateRegistry {
    state: Mutex<State>,
}
impl SavedStateRegistry {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                _components: SafeIterableMap::new(),
                attached: false,
                restored_state: None,
                is_restored: false,
                _recreator_provider: None,
                is_allowing_saving_state: true,
            }),
        })
    }
    pub fn is_restored(&self) -> bool {
        lock(&self.state).is_restored
    }
    pub fn is_allowing_saving_state(&self) -> bool {
        lock(&self.state).is_allowing_saving_state
    }

    pub(crate) fn perform_attach(
        self: &Arc<Self>,
        lifecycle: &Arc<Registry>,
    ) -> Result<(), CallbackFailure> {
        if lock(&self.state).attached {
            return Err(illegal_state("SavedStateRegistry was already attached."));
        }
        // The original saving lambda directly owns this actual registry.
        let gate: Arc<dyn LifecycleEventObserver> = Arc::new(SavingGate {
            registry: self.clone(),
        });
        lifecycle.add_observer(gate)?;
        // Original store follows successful addObserver. Failure does not undo
        // any already registered observer or callback prefix in the engine.
        lock(&self.state).attached = true;
        Ok(())
    }
    pub(crate) fn perform_restore(
        &self,
        saved_state: Option<&Bundle>,
    ) -> Result<(), CallbackFailure> {
        if !lock(&self.state).attached {
            return Err(illegal_state(
                "You must call performAttach() before calling performRestore(Bundle).",
            ));
        }
        if lock(&self.state).is_restored {
            return Err(illegal_state("SavedStateRegistry was already restored."));
        }
        if saved_state.is_some() {
            return Err(unpaired(
                "nonnull SavedStateRegistry restoration is outside Compose first attach",
            ));
        }
        let previous = {
            let mut state = lock(&self.state);
            let previous = state.restored_state.take();
            state.is_restored = true;
            previous
        };
        drop(previous);
        Ok(())
    }
    /// Original consume precondition and genuine null-restored-state branch.
    /// Recreator calls this only AFTER removing itself from the source lifecycle.
    pub fn consume_restored_state_for_key(
        &self,
        _key: &str,
    ) -> Result<Option<Bundle>, CallbackFailure> {
        if !lock(&self.state).is_restored {
            return Err(illegal_state("You can consumeRestoredStateForKey only after super.onCreate of corresponding component"));
        }
        if lock(&self.state).restored_state.is_some() {
            return Err(unpaired(
                "nonnull saved Bundle consumption is outside Compose first attach",
            ));
        }
        Ok(None)
    }
}
struct SavingGate {
    registry: Arc<SavedStateRegistry>,
}
impl LifecycleEventObserver for SavingGate {
    fn original_reference(self: Arc<Self>) -> native_application_abi::SharedReference {
        native_androidx_lifecycle_engine::observer_reference(self)
    }
    fn on_state_changed(
        &self,
        _owner: &Arc<dyn LifecycleOwner>,
        event: Event,
    ) -> Result<(), CallbackFailure> {
        if event == Event::Start {
            lock(&self.registry.state).is_allowing_saving_state = true;
        } else if event == Event::Stop {
            lock(&self.registry.state).is_allowing_saving_state = false;
        }
        Ok(())
    }

}

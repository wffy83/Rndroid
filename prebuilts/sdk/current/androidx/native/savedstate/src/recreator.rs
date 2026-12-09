// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{owner::acquire, SavedStateRegistryOwner};
use native_androidx_lifecycle_engine::{Event, LifecycleEventObserver, LifecycleOwner};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Weak};

pub(crate) struct Recreator {
    owner: Weak<dyn SavedStateRegistryOwner>,
    same: Weak<Self>,
}
impl Recreator {
    pub(crate) fn new(owner: Weak<dyn SavedStateRegistryOwner>) -> Arc<Self> {
        Arc::new_cyclic(|same| Self { owner, same: same.clone() })
    }
}
impl LifecycleEventObserver for Recreator {
    fn original_reference(self: Arc<Self>) -> native_application_abi::SharedReference {
        native_androidx_lifecycle_engine::observer_reference(self)
    }
    fn on_state_changed(
        &self,
        source: &Arc<dyn LifecycleOwner>,
        event: Event,
    ) -> Result<(), CallbackFailure> {
        if event != Event::Create {
            return Err(native_throwable_sdk::assertion_error_message(
                &"Next event must be ON_CREATE"
                    .to_utf16_vec(),
            ));
        }
        // Original removeObserver(this) uses THIS allocation, never a new
        // observer with the same callback or the captured Owner's registry.
        let same: Arc<dyn LifecycleEventObserver> = self.same.upgrade().ok_or_else(|| {
            crate::unpaired("Recreator callback lost its current observer allocation")
        })?;
        source.lifecycle().remove_observer(&same)?;
        let owner = acquire(&self.owner)?;
        let registry = owner.saved_state_registry()?;
        let bundle =
            registry.consume_restored_state_for_key("androidx.savedstate.Restarter")?;
        if bundle.is_none() {
            return Ok(());
        }
        // null restore never selects reflection/class loader reconstruction.
        Err(crate::unpaired(
            "nonnull Recreator classes are outside Compose first attach",
        ))
    }

}

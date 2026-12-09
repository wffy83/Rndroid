// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LayerDrawable constructor's empty state and per-instance padding.
use super::*;
impl DrawableInstance {
    pub(crate) fn new_layer_without_resources(transition: bool) -> Result<Self, DrawableError> {
        let mut state = LayerState::new();
        state.transition = transition;
        let constant = Arc::new(super::super::super::inflate::simple_constant(
            DrawableKind::Layer(Arc::new(Mutex::new(state))),
            -1,
            -1,
        ));
        Self::construct_with_optional_authority(constant, None, 0, None)
    }
    pub(crate) fn layer_constructor_prepare_padding(
        &self,
        length: usize,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        let mut local = self.layer_local.lock().unwrap();
        if local.padding.len() < length {
            let additional = length - local.padding.len();
            local
                .padding
                .try_reserve_exact(additional)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            local.padding.resize(length, Insets::default());
        }
        Ok(())
    }
    pub(crate) fn layer_constructor_scratch(&self) -> Insets {
        self.layer_local.lock().unwrap().scratch
    }
    pub(crate) fn layer_constructor_store_padding(&self, index: usize, value: Insets) {
        let mut local = self.layer_local.lock().unwrap();
        local.scratch = value;
        local.padding[index] = value;
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LayerDrawable array constructor prefix and per-instance padding.
use super::*;
impl DrawableBorrow<'_> {
    pub(crate) fn construct_layers(
        &self,
        layers: Vec<Option<Arc<Mutex<DrawableInstance>>>>,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        let state = self.instance().lock().unwrap().layer_state();
        let density = state.lock().unwrap().density;
        let mut children = Vec::new();
        children
            .try_reserve_exact(layers.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for layer in layers {
            let mut child = super::super::model::layer::ChildDrawable::new(density);
            child.drawable = layer.clone();
            if let Some(layer) = layer {
                // setCallback itself only replaces the original weak callback.
                // Neither original parent nor native field locks span a child
                // getChangingConfigurations implementation.
                {
                    let parent = self.instance().lock().unwrap();
                    parent.layer_attach(&mut layer.lock().unwrap());
                }
                let changes = layer
                    .lock()
                    .unwrap()
                    .changing_configurations()
                    .map_err(property_failure)?;
                state.lock().unwrap().children_configurations |= changes;
            }
            children.push(child);
        }
        state.lock().unwrap().children = children;
        let children = state.lock().unwrap().children.clone();
        self.instance()
            .lock()
            .unwrap()
            .layer_constructor_prepare_padding(children.len())?;
        for (index, child) in children.iter().enumerate() {
            if let Some(child) = child.drawable.as_ref() {
                let mut padding = self.instance().lock().unwrap().layer_constructor_scratch();
                // Release every parent storage loan before an original child
                // operation. Child callbacks can reenter this same parent.
                unsafe {
                    borrow_instance(Arc::as_ptr(child).cast()).get_padding(&mut padding)?;
                }
                self.instance()
                    .lock()
                    .unwrap()
                    .layer_constructor_store_padding(index, padding);
            }
        }
        Ok(())
    }
}

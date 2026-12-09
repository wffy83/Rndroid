// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared DotRenderer instances indexed by the profile's dot size.
use crate::notification_dot::dot_renderer::DotRenderer;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct DotRendererCache {
    renderers: Arc<Mutex<Vec<(i32, Arc<DotRenderer>)>>>,
}

impl DotRendererCache {
    pub fn new() -> Self {
        Self { renderers: Arc::new(Mutex::new(Vec::new())) }
    }

    pub fn get(&self, size: i32) -> Option<Arc<DotRenderer>> {
        let values = self.renderers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        values.binary_search_by_key(&size, |entry| entry.0).ok()
            .map(|index| values[index].1.clone())
    }

    pub fn put(&self, size: i32, renderer: Arc<DotRenderer>) -> Result<(), CallbackFailure> {
        let previous = {
            let mut values = self.renderers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match values.binary_search_by_key(&size, |entry| entry.0) {
                Ok(index) => Some(std::mem::replace(&mut values[index].1, renderer)),
                Err(index) => {
                    values.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                    values.insert(index, (size, renderer));
                    None
                }
            }
        };
        drop(previous);
        Ok(())
    }
}

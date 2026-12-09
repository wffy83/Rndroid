// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Ordered, private Quickstep callbacks used during unlock and destruction.
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, MutexGuard};

type Result<T> = std::result::Result<T, CallbackFailure>;

pub struct Action(Box<dyn Fn() -> Result<()> + Send + Sync>);

impl Action {
    pub fn run(&self) -> Result<()> {
        (self.0)()
    }

    pub fn new(run: impl Fn() -> Result<()> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self(Box::new(run)))
    }
}

#[derive(Default)]
struct State {
    entries: Vec<Arc<Action>>,
    mod_count: u32,
}

#[derive(Default)]
pub struct Actions(Mutex<State>);

impl Actions {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn add(&self, action: &Arc<Action>) -> Result<()> {
        let mut state = self.lock();
        state.mod_count = state.mod_count.wrapping_add(1);
        if state.entries.try_reserve(1).is_err() {
            drop(state);
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        state.entries.push(action.clone());
        Ok(())
    }

    pub fn remove(&self, action: &Arc<Action>) {
        let mut state = self.lock();
        if let Some(index) = state.entries.iter().position(|entry| Arc::ptr_eq(entry, action)) {
            state.mod_count = state.mod_count.wrapping_add(1);
            let removed = state.entries.remove(index);
            drop(state);
            drop(removed);
        }
    }

    pub fn run_iterator(&self) -> Result<()> {
        let expected_mod_count = self.lock().mod_count;
        let mut index = 0;
        loop {
            let action = {
                let state = self.lock();
                // ArrayList.Itr.hasNext checks size before next checks modCount.
                if index == state.entries.len() {
                    return Ok(());
                }
                (state.mod_count == expected_mod_count).then(|| state.entries[index].clone())
            };
            let action = action.ok_or_else(native_throwable_sdk::concurrent_modification_failure)?;
            action.run()?;
            index += 1;
        }
    }

    pub fn clear(&self) {
        let mut state = self.lock();
        state.mod_count = state.mod_count.wrapping_add(1);
        let retired = std::mem::take(&mut state.entries);
        drop(state);
        drop(retired);
    }
}

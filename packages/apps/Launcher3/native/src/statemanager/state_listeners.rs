// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! StateManager’s original listeners and their owning captures.
use crate::launcher_state::LauncherState;
use native_activity_client::ActivitySource;
use native_handler_runtime::CallbackFailure;
use std::{cell::RefCell, rc::Rc};

/// Same APP's compiler-lowered anonymous StateListener fields and overrides.
/// There is one Rc allocation per actual original listener, not an API proxy
/// object. Its original captured prefs/controller live inside these fields.
pub(crate) trait StateListenerBody{
    fn start(&self,_same:&Rc<StateListener>,_state:LauncherState)->Result<(),CallbackFailure>{Ok(())}
    fn complete(&self,_same:&Rc<StateListener>,_state:LauncherState)->Result<(),CallbackFailure>{Ok(())}
}
pub(crate) struct StateListener{body:Box<dyn StateListenerBody>,source:ActivitySource}
impl StateListener{
    pub fn new(body:impl StateListenerBody+'static,source:ActivitySource)->Rc<Self>{
        Rc::new(Self{body:Box::new(body),source})
    }
}

pub(crate) struct StateListeners {
    list: RefCell<Vec<Rc<StateListener>>>,
}

impl StateListeners {
    pub fn new() -> Self { Self { list: RefCell::new(Vec::new()) } }

    pub fn add(&self, listener: &Rc<StateListener>) -> Result<(), CallbackFailure> {
        let mut entries = self.list.borrow_mut();
        entries.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        entries.push(listener.clone());
        Ok(())
    }

    pub fn remove(&self, listener: &Rc<StateListener>) -> Result<(), CallbackFailure> {
        let removed = {
            let mut entries = self.list.borrow_mut();
            entries.iter().position(|entry| Rc::ptr_eq(entry, listener))
                .map(|index| entries.remove(index))
        };
        drop(removed);
        Ok(())
    }

    /// Reads each current index after the preceding callback, in reverse order.
    pub fn dispatch(&self, state: LauncherState, complete: bool) -> Result<(), CallbackFailure> {
        let count = self.list.borrow().len();
        for index in (0..count).rev() {
            let (entry, size) = {
                let entries = self.list.borrow();
                (entries.get(index).cloned(), entries.len())
            };
            let same = entry.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(
                &format!("Index {index} out of bounds for length {size}")
                    .encode_utf16().collect::<Vec<_>>(),
            )))?;
            if complete {
                same.body.complete(&same, state)?;
            } else {
                same.body.start(&same, state)?;
            }
        }
        Ok(())
    }
}

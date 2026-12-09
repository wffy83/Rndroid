// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BaseActivity owns these registrations and dispatches the live list in reverse order.
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewMember, ViewResult};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use crate::statehandlers::depth_controller::DepthController;

pub(crate) trait MultiWindowListenerBody:Send+Sync{
    unsafe fn changed(&self,enabled:bool)->Result<(),CallbackFailure>;
}
pub(crate) struct MultiWindowListener{body:Box<dyn MultiWindowListenerBody>}
impl MultiWindowListener{
    pub fn new(body:impl MultiWindowListenerBody+'static)->Arc<Self>{Arc::new(Self{body:Box::new(body)})}
}
// The listener's own field remains a weak View backedge. Only the external
// registration owns its physical View, avoiding View -> listener -> View.
enum Registration{
    Anonymous{listener:Arc<MultiWindowListener>,_view:ViewMember},
    Depth(Rc<DepthController>),
}
impl Registration{
    unsafe fn invoke(&self,enabled:bool)->Result<(),CallbackFailure>{match self{
        Self::Anonymous{listener,..}=>unsafe { listener.body.changed(enabled) },
        Self::Depth(value)=>value.on_multi_window_mode_changed(enabled),
    }}
}
pub(crate) struct MultiWindowListeners {
    entries: RefCell<Vec<(u64, Rc<Registration>)>>,
}

impl MultiWindowListeners {
    pub fn new() -> Self {
        Self { entries: RefCell::new(Vec::new()) }
    }

    fn add_registration(&self, value: Registration, identity: u64) -> Result<(), CallbackFailure> {
        let entry = Rc::new(value);
        let mut entries = self.entries.borrow_mut();
        entries.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        entries.push((identity, entry));
        Ok(())
    }

    pub fn add(&self, listener: &Arc<MultiWindowListener>, view: &ViewResult) -> Result<(), CallbackFailure> {
        self.add_registration(
            Registration::Anonymous { listener: listener.clone(), _view: view.member().clone() },
            Arc::as_ptr(listener) as usize as u64,
        )
    }

    pub fn add_depth(&self, listener: &Rc<DepthController>) -> Result<(), CallbackFailure> {
        self.add_registration(Registration::Depth(listener.clone()), Rc::as_ptr(listener) as usize as u64)
    }

    pub fn remove(&self, listener: &Arc<MultiWindowListener>) {
        let identity = Arc::as_ptr(listener) as usize as u64;
        let removed = {
            let mut entries = self.entries.borrow_mut();
            entries.iter().position(|entry| entry.0 == identity).map(|index| entries.remove(index))
        };
        drop(removed);
    }

    pub fn dispatch(&self, enabled: bool) -> Result<(), CallbackFailure> {
        let count = self.entries.borrow().len();
        for index in (0..count).rev() {
            let callback = self.entries.borrow().get(index).map(|entry| entry.1.clone())
                .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index as i32))?;
            unsafe { callback.invoke(enabled) }?;
        }
        Ok(())
    }
}

impl super::Launcher {
    pub(crate) fn add_depth_multi_window_listener(&self, listener: &Rc<DepthController>) -> Result<(), CallbackFailure> {
        self.multi_window_listeners.add_depth(listener)
    }

    pub(crate) fn add_multi_window_mode_changed_listener(&self, listener: &Arc<MultiWindowListener>, view: &ViewResult)
        -> Result<(), CallbackFailure> {
        self.multi_window_listeners.add(listener, view)
    }

    pub(crate) fn remove_multi_window_mode_changed_listener(&self, listener: &Arc<MultiWindowListener>)
        -> Result<(), CallbackFailure> {
        self.multi_window_listeners.remove(listener);
        Ok(())
    }
}

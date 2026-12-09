// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RecyclerView.OnScrollListener and its MAIN-owned live list.
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16 as _;
use native_view_client::ViewResult;
use std::{cell::RefCell, rc::Rc};

pub trait OnScrollListener {
    fn on_scroll_state_changed(&self, _view: &ViewResult, _state: i32)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn on_scrolled(&self, _view: &ViewResult, _dx: i32, _dy: i32)
        -> Result<(), CallbackFailure> { Ok(()) }
}

pub struct Listener {
    implementation: Rc<dyn OnScrollListener>,
}

impl Listener {
    pub fn new(implementation: Rc<dyn OnScrollListener>) -> Rc<Self> {
        Rc::new(Self { implementation })
    }
}

pub(crate) struct ScrollListeners {
    values: RefCell<Vec<Rc<Listener>>>,
}

impl ScrollListeners {
    pub(crate) fn new() -> Self {
        Self { values: RefCell::new(Vec::new()) }
    }

    pub(crate) fn add(&self, value: &Rc<Listener>) -> Result<(), CallbackFailure> {
        let mut values = self.values.borrow_mut();
        if values.len() == i32::MAX as usize {
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        values.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.push(value.clone());
        Ok(())
    }

    pub(crate) fn remove(&self, value: &Rc<Listener>) {
        let retired = {
            let mut values = self.values.borrow_mut();
            let index = values.iter().position(|entry| Rc::ptr_eq(entry, value));
            index.map(|index| values.remove(index))
        };
        drop(retired);
    }

    fn dispatch(&self, mut call: impl FnMut(&dyn OnScrollListener) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        // RecyclerView captures the starting index once and reads the current
        // list at each index. Listener callbacks may change the list in place.
        let end = self.values.borrow().len();
        for index in (0..end).rev() {
            let (listener, size) = {
                let values = self.values.borrow();
                (values.get(index).cloned(), values.len())
            };
            let listener = listener.ok_or_else(|| {
                let message = format!("Index {index} out of bounds for length {size}");
                native_throwable_sdk::index_out_of_bounds_message(Some(&message.to_utf16_vec()))
            })?;
            call(listener.implementation.as_ref())?;
        }
        Ok(())
    }

    pub(crate) fn state_changed(&self, view: &ViewResult, state: i32) -> Result<(), CallbackFailure> {
        self.dispatch(|listener| listener.on_scroll_state_changed(view, state))
    }

    pub(crate) fn scrolled(&self, view: &ViewResult, dx: i32, dy: i32) -> Result<(), CallbackFailure> {
        self.dispatch(|listener| listener.on_scrolled(view, dx, dy))
    }
}

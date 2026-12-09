// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RecyclerView.ItemDecoration and its Looper-local collection.
#[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use crate::state::State;
use native_handler_runtime::CallbackFailure;
use native_view_client::{View, ViewResult};
use std::{cell::RefCell, rc::Rc};
pub trait ItemDecoration {
    fn on_draw(&self, _canvas: &native_canvas_sdk::Canvas, _parent: &ViewResult, _state: &State) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_draw_over(&self, _canvas: &native_canvas_sdk::Canvas, _parent: &ViewResult, _state: &State) -> Result<(), CallbackFailure> { Ok(()) }
    fn item_offsets(&self, output: &mut [i32; 4], _view: &View, _parent: &ViewResult, _state: &State) -> Result<(), CallbackFailure> {
        *output = [0; 4]; Ok(())
    }
}
pub struct EmptyItemDecoration;
impl ItemDecoration for EmptyItemDecoration {}

/// Same original decoration/subclass allocation, directly owning its data.
pub struct Decoration { implementation:Rc<dyn ItemDecoration> }
impl Decoration {
    /// UI backedges and actual invocation/escape ownership belong to the
    /// original implementation, not a separate field declaration protocol.
    pub fn new(implementation:Rc<dyn ItemDecoration>)->Rc<Self>{
        Rc::new(Self{implementation})
    }
    pub(super) fn on_draw(&self, canvas: &native_canvas_sdk::Canvas, parent: &ViewResult, state: &State)
        -> Result<(), CallbackFailure> {
        self.implementation.on_draw(canvas, parent, state)
    }

    pub(super) fn item_offsets(&self, output: &mut [i32; 4], view: &View, parent: &ViewResult, state: &State)
        -> Result<(), CallbackFailure> {
        self.implementation.item_offsets(output, view, parent, state)
    }
}

#[derive(Default)]
pub(super) struct DecorationList(RefCell<Vec<Rc<Decoration>>>);

impl DecorationList {
    pub(super) fn size(&self) -> i32 { self.0.borrow().len() as i32 }

    pub(super) fn get(&self, index: i32) -> Result<Rc<Decoration>, CallbackFailure> {
        let (selected, len) = {
            let values = self.0.borrow();
            (values.get(index as usize).cloned(), values.len())
        };
        selected.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(
            &format!("Index {index} out of bounds for length {len}").to_utf16_vec(),
        )))
    }

    pub(super) fn add(&self, value: &Rc<Decoration>) -> Result<(), CallbackFailure> {
        let mut values = self.0.borrow_mut();
        if values.try_reserve(1).is_err() {
            drop(values);
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        values.push(value.clone());
        Ok(())
    }

    pub(super) fn remove(&self, value: &Rc<Decoration>) {
        let removed = {
            let mut values = self.0.borrow_mut();
            values.iter().position(|stored| Rc::ptr_eq(stored, value)).map(|index| values.remove(index))
        };
        drop(removed);
    }
}

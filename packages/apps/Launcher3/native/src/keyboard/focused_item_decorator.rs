// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FocusedItemDecorator with its SAME SimpleFocusIndicatorHelper.
use super::view_group_focus_helper::SimpleFocusIndicatorHelper;
use native_androidx_recyclerview::{item_decoration::{Decoration,ItemDecoration},state::State};

use native_handler_runtime::CallbackFailure;
use native_view_client::{FocusListener,ViewResult};
use std::rc::Rc;
pub struct FocusedItemDecorator{helper:Rc<SimpleFocusIndicatorHelper>}
impl FocusedItemDecorator{
    pub fn new(container:&ViewResult,application:&native_application_client::InwardApplicationContext)->Result<Rc<Self>,CallbackFailure>{
        Ok(Rc::new(Self{helper:SimpleFocusIndicatorHelper::new(container,application)?}))
    }
    pub fn decoration(this:&Rc<Self>)->Rc<Decoration>{
        Decoration::new(this.clone())
    }
    pub fn focus_listener(&self) -> Rc<FocusListener> {
        Rc::new(FocusListener::new(self.helper.clone(), Some(self.helper.enclosing())))
    }
}
impl ItemDecoration for FocusedItemDecorator{
    fn on_draw(&self,canvas:&native_canvas_sdk::Canvas,_parent:&ViewResult,_state:&State)->Result<(),CallbackFailure>{self.helper.draw(canvas)}
}

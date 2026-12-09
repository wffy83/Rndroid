// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original default SearchAdapterProvider constructor/base defaults. No search
//! backend, synthetic result or highlighted-item launch is started by first bind.
use crate::launcher::Launcher;
use native_androidx_recyclerview::{item_decoration::{Decoration, EmptyItemDecoration}, view_holder::RootedHolder};
use native_view_client::ViewMember;
use std::{cell::RefCell, rc::{Rc, Weak}};
pub struct DefaultSearchAdapterProvider {
    activity: Weak<Launcher>, decoration: Rc<Decoration>, highlighted_view: RefCell<Option<ViewMember>>,
}
impl DefaultSearchAdapterProvider {
    pub fn new(activity: &Rc<Launcher>) -> Rc<Self> {
        Rc::new(Self { activity: Rc::downgrade(activity),
            decoration: Decoration::new(Rc::new(EmptyItemDecoration)),
            highlighted_view: RefCell::new(None) })
    }
    pub fn is_view_supported(&self, _kind: i32) -> bool { false }
    pub fn supported_items_per_row(&self) -> Vec<i32> { Vec::new() }
    pub fn items_per_row(&self, _kind: i32, apps_per_row: i32) -> i32 { apps_per_row }
    pub fn decorator(&self) -> Rc<Decoration> { self.decoration.clone() }
    pub fn on_bind_view(&self, holder: &RootedHolder, position: i32) {
        if position == 0 { self.set_highlighted_item(Some(holder.item_view().member().clone())); }
    }
    pub fn clear_highlighted_item(&self) { self.set_highlighted_item(None); }
    fn set_highlighted_item(&self, value: Option<ViewMember>) {
        // Own the actual itemView allocation. Retire the previous item outside
        // the RefCell borrow; a data alias does not imply a new Context root.
        let old = self.highlighted_view.replace(value);
        drop(old);
    }
}

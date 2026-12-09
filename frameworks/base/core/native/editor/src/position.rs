// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{boundary, Editor};
use native_handler_runtime::CallbackFailure;
use crate::native_view_tree_observer::OnPreDrawListener;
use std::sync::{Arc, Mutex, Weak};

trait PositionSubscriber: Send + Sync {
    fn identity(&self) -> usize;
    unsafe fn update_position(&self, x: i32, y: i32, changed: bool, scrolled: bool) -> Result<(), CallbackFailure>;
}
#[allow(dead_code)]
pub(super) struct CursorAnchorInfoNotifier {
    editor: Weak<Editor>,
    builder: Mutex<crate::native_cursor_anchor_info::Builder>,
    view_to_screen: Mutex<native_graphics_matrix_sdk::Matrix>,
}
impl CursorAnchorInfoNotifier {
    pub fn new(editor: &Arc<Editor>) -> Result<Arc<Self>, CallbackFailure> {
        let builder = crate::native_cursor_anchor_info::Builder::new();
        let view_to_screen = native_graphics_matrix_sdk::Matrix::new()?;
        Ok(Arc::new(Self { editor: Arc::downgrade(editor), builder: Mutex::new(builder),
            view_to_screen: Mutex::new(view_to_screen) }))
    }
}
impl PositionSubscriber for CursorAnchorInfoNotifier {
    fn identity(&self) -> usize { self as *const Self as usize }
    unsafe fn update_position(&self, _: i32, _: i32, _: bool, _: bool) -> Result<(), CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same cursor notifier Editor source required"))?;
        if !editor.cursor_anchor_monitoring() {
            return Ok(());
        }
        Err(boundary("positive CursorAnchorInfo notifier InputMethodState/IME request is unpaired"))
    }
}
struct Fields {
    listeners: [Option<Arc<dyn PositionSubscriber>>; 7], can_move: [bool; 7],
    changed: bool, x: i32, y: i32, screen_x: i32, screen_y: i32,
    count: i32, scrolled: bool, temporary: [i32; 2],
}
pub(super) struct PositionListener {
    same: Weak<Self>, editor: Weak<Editor>, fields: Mutex<Fields>, name: Vec<u16>,
}
impl PositionListener {
    pub fn new(editor: &Arc<Editor>) -> Arc<Self> {
        Arc::new_cyclic(|same| Self { same: same.clone(), editor: Arc::downgrade(editor),
            fields: Mutex::new(Fields { listeners: std::array::from_fn(|_| None), can_move: [false; 7],
                changed: true, x: 0, y: 0, screen_x: 0, screen_y: 0, count: 0,
                scrolled: false, temporary: [0; 2] }), name: "android.widget.Editor$PositionListener".to_utf16_vec() })
    }
    fn callback(&self) -> Arc<dyn OnPreDrawListener> { self.same.upgrade().expect("actual PositionListener member") }
    pub unsafe fn add_notifier(&self, listener: Arc<CursorAnchorInfoNotifier>, can_move: bool, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).count == 0 {
            self.update_position()?;
            let editor = self.editor.upgrade().ok_or_else(|| boundary("same PositionListener owner required"))?;
            editor.host()?.view().observer_in_read(read)?.add_on_pre_draw_listener(Some(self.callback()))?;
        }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut empty = None;
        for (index, old) in fields.listeners.iter().enumerate() {
            if old.as_ref().map_or(false, |old| old.identity() == listener.identity()) { return Ok(()); }
            if empty.is_none() && old.is_none() { empty = Some(index); }
        }
        let index = empty.ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(-1))?;
        fields.listeners[index] = Some(listener);
        fields.can_move[index] = can_move;
        fields.count = fields.count.wrapping_add(1);
        Ok(())
    }
    pub unsafe fn remove_notifier(&self, listener: &CursorAnchorInfoNotifier, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(index) = fields.listeners.iter().position(|old|
                old.as_ref().map_or(false, |old| old.identity() == listener.identity())) {
                fields.count = fields.count.wrapping_sub(1);
                fields.listeners[index].take()
            } else { None }
        };
        drop(retired);
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).count == 0 {
            let editor = self.editor.upgrade().ok_or_else(|| boundary("same PositionListener removal owner required"))?;
            editor.host()?.view().observer_in_read(read)?.remove_on_pre_draw_listener(Some(&self.callback()))?;
        }
        Ok(())
    }
    pub fn on_scroll_changed(&self) { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scrolled = true; }
    unsafe fn update_position(&self) -> Result<(), CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same PositionListener position owner required"))?;
        let view = editor.host()?.view();
        // A synchronous writable borrow of the private two-element array. Copy
        // partial writes back even on a thrown original location getter.
        let mut coords = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).temporary;
        let result = view.location_in_window(Some(&mut coords));
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).temporary = coords;
        result?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.changed = coords[0] != fields.x || coords[1] != fields.y;
            fields.x = coords[0]; fields.y = coords[1];
        }
        let result = view.location_on_screen(Some(&mut coords));
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).temporary = coords;
        result?;
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        fields.screen_x = coords[0]; fields.screen_y = coords[1];
        Ok(())
    }
}
impl OnPreDrawListener for PositionListener {
    fn class_name(&self) -> &[u16] { &self.name }
    fn capture_callback(&self)
        -> Result<Option<native_application_abi::fields::CallbackSource>, CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same registered Editor callback owner required"))?;
        let (_, source) = editor.independent_callback_source()?;
        Ok(Some(super::editor_callback_source(editor, source)))
    }

    unsafe fn on_pre_draw(&self) -> Result<bool, CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same PositionListener callback owner required"))?;
        let (_, source) = editor.independent_callback_source()?;
        let source = super::editor_callback_source(editor, source);
        let borrow = native_application_abi::fields::CallbackBorrow::from_source(self as *const Self as usize, &source);
        self.on_pre_draw_in_borrow(&borrow)
    }
    unsafe fn on_pre_draw_in_borrow(&self, borrow: &native_application_abi::fields::CallbackBorrow<'_>)
        -> Result<bool, CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same PositionListener callback owner required"))?;
        // Validate the actual receiver; the entry borrow already owns it.
        editor.callback_read(self as *const Self as usize, borrow)?;
        self.update_position()?;
        for index in 0..7 {
            let (invoke, listener, x, y, changed, scrolled) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.changed || fields.scrolled || fields.can_move[index], fields.listeners[index].clone(),
                    fields.x, fields.y, fields.changed, fields.scrolled)
            };
            if invoke { if let Some(listener) = listener { listener.update_position(x, y, changed, scrolled)?; } }
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scrolled = false;
        Ok(true)
    }
}

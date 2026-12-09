// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::{boundary, Editor};
use native_handler_runtime::{CallbackFailure, CallbackToken};
use crate::native_view::QueuedViewAction;
use crate::native_view_tree_observer::OnDrawListener;
use std::sync::{Arc, Weak};

#[derive(Clone, Copy)]
pub(super) enum RunnableKind { StopActionMode, UpdateMagnifier, ShowToolbar, Blink }
pub(super) struct EditorRunnable { editor: Weak<Editor>, token: CallbackToken, kind: RunnableKind }
impl EditorRunnable {
    pub fn new(editor: &Arc<Editor>, kind: RunnableKind) -> Arc<Self> {
        Arc::new(Self { editor: Arc::downgrade(editor), token: CallbackToken::new(), kind })
    }
}
impl QueuedViewAction for EditorRunnable {
    fn snapshot_root(&self)->Result<Option<crate::native_view::QueuedActionRoot>,CallbackFailure>{
        let editor=self.editor.upgrade().ok_or_else(||boundary("same queued Editor source required"))?;
        let (_,source)=editor.independent_callback_source()?;
        Ok(Some(crate::native_view::QueuedActionRoot::with_callback_source(editor,source)))
    }

    fn callback_token(&self) -> CallbackToken { self.token }

    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same queued Editor allocation required"))?;
        let (_, source) = editor.independent_callback_source()?;
        let source = super::editor_callback_source(editor, source);
        let borrow = native_application_abi::fields::CallbackBorrow::from_source(self as *const Self as usize, &source);
        self.run_in_borrow(&borrow)
    }
    unsafe fn run_in_borrow(&self, borrow: &native_application_abi::fields::CallbackBorrow<'_>)
        -> Result<(), CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same queued Editor allocation required"))?;
        // Validate the actual receiver; the entry borrow already owns it.
        let read = editor.callback_read(self as *const Self as usize, borrow)?;
        let result = match self.kind {
            RunnableKind::StopActionMode => editor.stop_text_action_mode(),
            RunnableKind::ShowToolbar => {
                if editor.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_action_mode.is_some() {
                    Err(boundary("same TextActionMode.hide(0) is unpaired"))
                } else { Ok(()) }
            }
            RunnableKind::UpdateMagnifier => Err(boundary("same nonnull MagnifierMotionAnimator.update is unpaired")),
            RunnableKind::Blink => editor.run_blink(&read.loan()),
        };
        result
    }
}
pub(super) struct MagnifierOnDraw { editor: Weak<Editor> }
impl MagnifierOnDraw { pub fn new(editor: &Arc<Editor>) -> Arc<Self> { Arc::new(Self { editor: Arc::downgrade(editor) }) } }
impl OnDrawListener for MagnifierOnDraw {
    fn capture_callback(&self)
        -> Result<Option<native_application_abi::fields::CallbackSource>, CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same registered Editor callback owner required"))?;
        let (_, source) = editor.independent_callback_source()?;
        Ok(Some(super::editor_callback_source(editor, source)))
    }

    unsafe fn on_draw(&self) -> Result<(), CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same magnifier OnDraw allocation required"))?;
        let (_, source) = editor.independent_callback_source()?;
        let source = super::editor_callback_source(editor, source);
        let borrow = native_application_abi::fields::CallbackBorrow::from_source(self as *const Self as usize, &source);
        self.on_draw_in_borrow(&borrow)
    }
    unsafe fn on_draw_in_borrow(&self, borrow: &native_application_abi::fields::CallbackBorrow<'_>)
        -> Result<(), CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same magnifier OnDraw allocation required"))?;
        let read = editor.callback_read(self as *const Self as usize, borrow)?;
        let result = if editor.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).magnifier_animator.is_some() {
            read.loan().post_queued_action(editor.update_magnifier.get().expect("original member initialized").clone(), 0)
                .map(|_| ())
        } else { Ok(()) };
        result
    }
}

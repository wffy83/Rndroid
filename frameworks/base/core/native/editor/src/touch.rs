// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Editor's touch prefix and TextView-facing state, on the original UI owner.
//! This value state never owns an event, View, controller or queued callback.
use super::{boundary, Editor};
use native_handler_runtime::CallbackFailure;
use crate::native_input_event::InputEvent;
use crate::native_motion_event::MotionEvent;
use native_application_abi::fields::CallbackSource;
use crate::native_view_tree_observer::OnTouchModeChangeListener;
use std::sync::{Arc, Mutex, Weak};

#[derive(Clone, Copy)]
pub(super) enum CursorKind { Insertion, Selection }

enum CursorGesture {
    Insertion,
    Selection { offsets: [i32; 2], stayed_in_tap_region: bool, waiting_for_drag: bool },
}

/// The lazily allocated controller at the same Editor member. Handle windows
/// are requested later, after ordinary touch tracking and focus changes.
pub(super) struct CursorController {
    editor: Weak<Editor>,
    gesture: Mutex<CursorGesture>,
}

impl CursorController {
    fn new(editor: &Arc<Editor>, kind: CursorKind) -> Arc<Self> {
        let gesture = match kind {
            CursorKind::Insertion => CursorGesture::Insertion,
            CursorKind::Selection => CursorGesture::Selection {
                offsets: [-1; 2], stayed_in_tap_region: false, waiting_for_drag: false,
            },
        };
        Arc::new(Self { editor: Arc::downgrade(editor), gesture: Mutex::new(gesture) })
    }

    pub(super) fn reset_touch_offsets(&self) {
        if let CursorGesture::Selection { offsets, .. } =
            &mut *self.gesture.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            *offsets = [-1; 2];
        }
    }

    pub(super) fn last_tap_offset(&self) -> i32 {
        match &*self.gesture.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
            CursorGesture::Selection { offsets, .. } => offsets[0],
            CursorGesture::Insertion => -1,
        }
    }

    unsafe fn track_selection_touch(&self, editor: &Editor, event: &MotionEvent,
        config: &crate::native_view_configuration::ViewConfiguration) -> Result<(), CallbackFailure> {
        match event.action_masked() {
            0 => {
                if editor.extracted_mode_will_start()? { return Ok(()); }
                let point = event.point(0)?;
                let offset = editor.host()?.touch_offset(point.x, point.y)?;
                let (multi_tap, on_handle) = {
                    let touch = editor.touch_state.get().expect("Editor touch state").lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    (touch.multi_tap_in_same_area(), touch.on_handle())
                };
                let mut gesture = self.gesture.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let CursorGesture::Selection { offsets, stayed_in_tap_region, waiting_for_drag } = &mut *gesture {
                    *offsets = [offset; 2];
                    if *stayed_in_tap_region && multi_tap && (on_handle || event.source() & 0x2002 == 0x2002) {
                        return Err(boundary("Editor word/paragraph drag selection"));
                    }
                    *stayed_in_tap_region = true;
                    *waiting_for_drag = true;
                }
            }
            2 => {
                let point = event.point(0)?;
                let touch = editor.touch_state.get().expect("Editor touch state").lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let [x, y] = touch.down_position();
                let inside = super::touch_state::EditorTouchState::distance_within(x, y,
                    point.x, point.y, config.scaled_double_tap_touch_slop());
                let moved = touch.moved_enough();
                drop(touch);
                let mut gesture = self.gesture.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if let CursorGesture::Selection { stayed_in_tap_region, waiting_for_drag, .. } = &mut *gesture {
                    *stayed_in_tap_region &= inside;
                    *waiting_for_drag &= !moved;
                }
                if event.source() & 0x2002 == 0x2002 {
                    return Err(boundary("Editor selection mouse drag accelerator"));
                }
            }
            5 | 6 => {
                return Err(boundary("Editor distinct multitouch selection offsets"));
            }
            _ => {}
        }
        Ok(())
    }

    // The handle views are created by the insertion/selection popup paths.
    // A controller which only tracks touches has no handle to be dragging.
    pub(super) fn start_handle_dragging(&self) -> bool { false }
}

impl OnTouchModeChangeListener for CursorController {
    fn capture_callback(&self) -> Result<Option<CallbackSource>, CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("Original cursor controller owner retired"))?;
        let (_, source) = editor.independent_callback_source()?;
        Ok(Some(super::editor_callback_source(editor, source)))
    }

    unsafe fn on_touch_mode_changed(&self, _in_touch_mode: bool) -> Result<(), CallbackFailure> {
        // In this path neither controller has an active handle to hide.
        Ok(())
    }
}

impl Editor {
    pub(super) fn existing_cursor_controller(&self, kind: CursorKind) -> Option<Arc<CursorController>> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match kind {
            CursorKind::Insertion => fields.insertion_controller.clone(),
            CursorKind::Selection => fields.selection_controller.clone(),
        }
    }

    pub(super) unsafe fn cursor_controller(&self, kind: CursorKind)
        -> Result<Option<Arc<CursorController>>, CallbackFailure> {
        let controller = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let enabled = match kind {
                CursorKind::Insertion => fields.insertion_controller_enabled,
                CursorKind::Selection => fields.selection_controller_enabled,
            };
            if !enabled { return Ok(None); }
            let slot = match kind {
                CursorKind::Insertion => &mut fields.insertion_controller,
                CursorKind::Selection => &mut fields.selection_controller,
            };
            if let Some(controller) = slot { return Ok(Some(controller.clone())); }
            let controller = CursorController::new(&self.same.upgrade().expect("live Editor"), kind);
            *slot = Some(controller.clone());
            controller
        };
        self.register_cursor_controller(&controller, true)?;
        Ok(Some(controller))
    }

    pub(super) unsafe fn register_cursor_controller(&self, controller: &Arc<CursorController>, add: bool)
        -> Result<(), CallbackFailure> {
        let view = self.host()?.view();
        let listener: Arc<dyn OnTouchModeChangeListener> = controller.clone();
        view.reference()?.with_read(|read| {
            let observer = view.observer_in_read(read)?;
            if add { observer.add_on_touch_mode_change_listener(Some(listener)) }
            else { observer.remove_on_touch_mode_change_listener(Some(&listener)) }
        })
    }

    pub(super) unsafe fn remove_cursor_controller(&self, kind: CursorKind) -> Result<(), CallbackFailure> {
        let Some(controller) = self.existing_cursor_controller(kind) else { return Ok(()); };
        self.register_cursor_controller(&controller, false)?;
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match kind {
            CursorKind::Insertion => fields.insertion_controller = None,
            CursorKind::Selection => fields.selection_controller = None,
        }
        Ok(())
    }

    /// Original touch-focus selection marker.
    pub fn did_touch_focus_select(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).touch_focus_selected
    }

    /// Original soft-input-on-focus policy of this Editor.
    pub fn show_soft_input_on_focus(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).show_soft_input_on_focus
    }

    /// Completes the caret placement of an ordinary touch on the actual Editable.
    /// # Safety
    /// Same original View/Editor and text source on the hierarchy owner.
    pub unsafe fn on_touch_up_event(&self, event: &MotionEvent) -> Result<(), CallbackFailure> {
        let point = event.point(0)?;
        let host = self.host()?;
        let offset = host.touch_offset(point.x, point.y)?;
        let preserve = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.select_all_on_focus && fields.touch_focus_selected
        };
        self.hide_cursor_and_span_controllers()?;
        self.stop_text_action_mode()?;
        let text = host.text()?;
        if !preserve && !text.text().is_empty()? {
            let buffer = text.text().spannable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            crate::native_spannable::selection::set_selection(buffer, offset)?;
            let (spell_checker, insertion) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.spell_checker.is_some(), fields.insertion_controller_enabled)
            };
            if spell_checker { return Err(boundary("Editor SpellChecker.onSelectionChanged")); }
            if insertion && !self.extracted_mode_will_start()? && event.source() & 0x1002 == 0x1002 {
                return Err(boundary("Editor insertion handle window on nonempty text touch"));
            }
        }
        Ok(())
    }
    fn should_filter_touch(&self, event: &MotionEvent) -> bool {
        if event.source() & 0x2002 != 0x2002 { return false; }
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_button_state;
        let changed = (old ^ event.button_state()) & 1 != 0;
        let action = event.action_masked();
        (matches!(action, 0 | 1) && !changed) || (action == 2 && event.button_state() & 1 == 0)
    }

    /// Original button filter, gesture state, controller dispatch, suggestion removal and DOWN reset.
    /// # Safety
    /// Same actual Editor/TextView/event on UI through callbacks, queue cancellation and RETURN.
    pub unsafe fn on_touch_event(&self, event: &MotionEvent) -> Result<(), CallbackFailure> {
        let filtered = self.should_filter_touch(event);
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_button_state = event.button_state();
        if filtered {
            if event.action_masked() == 1 {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).discard_next_action_up = true;
            }
            return Ok(());
        }
        let host = self.host()?;
        let view = host.view();
        let context = view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let config = crate::native_view_configuration::ViewConfiguration::get(context.as_ref(),
            &crate::native_view::ConstructorResources::framework().configuration)?;
        self.touch_state.get().expect("constructed Editor touch state").lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).update(event, &config)?;

        let action_mode = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_action_mode.is_some();
        if action_mode && matches!(event.action_masked(), 1 | 2 | 3) {
            return Err(boundary("Editor actual floating toolbar touch visibility is not connected"));
        }
        if self.cursor_controller(CursorKind::Insertion)?.is_some() && event.action_masked() == 2
            && event.source() & 0x2002 != 0x2002 && !event.is_stylus_pointer()? && host.layout_present()
            && view.is_focused() {
            let (anywhere, minimum_ratio) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.cursor_drag_anywhere, fields.cursor_drag_xy_ratio)
            };
            let touch = self.touch_state.get().expect("Editor touch state").lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if anywhere && touch.moved_enough() && (touch.drag_ratio() > minimum_ratio || touch.on_handle()) {
                return Err(boundary("Editor insertion cursor drag from text"));
            }
        }
        if let Some(selection) = self.cursor_controller(CursorKind::Selection)? {
            selection.track_selection_touch(self, event, &config)?;
        }

        let suggestion = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).suggestion_runnable.clone();
        if let Some(suggestion) = suggestion {
            view.reference()?.remove_queued_action(suggestion.as_ref())?;
            // Original null assignment is after removeCallbacks, including its failures/reentry.
            let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).suggestion_runnable.take();
            drop(old);
        }
        if event.action_masked() == 0 {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.touch_focus_selected = false;
            fields.ignore_action_up_event = false;
        }
        Ok(())
    }

    /// Original post-Editor insertion/selection-controller queries, before View.onTouchEvent.
    pub fn cursor_consumes_touch(&self) -> Result<bool, CallbackFailure> {
        Ok(false)
    }
    /// Original long-press discard flag; a successful false query changes nothing.
    pub fn discard_next_action_up(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).discard_next_action_up
    }
    /// Original clear precedes any pending insertion action mode, with no failure rollback.
    pub fn discard_action_up(&self) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).discard_next_action_up = false;
        let pending = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insertion_action_mode_start_pending;
        if pending { return Err(boundary("Editor pending startInsertionActionMode is not connected")); }
        Ok(())
    }
    /// Same original state used after the View superclass may have changed focus.
    pub fn ignore_action_up_event(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ignore_action_up_event
    }
}

impl Editor {
    /// TextView.cancelLongPress's post-super flag on this same current Editor.
    pub fn cancel_long_press(&self){self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ignore_action_up_event=true;}
}

impl Editor {
    /// Original TextView prefix/suffix flag, including the exception prefix left set.
    pub fn set_being_long_clicked(&self,value:bool){self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_being_long_clicked=value;}
    /// Original handled-super path has no selection/toolbar work. An unhandled long press
    /// must enter the real Editor insertion/selection owner; it is not a default false.
    pub fn perform_long_click_after_view(&self,handled:bool)->Result<bool,CallbackFailure>{
        if handled{return Ok(true);}
        Err(boundary("Editor unhandled long press requires its insertion/selection action-mode path"))
    }
    /// Original post-handled TextView suffix on the current Editor.
    pub fn discard_next_action_up_after_long_click(&self){self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).discard_next_action_up=true;}
}

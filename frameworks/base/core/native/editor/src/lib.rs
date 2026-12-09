// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Editor.java
// Copyright (C) 2012 The Android Open Source Project

//! Original android.widget.Editor's cold TextView member and lifecycle.
//! Text, Editable, spans, movement, IMM and configuration keep their original
//! owners. Input/selection controllers are created only by their actual paths.
#[cfg(native_framework_libcore)]
use crate::native_package_manager_reference;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_application_abi::{LocalFieldValue, SharedReference, SourceLease,
    fields::{CallbackSource, CallbackBorrow}};
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::{TextChange, TextLease};
use crate::native_view::View;
use std::sync::OnceLock;
use std::sync::{Arc, Mutex, Weak};
mod callbacks;
mod lifecycle;
mod position;
mod spans;
mod edit_operation;
mod extracted_text;
mod saved_state;
mod touch_state;
mod touch;
mod selection_action_mode_helper;
mod r { include!(concat!(env!("OUT_DIR"), "/editor_resource_ids.rs")); }
use callbacks::{EditorRunnable, MagnifierOnDraw, RunnableKind};
use position::{CursorAnchorInfoNotifier, PositionListener};
use spans::{SpanController, UndoInputFilter};

/// Typed access to the same original mTextView, not a new widget or a second
/// text field. The inward reverse edge is weak; every escaped span/VTO/queue
/// reference obtains the complete same View source through this interface.
pub trait EditorHost: Send + Sync {
    /// The same TextView's inherited View allocation. Escaping work separately
    /// owns its actual host/Context through source_root; mutable field reads
    /// keep their original operation-local selection separately.
    fn view(&self) -> Arc<View>;
    /// Retains the same complete TextView, Context, fields and code using the
    /// original ancestry path; source-admission failures keep their original lease.
    /// Independent same TextView source, without an invented empty legacy path.
    fn source_root(&self) -> Result<CallbackSource, CallbackFailure>;
    /// The same current text with its existing text/span sources and failures.
    fn text(&self) -> Result<TextLease, CallbackFailure>;
    /// Original TextView values accompanying the input method's text extract.
    fn hint(&self) -> Result<Option<TextLease>, CallbackFailure>;
    /// Original TextView single-line flag independent of EditorInfo's input-type bits.
    fn is_single_line(&self) -> bool;
    /// Reapplies this host's current filters at the original constructor point,
    /// preserving the caller's assignment order while mEditor still has its prior value.
    /// `read` is the same already accepted constructor/API TextView receiver.
    fn synchronize_filters(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure>;
    /// Whether the same TextView currently has its original Layout allocated.
    fn layout_present(&self) -> bool;
    /// Returns the layout's original caret offset under a touch coordinate.
    fn touch_offset(&self, x: f32, y: f32) -> Result<i32, CallbackFailure>;
    /// Delivers onTakeFocus to the same TextView's live movement method.
    fn movement_on_take_focus(&self, direction: i32) -> Result<(), CallbackFailure>;
    /// Relayouts and invalidates this same editable View at the end of an edit.
    fn update_after_edit(&self) -> Result<(), CallbackFailure>;
    /// Invalidates the region occupied by the same TextView's caret.
    /// The loan must refer to the original TextView on its hierarchy owner.
    unsafe fn invalidate_caret(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure>;
    /// Original same-host Editable, text-editor and enabled tests, with their failures.
    fn is_text_editable(&self) -> Result<bool, CallbackFailure>;
    /// Original same movement/text/selectability/enabled query on this TextView.
    fn text_can_be_selected(&self) -> Result<bool, CallbackFailure>;
    /// Original suggestions-enabled predicate from this same TextView/Editor state.
    fn suggestions_enabled(&self) -> Result<bool, CallbackFailure>;
    /// Original host extracted-mode query used by the selected Editor path.
    fn in_extracted_mode(&self) -> bool;
    /// Reads the same current TextPaint LocaleList through its allocating owner.
    fn text_locales(&self) -> Result<native_locale_list_client::LocaleList, CallbackFailure>;
    /// Reads the original nullable text locale from that same TextPaint locale list.
    fn text_locale(&self) -> Result<Option<native_locale_client::LocaleValue>, CallbackFailure>;
    /// Current original TextView highlight-color bits.
    fn highlight_color(&self) -> u32;
}



fn editor_callback_source(editor: Arc<Editor>, source: CallbackSource) -> CallbackSource {
    let (source, receivers) = source.into_parts();
    // SAFETY: the independently accepted same host source and actual captured
    // old Editor jointly cover this entry; no current host.editor lookup occurs.
    unsafe { CallbackSource::new(SourceLease::Rust(Arc::new((editor, source))), receivers) }
}

/// Original Editor.InputContentType held lazily by this same Editor. Nullable
/// fields retain their original owners and default state until real assignment.
#[derive(Default)]
pub struct InputContentType {
    /// Original IME option bits, initially EditorInfo.IME_NULL.
    pub ime_options: i32,
    /// Original nullable UTF-16 privateImeOptions string.
    pub private_ime_options: Option<Vec<u16>>,
    /// Original nullable action-label CharSequence stored as an inward TextRef.
    pub ime_action_label: Option<crate::native_spannable::TextRef>,
    /// Original application-supplied IME action identifier.
    pub ime_action_id: i32,
    /// Original nullable extras Bundle reference on this same content object.
    pub extras: Option<crate::native_bundle_object::BundleReference>,
    /// Original nullable listener, retaining its allocating callback/source contract.
    pub(crate) on_editor_action_listener: Option<crate::native_handler_runtime_owner::OwnerLocalValue<
        crate::native_text_view::listener_abi::EditorActionInput>>,
    /// Original ENTER-down flag used by the paired editor-action key handling.
    pub enter_down: bool,
    /// Original nullable IME hint-locale list on this same content object.
    pub ime_hint_locales: Option<native_locale_list_client::LocaleList>,
}

struct InputMethodState {
    cursor_anchor_mode: i32,
    cursor_anchor_filter: i32,
    batch_edit_nesting: i32,
    content_changed: bool,
    selection_mode_changed: bool,
    changed_start: i32,
    changed_end: i32,
    changed_delta: i32,
    extracted_text_request: Option<crate::native_editor_info::extracted_text::ExtractedTextRequest>,
}
impl Default for InputMethodState {
    fn default() -> Self {
        Self { cursor_anchor_mode: 0, cursor_anchor_filter: 0, batch_edit_nesting: 0,
            content_changed: false, selection_mode_changed: false,
            changed_start: -1, changed_end: -1, changed_delta: 0, extracted_text_request: None }
    }
}

#[allow(dead_code)]
struct Fields {
    input_type: i32,
    last_button_state: i32,
    discard_next_action_up: bool, ignore_action_up_event: bool, is_being_long_clicked: bool,
    insertion_action_mode_start_pending: bool,
    key_listener: Option<Arc<dyn crate::native_text_method::KeyListener>>,
    cursor_visible: bool, select_all_on_focus: bool, text_is_selectable: bool, show_soft_input_on_focus: bool,
    selection_moved: bool, frozen_with_focus: bool, touch_focus_selected: bool,
    created_with_selection: bool, pending_restart: bool, allow_undo: bool,
    input_content_type: Option<Arc<Mutex<InputContentType>>>,
    input_method_state: Option<InputMethodState>,
    insertion_controller_enabled: bool, selection_controller_enabled: bool,
    insertion_controller: Option<Arc<touch::CursorController>>,
    selection_controller: Option<Arc<touch::CursorController>>,
    text_action_mode: Option<LocalFieldValue>, restart_action_mode: bool, preserve_selection: bool,
    error: Option<crate::native_spannable::TextRef>, error_popup: Option<LocalFieldValue>, show_error_after_attach: bool,
    error_was_changed: bool,
    blink: Option<Arc<EditorRunnable>>, blink_cancelled: bool, show_cursor: u64,
    magnifier_animator: Option<LocalFieldValue>,
    spell_checker: Option<LocalFieldValue>, text_render_nodes: Option<LocalFieldValue>,
    suggestion_runnable: Option<Arc<EditorRunnable>>, insertion_action_mode: Option<Arc<EditorRunnable>>,
    back_callback_registered: bool,
    draw_cursor_on_magnifier: bool, in_batch_edit_controllers: bool,
    update_word_iterator_text: bool,
    insert_mode_controller: Option<LocalFieldValue>,
    haptic_text_handle_enabled: bool,
    cursor_drag_anywhere: bool, cursor_drag_xy_ratio: f32,
    insertion_handle_gestures: bool, new_magnifier_enabled: bool,
    line_slop_ratio: f32, use_new_context_menu: bool, line_change_slop_max: i32, line_change_slop_min: i32,
}
impl Fields {
    fn new() -> Self {
        Self { input_type: 0, last_button_state: 0, discard_next_action_up: false,
            ignore_action_up_event: false, is_being_long_clicked: false, insertion_action_mode_start_pending: false, key_listener: None, cursor_visible: true,
            select_all_on_focus: false, text_is_selectable: false, selection_moved: false,
            show_soft_input_on_focus: true,
            frozen_with_focus: false, touch_focus_selected: false, created_with_selection: false,
            pending_restart: false, allow_undo: true, input_content_type: None, input_method_state: None,
            insertion_controller_enabled: false, selection_controller_enabled: false,
            insertion_controller: None, selection_controller: None, text_action_mode: None,
            restart_action_mode: false, preserve_selection: false, error: None, error_popup: None,
            show_error_after_attach: false, error_was_changed: false, blink: None, blink_cancelled: false, show_cursor: 0,
            magnifier_animator: None, spell_checker: None, text_render_nodes: None,
            suggestion_runnable: None, insertion_action_mode: None, back_callback_registered: false,
            draw_cursor_on_magnifier: false, in_batch_edit_controllers: false, update_word_iterator_text: false,
            insert_mode_controller: None,
            haptic_text_handle_enabled: false, cursor_drag_anywhere: false, cursor_drag_xy_ratio: 0.0,
            insertion_handle_gestures: false, new_magnifier_enabled: false, line_slop_ratio: 0.0,
            use_new_context_menu: false, line_change_slop_max: 0, line_change_slop_min: 0 }
    }
}
#[allow(dead_code)]
struct ProcessTextIntentActionsHandler {
    accessibility_intents: crate::native_sparse_array::SparseArray<SharedReference>,
    accessibility_actions: crate::native_sparse_array::SparseArray<SharedReference>,
    supported_activities: Arc<native_core_oj::native_array_list::ArrayList>,
    context: Arc<dyn crate::native_view::ViewContext>,
    package_manager: native_package_manager_reference::PackageManagerReference,
    package_name: Vec<u16>,
}
impl ProcessTextIntentActionsHandler {
    fn new(host: &Arc<dyn EditorHost>) -> Result<Self, CallbackFailure> {
        let accessibility_intents = crate::native_sparse_array::SparseArray::new();
        let accessibility_actions = crate::native_sparse_array::SparseArray::new();
        let supported_activities = native_core_oj::native_array_list::ArrayList::new();
        let context = host.view().context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package_manager = context.package_manager()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package_name = context.package_name()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Self { accessibility_intents, accessibility_actions, supported_activities,
            context, package_manager, package_name })
    }
}
struct AccessibilitySmartActions { _actions: crate::native_sparse_array::SparseArray<SharedReference> }
struct SuggestionHelper {
    _comparator: Arc<SuggestionSpanComparator>,
    _span_lengths: native_hash_map_sdk::ResidentHashMap,
}
struct SuggestionSpanComparator;

/// The original TextView-owned Editor and its member/state allocations. Inward
/// self/host edges are weak; escaped spans, VTO callbacks and queued work acquire
/// the same complete TextView source through the existing host protocol.
pub struct Editor {
    same: Weak<Editor>,
    host: OnceLock<Weak<dyn EditorHost>>,
    default_receive_content: crate::native_text_view_receive_content::TextViewOnReceiveContentListener,
    undo_manager: Arc<crate::native_undo_manager::UndoManager>,
    undo_owner: Mutex<Option<Arc<crate::native_undo_manager::UndoOwner>>>,
    undo_filter: OnceLock<Arc<UndoInputFilter>>,
    metrics: OnceLock<crate::native_metrics_logger::MetricsLogger>,
    back_callback: OnceLock<Arc<EditorRunnable>>,
    update_magnifier: OnceLock<Arc<EditorRunnable>>,
    magnifier_draw: OnceLock<Arc<MagnifierOnDraw>>,
    touch_state: OnceLock<Mutex<touch_state::EditorTouchState>>,
    cursor_notifier: OnceLock<Arc<CursorAnchorInfoNotifier>>,
    show_toolbar: OnceLock<Arc<EditorRunnable>>,
    suggestion_helper: OnceLock<SuggestionHelper>,
    process_text: OnceLock<ProcessTextIntentActionsHandler>,
    smart_actions: OnceLock<AccessibilitySmartActions>,
    span_controller: Mutex<Option<Arc<SpanController>>>,
    position_listener: Mutex<Option<Arc<PositionListener>>>,
    selection_action_mode_helper: Mutex<Option<Arc<selection_action_mode_helper::SelectionActionModeHelper>>>,
    fields: Mutex<Fields>,
}
impl crate::native_undo_manager::UndoData for Editor {
    fn identity(&self) -> usize { self as *const Self as usize }
}
impl Editor {
    /// Original field-initializer order, followed by Editor(TextView)'s body.
    /// The caller retains the actual TextView while mEditor is not assigned.
    /// Construction uses that TextView's original permitted calling owner;
    /// partial failure keeps this same Editor and host through its lifetime guard.
    /// The supplied read borrows that actual host's accepted receiver throughout
    /// the constructor callbacks; it is not a fresh source factory.
    pub fn new(host: &Arc<dyn EditorHost>, read: &crate::native_view::ViewReadLoan<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let default_receive_content = crate::native_text_view_receive_content::TextViewOnReceiveContentListener::new();
        let undo_manager = crate::native_undo_manager::UndoManager::new()?;
        let this = Arc::new_cyclic(|same| Self { same: same.clone(), host: OnceLock::new(),
            default_receive_content, undo_manager, undo_owner: Mutex::new(None), undo_filter: OnceLock::new(),
            metrics: OnceLock::new(), back_callback: OnceLock::new(), update_magnifier: OnceLock::new(),
            magnifier_draw: OnceLock::new(), touch_state: OnceLock::new(), cursor_notifier: OnceLock::new(),
            show_toolbar: OnceLock::new(), suggestion_helper: OnceLock::new(), process_text: OnceLock::new(),
            smart_actions: OnceLock::new(), span_controller: Mutex::new(None), position_listener: Mutex::new(None),
            selection_action_mode_helper: Mutex::new(None),
            fields: Mutex::new(Fields::new()) });
        {
            let data: Arc<dyn crate::native_undo_manager::UndoData> = this.clone();
            let owner = this.undo_manager.get_owner(Some("Editor"), Some(&data))?;
            *this.undo_owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(owner);
            assert!(this.undo_filter.set(UndoInputFilter::new(&this)).is_ok());
            assert!(this.metrics.set(crate::native_metrics_logger::MetricsLogger::new()).is_ok());
            assert!(this.back_callback.set(EditorRunnable::new(&this, RunnableKind::StopActionMode)).is_ok());
            assert!(this.update_magnifier.set(EditorRunnable::new(&this, RunnableKind::UpdateMagnifier)).is_ok());
            assert!(this.magnifier_draw.set(MagnifierOnDraw::new(&this)).is_ok());
            assert!(this.touch_state.set(Mutex::new(touch_state::EditorTouchState::default())).is_ok());
            assert!(this.cursor_notifier.set(CursorAnchorInfoNotifier::new(&this)?).is_ok());
            assert!(this.show_toolbar.set(EditorRunnable::new(&this, RunnableKind::ShowToolbar)).is_ok());
            let comparator = Arc::new(SuggestionSpanComparator);
            let span_lengths = native_hash_map_sdk::ResidentHashMap::new()?;
            assert!(this.suggestion_helper.set(SuggestionHelper {
                _comparator: comparator, _span_lengths: span_lengths }).is_ok());
            // Constructor body starts here. setFilters runs while TextView's
            // mEditor still has its prior value, just as the original assignment.
            assert!(this.host.set(Arc::downgrade(host)).is_ok());
            host.synchronize_filters(read)?;
            assert!(this.process_text.set(ProcessTextIntentActionsHandler::new(host)?).is_ok());
            assert!(this.smart_actions.set(AccessibilitySmartActions {
                _actions: crate::native_sparse_array::SparseArray::new() }).is_ok());
            let context = host.view().context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            // SAFETY: Original Editor construction stays on the TextView's
            // calling owner, with this same host/Context/component image rooted
            // through the getter and any escaping constructor failure.
            let resources = unsafe { context.view_resources() }?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let enabled = resources.boolean(r::CONFIG_ENABLEHAPTICTEXTHANDLE)
                .map_err(|error| error.into_callback_failure())?;
            this.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).haptic_text_handle_enabled = enabled;
            use crate::native_activity_thread_package_manager::{get_int_core_setting as int, get_float_core_setting as float};
            let enabled = int("widget__enable_cursor_drag_from_anywhere", 1)? != 0;
            this.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cursor_drag_anywhere = enabled;
            let angle = int("widget__min_angle_from_vertical_to_start_cursor_drag", 45)?;
            let ratio = touch_state::EditorTouchState::xy_ratio(angle);
            this.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cursor_drag_xy_ratio = ratio;
            let enabled = int("widget__enable_insertion_handle_gestures", 0)? != 0;
            this.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insertion_handle_gestures = enabled;
            let enabled = int("widget__enable_new_magnifier", 0)? != 0;
            this.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).new_magnifier_enabled = enabled;
            let ratio = float("widget__line_slop_ratio", 0.5)?;
            this.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).line_slop_ratio = ratio;
            let enabled = int("text__enable_new_context_menu", 0)? != 0;
            this.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).use_new_context_menu = enabled;
            // The two original resource/metrics evaluations are independent.
            for (amount, maximum) in [(45.0f32, true), (8.0f32, false)] {
                let context = host.view().context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                // SAFETY: Each original metrics read runs on the same constructor
                // owner with its retained host/Context/image, outside field guards.
                let resources = unsafe { context.view_resources() }?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let density = resources.display_metrics()?.density();
                let value = (amount * density) as i32;
                let mut fields = this.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if maximum { fields.line_change_slop_max = value; } else { fields.line_change_slop_min = value; }
            }
        }
        Ok(this)
    }
    fn host(&self) -> Result<Arc<dyn EditorHost>, CallbackFailure> {
        self.host.get().and_then(Weak::upgrade).ok_or_else(|| boundary("same Editor TextView source is required"))
    }

    fn independent_callback_source(&self) -> Result<(Arc<dyn EditorHost>, CallbackSource), CallbackFailure> {
        let host = self.host()?;
        let source = host.source_root()?;
        Ok((host, source))
    }
    fn callback_read<'a>(&self, target: usize, borrow: &'a CallbackBorrow<'a>)
        -> Result<crate::native_view::ViewCallbackRead<'a>, CallbackFailure> {
        // SAFETY: private callback callers pass their same entry's target and
        // receipt on the original View owner. The borrow holds that entry and
        // its old selection through the returned read and any callback CF.
        unsafe { self.host()?.view().read_in_callback(target, borrow) }
    }
    fn with_callback_read<R>(self: &Arc<Self>, target: usize, borrow: &CallbackBorrow<'_>,
        body: impl FnOnce(&crate::native_view::ViewReadLoan<'_>) -> Result<R, CallbackFailure>)
        -> Result<R, CallbackFailure> {
        let read = self.callback_read(target, borrow)?;
        body(&read.loan())
    }

    /// Reads this Editor's original mInputType field.
    pub fn input_type(&self) -> i32 { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_type }
    /// Assigns the same original mAllowUndo policy flag.
    pub fn set_allow_undo(&self, value: bool) { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).allow_undo = value; }
    /// Whether this Editor currently retains its original text ActionMode.
    pub fn has_action_mode(&self) -> bool { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_action_mode.is_some() }
    /// Whether its original InputMethodState object has been allocated.
    pub fn has_input_method_state(&self) -> bool { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_method_state.is_some() }
    /// Original createInputMethodStateIfNeeded and the two per-connection cursor resets.
    pub fn prepare_input_connection(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = fields.input_method_state.get_or_insert_with(InputMethodState::default);
        state.cursor_anchor_mode = 0;
        state.cursor_anchor_filter = 0;
    }
    /// Original CursorAnchorInfo monitor bit. A new connection hasn't asked to monitor.
    fn cursor_anchor_monitoring(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_method_state.as_ref().is_some_and(|state| state.cursor_anchor_mode & 2 != 0)
    }
    /// Access to the original nullable InputContentType during EditorInfo population.
    pub fn input_content_type(&self) -> Option<Arc<Mutex<InputContentType>>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_content_type.clone()
    }

    /// Borrows the same current TextView buffer for its original EditableInputConnection.
    pub fn input_connection_text(&self) -> Result<TextLease, CallbackFailure> {
        self.host()?.text()
    }

    /// Original EditableInputConnection finishComposingText target on the live TextView buffer.
    pub fn finish_ime_composition(&self) -> Result<bool, CallbackFailure> {
        let host = self.host()?;
        let text = host.text()?;
        if let Some(editable) = text.text().editable() {
            self.begin_ime_batch()?;
            let removed = crate::native_input_method_manager::remove_composing_spans(editable.as_spannable());
            removed.and(self.end_ime_batch())?;
        }
        Ok(true)
    }

    /// EditableInputConnection's commit on this Editor's original TextView.
    pub fn commit_ime_text(&self, value: Option<&crate::native_spannable::TextRef>, cursor: i32)
        -> Result<bool, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).error_was_changed = false;
        let text = self.host()?.text()?;
        if let Some(editable) = text.text().editable() {
            self.begin_ime_batch()?;
            let committed = crate::native_input_method_manager::commit_editable(editable, value, cursor);
            committed.and(self.end_ime_batch())?;
        }
        self.hide_error_if_unchanged()?;
        Ok(true)
    }

    /// EditableInputConnection's surrounding deletion on the active TextView buffer.
    pub fn delete_ime_surrounding_text(&self, before: i32, after: i32, code_points: bool)
        -> Result<bool, CallbackFailure> {
        let text = self.host()?.text()?;
        let Some(editable) = text.text().editable() else { return Ok(false); };
        self.begin_ime_batch()?;
        let accepted = if code_points {
            crate::native_input_method_manager::delete_code_points_editable(editable, before, after)
        } else {
            crate::native_input_method_manager::delete_surrounding_editable(editable, before, after)
        };
        let ended = self.end_ime_batch();
        accepted.and_then(|accepted| ended.map(|()| accepted))
    }

    /// Original Editor.beginBatchEdit, reached from TextView's KeyListener dispatch.
    pub fn begin_batch_edit(&self) -> Result<(), CallbackFailure> { self.begin_ime_batch() }
    /// Original Editor.endBatchEdit.
    pub fn end_batch_edit(&self) -> Result<(), CallbackFailure> { self.end_ime_batch() }

    fn begin_ime_batch(&self) -> Result<(), CallbackFailure> {
        let full_update = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.in_batch_edit_controllers = true;
            let Some(state) = fields.input_method_state.as_mut() else { return Ok(()); };
            state.batch_edit_nesting = state.batch_edit_nesting.wrapping_add(1);
            if state.batch_edit_nesting != 1 { return Ok(()); }
            state.changed_delta = 0;
            state.changed_start = if state.content_changed { 0 } else { -1 };
            state.changed_end = -1;
            state.content_changed
        };
        if full_update {
            let length = self.host()?.text()?.text().len()?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .input_method_state.as_mut().expect("live input method state").changed_end = length;
        }
        self.undo_filter.get().expect("original UndoInputFilter").begin_batch_edit();
        Ok(())
    }

    /// Original InputMethodState nesting guard used by TextView.handleTextChanged.
    pub fn in_ime_batch(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_method_state.as_ref().is_some_and(|state| state.batch_edit_nesting != 0)
    }

    /// Accumulates the original edit range and delta before invoking listeners.
    pub fn note_text_changed(&self, change: TextChange) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(state) = fields.input_method_state.as_mut() {
            state.content_changed = true;
            let before_end = change.start.wrapping_add(change.before);
            if state.changed_start < 0 {
                state.changed_start = change.start;
                state.changed_end = before_end;
            } else {
                state.changed_start = state.changed_start.min(change.start);
                state.changed_end = state.changed_end.max(before_end.wrapping_sub(state.changed_delta));
            }
            state.changed_delta = state.changed_delta.wrapping_add(change.after.wrapping_sub(change.before));
        }
        fields.error_was_changed = false;
    }

    /// Marks a change to the original META_SELECTING span.
    pub fn note_selection_mode_changed(&self) {
        if let Some(state) = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_method_state.as_mut() {
            state.selection_mode_changed = true;
        }
    }

    fn end_ime_batch(&self) -> Result<(), CallbackFailure> {
        let complete = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.in_batch_edit_controllers = false;
            fields.input_method_state.as_mut().is_some_and(|state| {
                state.batch_edit_nesting = state.batch_edit_nesting.wrapping_sub(1);
                state.batch_edit_nesting == 0
            })
        };
        if complete { self.finish_ime_edit()?; }
        Ok(())
    }

    fn ensure_ime_batch_ended(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(state) = fields.input_method_state.as_mut() else { return Ok(()); };
            if state.batch_edit_nesting == 0 { return Ok(()); }
            state.batch_edit_nesting = 0;
        }
        self.finish_ime_edit()
    }

    fn finish_ime_edit(&self) -> Result<(), CallbackFailure> {
        self.undo_filter.get().expect("original UndoInputFilter").end_batch_edit();
        let changed = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_method_state.as_ref().is_some_and(|state| state.content_changed || state.selection_mode_changed);
        if changed {
            self.host()?.update_after_edit()?;
            self.report_extracted_text()?;
        }
        self.send_update_selection()
    }
    /// Original start-handle drag query.
    pub fn selection_start_dragged(&self) -> Result<bool, CallbackFailure> {
        Ok(self.existing_cursor_controller(touch::CursorKind::Selection)
            .is_some_and(|controller| controller.start_handle_dragging()))
    }
    /// Checks the original direct transformation path when no insert-mode controller
    /// exists; active unpaired insert-mode restoration remains an explicit failure.
    pub fn transformation_is_direct(&self) -> Result<bool, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert_mode_controller.is_some() {
            return Err(boundary("Editor actual InsertModeController transformation selection restore"));
        }
        Ok(true)
    }
    /// Original null-TextRenderNodes invalidation path; existing unpaired nodes
    /// retain their explicit failure instead of reporting successful invalidation.
    pub fn invalidate_text_display_list(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_render_nodes.is_some() {
            return Err(boundary("Editor existing RenderNode dirty flags"));
        }
        Ok(())
    }
    /// Original absent-controller/action-mode invalidation path. Any existing
    /// unpaired handle controller or action mode keeps its explicit failure.
    pub fn invalidate_handles_and_action_mode(&self) -> Result<(), CallbackFailure> {
        let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.text_action_mode.is_some() {
            return Err(boundary("Editor actual controller/action-mode invalidation"));
        }
        Ok(())
    }
    /// Retains the same nullable allocating KeyListener object from this Editor.
    pub fn key_listener(&self) -> Option<Arc<dyn crate::native_text_method::KeyListener>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).key_listener.clone()
    }
    /// Replaces the original nullable KeyListener field, retiring its old object
    /// after the field guard ends on the caller's original ownership path.
    pub fn set_key_listener(&self, value: Option<Arc<dyn crate::native_text_method::KeyListener>>) {
        let retired = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).key_listener, value);
        drop(retired);
    }
    /// Raw original inputType assignment with the same caller-supplied bits.
    pub fn set_raw_input_type(&self, value: i32) { self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_type = value; }
    /// Original text-class multiline-bit adjustment for setSingleLine, preserving
    /// all other input classes and flags.
    pub fn set_input_type_single_line(&self, single: bool) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.input_type & 0xf == 1 {
            if single { fields.input_type &= !0x20000; } else { fields.input_type |= 0x20000; }
        }
    }
    /// Original getImeOptions: IME_NULL when InputContentType is absent. Read
    /// the existing object outside the Editor field lock; never initialize it.
    pub fn ime_options(&self) -> i32 {
        let content = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_content_type.clone();
        content.as_ref().map_or(0, |content|
            content.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_options)
    }
    /// Lazily obtains this same original InputContentType allocation with its
    /// initial default/null state; subsequent callers retain that same object.
    pub fn content_type(&self) -> Arc<Mutex<InputContentType>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_content_type
            .get_or_insert_with(|| Arc::new(Mutex::new(InputContentType::default()))).clone()
    }
    /// Retains the original UndoInputFilter of this completed Editor initializer,
    /// including its existing actual Editor/TextView source protocol.
    pub fn undo_filter(&self) -> Arc<dyn crate::native_spannable::InputFilter> {
        self.undo_filter.get().expect("completed original Editor initializer").clone()
    }
    /// Forgets all undo entries, then redo entries, for the same original UndoOwner;
    /// an earlier failure preserves the original unexecuted suffix.
    pub fn forget_undo_redo(&self) -> Result<(), CallbackFailure> {
        let owners = [self.current_undo_owner()];
        self.undo_manager.forget_undos(&owners, -1)?;
        self.undo_manager.forget_redos(&owners, -1)?;
        Ok(())
    }
    /// Marks the original pending restart bit for the later same setText path.
    pub fn schedule_restart_input_for_set_text(&self) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_restart = true;
    }
    /// When pending, queries the same Context's nullable IMM and invalidates the
    /// same actual TextView; the pending bit clears only on the normal suffix.
    /// # Safety
    /// Run on this TextView's original permitted calling owner. Retain the complete
    /// TextView/Editor, Context/IMM and component/code sources through the virtual
    /// getters, invalidation, escaping CF and final foreign release RETURN.
    pub unsafe fn maybe_fire_scheduled_restart_input(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_restart {
            let host = self.host()?;
            let context = host.view().context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(imm) = context.input_method_manager()? {
                let imm = crate::native_input_method_manager::InputMethodManager::from_reference(&imm);
                let view = host.view().reference()?;
                imm.invalidate_input(Some(&view))?;
            }
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_restart = false;
        }
        Ok(())
    }
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}

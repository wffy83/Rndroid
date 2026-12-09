// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original selected SelectionActionModeHelper construction and no-selection
//! text-change path. No classifier/session/model request is run by this ctor.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{boundary, Editor, EditorHost};
use native_handler_runtime::{CallbackFailure, CallbackToken};
use crate::native_spannable::TextChange;
use std::sync::OnceLock;
use std::sync::{Arc, Mutex, Weak, atomic::{AtomicBool, Ordering}};

use native_core_oj::native_regex_sdk_owner::CompiledPattern;

static WHITESPACE: OnceLock<Result<Arc<CompiledPattern>, CallbackFailure>> = OnceLock::new();
#[allow(dead_code)]
struct ClassificationHelper {
    _context: Arc<dyn crate::native_view::ViewContext>,
    _classifier_supplier: Weak<dyn EditorHost>,
    _configuration: Arc<crate::native_view_configuration::ViewConfiguration>,
    text: Arc<Vec<u16>>, start: i32, end: i32,
    _locales: native_locale_list_client::LocaleList,
}
#[allow(dead_code)]
struct SelectionMetricsLogger { editable: bool, _tokens: Mutex<native_core_oj::native_break_iterator::BreakIterator> }
#[allow(dead_code)]
struct SelectionTracker {
    _host: Weak<dyn EditorHost>, _logger: SelectionMetricsLogger,
    original_start: i32, original_end: i32, start: i32, end: i32, allow_reset: bool,
    delayed_abandon: Arc<LogAbandonRunnable>,
}
/// Original SelectionTracker's inner Runnable. Its identity and pending field
/// belong to this one allocation; a queued instance independently roots the
/// actual Editor/TextView, using the existing View run queue protocol.
struct LogAbandonRunnable { editor: Weak<Editor>, token: CallbackToken, pending: AtomicBool }
impl LogAbandonRunnable {
    fn new(editor: &Arc<Editor>) -> Arc<Self> {
        Arc::new(Self { editor: Arc::downgrade(editor), token: CallbackToken::new(), pending: AtomicBool::new(false) })
    }
    #[allow(dead_code)]
    unsafe fn schedule(self: &Arc<Self>, delay: i32, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if self.pending.load(Ordering::Relaxed) {
            native_log_println::println(6, &"SelectionActionModeHelper".to_utf16_vec(),
                &"Force flushing abandon due to new scheduling request".to_utf16_vec());
            self.flush(read)?;
        }
        self.pending.store(true, Ordering::Relaxed);
        read.post_queued_action(self.clone(), i64::from(delay)).map(|_| ())
    }
    #[allow(dead_code)]
    unsafe fn flush(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same SelectionTracker Editor required"))?;
        read.remove_queued_action(self)?;
        self.run_in_read(editor, read)
    }
}
impl crate::native_view::QueuedViewAction for LogAbandonRunnable {
    fn callback_class_name(&self) -> Option<Vec<u16>> {
        Some("android.widget.SelectionActionModeHelper$SelectionTracker$LogAbandonRunnable".encode_utf16().collect())
    }
    fn snapshot_root(&self)->Result<Option<crate::native_view::QueuedActionRoot>,CallbackFailure>{
        let editor=self.editor.upgrade().ok_or_else(||boundary("same queued Editor source required"))?;
        let (_,source)=editor.independent_callback_source()?;
        Ok(Some(crate::native_view::QueuedActionRoot::with_callback_source(editor,source)))
    }

    fn callback_token(&self) -> CallbackToken { self.token }

    unsafe fn run(&self) -> Result<(), CallbackFailure> {
        if !self.pending.load(Ordering::Relaxed) { return Ok(()); }
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same SelectionTracker queued Editor required"))?;
        let (_, source) = editor.independent_callback_source()?;
        let source = super::editor_callback_source(editor, source);
        let borrow = native_application_abi::fields::CallbackBorrow::from_source(self as *const Self as usize, &source);
        self.run_in_borrow(&borrow)
    }
    unsafe fn run_in_borrow(&self, borrow: &native_application_abi::fields::CallbackBorrow<'_>)
        -> Result<(), CallbackFailure> {
        if !self.pending.load(Ordering::Relaxed) { return Ok(()); }
        let editor = self.editor.upgrade().ok_or_else(|| boundary("same SelectionTracker queued Editor required"))?;
        let read = editor.callback_read(self as *const Self as usize, borrow)?;
        self.run_in_read(editor, &read.loan())
    }
}
impl LogAbandonRunnable {
    unsafe fn run_in_read(&self, _editor: Arc<Editor>, _read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        if !self.pending.load(Ordering::Relaxed) { return Ok(()); }
        // The original pending prefix and metrics failure remain before reset.
        Err(boundary("SelectionTracker pending abandon original metrics/session"))
    }
}
#[allow(dead_code)]
struct SmartSelectSprite {
    _expand: Option<native_interpolator_client::Interpolator>, fill_color: u32,
    _invalidator: Weak<dyn EditorHost>,
}
#[allow(dead_code)]
pub(super) struct SelectionActionModeHelper {
    _editor: Weak<Editor>, _host: Weak<dyn EditorHost>, _helper: ClassificationHelper,
    tracker: Mutex<SelectionTracker>, _sprite: Option<SmartSelectSprite>,
}
impl SelectionActionModeHelper {
    pub unsafe fn new(editor: &Arc<Editor>) -> Result<Arc<Self>, CallbackFailure> {
        let host = editor.host()?;
        let context = host.view().context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let text = host.text()?;
        let locales = host.text_locales()?;
        // TextClassificationHelper.init gets the original String before its
        // 1>0 precondition; it does not demand that empty text has offset 1.
        let value = text.text().string_value()?;
        let configuration = crate::native_view_configuration::ViewConfiguration::get(context.as_ref(),
            &crate::native_view::ConstructorResources::framework().configuration)?;
        let helper = ClassificationHelper { _context: context.clone(), _classifier_supplier: Arc::downgrade(&host),
            _configuration: configuration, text: value, start: 0, end: 1, _locales: locales };
        let delayed_abandon = LogAbandonRunnable::new(editor);
        WHITESPACE.get_or_init(|| CompiledPattern::compile(Some(&"\\s+".to_utf16_vec()))
            .map_err(|(_, failure)| failure)).as_ref().map_err(Clone::clone)?;
        let editable = host.is_text_editable()?;
        let locale = host.text_locale()?;
        let tokens = native_core_oj::native_break_iterator::BreakIterator::word(locale.as_ref())?;
        let tracker = SelectionTracker { _host: Arc::downgrade(&host),
            _logger: SelectionMetricsLogger { editable, _tokens: Mutex::new(tokens) },
            original_start: 0, original_end: 0, start: 0, end: 0, allow_reset: false,
            delayed_abandon };
        let settings = context.text_classification_settings()?;
        let sprite = if settings.smart_selection_animation_enabled()? {
            let context = host.view().context().cloned().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let expand = crate::native_view::load_context_interpolator(context.as_ref(), super::r::FAST_OUT_SLOW_IN)?;
            let fill_color = host.highlight_color();
            Some(SmartSelectSprite { _expand: expand, fill_color, _invalidator: Arc::downgrade(&host) })
        } else { None };
        Ok(Arc::new(Self { _editor: Arc::downgrade(editor), _host: Arc::downgrade(&host),
            _helper: helper, tracker: Mutex::new(tracker), _sprite: sprite }))
    }
    fn on_text_changed(&self, start: i32, end: i32) -> Result<(), CallbackFailure> {
        let tracker = self.tracker.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (start, end) = if start < end { (start, end) } else { (end, start) };
        if tracker.start >= 0 && tracker.end >= 0 && tracker.start != tracker.end
            && start == tracker.start && end == tracker.end {
            return Err(boundary("SelectionTracker active selection overtype metrics/session"));
        }
        Ok(())
    }
}
impl Editor {
    /// Sends the original text-change sequence through the same lazy selection
    /// helper, spell-check spans and word-iterator/controller/action-mode suffix.
    /// A failure leaves the original completed prefix in place.
    /// # Safety
    /// Retain the complete same TextView/Editor and current text sources through
    /// host/Context callbacks, failure readout and foreign release RETURN. Follow
    /// the actual receiver's existing constructor/edit threading contract, with
    /// no field guard across callbacks; its inward weak host is no lifetime root.
    pub unsafe fn send_on_text_changed(&self, change: TextChange) -> Result<(), CallbackFailure> {
        let previous = self.selection_action_mode_helper.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let helper = match previous { Some(helper) => helper, None => {
            let helper = SelectionActionModeHelper::new(&self.same.upgrade().expect("original enclosing Editor"))?;
            let old = self.selection_action_mode_helper.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(helper.clone());
            drop(old); helper
        } };
        helper.on_text_changed(change.start, change.start.wrapping_add(change.before))?;
        self.update_spell_check_spans(change.start, change.start.wrapping_add(change.after), false)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).update_word_iterator_text = true;
        self.hide_cursor_and_span_controllers()?;
        if let Some(controller) = self.existing_cursor_controller(super::touch::CursorKind::Selection) {
            controller.reset_touch_offsets();
        }
        self.stop_text_action_mode()
    }
}

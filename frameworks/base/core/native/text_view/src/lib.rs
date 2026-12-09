// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/IconMenuItemView.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original TextView construction and text/style state on the same inherited
//! View, Paint, text and layout allocations. Unpaired positive editing/widget
//! branches remain explicit failures, not a plain-View or guessed-font substitute.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_application_abi::Reference;
use native_color_state_list_client::ColorStateList;
use native_handler_runtime::CallbackFailure;
use crate::native_spannable::TextChange;
use native_system_resources_client::{styleables as r, ThemedTypedArray, XmlResourceParser};
pub mod chronometer;
use native_typeface_client::Typeface;
use crate::native_view::{ConstructorResources, View, ViewContext, ViewObject};
use std::sync::{Arc, Mutex, Weak};

mod lifecycle;
mod saved_state;
pub use saved_state::create_saved_state_from_parcel;
mod marquee;
mod enabled;
mod measurement;
mod drawing;
mod pre_draw;
mod properties;
mod transformation;
mod filters;
mod hint_layout;
mod drawable_state;
mod fields;
mod editing;
mod input_connection;
mod change_watcher;
use crate::native_view::object_abi::View as ListenerView;
pub mod listener_abi;
mod watchers;
mod compound_drawables;
mod sdk;
pub mod text_string_abi;
mod key_dispatch;
mod touch;

// Original TextView's repeated empty String literal, not a String interner,
// editable buffer, source registry or per-call replacement text allocation.
static EMPTY_TEXT: Mutex<Option<crate::native_spannable::TextRef>> = Mutex::new(None);
fn empty_text() -> crate::native_spannable::TextRef {
    EMPTY_TEXT.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_or_insert_with(|| crate::native_spannable::PlainText::from_owned(Vec::new())).clone()
}

#[allow(dead_code)]
struct Fields {
    text: crate::native_spannable::TextRef,
    transformed: Option<crate::native_spannable::TextRef>,
    transformation: Option<crate::native_text_method::Transformation>,
    filters: filters::FilterArray,
    spannable_factory: Option<Arc<dyn crate::native_spannable::SpannableFactoryObject>>,
    allow_transformation_length_change: bool,
    text_set_from_xml: bool,
    text_id: i32,
    hint_id: i32,
    hint: Option<crate::native_spannable::TextRef>,
    hint_layout: Option<Arc<dyn crate::native_text_layout::Layout>>,
    saved_hint_layout: Option<Arc<crate::native_text_layout::BoringLayout>>,
    hint_boring: Option<Arc<Mutex<crate::native_text_layout::Metrics>>>,
    text_paint: Option<Arc<Mutex<crate::native_text_paint::TextPaint>>>,
    highlight_paint: Option<Arc<Mutex<crate::native_graphics_paint::Paint>>>,
    original_typeface: Option<Typeface>,
    font_weight_adjustment: i32,
    text_color: Option<ColorStateList>,
    hint_color: Option<ColorStateList>,
    link_color: Option<ColorStateList>,
    current_text_color: u32,
    current_hint_color: u32,
    highlight_color: u32,
    search_color: u32,
    focused_search_color: u32,
    text_size_unit: i32,
    break_strategy: i32,
    hyphenation_frequency: i32,
    justification_mode: i32,
    line_break_style: i32,
    line_break_word_style: i32,
    user_line_break_word_style: bool,
    use_internationalized_input: bool,
    use_fallback_line_spacing: i32,
    use_text_padding_for_translation: bool,
    spacing_add: f32,
    spacing_multiplier: f32,
    user_text_scale_x: bool,
    locales_changed: bool,
    cursor_drawable: i32,
    loaded_cursor_drawable: Option<crate::native_view::DrawableReference>,
    select_handles: [i32; 3],
    suggestion_resources: [i32; 3],
    last_layout_direction: i32,
    layout: Option<Arc<dyn crate::native_text_layout::Layout>>,
    saved_layout: Option<Arc<crate::native_text_layout::BoringLayout>>,
    boring: Option<Arc<Mutex<crate::native_text_layout::Metrics>>>,
    text_direction: Option<crate::native_text_layout::TextDirection>,
    gravity: i32,
    horizontally_scrolling: bool,
    maximum: i32,
    max_mode: i32,
    minimum: i32,
    min_mode: i32,
    old_maximum: i32,
    old_max_mode: i32,
    max_width: i32,
    max_width_mode: i32,
    min_width: i32,
    min_width_mode: i32,
    include_pad: bool,
    desired_height_at_measure: i32,
    highlight_path_bogus: bool,
    highlight_path: Option<Arc<Mutex<crate::native_graphics_path::Path>>>,
    highlight_paths_bogus: bool,
    highlights: Option<Arc<drawing::TextHighlights>>,
    movement: Option<Arc<dyn crate::native_text_method::MovementMethod>>,
    prevent_default_movement: bool,
    last_input_source: i32, prime_pointer_id: i32, prime_pointer_from_handle: bool,
    shadow_radius: f32,
    shadow_dx: f32,
    shadow_dy: f32,
    hide_hint: bool,
    single_line: bool,
    single_line_length_filter:Option<Arc<dyn crate::native_spannable::InputFilter>>,
    freezes_text: bool,
    marquee_repeat_limit: i32,
    auto_size_type: i32,
    needs_auto_size_text: bool,
    line_height_complex_dimension: u32,
    links_clickable: bool,
    auto_link_mask: i32,
    editor: Option<Arc<crate::native_editor::Editor>>,
    editable_factory: Option<Arc<dyn crate::native_editable::EditableFactoryObject>>,
    buffer_type: i32,
    listener_changed: bool,
    compound_drawables: Option<Arc<Mutex<compound_drawables::Drawables>>>,
    pre_draw_registered: bool,
    pre_draw_listener_detached: bool,
    ellipsize: Option<i32>,
    marquee_fade_mode: marquee::FadeMode,
    marquee: Option<Arc<marquee::Marquee>>,
    saved_marquee_mode_layout: Option<Arc<dyn crate::native_text_layout::Layout>>,
    scroller: Option<native_application_abi::LocalFieldValue>,
    shadow_color: u32,
    restart_marquee: bool,
    defer_scroll: i32,
}

impl Fields {
    fn new() -> Self {
        Self { text: empty_text(), transformed: None,
            transformation: None, filters: filters::no_filters(),
            spannable_factory: Some(crate::native_spannable::SpannableFactory::get_instance()),
            allow_transformation_length_change: false, text_set_from_xml: false,
            text_id: 0, hint_id: 0, hint: None, hint_layout: None, saved_hint_layout: None,
            hint_boring: None, text_paint: None, highlight_paint: None,
            original_typeface: None, font_weight_adjustment: 0,
            text_color: None, hint_color: None, link_color: None, current_text_color: 0,
            current_hint_color: 0, highlight_color: 0x6633_b5e5, search_color: 0,
            focused_search_color: 0, text_size_unit: -1, break_strategy: 0,
            hyphenation_frequency: 0, justification_mode: 0, line_break_style: 0,
            line_break_word_style: 0, user_line_break_word_style: false,
            use_internationalized_input: false, use_fallback_line_spacing: 0,
            use_text_padding_for_translation: false, spacing_add: 0.0,
            spacing_multiplier: 1.0, user_text_scale_x: false, locales_changed: false, cursor_drawable: 0,
            loaded_cursor_drawable: None,
            select_handles: [0; 3], suggestion_resources: [0; 3],
            last_layout_direction: -1, layout: None, saved_layout: None, boring: None,
            text_direction: None, gravity: 0x0080_0033, horizontally_scrolling: false,
            maximum: i32::MAX, max_mode: 1, minimum: 0, min_mode: 1,
            old_maximum: i32::MAX, old_max_mode: 1, max_width: i32::MAX,
            max_width_mode: 2, min_width: 0, min_width_mode: 2, include_pad: true,
            desired_height_at_measure: -1, highlight_path_bogus: true, highlight_path: None,
            highlight_paths_bogus: true, hide_hint: false,
            highlights: None, movement: None, prevent_default_movement: false,
            last_input_source: 0x1002, prime_pointer_id: -1, prime_pointer_from_handle: false,
            shadow_radius: 0.0, shadow_dx: 0.0, shadow_dy: 0.0,
            single_line: false, single_line_length_filter:None, freezes_text: false, marquee_repeat_limit: 3,
            auto_size_type: 0, needs_auto_size_text: false,
            line_height_complex_dimension: 0, links_clickable: true, auto_link_mask: 0,
            editor: None, editable_factory: Some(crate::native_editable::EditableFactory::get_instance()),
            buffer_type: 0, listener_changed: false, compound_drawables: None, pre_draw_registered: false,
            pre_draw_listener_detached: false, ellipsize: None, scroller: None, shadow_color: 0,
            marquee_fade_mode: marquee::FadeMode::Normal, marquee: None, saved_marquee_mode_layout: None,
            restart_marquee: false, defer_scroll: -1 }
    }
}

/// Same concrete TextView, retaining one inherited View and its real TextPaint.
pub struct TextView {
    view: Arc<View>,
    _source: crate::native_view::InwardViewSource,
    fields: Mutex<Fields>,
    self_reference: Weak<Self>,
    pre_draw_listener: Mutex<Option<Arc<dyn crate::native_view_tree_observer::OnPreDrawListener>>>,
    parent_methods: Arc<dyn TextViewParentMethods>,
    change_watcher: Mutex<Option<Arc<change_watcher::ChangeWatcher>>>,
    listeners: Mutex<Option<Arc<watchers::ListenerList>>>,
}

/// The original protected TextView methods overridden by its actual Framework
/// subclass. EditText's field payload and policy are issued by that owner;
/// this parent never infers editing from a requested XML class name.
pub trait TextViewParentMethods: Send + Sync {
    /// The concrete IconMenuItemView payload on this TextView.
    #[allow(private_interfaces, reason = "IconMenuItemView stays in Framework")]
    fn icon_menu_item(&self) -> Option<&crate::native_menu::icon_item::IconMenuItemView> { None }
    /// Original native subclass's onTextChanged after inherited notification.
    fn on_text_changed(&self, _owner: &TextView) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original Checkable/CompoundButton ancestor of this allocation.
    fn compound_button(&self) -> Option<&crate::native_button::compound_button::CompoundButtonState> { None }
    /// Original CheckedTextView child fields on this same TextView.
    fn checked_text_view(&self) -> Option<&crate::native_button::checked_text_view::CheckedTextView> { None }
    /// RadioButton's toggle can only check the receiver.
    fn is_radio_button(&self) -> bool { false }
    /// Subclass work after the actual CompoundButton.setChecked returns.
    /// # Safety
    /// Same complete View and its original owner through the callback.
    unsafe fn compound_checked_changed(&self, _owner: &TextView) -> Result<(), CallbackFailure> { Ok(()) }
    /// # Safety
    /// Same TextView and original resource owner through the synchronous read.
    unsafe fn compound_state_description(&self, owner: &TextView, checked: bool)
        -> Result<crate::native_spannable::TextLease, CallbackFailure> {
        use crate::native_button::compound_button::{checked_description_resource, state_description_string};
        state_description_string(owner, checked_description_resource(checked))
    }
    /// Actual Framework subclass onMeasure; ordinary TextView/Button/EditText
    /// retain the original TextView body on this SAME allocation.
    /// # Safety
    /// Same actual UI receiver, Context/text/layout/source through RETURN.
    unsafe fn measure_text_view(&self, owner: &TextView, spec: [i32; 2], read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        owner.measure_text_super(spec[0], spec[1], read)
    }
    /// Additional compound padding contributed by a Framework TextView subclass (e.g. Switch).
    fn extra_compound_padding(&self, _owner: &TextView) -> Result<[i32; 4], CallbackFailure> {
        Ok([0; 4])
    }
    /// Actual Framework subclass onLayout; ordinary TextView retains layout_text_super.
    /// # Safety
    /// Same actual UI receiver, Context/text/layout/source through RETURN.
    unsafe fn layout_text_view(&self, owner: &TextView, _changed: bool, _bounds: [i32; 4], read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        owner.layout_text_super_public(read)
    }
    /// Actual Framework subclass onDraw; ordinary TextView retains on_draw_super.
    /// # Safety
    /// Same actual UI receiver, Canvas and layout/source through RETURN.
    unsafe fn draw_text_view(&self, owner: &TextView, canvas: &crate::native_view::DrawingCanvas<'_>, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        owner.on_draw_super(canvas, read)
    }
    /// Actual Framework subclass onCreateDrawableState (e.g. CompoundButton state_checked).
    fn create_drawable_state(&self, owner: &TextView, extra_space: i32) -> Result<Option<crate::native_view::DrawableState>, CallbackFailure> {
        owner.create_drawable_state_super(extra_space)
    }
    /// Actual Framework subclass drawableStateChanged.
    /// # Safety
    /// Same UI receiver and drawables through RETURN.
    unsafe fn drawable_state_changed(&self, owner: &TextView, source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        owner.drawable_state_changed_super(source)
    }
    /// Actual Framework subclass jumpDrawablesToCurrentState.
    /// # Safety
    /// Same UI receiver and drawables through RETURN.
    unsafe fn jump_drawables_to_current_state(&self, owner: &TextView, source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        owner.jump_drawables_to_current_state_super(source)
    }
    /// Actual Framework subclass verifyDrawable.
    /// # Safety
    /// Same UI receiver and borrowed drawable handle through RETURN.
    unsafe fn verify_drawable(&self, owner: &TextView, who: *const std::ffi::c_void) -> Result<bool, CallbackFailure> {
        owner.verify_compound_drawable_super(who)
    }
    /// Actual Framework subclass performClick (e.g. CompoundButton.toggle before super).
    /// # Safety
    /// Same UI receiver and listeners through RETURN.
    unsafe fn perform_click(&self, owner: &TextView) -> Result<bool, CallbackFailure> {
        owner.perform_click_super()
    }

    /// Actual native declaration of this protected-method payload.
    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        Ok(crate::native_view::declaration_name!("android.widget.TextView"))
    }
    fn accessibility_class_name(&self) -> &'static [u16] {
        crate::native_view::declaration_name!("android.widget.TextView")
    }
    /// Original getDefaultEditable value, read before the constructor's editable attributes.
    fn default_editable(&self) -> bool { false }
    /// Original getDefaultMovementMethod result stored during TextView construction.
    fn default_movement(&self) -> Option<Arc<dyn crate::native_text_method::MovementMethod>> { None }
    /// Whether this subclass's setText always selects BufferType.EDITABLE.
    fn force_editable_buffer(&self) -> bool { false }
    /// Whether this payload belongs to the original EditText ancestry.
    fn is_edit_text(&self) -> bool { false }
    /// Original supportsAutoSizeText policy of this Framework subclass.
    fn supports_auto_size(&self) -> bool { true }
    /// Whether this subclass's getFreezesText always returns true.
    fn always_freezes_text(&self) -> bool { false }
    /// Constructor-issued actual Button ancestry on this SAME TextView.
    fn is_button(&self)->bool{false}
}
struct TextViewMethods;
impl TextViewParentMethods for TextViewMethods {}

static TEXT_VIEW_METHODS: std::sync::LazyLock<Arc<TextViewMethods>> =
    std::sync::LazyLock::new(|| Arc::new(TextViewMethods));

impl TextView {
    fn text_for_accessibility(&self) -> Result<Option<crate::native_spannable::TextRef>, CallbackFailure> {
        let (text, displayed, hint) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.text.clone(), fields.transformed.clone(), fields.hint.clone())
        };
        if text.text().len()? == 0 { return Ok(hint); }
        let Some(mut text) = displayed else { return Ok(None); };
        if text.text().len()? > 100_000 {
            let mut end = 100_000;
            if (0xd800..=0xdbff).contains(&text.text().char_at(end - 1)?)
                && (0xdc00..=0xdfff).contains(&text.text().char_at(end)?)
            {
                end -= 1;
            }
            text = text.text().sub_sequence(crate::native_spannable::TextRange { start: 0, end })?.resident();
        }
        Ok(Some(text))
    }
}

#[allow(private_interfaces, reason = "Accessibility events stay in Framework")]
impl ViewObject for TextView {
    unsafe fn initialize_accessibility_node(
        &self, node: &mut crate::native_accessibility_node_info::AccessibilityNode,
    ) -> Result<(), CallbackFailure> {
        use crate::{native_accessibility_node_info::AccessibilityNode, native_spannable::selection};
        unsafe { self.view.initialize_accessibility_node_super(self, node)?; }
        let (text, hint) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.text.clone(), fields.hint.clone())
        };
        node.set_property(AccessibilityNode::PASSWORD, self.has_password_transformation_method());
        node.set_property(1 << 20, text.text().len()? == 0 && hint.is_some());
        node.hint = hint;
        node.text = self.text_for_accessibility()?;
        if text.text().len()? > 0 {
            node.selection = [selection::get_selection_start(Some(text.text()))?,
                selection::get_selection_end(Some(text.text()))?];
            node.movement_granularities = 1 | 2 | 4 | 8 | 16;
            node.standard_actions |= (1 << 8) | (1 << 9) | (1 << 17);
        }
        node.input_type = self.editor().map_or(0, |editor| editor.input_type());
        if let Some(button) = self.parent_methods.compound_button() {
            node.set_property(AccessibilityNode::CHECKABLE, true);
            // CompoundButton publishes its stored state directly on accessibility records.
            node.set_property(AccessibilityNode::CHECKED, button.is_checked());
        }
        Ok(())
    }
    unsafe fn initialize_accessibility_event(
        &self, event: &mut crate::native_accessibility_manager::event::AccessibilityEvent,
    ) -> Result<(), CallbackFailure> {
        use crate::{native_accessibility_manager::event::TEXT_SELECTION_CHANGED, native_spannable::selection};
        unsafe { self.view.initialize_accessibility_event_super(self, event)?; }
        event.record.set_password(self.has_password_transformation_method());
        if event.event_type == TEXT_SELECTION_CHANGED {
            let text = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text.clone();
            event.record.from_index = selection::get_selection_start(Some(text.text()))?;
            event.record.to_index = selection::get_selection_end(Some(text.text()))?;
            event.record.item_count = text.text().len()?;
        }
        if let Some(button) = self.parent_methods.compound_button() {
            event.record.set_checked(button.is_checked());
        }
        Ok(())
    }

    unsafe fn populate_accessibility_event(
        &self, event: &mut crate::native_accessibility_manager::event::AccessibilityEvent,
    ) -> Result<(), CallbackFailure> {
        if self.view.is_accessibility_data_sensitive() && !event.record.is_sensitive() {
            return Ok(());
        }
        if let Some(text) = self.text_for_accessibility()? {
            if text.text().len()? != 0 { event.record.append_text(text)?; }
        }
        Ok(())
    }

    unsafe fn perform_click(&self) -> Result<bool, CallbackFailure> {
        self.parent_methods.perform_click(self)
    }
    unsafe fn perform_long_click(&self)->Result<bool,CallbackFailure>{self.perform_text_long_click()}
    unsafe fn cancel_long_press_super(&self)->Result<(),CallbackFailure>{
        self.view.cancel_long_press_super()?;
        if let Some(editor)=self.editor(){editor.cancel_long_press();}Ok(())
    }
    unsafe fn on_touch_event_super(&self, event: &crate::native_motion_event::MotionEvent) -> Result<bool, CallbackFailure> {
        self.on_text_touch_event(event)
    }
    unsafe fn on_focus_changed(&self,focused:bool,direction:i32,previous:Option<&Arc<Mutex<crate::native_rect::Rect>>>)->Result<(),CallbackFailure>{
        self.key_focus_changed(focused,direction,previous)
    }

    unsafe fn on_key_down(&self, code:i32, event:&crate::native_key_event::KeyEvent)->Result<bool,CallbackFailure>{self.key_down(code,event)}
    unsafe fn on_key_up(&self, code:i32, event:&crate::native_key_event::KeyEvent)->Result<bool,CallbackFailure>{self.key_up(code,event)}
    unsafe fn on_key_multiple(&self, code:i32, count:i32, event:&crate::native_key_event::KeyEvent)->Result<bool,CallbackFailure>{self.key_multiple(code,count,event)}
    unsafe fn on_key_pre_ime(&self,code:i32,event:&crate::native_key_event::KeyEvent)->Result<bool,CallbackFailure>{
        if code==4 && self.editor().map_or(false,|editor|editor.has_action_mode()) {
            return Err(unpaired("TextView actual Editor stopTextActionMode/onKeyPreIme"));
        }
        self.view.on_key_pre_ime_super(code,event)
    }

    fn declaration_name(&self) -> std::result::Result<&'static [u16], CallbackFailure> {
        self.parent_methods.declaration_name()
    }
    unsafe fn set_enabled_in_read(&self,enabled:bool,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{self.set_enabled_text(enabled,read)}
    fn text_view_superclass(&self)->Option<&dyn crate::native_view::TextViewSuperclass>{Some(self)}
    #[allow(private_interfaces, reason = "MenuBuilder stays within Framework")]
    unsafe fn on_create_context_menu(&self, _menu: &crate::native_menu::MenuBuilder) -> Result<(), CallbackFailure> {
        if self.editor().is_some() { return Err(unpaired("TextView Editor.onCreateContextMenu")); }
        Ok(())
    }
    unsafe fn resolve_pointer_icon_type(&self, source: &crate::native_view::ViewReference,
        event: &crate::native_motion_event::MotionEvent)
        -> Result<Option<i32>, CallbackFailure> {
        if self.is_text_selectable() || self.is_text_editable()? { return Ok(Some(1008)); } // TYPE_TEXT
        unsafe { self.view.resolve_pointer_icon_type_super(self, source, event) }
    }
    unsafe fn on_resolve_drawables(&self,direction:i32)->Result<(),CallbackFailure>{
        self.resolve_compound_drawables(direction)?;
        if let Some(compound) = self.parent_methods.compound_button() {
            compound.resolve_drawable(direction)?;
        }
        Ok(())
    }
    fn on_create_drawable_state(&self, extra_space: i32, _source: Option<&crate::native_view::ViewReadLoan<'_>>)
        -> Result<Option<crate::native_view::DrawableState>, CallbackFailure> {
        if let Some(result)=self.view.application_class().and_then(|class|unsafe{
            class.on_create_drawable_state(&self.view,extra_space)}){return result;}
        self.parent_methods.create_drawable_state(self, extra_space)
    }
    fn text_locale_view(&self) -> Option<&dyn crate::native_view::TextLocaleView> { Some(self) }
    unsafe fn on_rtl_properties_changed(&self, direction: i32) -> Result<(), CallbackFailure> {
        if let Some(result)=self.view.application_class().and_then(|class|
            class.on_rtl_properties_changed(&self.view,direction)){return result;}
        self.rtl_properties_changed_super(direction)?;
        if let Some(checked) = self.parent_methods.checked_text_view() {
            checked.update_padding(self, direction)?;
        }
        Ok(())
    }
    unsafe fn on_internal_padding_set(&self, padding: [i32; 4]) -> Result<(), CallbackFailure> {
        if let Some(checked) = self.parent_methods.checked_text_view() {
            checked.set_base_padding(self, padding)?;
        }
        Ok(())
    }
    unsafe fn on_visibility_set(&self, visibility: i32) -> Result<(), CallbackFailure> {
        if let Some(checked) = self.parent_methods.checked_text_view() {
            checked.set_mark_visible(visibility == 0)?;
        }
        if let Some(item) = self.parent_methods.icon_menu_item() { item.visibility_set()?; }
        Ok(())
    }
    unsafe fn set_frame(&self, left: i32, top: i32, right: i32, bottom: i32) -> Result<bool, CallbackFailure> {
        let result = self.view.set_frame_super(self, left, top, right, bottom)?;
        if let Some(editor) = self.editor() { editor.set_frame()?; }
        self.restart_marquee_if_needed()?;
        Ok(result)
    }
    unsafe fn on_layout(&self, changed: bool, left: i32, top: i32, right: i32, bottom: i32)
        -> Result<(), CallbackFailure> {
        self.view.reference()?.with_read(|read| <Self as ViewObject>::on_layout_in_read(
            self, changed, left, top, right, bottom, read))
    }
    unsafe fn on_layout_in_read(&self, changed: bool, left: i32, top: i32, right: i32, bottom: i32,
        read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if let Some(result) = self.view.application_class().and_then(|class|
            class.on_layout(&self.view, changed, [left, top, right, bottom])) { return result; }
        self.parent_methods.layout_text_view(self, changed, [left, top, right, bottom], read)
    }
    fn on_check_is_text_editor(&self) -> Result<bool, CallbackFailure> {
        Ok(self.editor().map_or(false, |editor| editor.input_type() != 0))
    }
    unsafe fn on_create_input_connection(&self, attributes: &Arc<crate::native_editor_info::EditorInfo>)
        -> Result<Option<Arc<dyn crate::native_input_binding::InputConnection>>, CallbackFailure> {
        if !self.on_check_is_text_editor()? || !self.view.is_enabled() { return Ok(None); }
        self.create_editable_connection(attributes)
    }
    fn on_input_connection_closed(&self) -> Result<(), CallbackFailure> {
        if let Some(editor) = self.editor() { editor.clear_receive_content_input_connection(); }
        Ok(())
    }
    fn on_input_connection_opened(&self, _: &Arc<dyn crate::native_input_binding::InputConnection>,
        attributes: &Arc<crate::native_editor_info::EditorInfo>) -> Result<(), CallbackFailure> {
        let Some(editor) = self.editor() else { return Ok(()); };
        if attributes.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .content_mime_types.as_ref().is_some_and(|types| !types.is_empty()) {
            return Err(unpaired("TextView receive-content preview for the editor's actual MIME types"));
        }
        editor.clear_receive_content_input_connection();
        Ok(())
    }
    unsafe fn on_save_instance_state(&self)
        -> Result<Option<crate::native_abs_saved_state::SavedStateLease>, CallbackFailure> {
        use crate::native_button::checked_state::{save, Widget};
        let state = self.save_text_state()?;
        if let Some(compound) = self.parent_methods.compound_button() {
            save(Widget::CompoundButton, state.as_ref(), || self.checked_with_default(|| compound.is_checked())).map(Some)
        } else if let Some(text) = self.parent_methods.checked_text_view() {
            save(Widget::CheckedTextView, state.as_ref(), || self.checked_with_default(|| text.is_checked())).map(Some)
        } else {
            Ok(state)
        }
    }
    unsafe fn on_restore_instance_state(&self, state: Option<&crate::native_abs_saved_state::SavedStateLease>)
        -> Result<(), CallbackFailure> {
        use crate::native_button::checked_state::{restore, Widget};
        let widget = if self.parent_methods.compound_button().is_some() {
            Widget::CompoundButton
        } else if self.parent_methods.checked_text_view().is_some() {
            Widget::CheckedTextView
        } else {
            return self.restore_text_state(state);
        };
        let (parent, checked) = restore(widget, state)?;
        self.restore_text_state(parent.as_ref())?;
        self.set_checked_if_checkable(checked)?;
        self.view.request_layout()
    }
    unsafe fn on_measure(&self, width_spec: i32, height_spec: i32) -> Result<(), CallbackFailure> {
        self.view.reference()?.with_read(|read|
            <Self as ViewObject>::on_measure_in_read(self, width_spec, height_spec, read))
    }
    unsafe fn on_measure_in_read(&self, width_spec: i32, height_spec: i32,
        read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if let Some(result)=self.view.application_class().and_then(|class|
            class.on_measure(&self.view,width_spec,height_spec)){return result;}
        self.parent_methods.measure_text_view(self, [width_spec, height_spec], read)
    }
    fn get_baseline(&self) -> Result<i32, CallbackFailure> {
        self.view.reference()?.with_read(|read| <Self as ViewObject>::get_baseline_in_read(self, read))
    }
    fn get_baseline_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<i32, CallbackFailure> {
        unsafe { self.baseline(read) }
    }
    unsafe fn on_draw(&self, canvas: &crate::native_view::DrawingCanvas<'_>) -> Result<(), CallbackFailure> {
        self.view.reference()?.with_read(|read| <Self as ViewObject>::on_draw_in_read(self, canvas, read))
    }
    unsafe fn on_draw_in_read(&self, canvas: &crate::native_view::DrawingCanvas<'_>,
        read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if let Some(result)=self.view.application_class().and_then(|class|
            class.on_draw(&self.view,canvas)){return result;}
        self.parent_methods.draw_text_view(self, canvas, read)
    }
    unsafe fn compute_scroll(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).scroller.is_some() {
            return Err(unpaired("TextView actual Scroller computeScrollOffset"));
        }
        Ok(())
    }
    fn has_overlapping_rendering(&self) -> Result<bool, CallbackFailure> {
        if let Some(background) = self.view.background() {
            let handle = background.lock().unwrap_or_else(|e| e.into_inner()).as_native_handle();
            if unsafe { crate::native_graphics_drawable::borrow_instance(handle) }.has_current() {
                return Ok(true);
            }
        }
        // This constructor's actual NORMAL CharSequence is not Spannable and
        // has no Selection spans; selectable/editor constructors remain unpaired.
        Ok(self.view.is_horizontal_fading_edge_enabled()
            || self.fields.lock().unwrap_or_else(|e| e.into_inner()).shadow_color != 0)
    }
    fn inherited_view(&self) -> Arc<View> { self.view.clone() }
    fn inherited_group(&self) -> Option<Arc<crate::native_view::ViewGroup>> { None }
    fn group_layout(&self) -> Option<&dyn crate::native_view::ViewGroupLayout> { None }
    fn on_finish_inflate(&self) -> Result<(), CallbackFailure> { self.view.on_finish_inflate() }
    fn resolve_layout_params(&self) -> Result<(), CallbackFailure> {
        self.view.resolve_layout_params_super()
    }
    fn on_set_alpha(&self, _alpha: i32) -> Result<bool, CallbackFailure> { Ok(false) }
    fn has_transient_state(&self) -> bool { self.view.has_transient_state() }
    unsafe fn on_attached_to_window_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if let Some(result)=self.view.application_class().and_then(|class|class.on_attached_to_window(&self.view)){return result;}
        self.on_attached_to_window(read)
    }
    unsafe fn on_window_focus_changed_in_read(&self, has_focus: bool,
        read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        if let Some(result) = self.view.application_class().and_then(|class|
            class.on_window_focus_changed(&self.view, has_focus)) { return result; }
        self.on_window_focus_changed(has_focus, read)
    }
    unsafe fn on_detached_from_window_internal_in_read(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.on_detached_from_window_internal(read)
    }
    unsafe fn jump_drawables_to_current_state(&self, source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        self.parent_methods.jump_drawables_to_current_state(self, source)
    }
    unsafe fn drawable_state_changed(&self, source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        self.parent_methods.drawable_state_changed(self, source)
    }
    unsafe fn on_visibility_changed(&self, _changed: &crate::native_view::ViewReadLoan<'_>, visibility: i32)
        -> Result<(), CallbackFailure> {
        // The original View superclass body is empty.
        if visibility != 0 { if let Some(editor) = self.editor() { editor.on_visibility_changed()?; } }
        Ok(())
    }
    unsafe fn on_visibility_aggregated(&self, visible: bool) -> Result<(), CallbackFailure> {
        if let Some(result)=self.view.application_class().and_then(|class|
            class.on_visibility_aggregated(&self.view,visible)){return result;}
        self.visibility_aggregated_super(visible)
    }
    unsafe fn set_selected(&self, selected: bool) -> Result<(), CallbackFailure> {
        let previous = self.view.is_selected();
        self.view.set_selected_super(self, selected)?;
        if previous != selected {
            self.start_stop_marquee(selected)?;
        }
        Ok(())
    }
    unsafe fn set_state_description(&self, value: Option<crate::native_spannable::TextLease>)
        -> Result<(), CallbackFailure> {
        if let Some(compound) = self.parent_methods.compound_button() {
            compound.set_state_description(self, value)
        } else {
            self.view.set_state_description_super(value)
        }
    }
    fn get_autofill_type(&self) -> Result<i32, CallbackFailure> {
        if self.parent_methods.compound_button().is_some() {
            return Ok(if self.view.is_enabled() { 2 } else { 0 });
        }
        self.is_text_editable().map(|editable| if editable { 1 } else { 0 })
    }
    fn is_platform_autofill_widget(&self) -> bool {
        self.parent_methods.compound_button().is_some()
    }
    unsafe fn verify_drawable(&self,who:*const std::ffi::c_void)->Result<bool,CallbackFailure>{
        if let Some(result)=self.view.application_class().and_then(|class|class.verify_drawable(&self.view,who)){return result;}
        self.parent_methods.verify_drawable(self, who)
    }
    unsafe fn drawable_hotspot_changed(&self, x: f32, y: f32) -> Result<(), CallbackFailure> {
        self.view.drawable_hotspot_changed_super(self, x, y)?;
        if let Some(compound) = self.parent_methods.compound_button() {
            compound.hotspot(x, y)?;
        } else if let Some(text) = self.parent_methods.checked_text_view() {
            text.mark_hotspot(x, y)?;
        }
        Ok(())
    }
    unsafe fn invalidate_drawable(&self, who: *const std::ffi::c_void)
        -> Result<(), CallbackFailure> {
        if self.verify_drawable(who)? {
            let bounds = crate::native_graphics_drawable::borrow_instance(who).bounds()?;
            if self.invalidate_compound_drawable(who, bounds, self.view.scroll())? {
                return Ok(());
            }
        }
        // View.invalidateDrawable calls the receiver's verifyDrawable again.
        // That call can see a different drawable after a subclass callback.
        if self.verify_drawable(who)? {
            self.view.invalidate_verified_drawable(who)?;
        }
        Ok(())
    }
}

impl crate::native_view::TextLocaleView for TextView {
    fn text_locale(&self) -> Result<Option<native_locale_client::LocaleValue>, CallbackFailure> {
        // Original TextView.getTextLocale -> SAME mTextPaint.getTextLocale ->
        // mLocales.get(0). No constructor/default Locale preflight or snapshot.
        let paint = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .text_paint.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let paint = paint.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let locales = unsafe { crate::native_graphics_paint::text_locales(paint.paint.as_borrowed_native_handle()) }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(locales.get(0))
    }
}

impl TextView {
    /// Original statically selected TextView.onMeasure body for DialogTitle's super.
    /// # Safety
    /// Same actual hierarchy owner and complete Context/text/layout/source through RETURN.
    pub unsafe fn measure_text_super(&self, width: i32, height: i32, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.on_measure(width, height, read)
    }
    /// Original statically selected TextView.onLayout body for Framework subclasses.
    /// # Safety
    /// Same actual hierarchy owner and complete Context/text/layout/source through RETURN.
    pub unsafe fn layout_text_super_public(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.layout_text(read)
    }
    /// Original statically selected TextView.onDraw body for Framework subclasses.
    /// # Safety
    /// Same actual hierarchy owner, Canvas and layout/source through RETURN.
    pub unsafe fn on_draw_super(&self, canvas: &crate::native_view::DrawingCanvas<'_>, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.on_draw(canvas, read)
    }
    /// Original statically selected TextView.onCreateDrawableState body for Framework subclasses.
    pub fn create_drawable_state_super(&self, extra_space: i32) -> Result<Option<crate::native_view::DrawableState>, CallbackFailure> {
        self.create_drawable_state(extra_space)
    }
    /// Original statically selected TextView.drawableStateChanged body for Framework subclasses.
    /// # Safety
    /// Same UI receiver and drawables through RETURN.
    pub unsafe fn drawable_state_changed_super(&self, source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        self.drawable_state_changed(source)
    }
    /// Original statically selected TextView.jumpDrawablesToCurrentState body for Framework subclasses.
    /// # Safety
    /// Same UI receiver and drawables through RETURN.
    pub unsafe fn jump_drawables_to_current_state_super(&self, source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        self.jump_drawables_to_current_state(source)
    }
    /// Original statically selected TextView.verifyDrawable body for Framework subclasses.
    /// # Safety
    /// Same UI receiver and borrowed drawable handle through RETURN.
    pub unsafe fn verify_compound_drawable_super(&self, who: *const std::ffi::c_void) -> Result<bool, CallbackFailure> {
        self.verify_compound_drawable(who)
    }
    /// Original statically selected View.performClick body for Framework subclasses.
    /// # Safety
    /// Same UI receiver and listeners through RETURN.
    pub unsafe fn perform_click_super(&self) -> Result<bool, CallbackFailure> {
        self.view.perform_click_super(self)
    }
    unsafe fn layout_text(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let deferred = self.fields.lock().unwrap_or_else(|e| e.into_inner()).defer_scroll;
        if deferred >= 0 {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).defer_scroll = -1;
            let text = self.read_fields(|fields| fields.text.clone());
            let length = text.text().len()?;
            self.bring_point_into_view(deferred.min(length), read)?;
        }
        self.auto_size_text()
    }
    /// Original getLayout, independently admitting the SAME current Layout/text.
    /// The result directly owns the actual allocation read from this field.
    pub fn layout_reference(&self) -> Result<Option<crate::native_text_layout::LayoutLease>, CallbackFailure> {
        Ok(self.read_fields(|fields| fields.layout.clone()).map(crate::native_text_layout::LayoutLease::new))
    }

    /// Same original Framework subclass's private fields, borrowed only by
    /// that allocating owner. This does not inspect APP declaration payloads.
    pub fn parent_methods(&self) -> &dyn TextViewParentMethods { self.parent_methods.as_ref() }
    pub(crate) unsafe fn set_checked_if_checkable(&self, checked: bool) -> Result<bool, CallbackFailure> {
        unsafe { self.set_checked_if_checkable_with(|| Ok(checked)) }
    }
    pub(crate) unsafe fn set_checked_if_checkable_with(&self, checked: impl Fn() -> Result<bool, CallbackFailure>) -> Result<bool, CallbackFailure> {
        if let Some(result) = self.declared_checkable().and_then(|class| unsafe { class.set_checked(&self.view, &checked) }) {
            return result.map(|()| true);
        }
        if let Some(button) = self.parent_methods.compound_button() {
            button.set_checked(self, checked()?)?;
        } else if let Some(text) = self.parent_methods.checked_text_view() {
            text.set_checked(self, checked()?)?;
        } else {
            return Ok(false);
        }
        Ok(true)
    }
    pub(crate) unsafe fn checked_state(&self) -> Result<Option<bool>, CallbackFailure> {
        if let Some(result) = self.declared_checked_state() {
            return result.map(Some);
        }
        Ok(self.checked_state_super())
    }
    /// Selects the same declaring-class override before the built-in checked field.
    /// # Safety
    /// Retain this View and its declaration on the original Looper through the callback.
    pub(crate) unsafe fn checked_with_default(&self, default: impl FnOnce() -> bool) -> Result<bool, CallbackFailure> {
        self.declared_checked_state().unwrap_or_else(|| Ok(default()))
    }
    unsafe fn declared_checked_state(&self) -> Option<Result<bool, CallbackFailure>> {
        self.declared_checkable().and_then(|class| class.query_checked(&self.view))
    }
    pub(crate) unsafe fn toggle_if_checkable(&self) -> Result<bool, CallbackFailure> {
        if let Some(result) = self.declared_checkable().and_then(|class| class.toggle_checked(&self.view)) {
            return result.map(|()| true);
        }
        if self.parent_methods.is_radio_button() && self.checked_state()? == Some(true) { return Ok(true); }
        let Some(checked) = self.checked_state_super() else { return Ok(false); };
        self.set_checked_if_checkable(!checked)
    }
    fn declared_checkable(&self) -> Option<Arc<crate::native_view::ApplicationClass>> {
        self.view.application_class().filter(|class| class.implements_checkable()
            || self.parent_methods.compound_button().is_some() || self.parent_methods.checked_text_view().is_some())
    }
    fn checked_state_super(&self) -> Option<bool> {
        self.parent_methods.compound_button().map(|button| button.is_checked())
            .or_else(|| self.parent_methods.checked_text_view().map(|text| text.is_checked()))
    }
    /// TextView(Context,attrs) with its actual textViewStyle superclass and suffix.
    /// Conditional editors/spans/compound drawables remain explicit unpaired paths;
    /// the actual finishing-boot text is plain NORMAL text, not a widget substitute.
    /// # Safety
    /// The original inflater owns this live START_TAG and serialized View/Context
    /// caller. Its component/image and parser lease stay rooted.
    pub unsafe fn new_xml(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        parser: &mut XmlResourceParser, source_layout_id: u32)
        -> Result<(Arc<Self>, crate::native_view::ViewReference), CallbackFailure> {
        Self::new_styled(context, ids, Some(parser), source_layout_id, [r::TEXTVIEWSTYLE, 0])
    }

    /// Original TextView(Context) overload, with the same textViewStyle and null attributes.
    /// # Safety
    /// Invoke on the original serialized View/Context constructor with its actual source rooted.
    pub unsafe fn new_context(context: Arc<dyn ViewContext>, ids: &ConstructorResources)
        -> Result<(Arc<Self>, crate::native_view::ViewReference), CallbackFailure> {
        Self::new_styled(context, ids, None, 0, [r::TEXTVIEWSTYLE, 0])
    }

    /// Original four-argument constructor; style is [defStyleAttr,defStyleRes].
    /// # Safety
    /// A supplied parser is the actual live AttributeSet; no cursor or Context is substituted.
    pub unsafe fn new_styled(context: Arc<dyn ViewContext>, ids: &ConstructorResources,
        parser: Option<&mut XmlResourceParser>, source_layout_id: u32, style: [u32; 2])
        -> Result<(Arc<Self>, crate::native_view::ViewReference), CallbackFailure> {
        Self::new_styled_with_class(context,ids,parser,source_layout_id,style,
            &"android.widget.TextView".to_utf16_vec(),None)
    }
    /// Same original styled TextView superclass of the actual APP declaration.
    /// Its View fields, TextPaint, text/layouts and complete allocation stay in
    /// their original owners; no plain View or copied TextView is constructed.
    /// # Safety
    /// The actual constructor Context/parser/declaring source remain alive on
    /// their original main owner through callbacks and failing prefixes.
    pub unsafe fn new_styled_with_class(context:Arc<dyn ViewContext>,ids:&ConstructorResources,
        parser:Option<&mut XmlResourceParser>,source_layout_id:u32,style:[u32;2],
        class_name:&[u16],class:Option<Arc<crate::native_view::ApplicationClass>>)
        -> Result<(Arc<Self>, crate::native_view::ViewReference), CallbackFailure> {
        Self::new_styled_with_parent(context, ids, parser, source_layout_id, style, class_name,
            (class, TEXT_VIEW_METHODS.clone()))
    }
    /// Original TextView superclass construction with the declaring Framework
    /// subclass's protected-method payload, held on that SAME View allocation.
    /// Returns that widget with its accepted current constructor source. The
    /// caller carries it through the remaining subclass and final API/Inflater
    /// acceptance, including any constructor failure.
    /// # Safety
    /// Original Context/parser/component owner and actual subclass declaration.
    pub unsafe fn new_styled_with_parent(context:Arc<dyn ViewContext>,ids:&ConstructorResources,
        mut parser:Option<&mut XmlResourceParser>,source_layout_id:u32,style:[u32;2],
        class_name:&[u16],
        class_and_parent:(Option<Arc<crate::native_view::ApplicationClass>>,Arc<dyn TextViewParentMethods>))
        -> Result<(Arc<Self>, crate::native_view::ViewReference), CallbackFailure> {
        let (class,parent_methods)=class_and_parent;
        filters::initialize_empty_spanned()?;
        struct Methods(Option<Arc<crate::native_view::ApplicationClass>>);
        impl crate::native_view::ViewConstructorOverrides for Methods{
            fn application_class(&self)->Option<Arc<crate::native_view::ApplicationClass>>{self.0.clone()}
            fn is_frame_layout(&self)->bool{false}
            fn on_set_alpha(&self,view:&View,alpha:i32)->Result<bool,CallbackFailure>{
                let view=ViewObject::inherited_view(view);
                self.0.as_ref().and_then(|class|unsafe{class.on_set_alpha(&view,alpha)}).unwrap_or(Ok(false))
            }
            unsafe fn set_background(&self,view:&Arc<View>,background:Option<crate::native_view::DrawableReference>)
                ->Result<(),CallbackFailure>{view.set_background_drawable(background)}
            unsafe fn set_foreground_gravity(&self,view:&Arc<View>,gravity:i32)->Result<(),CallbackFailure>{
                view.set_foreground_gravity(gravity)
            }
        }
        let initial=Arc::new(drawable_state::InitialState(class.clone(), Mutex::new(None)));
        let view=View::new_styled_with_initial_state_and_overrides(context.clone(),class_name,ids,
            parser.as_deref_mut(),source_layout_id,style,(initial,&Methods(class)))?;
        let widget = Arc::new_cyclic(|weak: &Weak<Self>| {
            let allocation: Weak<dyn ViewObject> = weak.clone();
            let source = view.inward_source_binding(allocation);
            let mut fields = Fields::new();
            // Preserve the same super-constructor mTextDir write before bind;
            // there is no replay of the RTL callback on the final allocation.
            fields.text_direction = view.initial_text_direction();
            Self { view, _source: source, fields: Mutex::new(fields),
                self_reference: weak.clone(), pre_draw_listener: Mutex::new(None),
                parent_methods, change_watcher: Mutex::new(None), listeners: Mutex::new(None) }
        });
        let allocation: Arc<dyn ViewObject> = widget.clone();
        widget.view.bind_allocation(&allocation);
        // This exact bound/current-super allocation has its original default fields
        // published. Keep its genuine constructor source through all remaining
        // transformations, callbacks and the subclass/API handoff.
        let source = crate::native_view::ViewBinding::from_allocation(&allocation).rooted()?;
        source.with_read(|read| {
        if widget.view.important_for_autofill() == 0 { widget.view.set_important_for_autofill(1); }
        if widget.view.important_for_content_capture() == 0 {
            widget.view.set_important_for_content_capture(1);
        }
        // setTextInternal("") precedes this independent virtual Resources read.
        let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let compatibility = crate::native_system_resources::reference_compatibility(resources.borrowed_handle())?
            .unwrap_or_else(crate::native_default_compatibility_info_client::default_compatibility_info);
        let paint = crate::native_text_paint::TextPaint::new(1)?;
        widget.fields.lock().unwrap_or_else(|error| error.into_inner()).text_paint = Some(Arc::new(Mutex::new(paint)));
        let density = resources.density().map_err(resource_failure)?;
        {
            let paint = widget.text_paint();
            let mut paint = paint.lock().unwrap_or_else(|e| e.into_inner());
            paint.density = density;
            crate::native_graphics_paint::set_compatibility_scaling(paint.paint.as_native_handle(),
                compatibility.application_scale);
        }
        let mut highlight = crate::native_graphics_paint::Paint::new(1)?;
        crate::native_graphics_paint::set_compatibility_scaling(highlight.as_native_handle(),
            compatibility.application_scale);
        widget.fields.lock().unwrap_or_else(|error| error.into_inner()).highlight_paint =
            Some(Arc::new(Mutex::new(highlight)));
        widget.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).movement =
            widget.parent_methods.default_movement();
        let mut appearance = Appearance::new();
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes = styled_array(&theme, parser.as_deref_mut(), &r::TEXTVIEWAPPEARANCE, style)?;
        widget.view.save_attribute_data_for_styleable()?;
        let appearance_id = attributes.get_resource_id_classified(r::TEXTVIEWAPPEARANCE_TEXTAPPEARANCE, -1)?;
        attributes.recycle_classified()?;
        if appearance_id != -1 {
            let mut array = theme.obtain_styled_attributes_null_classified(&r::TEXTAPPEARANCE, 0,
                appearance_id as u32)?;
            widget.view.save_attribute_data_for_styleable()?;
            appearance.read(widget.as_ref(), context.as_ref(), &array, false)?;
            appearance.family_explicit = false;
            array.recycle_classified()?;
        }
        let mut array = styled_array(&theme, parser.as_deref_mut(), &r::TEXTVIEW, style)?;
        widget.view.save_attribute_data_for_styleable()?;
        appearance.read(widget.as_ref(), context.as_ref(), &array, true)?;
        let mut text = Some(empty_text().rooted());
        let mut hint = None;
        let mut input_method = None;
        let mut digits = None;
        let mut text_is_set_from_xml = false;
        let mut requested_buffer_type = 0;
        let mut maximum_length = -1;
        let mut single_line = false;
        let mut ellipsize = -1;
        let mut editable = widget.parent_methods.default_editable();
        let mut numeric = 0;
        let mut phone = false;
        let mut auto_text = false;
        let mut capitalization = -1;
        let mut password = false;
        let mut input_type = 0;
        let mut select_all = false;
        let mut compound: [Option<crate::native_view::DrawableReference>; 6] = std::array::from_fn(|_| None);
        let mut drawable_tint = None;
        let mut drawable_tint_mode = None;
        let mut drawable_padding = 0;
        let mut first_baseline_to_top_height = -1;
        let mut last_baseline_to_bottom_height = -1;
        let mut line_height = -1.0_f32;
        let mut line_height_unit = -1;
        let count = array.get_index_count()?;
        for offset in 0..count {
            let index = array.get_index(offset)?;
            match index {
                r::TEXTVIEW_ENABLED => {
                    let enabled = array.get_boolean_classified(index, widget.view.is_enabled())?;
                    if enabled != widget.view.is_enabled() {
                        widget.set_enabled_text(enabled, read)?;
                    }
                }
                r::TEXTVIEW_DRAWABLELEFT | r::TEXTVIEW_DRAWABLETOP | r::TEXTVIEW_DRAWABLERIGHT
                    | r::TEXTVIEW_DRAWABLEBOTTOM | r::TEXTVIEW_DRAWABLESTART | r::TEXTVIEW_DRAWABLEEND => {
                    let slot = if index == r::TEXTVIEW_DRAWABLELEFT { 0 }
                        else if index == r::TEXTVIEW_DRAWABLETOP { 1 }
                        else if index == r::TEXTVIEW_DRAWABLERIGHT { 2 }
                        else if index == r::TEXTVIEW_DRAWABLEBOTTOM { 3 }
                        else if index == r::TEXTVIEW_DRAWABLESTART { 4 } else { 5 };
                    compound[slot] = crate::native_system_resources::styled_drawable(&array, index)?.map(|drawable| Arc::new(Mutex::new(drawable)));
                }
                r::TEXTVIEW_DRAWABLETINT => drawable_tint = array.get_color_state_list(index)?,
                r::TEXTVIEW_DRAWABLETINTMODE => drawable_tint_mode = crate::native_graphics_drawable::parse_blend_mode(
                    array.get_int(index, -1)?, drawable_tint_mode),
                r::TEXTVIEW_DRAWABLEPADDING => drawable_padding = array.get_dimension_pixel_size(index, drawable_padding)?,
                r::TEXTVIEW_FIRSTBASELINETOTOPHEIGHT => first_baseline_to_top_height = array.get_dimension_pixel_size(index, -1)?,
                r::TEXTVIEW_LASTBASELINETOBOTTOMHEIGHT => last_baseline_to_bottom_height = array.get_dimension_pixel_size(index, -1)?,
                r::TEXTVIEW_LINEHEIGHT => {
                    if let Some((5, data)) = array.peek_value_kind_and_data(index)? {
                        line_height_unit = (data & 0xf) as i32;
                        line_height = native_framework_resources::typed_value::complex_to_float(data);
                    } else { line_height = array.get_dimension_pixel_size(index, -1)? as f32; }
                }
                r::TEXTVIEW_MAXLINES => { widget.set_max_lines(array.get_int(index, -1)?)?; }
                r::TEXTVIEW_MAXHEIGHT => { widget.set_max_height(array.get_dimension_pixel_size(index, -1)?)?; }
                r::TEXTVIEW_LINES => { widget.set_lines(array.get_int(index, -1)?)?; }
                r::TEXTVIEW_HEIGHT => { widget.set_height(array.get_dimension_pixel_size(index, -1)?)?; }
                r::TEXTVIEW_MINLINES => { widget.set_min_lines(array.get_int(index, -1)?)?; }
                r::TEXTVIEW_MINHEIGHT => { widget.set_min_height(array.get_dimension_pixel_size(index, -1)?)?; }
                r::TEXTVIEW_MAXEMS => { widget.set_max_ems(array.get_int(index, -1)?)?; }
                r::TEXTVIEW_MAXWIDTH => { widget.set_max_width(array.get_dimension_pixel_size(index, -1)?)?; }
                r::TEXTVIEW_EMS => { widget.set_ems(array.get_int(index, -1)?)?; }
                r::TEXTVIEW_WIDTH => { widget.set_width(array.get_dimension_pixel_size(index, -1)?)?; }
                r::TEXTVIEW_MINEMS => { widget.set_min_ems(array.get_int(index, -1)?)?; }
                r::TEXTVIEW_MINWIDTH => { widget.set_min_width(array.get_dimension_pixel_size(index, -1)?)?; }
                r::TEXTVIEW_GRAVITY => { widget.set_gravity(array.get_int(index, -1)?)?; }
                r::TEXTVIEW_SCROLLHORIZONTALLY => {
                    if array.get_boolean_classified(index, false)? { widget.set_horizontally_scrolling(true)?; }
                }
                r::TEXTVIEW_INCLUDEFONTPADDING => {
                    if !array.get_boolean_classified(index, true)? { widget.set_include_font_padding(false)?; }
                }
                r::TEXTVIEW_TEXT => {
                    text_is_set_from_xml = true;
                    let resource_id = array.get_resource_id_classified(index, 0)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).text_id =
                        resource_id;
                    text = crate::native_system_resources::styled_text(&array, index)?;
                }
                r::TEXTVIEW_HINT => {
                    let resource_id = array.get_resource_id_classified(index, 0)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).hint_id = resource_id;
                    hint = crate::native_system_resources::styled_text(&array, index)?;
                }
                r::TEXTVIEW_INPUTMETHOD => input_method = crate::native_system_resources::styled_text(&array, index)?,
                r::TEXTVIEW_DIGITS => digits = crate::native_system_resources::styled_text(&array, index)?,
                r::TEXTVIEW_BUFFERTYPE => requested_buffer_type = array.get_int(index, requested_buffer_type)?,
                r::TEXTVIEW_MAXLENGTH => maximum_length = array.get_int(index, -1)?,
                r::TEXTVIEW_SINGLELINE => single_line = array.get_boolean_classified(index, single_line)?,
                r::TEXTVIEW_ELLIPSIZE => ellipsize = array.get_int(index, ellipsize)?,
                r::TEXTVIEW_EDITABLE => editable = array.get_boolean_classified(index, editable)?,
                r::TEXTVIEW_NUMERIC => numeric = array.get_int(index, numeric)?,
                r::TEXTVIEW_PHONENUMBER => phone = array.get_boolean_classified(index, phone)?,
                r::TEXTVIEW_AUTOTEXT => auto_text = array.get_boolean_classified(index, auto_text)?,
                r::TEXTVIEW_CAPITALIZE => capitalization = array.get_int(index, capitalization)?,
                r::TEXTVIEW_PASSWORD => password = array.get_boolean_classified(index, password)?,
                r::TEXTVIEW_INPUTTYPE => input_type = array.get_int(index, 0)?,
                r::TEXTVIEW_ALLOWUNDO => {
                    let editor = widget.create_editor_if_needed(read)?;
                    editor.set_allow_undo(array.get_boolean_classified(index, true)?);
                }
                r::TEXTVIEW_IMEOPTIONS => {
                    let content = widget.create_editor_if_needed(read)?.content_type();
                    let previous = content.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_options;
                    let value = array.get_int(index, previous)?;
                    content.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_options = value;
                }
                r::TEXTVIEW_IMEACTIONID => {
                    let content = widget.create_editor_if_needed(read)?.content_type();
                    let previous = content.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_action_id;
                    let value = array.get_int(index, previous)?;
                    content.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_action_id = value;
                }
                r::TEXTVIEW_IMEACTIONLABEL => {
                    let content = widget.create_editor_if_needed(read)?.content_type();
                    let value = crate::native_system_resources::styled_text(&array, index)?;
                    content.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ime_action_label =
                        value.as_ref().map(crate::native_spannable::TextLease::resident);
                }
                r::TEXTVIEW_PRIVATEIMEOPTIONS => {
                    let value = array.get_string_units_classified(index)?;
                    widget.create_editor_if_needed(read)?.content_type().lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).private_ime_options = value;
                }
                r::TEXTVIEW_SELECTALLONFOCUS => select_all = array.get_boolean_classified(index, select_all)?,
                r::TEXTVIEW_AUTOLINK => {
                    let mask = array.get_int(index, 0)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).auto_link_mask = mask;
                }
                r::TEXTVIEW_LINKSCLICKABLE => {
                    let clickable = array.get_boolean_classified(index, true)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).links_clickable = clickable;
                }
                r::TEXTVIEW_FREEZESTEXT => {
                    let freezes = array.get_boolean_classified(index, false)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).freezes_text = freezes;
                }
                r::TEXTVIEW_MARQUEEREPEATLIMIT => {
                    let fallback = widget.fields.lock().unwrap_or_else(|error| error.into_inner()).marquee_repeat_limit;
                    let value = array.get_int(index, fallback)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).marquee_repeat_limit = value;
                }
                r::TEXTVIEW_TEXTSCALEX => widget.set_text_scale_x(array.get_float_classified(index, 1.0)?)?,
                r::TEXTVIEW_CURSORVISIBLE => {
                    if !array.get_boolean_classified(index, true)? {
                        widget.create_editor_if_needed(read)?.set_cursor_visible(false);
                    }
                }
                r::TEXTVIEW_TEXTISSELECTABLE => {
                    let selectable = array.get_boolean_classified(index, false)?;
                    if selectable || widget.fields.lock().unwrap_or_else(|error| error.into_inner()).editor.is_some() {
                        return Err(unpaired("TextView actual Editor.setTextIsSelectable"));
                    }
                }
                r::TEXTVIEW_TEXTCURSORDRAWABLE => {
                    let resource_id = array.get_resource_id_classified(index, 0)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).cursor_drawable = resource_id;
                }
                r::TEXTVIEW_TEXTSELECTHANDLELEFT | r::TEXTVIEW_TEXTSELECTHANDLERIGHT
                    | r::TEXTVIEW_TEXTSELECTHANDLE => {
                    let slot = if index == r::TEXTVIEW_TEXTSELECTHANDLELEFT { 0 }
                        else if index == r::TEXTVIEW_TEXTSELECTHANDLERIGHT { 1 } else { 2 };
                    let resource_id = array.get_resource_id_classified(index, 0)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).select_handles[slot] = resource_id;
                }
                r::TEXTVIEW_TEXTEDITSUGGESTIONITEMLAYOUT | r::TEXTVIEW_TEXTEDITSUGGESTIONCONTAINERLAYOUT
                    | r::TEXTVIEW_TEXTEDITSUGGESTIONHIGHLIGHTSTYLE => {
                    let slot = if index == r::TEXTVIEW_TEXTEDITSUGGESTIONITEMLAYOUT { 0 }
                        else if index == r::TEXTVIEW_TEXTEDITSUGGESTIONCONTAINERLAYOUT { 1 } else { 2 };
                    let resource_id = array.get_resource_id_classified(index, 0)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).suggestion_resources[slot] = resource_id;
                }
                r::TEXTVIEW_BREAKSTRATEGY => {
                    let value = array.get_int(index, 0)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).break_strategy = value;
                }
                r::TEXTVIEW_HYPHENATIONFREQUENCY => {
                    let value = array.get_int(index, 0)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).hyphenation_frequency = value;
                }
                r::TEXTVIEW_JUSTIFICATIONMODE => {
                    let value = array.get_int(index, 0)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).justification_mode = value;
                }
                r::TEXTVIEW_LINEBREAKSTYLE => {
                    let value = array.get_int(index, 0)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).line_break_style = value;
                }
                r::TEXTVIEW_LINEBREAKWORDSTYLE => {
                    if array.has_value_classified(index)? {
                        widget.fields.lock().unwrap_or_else(|error| error.into_inner()).user_line_break_word_style = true;
                    }
                    let value = array.get_int(index, 0)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).line_break_word_style = value;
                }
                r::TEXTVIEW_LINESPACINGEXTRA => {
                    let fallback = widget.fields.lock().unwrap_or_else(|error| error.into_inner()).spacing_add;
                    let value = array.get_dimension_pixel_size(index, fallback as i32)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).spacing_add = value as f32;
                }
                r::TEXTVIEW_LINESPACINGMULTIPLIER => {
                    let fallback = widget.fields.lock().unwrap_or_else(|error| error.into_inner()).spacing_multiplier;
                    let value = array.get_float_classified(index, fallback)?;
                    widget.fields.lock().unwrap_or_else(|error| error.into_inner()).spacing_multiplier = value;
                }
                r::TEXTVIEW_TEXTAPPEARANCE | r::TEXTVIEW_TEXTEDITPASTEWINDOWLAYOUT
                    | r::TEXTVIEW_TEXTEDITNOPASTEWINDOWLAYOUT | r::TEXTVIEW_TEXTEDITSIDEPASTEWINDOWLAYOUT
                    | r::TEXTVIEW_TEXTEDITSIDENOPASTEWINDOWLAYOUT => {}
                _ if appearance_index(index).is_some() => {}
                _ => return Err(CallbackFailure::new(Unpaired(std::borrow::Cow::Owned(format!(
                    "TextView conditional editor/compound/size attribute suffix: index={index} class_utf16={class_name:?} def_style_attr=0x{:08x} def_style_res=0x{:08x} source_layout=0x{source_layout_id:08x}",
                    style[0], style[1]))))),
            }
        }
        array.recycle_classified()?;
        let mut buffer_type = 2;
        let target = context.application_target_sdk()?;
        widget.fields.lock().unwrap_or_else(|error| error.into_inner()).use_internationalized_input = target >= 26;
        let fallback = if native_compatibility_client::is_change_enabled(210_923_482) { 2 }
            else if native_compatibility_client::is_change_enabled(37_756_858) { 1 } else { 0 };
        widget.fields.lock().unwrap_or_else(|error| error.into_inner()).use_fallback_line_spacing = fallback;
        widget.fields.lock().unwrap_or_else(|error| error.into_inner()).use_text_padding_for_translation = target <= 30;
        if input_method.is_some() || digits.is_some() || phone || numeric != 0 {
            // These actual CharSequence values stay leased through the real
            // KeyListener construction suffix; no String flattening at getText.
            let error = unpaired("TextView actual KeyListener constructor/inputMethod/digits");
            return Err(error);
        }
        if input_type != 0 {
            widget.set_input_type_direct(input_type, read)?;
            single_line = input_type & (0xf | 0x20000) != (1 | 0x20000);
        } else if auto_text || capitalization != -1 {
            use crate::native_text_method::Capitalize;
            let (cap, flag) = match capitalization { 1 => (Capitalize::Sentences, 0x4000),
                2 => (Capitalize::Words, 0x2000), 3 => (Capitalize::Characters, 0x1000),
                _ => (Capitalize::None, 0) };
            let editor = widget.create_editor_if_needed(read)?;
            editor.set_key_listener(Some(crate::native_text_method::TextKeyListener::get_instance(auto_text, cap)));
            editor.set_raw_input_type(1 | flag);
        } else if editable {
            let editor = widget.create_editor_if_needed(read)?;
            editor.set_key_listener(Some(crate::native_text_method::TextKeyListener::default_instance()));
            editor.set_raw_input_type(1);
        } else if widget.is_text_selectable() {
            return Err(unpaired("TextView selectable constructor movement/focus configuration"));
        } else {
            if let Some(editor) = widget.editor() { editor.set_key_listener(None); }
            buffer_type = match requested_buffer_type { 0..=2 => requested_buffer_type, _ => 2 };
        }
        if password || matches!(input_type & (0xf | 0xff0), 0x81 | 0xe1 | 0x12) {
            return Err(unpaired("Editor actual password adjustInputType/transformation"));
        }
        if select_all {
            widget.create_editor_if_needed(read)?.set_select_all_on_focus(true);
            if buffer_type == 0 { buffer_type = 1; }
        }
        // Tint metadata precedes the absolute setter and survives successful null inputs.
        widget.set_constructor_compound_tint(drawable_tint, drawable_tint_mode)?;
        let [left, top, right, bottom, start, end] = compound;
        widget.set_compound_drawables_with_intrinsic_bounds([left, top, right, bottom])?;
        widget.set_relative_drawables_if_needed(start, end)?;
        widget.set_compound_drawable_padding(drawable_padding)?;
        // The actual
        // applySingleLine constructor overload does NOT change max-length here.
        widget.fields.lock().unwrap_or_else(|error| error.into_inner()).single_line = single_line;
        if let Some(editor) = widget.editor() { editor.set_input_type_single_line(single_line); }
        if single_line {
            widget.set_lines(1)?;
            widget.set_horizontally_scrolling(true)?;
            widget.set_transformation_method(Some(crate::native_text_method::Transformation::new(
                crate::native_text_method::SingleLineTransformationMethod::get_instance())), read)?;
        } else { widget.set_horizontally_scrolling(false)?; }
        if single_line && widget.key_listener().is_none() && ellipsize == -1 { ellipsize = 3; }
        match ellipsize {
            1 => widget.set_ellipsize(Some(crate::native_spannable::TruncateAt::Start))?,
            2 => widget.set_ellipsize(Some(crate::native_spannable::TruncateAt::Middle))?,
            3 => widget.set_ellipsize(Some(crate::native_spannable::TruncateAt::End))?,
            4 => widget.configure_marquee()?,
            _ => {},
        }
        if password { appearance.typeface_index = 3; }
        let current_resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let adjustment = crate::native_system_resources::reference_configuration(current_resources.borrowed_handle())
            .map_err(resource_failure)?.font_weight_adjustment;
        widget.fields.lock().unwrap_or_else(|error| error.into_inner()).font_weight_adjustment = adjustment;
        widget.apply_appearance(appearance, read)?;
        if password { return Err(unpaired("TextView actual PasswordTransformationMethod singleton")); }
        if buffer_type == 2 && single_line && maximum_length == -1 {
            widget.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).single_line_length_filter=
                Some(Arc::new(crate::native_editable::filters::LengthFilter::new(5000)));
        }
        let single_line_filter=widget.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).single_line_length_filter.clone();
        if single_line_filter.is_some() || maximum_length >= 0 {
            let mut entries = Vec::new();
            entries.try_reserve_exact(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            let filter: Arc<dyn crate::native_spannable::InputFilter> =match single_line_filter{
                Some(filter)=>filter,None=>Arc::new(crate::native_editable::filters::LengthFilter::new(maximum_length))};
            entries.push(Some(filter));
            widget.set_filters(Some(Arc::from(entries.into_boxed_slice())), read)?;
        } else { widget.set_filters(Some(filters::no_filters()), read)?; }
        widget.set_text_with_buffer(text, buffer_type, read)?;
        if text_is_set_from_xml {
            widget.fields.lock().unwrap_or_else(|error| error.into_inner()).text_set_from_xml = true;
        }
        if hint.is_some() { widget.set_hint_value(hint, read)?; }
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut view_attributes = styled_array(&theme, parser, &r::VIEW, style)?;
        let mut focusable = widget.view.focusable();
        let can_input_or_move = widget.read_fields(|fields| fields.movement.is_some())
            || widget.key_listener().is_some();
        let mut clickable = can_input_or_move || widget.view.is_clickable();
        let mut long_clickable = can_input_or_move || widget.view.is_long_clickable();
        for offset in 0..view_attributes.get_index_count()? {
            let index = view_attributes.get_index(offset)?;
            match index {
                r::VIEW_FOCUSABLE => {
                    let value = Mutex::new(crate::native_typed_value_owner::TypedValue::default());
                    if unsafe { crate::native_system_resources::styled_value(&view_attributes, index, &value) }? {
                        let value = value.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        focusable = if value.data_type == 18 { i32::from(value.data != 0) }
                            else { value.data };
                    }
                }
                r::VIEW_CLICKABLE => clickable = view_attributes.get_boolean_classified(index, clickable)?,
                r::VIEW_LONGCLICKABLE => long_clickable =
                    view_attributes.get_boolean_classified(index, long_clickable)?,
                _ => {}
            }
        }
        view_attributes.recycle_classified()?;
        if focusable != widget.view.focusable() { widget.view.set_focusable(focusable)?; }
        widget.view.set_clickable(clickable)?;
        widget.view.set_long_clickable(long_clickable)?;
        if widget.view.important_for_accessibility() == 0 {
            widget.view.set_important_for_accessibility(1)?;
        }
        if first_baseline_to_top_height >= 0 { widget.set_first_baseline_to_top_height(first_baseline_to_top_height)?; }
        if last_baseline_to_bottom_height >= 0 { widget.set_last_baseline_to_bottom_height(last_baseline_to_bottom_height)?; }
        if line_height >= 0.0 {
            if line_height_unit == -1 { widget.set_line_height_px(line_height)?; }
            else { widget.set_line_height(line_height_unit, line_height)?; }
        }
        Ok(())
        })?;
        Ok((widget, source))
    }

    /// Original resource-only text-appearance overload uses this same View Context.
    /// # Safety
    /// Same hierarchy/actual component is retained through all virtual style/layout calls.
    pub unsafe fn set_text_appearance(&self, resource: i32, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.set_text_appearance_from_context(self.view.context().map(|context| context.as_ref()), resource, read)
    }
    /// Original deprecated Context overload, including nullable Context and normal-only recycle.
    /// # Safety
    /// Both actual Context and widget/source stay alive on their original synchronous owner.
    pub unsafe fn set_text_appearance_from_context(&self, context: Option<&dyn ViewContext>,
        resource: i32, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let theme = context.view_theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut array = theme.obtain_styled_attributes_null_classified(&r::TEXTAPPEARANCE, 0, resource as u32)?;
        let mut attributes = Appearance::empty();
        attributes.read(self, context, &array, false)?;
        array.recycle_classified()?;
        self.apply_appearance(attributes, read)
    }

    unsafe fn apply_appearance(&self, mut appearance: Appearance, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        for (slot, color) in [appearance.text_color, appearance.hint_color, appearance.link_color]
            .into_iter().enumerate() {
            if let Some(color) = color {
                if slot==0{self.set_text_color_list(Some(color),read)?;continue;}
                {
                    let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
                    match slot { 0 => fields.text_color = Some(color), 1 => fields.hint_color = Some(color),
                        _ => fields.link_color = Some(color) }
                }
                self.update_text_colors(Some(read))?;
            }
        }
        for (slot, color) in [appearance.highlight, appearance.search_color, appearance.focused_search_color]
            .into_iter().enumerate() {
            if color == 0 { continue; }
            let changed = {
                let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
                let field = match slot { 0 => &mut fields.highlight_color, 1 => &mut fields.search_color,
                    _ => &mut fields.focused_search_color };
                let changed = *field != color;
                if changed { *field = color; }
                changed
            };
            if changed { self.view.invalidate()?; }
        }
        if appearance.text_size != -1 {
            self.fields.lock().unwrap_or_else(|error| error.into_inner()).text_size_unit = appearance.text_size_unit;
            self.set_raw_text_size(appearance.text_size as f32, true)?;
        }
        if let Some(locales) = appearance.locales { self.set_text_locales(Some(locales))?; }
        if appearance.typeface_index != -1 && !appearance.family_explicit { appearance.family = None; }
        let mut face = appearance.font;
        if face.is_none() {
            if let Some(family) = appearance.family {
                face = Some(Typeface::create(Some(&family), 0)?);
            } else if matches!(appearance.typeface_index, 1..=3) {
                let field = match appearance.typeface_index {
                    1 => crate::native_graphics_typeface::StandardFace::SansSerif,
                    2 => crate::native_graphics_typeface::StandardFace::Serif,
                    _ => crate::native_graphics_typeface::StandardFace::Monospace,
                };
                face = crate::native_graphics_typeface::standard_face(field).map(|face| unsafe {
                    Typeface::from_owned_reference(crate::native_graphics_typeface::reference(face))
                });
            }
        }
        if appearance.weight >= 0 {
            self.set_typeface(Some(Typeface::create_with_weight(face.as_ref(),
                appearance.weight.min(1000), appearance.style & 2 != 0)?))?;
        } else if appearance.style > 0 {
            let face = match face { Some(face) => Typeface::create_from_typeface(Some(&face), appearance.style)?,
                None => Typeface::default_from_style(appearance.style)? };
            self.set_typeface(Some(face.clone()))?;
            let needed = appearance.style & !face.style();
            let paint = self.text_paint();
            let mut paint = paint.lock().unwrap_or_else(|e| e.into_inner());
            let paint = &mut paint.paint;
            paint.set_fake_bold_text(needed & 1 != 0);
            paint.set_text_skew_x(if needed & 2 != 0 { -0.25 } else { 0.0 });
        } else {
            {
                let paint = self.text_paint();
                let mut paint = paint.lock().unwrap_or_else(|e| e.into_inner());
                let paint = &mut paint.paint;
                paint.set_fake_bold_text(false);
                paint.set_text_skew_x(0.0);
            }
            self.set_typeface(face)?;
        }
        if appearance.shadow_color != 0 {
            self.set_shadow_layer(appearance.shadow_radius, appearance.shadow_dx,
                appearance.shadow_dy, appearance.shadow_color)?;
        }
        if appearance.all_caps { self.set_all_caps(true, read)?; }
        if let Some(elegant) = appearance.elegant { self.set_elegant_text_height(elegant)?; }
        if let Some(fallback) = appearance.fallback_line_spacing { self.set_fallback_line_spacing(fallback)?; }
        if let Some(spacing) = appearance.letter_spacing { self.set_letter_spacing(spacing)?; }
        if let Some(features) = appearance.font_features { self.set_font_feature_settings(Some(features))?; }
        if let Some(variations) = appearance.font_variations { self.set_font_variation_settings(Some(variations))?; }
        self.update_appearance_line_break(appearance.line_break_style, appearance.line_break_word_style)?;
        Ok(())
    }

    fn set_typeface(&self, face: Option<Typeface>) -> Result<(), CallbackFailure> {
        let adjustment = {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            fields.original_typeface = face.clone();
            fields.font_weight_adjustment
        };
        let face = if adjustment != 0 && adjustment != i32::MAX {
            match face {
                None => crate::native_graphics_typeface::standard_face(crate::native_graphics_typeface::StandardFace::Default).map(|face| unsafe {
                    Typeface::from_owned_reference(crate::native_graphics_typeface::reference(face))
                }),
                Some(face) => {
                    let weight = face.weight().wrapping_add(adjustment).clamp(1, 1000);
                    Some(Typeface::create_with_weight(Some(&face), weight, face.style() & 2 != 0)?)
                }
            }
        } else { face };
        let changed = {
            let paint = self.text_paint();
            let mut paint = paint.lock().unwrap_or_else(|e| e.into_inner());
            let previous = paint.paint.typeface();
            let same = match (&previous, &face) { (None, None) => true,
                (Some(previous), Some(face)) => previous.same_instance(face), _ => false };
            if !same { paint.paint.set_typeface(face.as_ref())?; }
            !same
        };
        if changed { unsafe { self.relayout_existing_layout() }?; }
        Ok(())
    }

    fn update_text_colors(&self, source: Option<&crate::native_view::ViewReadLoan<'_>>) -> Result<(), CallbackFailure> {
        let state = self.view.drawable_state_in_source(source)?;
        let mut invalidate = false;
        let mut check_empty = false;
        {
            let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
            let states = state.as_ref().map(|state| state.lock().unwrap_or_else(|error| error.into_inner()));
            let color = fields.text_color.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .get_color_for_state(states.as_ref().map(|states| states.as_slice()), 0)?;
            if color != fields.current_text_color { fields.current_text_color = color; invalidate = true; }
            if let Some(color) = &fields.link_color {
                let color = color.get_color_for_state(states.as_ref().map(|states| states.as_slice()), 0)?;
                let paint = fields.text_paint.as_ref().expect("same initialized TextPaint").clone();
                let mut paint = paint.lock().unwrap_or_else(|e| e.into_inner());
                if color != paint.link_color { paint.link_color = color; invalidate = true; }
            }
            if let Some(color) = &fields.hint_color {
                let color = color.get_color_for_state(states.as_ref().map(|states| states.as_slice()), 0)?;
                if color != fields.current_hint_color {
                    fields.current_hint_color = color;
                    check_empty = true;
                }
            }
        }
        if check_empty {
            let length = match source {
                Some(source) => self.current_text_length(source)?,
                None => { let text = self.text()?; text.text().len()? },
            };
            if length == 0 { invalidate = true; }
        }
        if invalidate { self.view.invalidate()?; }
        Ok(())
    }

    /// Actual outward getter. The resident field never keeps an escaping lease.
    pub fn text(&self) -> Result<crate::native_spannable::TextLease, CallbackFailure> {
        self.view.reference()?.with_read(|read| self.text_in_read(read))
    }
    /// Same original getHint result, including null and dynamic span roots.
    pub fn hint(&self) -> Result<Option<crate::native_spannable::TextLease>, CallbackFailure> {
        self.view.reference()?.with_read(|read| self.hint_in_read(read))
    }
    /// Original setText(resource) obtains actual Resources.getText, not getString.
    /// # Safety
    /// Invoke on the original serialized View/text owner with its whole source
    /// retained through resource, transformation and hierarchy callbacks/CF.
    pub unsafe fn set_text_resource(&self, resource: u32, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let text = crate::native_system_resources::resources_text(&resources, resource)?;
        self.set_text_value(Some(text), read)?;
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner());
        fields.text_set_from_xml = true; fields.text_id = resource as i32; Ok(())
    }
    /// Original setHint(resource) shares the same actual CharSequence owner.
    /// # Safety
    /// Same serialized View owner; actual resource/text/layout sources remain
    /// rooted through all callbacks.
    pub unsafe fn set_hint_resource(&self, resource: u32, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).hint_id = resource as i32;
        let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let text = crate::native_system_resources::resources_text(&resources, resource)?;
        self.set_hint_value(Some(text), read)?;
        Ok(())
    }
    unsafe fn set_hint_value(&self, hint: Option<crate::native_spannable::TextLease>, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let value = hint.as_ref().map(|hint| crate::native_spannable::string_or_spanned_string(&hint.resident())).transpose()?;
        self.replace_field(|fields| std::mem::replace(&mut fields.hint, value.as_ref().map(crate::native_spannable::TextLease::resident)));
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).layout.is_some() {
            self.check_for_relayout()?;
        }
        if self.current_text_length(read)? == 0 { self.view.invalidate()?; }
        Ok(())
    }
    unsafe fn set_text_value(&self, text: Option<crate::native_spannable::TextLease>, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let buffer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).buffer_type;
        self.set_text_with_buffer(text, buffer, read)
    }
    /// Original setText(CharSequence, BufferType), including the editable override.
    /// # Safety
    /// Invoke on this View's original serialized owner under its actual read.
    pub unsafe fn set_text_with_buffer(&self, text: Option<crate::native_spannable::TextLease>, buffer: i32, read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        let buffer = if self.parent_methods.force_editable_buffer() { 2 } else { buffer };
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).text_set_from_xml = false;
        let incoming = filters::TextInput::Accepted(match text { Some(text) => text,
            None => empty_text().rooted() });
        self.set_text_from_input(&incoming, buffer, read)
    }
    // Internal setText(mText) reads that actual field once, preserving the old
    // text while callbacks replace the current field.
    unsafe fn set_current_text_value(&self, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let text = self.read_fields(|fields| fields.text.clone());
        self.set_captured_text_value(&text, read)
    }
    unsafe fn set_captured_text_value(&self, text: &crate::native_spannable::TextRef,
        read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> {
        let buffer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).buffer_type;
        let buffer = if self.parent_methods.force_editable_buffer() { 2 } else { buffer };
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_set_from_xml = false;
        self.set_text_from_input(&filters::TextInput::Borrowed(text.clone()), buffer, read)
    }
    unsafe fn set_text_from_input(&self, incoming: &filters::TextInput, buffer: i32,
        read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        let text = if !self.suggestions_enabled() {
            self.remove_suggestion_spans(incoming)?
        } else {
            incoming.clone()
        };
        let reset_scale = !self.fields.lock().unwrap_or_else(|error| error.into_inner()).user_text_scale_x;
        if reset_scale {
            self.text_paint().lock().unwrap_or_else(|e| e.into_inner()).paint.set_text_scale_x(1.0);
        }
        if let Some(spanned) = text.text().spanned() {
            if spanned.span_start(&crate::native_spannable::TruncateAt::Marquee.span())? >= 0 {
                self.configure_marquee()?;
            }
        }
        let filtered = self.filter_text_in_read(&text, read)?;
        // Even the original empty-list sendBeforeTextChanged call evaluates
        // BOTH live lengths, in this order, before selecting/copying a buffer.
        let previous = self.read_fields(|fields| fields.text.clone());
        let before = (|| {
                let old_length = previous.text().len()?;
                let new_length = filtered.text().len()?;
                self.send_before_text_changed(&previous, read, TextChange { start: 0, before: old_length, after: new_length })?;
                Ok(old_length)
            })();
        let old_length = before?;
        let need_editable_for_notification = self.has_text_watchers();
        let editable = buffer == 2 || self.key_listener().is_some() || need_editable_for_notification;
        if !editable && filtered.text().precomputed_text().is_some() {
            return Err(unpaired("TextView actual PrecomputedText parameter validation/recompute"));
        }
        let text = if editable {
            let editor = self.create_editor_if_needed(read)?;
            editor.forget_undo_redo()?;
            editor.schedule_restart_input_for_set_text();
            let factory = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).editable_factory.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let value = factory.new_editable(Some(filtered.text()))?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let result = (|| {
                let editable = value.text().editable().ok_or_else(|| unpaired("Editable.Factory same original return type"))?;
                let filters = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filters.clone();
                self.set_editable_filters(editable, filters, read)
            })();
            result?;
            value
        } else if buffer == 1 || self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).movement.is_some() {
            let factory = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spannable_factory.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            factory.new_spannable(Some(filtered.text()))?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
        } else {
            crate::native_spannable::string_or_spanned_string(&filtered.resident())?
        };
        let context = self.view.context().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let enabled = context.accessibility_enabled()?;
        let changed = if enabled {
            let previous = self.read_fields(|fields| fields.text.clone());
            crate::native_accessibility_utils::text_or_span_changed(Some(&text.resident()),
                        Some(&previous))?
        } else { 0 };
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).auto_link_mask != 0 {
            return Err(unpaired("TextView actual Linkify.addLinks and movement installation"));
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).buffer_type = buffer;
        self.replace_field(|fields| std::mem::replace(&mut fields.text, text.resident()));
        // Original setTextInternal commits mText BEFORE invoking the current
        // transformation. A thrown method leaves that prefix, not a rollback.
        let transformation = self.fields.lock().unwrap_or_else(|error| error.into_inner()).transformation.clone();
        let transformed = match transformation {
            Some(method) => method.transform(Some(text.resident()), Some(self))?,
            None => Some(text.clone()),
        };
        let transformed = match transformed { Some(transformed) => transformed,
            None => empty_text().rooted() };
        self.replace_field(|fields| std::mem::replace(&mut fields.transformed, Some(transformed.resident())));
        let text_length = text.text().len()?;
        self.install_span_watchers(&text, &transformed)?;
        if self.fields.lock().unwrap_or_else(|error| error.into_inner()).layout.is_some() {
            self.check_for_relayout()?;
        }
        let change = TextChange { start: 0, before: old_length, after: text_length };
        self.send_on_text_changed(&text, change)?;
        self.dispatch_declared_text_changed(&text, change)?;
        self.fields.lock().unwrap_or_else(|error| error.into_inner()).hide_hint = false;
        if changed == 1 { self.view.notify_accessibility_state_changed(2)?; }
        else if changed == 2 { self.view.notify_accessibility_state_changed(0)?; }
        if need_editable_for_notification {
            text.text().editable().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.send_after_text_changed(&text)?;
        } else { self.notify_listening_managers_after_text_changed()?; }
        if let Some(editor) = self.editor() {
            editor.prepare_cursor_controllers()?;
            editor.maybe_fire_scheduled_restart_input()?;
        }
        Ok(())
    }
}

impl TextView{
    unsafe fn rtl_properties_changed_super(&self,_direction:i32)->Result<(),CallbackFailure>{
        let direction=self.get_text_direction_heuristic()?;
        let changed={let mut fields=self.fields.lock().unwrap_or_else(|error|error.into_inner());
            if fields.text_direction==Some(direction){false}else{
                fields.text_direction=Some(direction);fields.layout.is_some()
            }
        };
        if changed{self.check_for_relayout()?;}Ok(())
    }
    unsafe fn visibility_aggregated_super(&self,visible:bool)->Result<(),CallbackFailure>{
        self.view.on_visibility_aggregated_super(self,visible)?;
        self.start_stop_marquee(visible)
    }
}

impl crate::native_view::TextViewSuperclass for TextView{
    fn text_view_owner(&self) -> &TextView { self }
    fn text_accessibility_class_name(&self) -> &'static [u16] {
        self.parent_methods.accessibility_class_name()
    }
    unsafe fn text_focus_rect(&self, read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<[i32; 4], CallbackFailure> {
        unsafe { self.read_focused_rect(read) }
    }
    fn current_text_color_super(&self)->u32{
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_text_color
    }
    unsafe fn extended_padding_top_super(&self,read:&crate::native_view::ViewReadLoan<'_>)->Result<i32,CallbackFailure>{self.extended_padding(false,read)}
    unsafe fn horizontal_fading_edges(&self, read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<([i32; 4], Option<[f32; 2]>), CallbackFailure> {
        Ok((self.marquee_fade_bounds(read)?, self.marquee_fade_distances()?))
    }
    unsafe fn set_text_shadow_layer(&self,radius:f32,dx:f32,dy:f32,color:u32)->Result<(),CallbackFailure>{
        self.set_shadow_layer(radius,dx,dy,color)
    }
    fn autofill_is_edit_text(&self) -> bool { self.parent_methods.is_edit_text() }
    fn autofill_min_lines(&self) -> i32 { self.min_lines() }
    fn autofill_ime_options(&self) -> i32 { self.editor().map_or(0, |editor| editor.ime_options()) }
    fn autofill_text_is_empty(&self) -> Result<bool, CallbackFailure> { Ok(self.text()?.text().len()? == 0) }
    unsafe fn set_text_sequence_super(&self,value:Option<crate::native_spannable::TextLease>,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{self.set_text_value(value,read)}
    unsafe fn verify_text_drawable_super(&self, who: *const std::ffi::c_void) -> Result<bool, CallbackFailure> {
        self.parent_methods.verify_drawable(self, who)
    }
    fn text_colors_super(&self)->Option<ColorStateList>{self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).text_color.clone()}
    fn line_count_super(&self,_read:&crate::native_view::ViewReadLoan<'_>)->Result<i32,CallbackFailure>{
        let layout = self.read_fields(|fields| fields.layout.clone());
        match layout { Some(layout) => crate::native_text_layout::LayoutRead::new(&layout).with(|layout| layout.line_count()), None => Ok(0) }
    }
    fn input_type_super(&self)->i32{self.editor().map_or(0,|editor|editor.input_type())}
    unsafe fn set_input_type_super(&self,value:i32,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{self.set_input_type_public(value,read)}
    fn is_button(&self)->bool{self.parent_methods.is_button()}
    unsafe fn attached_text_super(&self,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{self.on_attached_to_window(read)}
    unsafe fn rtl_text_super(&self,direction:i32)->Result<(),CallbackFailure>{self.rtl_properties_changed_super(direction)}
    fn original_text_super(&self, hint: bool, read: &crate::native_view::ViewReadLoan<'_>) -> Result<Option<crate::native_spannable::TextLease>, CallbackFailure> {
        if hint {
            self.hint_in_read(read)
        } else { self.text_in_read(read).map(Some) }
    }
    unsafe fn set_text_hint_super(&self, hint: Option<crate::native_spannable::TextLease>, read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.set_hint_value(hint, read)
    }
    unsafe fn set_editor_action_super(&self, listener: Option<&listener_abi::EditorActionInput>, read: &crate::native_view::ViewReadLoan<'_>)
        -> Result<(), CallbackFailure> { self.set_editor_action_listener(listener, read) }
    unsafe fn layout_text_super(&self, _changed: bool, _bounds: [i32; 4], read: &crate::native_view::ViewReadLoan<'_>) -> Result<(), CallbackFailure> {
        self.layout_text(read)
    }
    unsafe fn change_text_watcher_super(&self, value: Option<&listener_abi::TextWatcherInput>, add: bool)
        -> Result<(), CallbackFailure> { self.change_text_watcher(value, add) }
    fn has_owner_bound_text_callbacks(&self) -> bool {
        let listeners = self.listeners.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        listeners
            .as_ref().is_some_and(|list| list.has_listener())
            || self.editor().and_then(|editor| editor.input_content_type())
                .is_some_and(|content| content.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .on_editor_action_listener.is_some())
    }
    unsafe fn on_text_scroll_changed(&self, position: [i32; 2], old: [i32; 2]) -> Result<(), CallbackFailure> {
        self.view.on_constructor_scroll_changed(position, old)?;
        if let Some(editor) = self.editor() { editor.on_scroll_changed()?; }
        Ok(())
    }
    unsafe fn set_text_single_line(&self,value:bool,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{self.set_single_line(value,read)}
    fn set_text_max_lines(&self,value:i32)->Result<(),CallbackFailure>{self.set_max_lines(value)}
    fn text_string_super(&self)->Result<Arc<Vec<u16>>,CallbackFailure>{
        let text=self.text()?;
        text.text().string_value()
    }
    unsafe fn set_text_letter_spacing(&self,value:f32)->Result<(),CallbackFailure>{self.set_letter_spacing(value)}
    unsafe fn visibility_text_super(&self,visible:bool)->Result<(),CallbackFailure>{self.visibility_aggregated_super(visible)}
    fn text_compound_drawable_padding(&self)->i32{self.compound_drawable_padding()}
    fn text_paint_super(&self)->(*mut std::ffi::c_void,Reference){sdk::text_paint_reference(self.text_paint())}
    unsafe fn measure_text_super(&self,width:i32,height:i32,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{
        self.on_measure(width,height,read)
    }
    unsafe fn draw_text_super(&self,canvas:&crate::native_view::DrawingCanvas<'_>,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{
        self.on_draw(canvas,read)
    }
    fn create_text_state_super(&self,extra:i32)->Result<Option<crate::native_view::DrawableState>,CallbackFailure>{
        self.create_drawable_state(extra)
    }
    unsafe fn set_text_compound_super(&self,values:[Option<crate::native_view::DrawableReference>;4],relative:bool)
        ->Result<(),CallbackFailure>{
        if relative{self.set_compound_drawables_relative(values)}else{self.set_compound_drawables(values)}
    }
    fn set_text_compound_padding(&self,padding:i32)->Result<(),CallbackFailure>{self.set_compound_drawable_padding(padding)}
    unsafe fn set_text_size_super(&self,unit:i32,size:f32)->Result<(),CallbackFailure>{self.set_text_size(unit,size)}
    unsafe fn set_text_appearance_super(&self,resource:i32,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{self.set_text_appearance(resource,read)}
    unsafe fn set_text_plain(&self,text:Option<&[u16]>,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{
        let text=text.map(|text|crate::native_spannable::PlainText::from_owned(text.to_vec()).rooted());
        self.set_text_value(text,read)
    }
    fn set_text_color_super(&self,color:Option<ColorStateList>,read:&crate::native_view::ViewReadLoan<'_>)->Result<(),CallbackFailure>{
        self.set_text_color_list_super(color,read)
    }
    unsafe fn set_text_ellipsize(&self,method:Option<crate::native_spannable::TruncateAt>)->Result<(),CallbackFailure>{
        self.set_ellipsize(method)
    }
}

struct Appearance {
    highlight: u32, search_color: u32, focused_search_color: u32,
    text_color: Option<ColorStateList>, hint_color: Option<ColorStateList>, link_color: Option<ColorStateList>,
    text_size: i32, text_size_unit: i32, family: Option<Arc<Vec<u16>>>, font: Option<Typeface>,
    family_explicit: bool, typeface_index: i32, style: i32, weight: i32,
    locales: Option<native_locale_list_client::LocaleList>, all_caps: bool,
    shadow_color: u32, shadow_dx: f32, shadow_dy: f32, shadow_radius: f32,
    elegant: Option<bool>, fallback_line_spacing: Option<bool>, letter_spacing: Option<f32>,
    font_features: Option<Arc<Vec<u16>>>, font_variations: Option<Arc<Vec<u16>>>,
    line_break_style: Option<i32>, line_break_word_style: Option<i32>,
}
impl Appearance {
    fn new() -> Self {
        let mut appearance = Self::empty();
        appearance.text_color = Some(ColorStateList::value_of(0xff00_0000));
        appearance.text_size = 15;
        appearance
    }
    fn empty() -> Self {
        Self { highlight: 0, search_color: 0, focused_search_color: 0,
            text_color: None, hint_color: None, link_color: None,
            text_size: -1, text_size_unit: -1, family: None, font: None,
            family_explicit: false, typeface_index: -1, style: 0, weight: -1,
            locales: None, all_caps: false, shadow_color: 0, shadow_dx: 0.0, shadow_dy: 0.0,
            shadow_radius: 0.0, elegant: None, fallback_line_spacing: None, letter_spacing: None,
            font_features: None, font_variations: None, line_break_style: None, line_break_word_style: None }
    }
    fn read(&mut self, widget: &TextView, context: &dyn ViewContext, array: &ThemedTypedArray, style_array: bool)
        -> Result<(), CallbackFailure> {
        for offset in 0..array.get_index_count()? {
            let attribute = array.get_index(offset)?;
            let index = if style_array { match appearance_index(attribute) {
                Some(index) => index, None => continue } } else { attribute };
            match index {
                r::TEXTAPPEARANCE_TEXTCOLOR => self.text_color = array.get_color_state_list(attribute)?,
                r::TEXTAPPEARANCE_TEXTCOLORHINT => self.hint_color = array.get_color_state_list(attribute)?,
                r::TEXTAPPEARANCE_TEXTCOLORLINK => self.link_color = array.get_color_state_list(attribute)?,
                r::TEXTAPPEARANCE_TEXTCOLORHIGHLIGHT => self.highlight =
                    array.get_color(attribute, self.highlight as i32)? as u32,
                r::TEXTAPPEARANCE_SEARCHRESULTHIGHLIGHTCOLOR => self.search_color =
                    array.get_color(attribute, self.search_color as i32)? as u32,
                r::TEXTAPPEARANCE_FOCUSEDSEARCHRESULTHIGHLIGHTCOLOR => self.focused_search_color =
                    array.get_color(attribute, self.focused_search_color as i32)? as u32,
                r::TEXTAPPEARANCE_TEXTSIZE => {
                    self.text_size = array.get_dimension_pixel_size(attribute, self.text_size)?;
                    self.text_size_unit = array.peek_value_complex_unit(attribute)?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                }
                r::TEXTAPPEARANCE_TYPEFACE => {
                    self.typeface_index = array.get_int(attribute, self.typeface_index)?;
                    if self.typeface_index != -1 && !self.family_explicit { self.family = None; }
                }
                r::TEXTAPPEARANCE_FONTFAMILY => {
                    if !context.is_restricted()? && context.can_load_unsafe_resources()? {
                        match array.get_font(attribute) { Ok(font) => self.font = font,
                            Err(error) if error.is_expected() => {},
                            Err(error) => return Err(error.into_callback_failure()) }
                    }
                    if self.font.is_none() { self.family = array.get_string_units_classified(attribute)?.map(Arc::new); }
                    self.family_explicit = true;
                }
                r::TEXTAPPEARANCE_TEXTSTYLE => self.style = array.get_int(attribute, self.style)?,
                r::TEXTAPPEARANCE_TEXTFONTWEIGHT => self.weight = array.get_int(attribute, self.weight)?,
                r::TEXTAPPEARANCE_TEXTLOCALE => {
                    if let Some(locale_string) = array.get_string_units_classified(attribute)? {
                        let locales = native_locale_list_client::LocaleList::for_language_tags_utf16(Some(&locale_string))?;
                        if !locales.is_empty() { self.locales = Some(locales); }
                    }
                }
                r::TEXTAPPEARANCE_TEXTALLCAPS => self.all_caps = array.get_boolean_classified(attribute, self.all_caps)?,
                r::TEXTAPPEARANCE_SHADOWCOLOR => self.shadow_color = array.get_int(attribute, self.shadow_color as i32)? as u32,
                r::TEXTAPPEARANCE_SHADOWDX => self.shadow_dx = array.get_float_classified(attribute, self.shadow_dx)?,
                r::TEXTAPPEARANCE_SHADOWDY => self.shadow_dy = array.get_float_classified(attribute, self.shadow_dy)?,
                r::TEXTAPPEARANCE_SHADOWRADIUS => self.shadow_radius = array.get_float_classified(attribute, self.shadow_radius)?,
                r::TEXTAPPEARANCE_ELEGANTTEXTHEIGHT => self.elegant = Some(array.get_boolean_classified(attribute, self.elegant.unwrap_or(false))?),
                r::TEXTAPPEARANCE_FALLBACKLINESPACING => self.fallback_line_spacing = Some(array.get_boolean_classified(attribute,
                    self.fallback_line_spacing.unwrap_or(false))?),
                r::TEXTAPPEARANCE_LETTERSPACING => self.letter_spacing = Some(array.get_float_classified(attribute, self.letter_spacing.unwrap_or(0.0))?),
                r::TEXTAPPEARANCE_FONTFEATURESETTINGS => self.font_features = array.get_string_units_classified(attribute)?.map(Arc::new),
                r::TEXTAPPEARANCE_FONTVARIATIONSETTINGS => self.font_variations = array.get_string_units_classified(attribute)?.map(Arc::new),
                r::TEXTAPPEARANCE_LINEBREAKSTYLE => self.line_break_style = Some(array.get_int(attribute, self.line_break_style.unwrap_or(0))?),
                r::TEXTAPPEARANCE_LINEBREAKWORDSTYLE => {
                    widget.fields.lock().unwrap_or_else(|e| e.into_inner()).user_line_break_word_style = true;
                    self.line_break_word_style = Some(array.get_int(attribute, self.line_break_word_style.unwrap_or(0))?);
                }
                _ => {},
            }
        }
        Ok(())
    }
}

fn appearance_index(attribute: usize) -> Option<usize> {
    // Same compiled attr identity used by the original sAppearanceValues mapping.
    // No style values or Theme state are reconstructed from the index numbers.
    let attr = *r::TEXTVIEW.get(attribute)?;
    r::TEXTAPPEARANCE.iter().position(|candidate| *candidate == attr)
}
fn styled_array(theme: &native_system_resources_client::Theme,
    parser: Option<&mut XmlResourceParser>, attributes: &[u32], style: [u32; 2])
    -> Result<ThemedTypedArray, CallbackFailure> {
    match parser {
        Some(parser) => theme.obtain_styled_attributes_xml_classified(parser, attributes, style[0], style[1]),
        None => theme.obtain_styled_attributes_null_classified(attributes, style[0], style[1]),
    }
}
fn resource_failure(mut error: native_resources_read_abi::ResourceReadError) -> CallbackFailure {
    match error.original.take() { Some(original) => native_binder_failure_sdk::status_to_callback_failure(
        binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => CallbackFailure::new(error) }
}
fn unpaired(operation: &'static str) -> CallbackFailure {
    CallbackFailure::new(Unpaired(std::borrow::Cow::Borrowed(operation)))
}
#[derive(Debug)]
struct Unpaired(std::borrow::Cow<'static, str>);
impl std::fmt::Display for Unpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "original {} is not paired", self.0)
    }
}
impl std::error::Error for Unpaired {}

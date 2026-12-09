// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/MenuDialogHelper.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original AlertController selected custom-panel/title path, inside the Framework owner.
use native_application_abi::Reference;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use crate::native_context_theme_wrapper_window::WindowThemeContext;
use crate::native_adapter::{ItemClickListener, ListAdapter};
use crate::native_dialog::{DialogBinding, DialogReference};
use crate::native_layout_inflater::LayoutInflaterReference;
use native_handler_runtime::{CallbackFailure, Handler};
use crate::native_phone_window::PhoneWindow;
use crate::native_spannable::TextRef;
use crate::native_view::{ComponentFieldSource, ConstructorResources, DrawableReference, ViewBinding, ViewContext, ViewReference};
use std::{rc::Rc, sync::{Arc, Mutex, Weak}};
pub(crate) mod resources { include!(concat!(env!("OUT_DIR"), "/alert_controller_ids.rs")); }
use resources as r;

#[derive(Clone)]
struct ListContent {
    /// Original dialog list / inward member / content installation / AlertController drop.
    view: ViewBinding,
    /// Original caller adapter / strong / delayed ListView.setAdapter / AlertController drop.
    adapter: Arc<dyn ListAdapter>,
    checked: i32,
}

struct Fields {
    title: Option<TextRef>,
    message: Option<TextRef>,
    custom_view: Option<ViewBinding>, custom_layout: u32,
    title_view: Option<ViewBinding>, message_view: Option<ViewBinding>, icon_view: Option<ViewBinding>,
    scroll_view: Option<ViewBinding>, list: Option<ListContent>, custom_title: Option<ViewBinding>,
    icon: Option<DrawableReference>,
    buttons: [Option<ViewBinding>; 3], button_text: [Option<TextRef>; 3],
    button_messages: [Option<native_message_client::Message>; 3],
    handler: Option<Handler>,
}
enum Store { TitleView(Option<ViewBinding>), MessageView(Option<ViewBinding>),
    IconView(Option<ViewBinding>), ScrollView(Option<ViewBinding>), Button(usize, ViewBinding) }
impl Store {
    fn replace(self, fields: &mut Fields) -> Option<ViewBinding> {
        match self {
            Self::TitleView(value) => std::mem::replace(&mut fields.title_view, value),
            Self::MessageView(value) => std::mem::replace(&mut fields.message_view, value),
            Self::IconView(value) => std::mem::replace(&mut fields.icon_view, value),
            Self::ScrollView(value) => std::mem::replace(&mut fields.scroll_view, value),
            Self::Button(index, value) => fields.buttons[index].replace(value),
        }
    }
}
/// Actual controller of the same AlertDialog. UI fields remain in this owner;
/// only their constructor-issued metadata can be admitted off its UiThread.
pub struct AlertController {
    context: Arc<WindowThemeContext>, phone: Rc<PhoneWindow>, dialog: DialogBinding,
    button_listener: Arc<dyn crate::native_view::OnClickListener>, fields: Arc<Mutex<Fields>>,
    layout: u32, button_side_layout: u32, button_panel_layout_hint: i32,
    list_layout: u32, _multi_choice_layout: u32, _single_choice_layout: u32, _list_item_layout: u32,
    show_title: bool,
}
impl AlertController {
    /// Original create/constructor selected by the actual AlertDialog Theme.
    /// # Safety
    /// Same original Dialog/Context/Window UiThread and full source through callbacks.
    pub unsafe fn create(context: Arc<WindowThemeContext>, phone: Rc<PhoneWindow>,
        reference: &DialogReference) -> Result<Rc<Self>, CallbackFailure> {
        let theme = crate::native_view::ViewContext::view_theme(context.as_ref())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut a = theme.obtain_styled_attributes_null_classified(&r::ALERTDIALOG,
            r::ALERT_DIALOG_STYLE, r::THEME_DEVICEDEFAULT_SETTINGS)?;
        let controller_type = a.get_int(r::ALERTDIALOG_CONTROLLERTYPE, 0)?;
        a.recycle_classified()?;
        if controller_type == 1 { return Err(unpaired("selected MicroAlertController")); }
        // Original instance initializer's one mButtonHandler listener precedes
        // the body. It reads the SAME later-assigned mHandler field when invoked.
        let binding = reference.inward_binding();
        let fields = Arc::new(Mutex::new(Fields { title: None, message: None, custom_view: None, custom_layout: 0,
            title_view: None, message_view: None, icon_view: None, scroll_view: None, list: None,
            custom_title: None, icon: None, buttons: [None, None, None], button_text: [None, None, None],
            button_messages: [None, None, None], handler: None }));
        let button_listener: Arc<dyn crate::native_view::OnClickListener> = Arc::new(ButtonClick {
            fields: Arc::downgrade(&fields), dialog: binding.clone() });
        // Actual ButtonHandler identity is constructed before the original styled reads.
        let raw = crate::native_handler_runtime_owner::new_current_rust_message_handler(false,
            Some(Arc::new(ButtonDispatcher { _dialog: binding.clone() })))
            .map_err(|failure| CallbackFailure::from_owned_handle(failure))?;
        let handler = Handler::from_owned_native_handle(raw);
        fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).handler = Some(handler);
        let theme = crate::native_view::ViewContext::view_theme(context.as_ref())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut a = theme.obtain_styled_attributes_null_classified(&r::ALERTDIALOG, r::ALERT_DIALOG_STYLE, 0)?;
        let layout = resource_id(&a, r::ALERTDIALOG_LAYOUT, r::ALERT_DIALOG_LAYOUT)?;
        let button_side = resource_id(&a, r::ALERTDIALOG_BUTTONPANELSIDELAYOUT, 0)?;
        let list = resource_id(&a, r::ALERTDIALOG_LISTLAYOUT, r::SELECT_DIALOG_LAYOUT)?;
        let multi = resource_id(&a, r::ALERTDIALOG_MULTICHOICEITEMLAYOUT, r::SELECT_DIALOG_MULTICHOICE)?;
        let single = resource_id(&a, r::ALERTDIALOG_SINGLECHOICEITEMLAYOUT, r::SELECT_DIALOG_SINGLECHOICE)?;
        let item = resource_id(&a, r::ALERTDIALOG_LISTITEMLAYOUT, r::SELECT_DIALOG_ITEM)?;
        let show_title = a.get_boolean_classified(r::ALERTDIALOG_SHOWTITLE, true)?;
        a.recycle_classified()?;
        phone.request_feature(1)?;
        Ok(Rc::new(Self { context, phone, dialog: binding, button_listener,
            fields, layout, button_side_layout: button_side,
            button_panel_layout_hint: 0, list_layout: list, _multi_choice_layout: multi,
            _single_choice_layout: single, _list_item_layout: item, show_title }))
    }
    fn store(&self, store: Store) -> Result<(), CallbackFailure> {
        let old = store.replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(old);
        Ok(())
    }
    /// Original controller setTitle stores before updating its live TextView/Window.
    /// # Safety
    /// Same actual UI receiver and complete Dialog source through all callbacks.
    pub unsafe fn set_title(&self, title: Option<TextRef>, units: Option<&[u16]>) -> Result<(), CallbackFailure> {
        let old = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut fields.title, title.clone())
        };
        drop(old);
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).title_view.clone();
        if let Some(view) = view { set_text(&view.rooted()?, title.clone())?; }
        self.phone.set_title(units)
    }

    pub(crate) unsafe fn prepare_list(&self, adapter: Arc<dyn ListAdapter>, click: Arc<dyn ItemClickListener>,
        selected: Option<i32>) -> Result<(), CallbackFailure> {
        let inflater = unsafe { self.context.layout_inflater_reference()? };
        let inflater = unsafe { LayoutInflaterReference::from_borrowed_reference(&inflater) }
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let view = unsafe { inflater.inflate(self.list_layout, None, false, &ConstructorResources::framework())? };
        let allocation = view.allocation()?;
        let list = allocation.list_view_superclass().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        unsafe { list.prepare_alert_list(click, selected.is_some())? };
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).list.replace(
            ListContent { view: view.inward_binding(), adapter, checked: selected.unwrap_or(-1) });
        drop(previous);
        Ok(())
    }

    pub(crate) fn prepare_header(&self, custom: Option<ViewBinding>, icon: Option<DrawableReference>) {
        let previous = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (std::mem::replace(&mut fields.custom_title, custom), std::mem::replace(&mut fields.icon, icon))
        };
        drop(previous);
    }

    pub(crate) fn list_view(&self) -> Result<Option<ViewReference>, CallbackFailure> {
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .list.as_ref().map(|list| list.view.clone());
        view.as_ref().map(ViewBinding::rooted).transpose()
    }
    /// Original Window.setContentView(resourceId), then full selected setupView.
    /// # Safety
    /// Same original UiThread, parser/factories and Dialog/component source.
    pub unsafe fn install_content(&self) -> Result<(), CallbackFailure> {
        let layout = if self.button_side_layout != 0 && self.button_panel_layout_hint == 1 {
            self.button_side_layout
        } else { self.layout };
        self.phone.set_content_view_resource(layout)?;
        self.setup_view()
    }
    unsafe fn window_find(&self, id: u32) -> Result<Option<ViewReference>, CallbackFailure> {
        self.dialog.rooted()?.borrow_on_owner().find_view_by_id(id as i32)
    }
    unsafe fn setup_view(&self) -> Result<(), CallbackFailure> {
        let parent = required(self.window_find(r::PARENT_PANEL)?)?;
        let default_top = find(&parent, r::TOP_PANEL)?;
        let default_content = find(&parent, r::CONTENT_PANEL)?;
        let default_button = find(&parent, r::BUTTON_PANEL)?;
        let custom = required(find(&parent, r::CUSTOM_PANEL)?)?;
        self.setup_custom_content(&custom)?;
        let custom_top = find(&custom, r::TOP_PANEL)?;
        let custom_content = find(&custom, r::CONTENT_PANEL)?;
        let custom_button = find(&custom, r::BUTTON_PANEL)?;
        let top = resolve_panel(custom_top, default_top)?;
        let content = resolve_panel(custom_content, default_content)?;
        let buttons = resolve_panel(custom_button, default_button)?;
        self.setup_content(&content)?;
        self.setup_buttons(&buttons)?;
        self.setup_title(&top)?;
        let has_custom = custom.view().visibility() != 8;
        let has_top = top.view().visibility() != 8;
        let has_buttons = buttons.view().visibility() != 8;
        if !parent.view().is_in_touch_mode()? {
            let panel = if has_custom { &custom } else { &content };
            if !panel.allocation()?.request_focus(130, None)? {
                let button_fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).buttons.clone();
                for button in button_fields.into_iter().flatten() {
                    let button = button.rooted()?;
                    if button.view().visibility() == 0 { button.allocation()?.request_focus(130, None)?; break; }
                }
            }
        }
        if !has_buttons {
            if let Some(spacer) = find(&content, r::TEXT_SPACER_NO_BUTTONS)? { spacer.view().set_visibility(0)?; }
            self.phone.window().set_close_on_touch_outside_if_not_set(true);
        }
        if has_top {
            let scroll = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scroll_view.clone();
            if let Some(scroll) = scroll { group(&scroll.rooted()?)?.set_clip_to_padding(true)?; }
            let (message, list) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                (fields.message.is_some(), fields.list.is_some())
            };
            let divider = if message || list || has_custom {
                let mut divider = if !has_custom { find(&top, r::TITLE_DIVIDER_NO_CUSTOM)? } else { None };
                if divider.is_none() { divider = find(&top, r::TITLE_DIVIDER)?; }
                divider
            } else { find(&top, r::TITLE_DIVIDER_TOP)? };
            if let Some(divider) = divider { divider.view().set_visibility(0)?; }
        } else if let Some(spacer) = find(&content, r::TEXT_SPACER_NO_TITLE)? { spacer.view().set_visibility(0)?; }
        let list = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).list.clone();
        if let Some(list) = &list {
            let allocation = list.view.rooted()?.allocation()?;
            let list = allocation.list_view_superclass().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            unsafe { list.set_alert_decor(has_top, has_buttons)? };
        }
        if !has_custom {
            let target = list.as_ref().map(|list| list.view.clone()).or_else(|| {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scroll_view.clone()
            });
            if let Some(target) = target {
                target.rooted()?.view().set_scroll_indicators(if has_top { 1 } else { 0 } | if has_buttons { 2 } else { 0 }, 3)?;
            }
        }
        let theme = crate::native_view::ViewContext::view_theme(self.context.as_ref())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut a = theme.obtain_styled_attributes_null_classified(&r::ALERTDIALOG, r::ALERT_DIALOG_STYLE, 0)?;
        self.set_background(&mut a, [&top, &content, &custom, &buttons], [has_top, has_custom, has_buttons])?;
        if let Some(list) = list {
            let offset = if list.checked < 0 { 0 } else { a.get_dimension_pixel_size(r::ALERTDIALOG_SELECTIONSCROLLOFFSET, 0)? };
            let allocation = list.view.rooted()?.allocation()?;
            let widget = allocation.list_view_superclass().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            widget.set_alert_adapter(list.adapter, list.checked, offset)?;
        }
        a.recycle_classified()
    }
    unsafe fn setup_custom_content(&self, custom: &ViewReference) -> Result<(), CallbackFailure> {
        let (view, layout) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.custom_view.clone(), fields.custom_layout)
        };
        if view.is_some() || layout != 0 { return Err(unpaired("AlertController positive preinstalled custom content")); }
        self.phone.window().set_flags(0x20000, 0x20000)?;
        custom.view().set_visibility(8)
    }
    unsafe fn setup_content(&self, content: &ViewReference) -> Result<(), CallbackFailure> {
        let scroll = find(content, r::SCROLL_VIEW)?;
        if let Some(scroll) = &scroll {
            if scroll.allocation()?.scroll_view_superclass().is_none() { return Err(unpaired("Alert content is not its original ScrollView")); }
        }
        self.store(Store::ScrollView(scroll.as_ref().map(ViewReference::inward_binding)))?;
        required(scroll.clone())?.view().set_focusable(0)?;
        let message = find(content, r::MESSAGE)?;
        self.store(Store::MessageView(message.as_ref().map(ViewReference::inward_binding)))?;
        let Some(message) = message else { return Ok(()); };
        let text = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).message.clone();
        if let Some(text) = text { set_text(&message, Some(text))?; }
        else {
            message.view().set_visibility(8)?;
            let scroll=required(scroll)?;
            group(&scroll)?.remove_view(Some(message.allocation()?),Some(&scroll),Some(&message))?;
            let list = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).list.clone();
            if let Some(list) = list {
                let parent = scroll.view().parent()?.and_then(|parent| parent.inherited_group())
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let index = parent.index_of_child(&scroll.allocation()?);
                unsafe { parent.remove_view_at(index, None)? };
                let list = list.view.rooted()?;
                unsafe { parent.add_view(Some(list.allocation()?), index, Arc::new(crate::native_view::LayoutParams::new(-1, -1)))? };
            } else {
                content.view().set_visibility(8)?;
            }
        }
        Ok(())
    }
    unsafe fn setup_buttons(&self, panel: &ViewReference) -> Result<(), CallbackFailure> {
        let listener = self.button_listener.clone();
        let mut which = 0;
        for (index, id) in [r::BUTTON1, r::BUTTON2, r::BUTTON3].into_iter().enumerate() {
            let button = required(find(panel, id)?)?;
            require_text(&button)?;
            self.store(Store::Button(index, button.inward_binding()))?;
            button.view().set_click_listener(Some(listener.clone()))?;
            let text = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).button_text[index].clone();
            if text_empty(&text)? { button.view().set_visibility(8)?; }
            else { set_text(&button, text)?; button.view().set_visibility(0)?; which |= 1 << index; }
        }
        let theme = crate::native_view::ViewContext::view_theme(self.context.as_ref())?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let value = native_framework_resources::AssetManagerValue::default();
        crate::native_system_resources::resolve_theme_attribute(&theme, r::ALERT_DIALOG_CENTER_BUTTONS, &value, true)?;
        let center = value.with_fields(|fields| fields.data != 0);
        if center && matches!(which, 1 | 2 | 4) { return Err(unpaired("AlertController selected single standard-button center layout")); }
        if which == 0 { panel.view().set_visibility(8)?; }
        Ok(())
    }
    unsafe fn setup_title(&self, panel: &ViewReference) -> Result<(), CallbackFailure> {
        let custom = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).custom_title.clone();
        if let Some(custom) = custom.filter(|_| self.show_title) {
            let view = custom.rooted()?;
            unsafe { group(panel)?.add_view(Some(view.allocation()?), 0, Arc::new(crate::native_view::LayoutParams::new(-1, -2)))? };
            return unsafe { required(self.window_find(r::TITLE_TEMPLATE)?)?.view().set_visibility(8) };
        }
        let icon = self.window_find(r::ICON)?;
        self.store(Store::IconView(icon.as_ref().map(ViewReference::inward_binding)))?;
        let title = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).title.clone();
        if !text_empty(&title)? && self.show_title {
            let view = self.window_find(r::ALERT_TITLE)?;
            self.store(Store::TitleView(view.as_ref().map(ViewReference::inward_binding)))?;
            let view = required(view)?;
            set_text(&view, title)?;
            let icon = required(icon)?;
            let drawable = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).icon.clone();
            if let Some(drawable) = drawable {
                let allocation = icon.allocation()?;
                let image = allocation.image_view_superclass().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
                unsafe { image.set_image_drawable_super(Some(drawable))? };
            } else {
                view.view().set_padding(icon.view().resolved_padding()?)?;
                icon.view().set_visibility(8)?;
            }
        } else {
            required(self.window_find(r::TITLE_TEMPLATE)?)?.view().set_visibility(8)?;
            required(icon)?.view().set_visibility(8)?;
            panel.view().set_visibility(8)?;
        }
        Ok(())
    }
    unsafe fn set_background(&self, a: &mut native_system_resources_client::ThemedTypedArray,
        panels: [&ViewReference; 4], flags: [bool; 3]) -> Result<(), CallbackFailure> {
        let [has_title, has_custom, has_buttons] = flags;
        let defaults = a.get_boolean_classified(r::ALERTDIALOG_NEEDSDEFAULTBACKGROUNDS, true)?;
        let mut full_dark = if defaults { r::POPUP_FULL_DARK } else { 0 };
        let mut top_dark = if defaults { r::POPUP_TOP_DARK } else { 0 };
        let mut center_dark = if defaults { r::POPUP_CENTER_DARK } else { 0 };
        let mut bottom_dark = if defaults { r::POPUP_BOTTOM_DARK } else { 0 };
        let mut full_bright = if defaults { r::POPUP_FULL_BRIGHT } else { 0 };
        let mut top_bright = if defaults { r::POPUP_TOP_BRIGHT } else { 0 };
        let mut center_bright = if defaults { r::POPUP_CENTER_BRIGHT } else { 0 };
        let mut bottom_bright = if defaults { r::POPUP_BOTTOM_BRIGHT } else { 0 };
        let mut bottom_medium = if defaults { r::POPUP_BOTTOM_MEDIUM } else { 0 };
        top_bright = resource_id(a, r::ALERTDIALOG_TOPBRIGHT, top_bright)?;
        top_dark = resource_id(a, r::ALERTDIALOG_TOPDARK, top_dark)?;
        center_bright = resource_id(a, r::ALERTDIALOG_CENTERBRIGHT, center_bright)?;
        center_dark = resource_id(a, r::ALERTDIALOG_CENTERDARK, center_dark)?;
        let mut views = Vec::new();
        if has_title { views.push((panels[0], false)); }
        if panels[1].view().visibility() != 8 {
            let list = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).list.is_some();
            views.push((panels[1], list));
        }
        if has_custom { views.push((panels[2], false)); }
        if has_buttons { views.push((panels[3], true)); }
        let mut last: Option<(&ViewReference, bool)> = None;
        let mut set = false;
        for (view, light) in views {
            if let Some((last, last_light)) = last {
                let resource = if !set { if last_light { top_bright } else { top_dark } }
                    else if last_light { center_bright } else { center_dark };
                last.view().set_background_resource(resource)?;
                set = true;
            }
            last = Some((view, light));
        }
        if let Some((last, light)) = last {
            let resource = if set {
                bottom_bright = resource_id(a, r::ALERTDIALOG_BOTTOMBRIGHT, bottom_bright)?;
                bottom_medium = resource_id(a, r::ALERTDIALOG_BOTTOMMEDIUM, bottom_medium)?;
                bottom_dark = resource_id(a, r::ALERTDIALOG_BOTTOMDARK, bottom_dark)?;
                if light { if has_buttons { bottom_medium } else { bottom_bright } } else { bottom_dark }
            } else {
                full_bright = resource_id(a, r::ALERTDIALOG_FULLBRIGHT, full_bright)?;
                full_dark = resource_id(a, r::ALERTDIALOG_FULLDARK, full_dark)?;
                if light { full_bright } else { full_dark }
            };
            last.view().set_background_resource(resource)?;
        }
        Ok(())
    }
    /// Original Alert key override delegates to its actual ScrollView, including null.
    /// # Safety
    /// Same actual UI owner/event/source; inherited Dialog fallback stays with AlertDialog.
    pub unsafe fn on_key(&self, event: &crate::native_key_event::KeyEvent) -> Result<bool, CallbackFailure> {
        let scroll = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).scroll_view.clone();
        let Some(scroll) = scroll else { return Ok(false); };
        let scroll = scroll.rooted()?;
        let allocation = scroll.allocation()?;
        allocation.scroll_view_superclass().ok_or_else(|| unpaired("Alert original ScrollView projection"))?
            .execute_key_event(event)
    }
}
fn resource_id(a: &native_system_resources_client::ThemedTypedArray, index: usize, fallback: u32)
    -> Result<u32, CallbackFailure> {
    // Java's signed int is the same resource-ID bit pattern at the native owner.
    a.get_resource_id_classified(index, fallback as i32).map(|value| value as u32)
}
fn unpaired(message: &'static str) -> CallbackFailure { CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message)) }
fn required(view: Option<ViewReference>) -> Result<ViewReference, CallbackFailure> { view.ok_or_else(native_throwable_sdk::null_pointer_failure) }
fn find(view: &ViewReference, id: u32) -> Result<Option<ViewReference>, CallbackFailure> { view.find_view_by_id(id as i32) }
fn group(view: &ViewReference) -> Result<Arc<crate::native_view::ViewGroup>, CallbackFailure> { view.allocation()?.inherited_group().ok_or_else(|| unpaired("Alert original ViewGroup panel")) }
fn require_text(view: &ViewReference) -> Result<(), CallbackFailure> {
    if view.allocation()?.text_view_superclass().is_none() { return Err(unpaired("Alert original TextView/Button projection")); }
    Ok(())
}
unsafe fn set_text(view: &ViewReference, text: Option<TextRef>) -> Result<(), CallbackFailure> {
    let allocation = view.allocation()?;
    // The actual producer is AlertDialog's PlainText title; message/button
    // text fields are still constructor-null. The owner factory validates
    // source-free input rather than admitting unknown PCO captures without data.
    let owner=allocation.text_view_superclass().ok_or_else(|| unpaired("Alert original TextView projection"))?;
    let text=text.map(|text| text.rooted());
    view.with_read(|read|owner.set_text_sequence_super(text,read))
}
fn text_empty(text: &Option<TextRef>) -> Result<bool, CallbackFailure> {
    text.as_ref().map_or(Ok(true), |text| text.text().len().map(|length| length == 0))
}
unsafe fn resolve_panel(custom: Option<ViewReference>, default: Option<ViewReference>) -> Result<ViewReference, CallbackFailure> {
    if custom.is_some() { return Err(unpaired("Alert selected custom panel override/ViewStub")); }
    let default = required(default)?;
    group(&default)?;
    Ok(default)
}
struct ButtonClick { fields: Weak<Mutex<Fields>>, dialog: DialogBinding }
impl crate::native_view::OnClickListener for ButtonClick {
    fn source_root(&self) -> Result<Option<Reference>, CallbackFailure> { self.dialog.root_independent() }
    unsafe fn on_click(&self, view: &ViewReference) -> Result<(), CallbackFailure> {
        let dialog = self.dialog.rooted()?;
        let fields = self.fields.upgrade().ok_or_else(|| unpaired("original AlertController lost its fields"))?;
        let (buttons, messages) = {
            let fields = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.buttons.clone(), fields.button_messages.clone())
        };
        for (index, button) in buttons.into_iter().enumerate() {
            if button.as_ref().map_or(false, |button| Arc::ptr_eq(button.inherited_view(), view.view())) && messages[index].is_some() {
                return Err(unpaired("Alert standard-button Message.obtain(copy) listener producer"));
            }
        }
        let message = native_message_client::Message::obtain();
        message.set_what(1);
        crate::native_message::set_rust_object(message.as_raw(), Some(Arc::new(dialog.clone())));
        let handler = fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).handler.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        message.send_to_handler_with_source(&handler, &dialog.source_reference()?)?;
        Ok(())
    }
}
struct ButtonDispatcher { _dialog: DialogBinding }
impl crate::native_handler_runtime_owner::RustMessageDispatcher for ButtonDispatcher {
    fn class_name(&self) -> &'static str { "com.android.internal.app.AlertController$ButtonHandler" }
    unsafe fn handle_message(&self, message: *const std::ffi::c_void) -> Result<(), crate::native_handler_runtime_owner::CallbackFailure> {
        let result = (|| {
            let message_view = native_message_client::Message::from_borrowed(message);
            match message_view.scalars().what {
                -3..=-1 => Err(unpaired("Alert ButtonHandler OnClickListener message producer")),
                1 => {
                    let object = crate::native_message::rust_object(message).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let dialog = object.as_any().downcast_ref::<DialogReference>()
                        .ok_or_else(|| unpaired("Alert ButtonHandler non-Dialog obj"))?;
                    dialog.dismiss()
                },
                _ => Ok(()),
            }
        })();
        result.map_err(|failure| crate::native_handler_runtime_owner::CallbackFailure::from_owned_runtime_handle(failure.into_owned_handle()))
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/view/MenuInflater.java
//   Copyright (C) 2006 The Android Open Source Project

//! android.view.MenuInflater's XML parser and per-menu group/item state.
use super::{item::ClickListener, provider::ActionProvider, r, sdk::declarations_sdk::DeclaredMenuOwner,
    MenuBuilder, MenuItem, Result};
use crate::{
    native_activity::ActivityCallbackBinding,
    native_framework_resources::{CompiledXmlEvent, CompiledXmlEventKind},
    native_spannable::TextRef,
    native_system_resources::{layout_for_resources, xml_attribute_set, XmlAttributes},
    native_view::ViewContext,
};
use native_color_state_list_client::ColorStateList;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ClassifiedXmlResourceError, XmlResourceParser};
use native_utf16::EncodeUtf16 as _;
use std::sync::{Arc, Mutex, PoisonError};

/// Context / original member / resources, theme and XML callback owner / inflater release.
/// Declaration / original member / finite APP lookup and factories / inflater release.
/// Click owner / original class and weak component / first resolved Context / inflater release.
pub(crate) struct MenuInflater {
    context: Arc<dyn ViewContext>,
    declared: Option<DeclaredMenuOwner>,
    click_owner: Mutex<Option<ResolvedOwner>>,
}

#[derive(Clone)]
struct ResolvedOwner {
    name: Arc<Vec<u16>>,
    activity: Option<ActivityCallbackBinding>,
}

struct Group {
    id: i32,
    category: i32,
    order: i32,
    checkable: i32,
    visible: bool,
    enabled: bool,
}

impl Default for Group {
    fn default() -> Self {
        Self {
            id: 0,
            category: 0,
            order: 0,
            checkable: 0,
            visible: true,
            enabled: true,
        }
    }
}

#[derive(Default)]
struct Item {
    id: i32,
    order: i32,
    title: Option<TextRef>,
    condensed: Option<TextRef>,
    icon: u32,
    icon_tint: Option<ColorStateList>,
    icon_mode: Option<i32>,
    alphabetic: (u16, i32),
    numeric: (u16, i32),
    checkable: i32,
    checked: bool,
    enabled: bool,
    visible: bool,
    show_as_action: i32,
    listener: Option<Vec<u16>>,
    action_layout: i32,
    action_class: Option<Vec<u16>>,
    provider: Option<Arc<ActionProvider>>,
    description: Option<TextRef>,
    tooltip: Option<TextRef>,
    added: bool,
}

impl MenuInflater {
    pub(crate) fn new(
        context: Arc<dyn ViewContext>,
        declared: Option<DeclaredMenuOwner>,
    ) -> Self {
        Self { context, declared, click_owner: Mutex::new(None) }
    }

    pub(crate) fn for_activity(context: Arc<dyn ViewContext>, activity: ActivityCallbackBinding) -> Self {
        Self::new(context, Some(DeclaredMenuOwner::Activity(activity)))
    }

    pub(super) fn activity_owner(&self) -> Option<&ActivityCallbackBinding> {
        self.declared.as_ref().and_then(DeclaredMenuOwner::activity)
    }

    pub(super) fn context(&self) -> &Arc<dyn ViewContext> {
        &self.context
    }

    /// # Safety
    /// The original Context, theme, declared owner and menu remain live on the UI Looper.
    pub(crate) unsafe fn inflate(&self, resource: u32, menu: Option<&MenuBuilder>) -> Result<()> {
        let resources = unsafe { self.context.view_resources()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut parser = layout_for_resources(&resources, resource)
            .map_err(|error| error.into_callback_failure())?;
        let mut cursor = unsafe { xml_attribute_set(&parser)? };
        let result = (|| {
            let root = loop {
                let event = unsafe { next(&mut cursor)? };
                if matches!(event.kind, CompiledXmlEventKind::EndDocument | CompiledXmlEventKind::StartTag) {
                    break event;
                }
            };
            if root.kind == CompiledXmlEventKind::EndDocument {
                return Err(runtime("Unexpected end of document"));
            }
            if root.name.as_deref() != Some("menu") {
                let name = root.name.as_deref().unwrap_or("null");
                return Err(runtime(&format!("Expecting menu, got {name}")));
            }
            unsafe { self.parse_menu(&mut parser, &mut cursor, menu) }
        })();
        unsafe { cursor.close(); }
        result
    }

    unsafe fn parse_menu(
        &self, parser: &mut XmlResourceParser, cursor: &mut XmlAttributes, menu: Option<&MenuBuilder>,
    ) -> Result<()> {
        use CompiledXmlEventKind::{EndDocument, EndTag, StartTag};

        let mut group = Group::default();
        let mut item = Item::default();
        let mut unknown: Option<String> = None;
        loop {
            let event = unsafe { next(cursor)? };
            match (event.kind, event.name.as_deref()) {
                (StartTag, _) if unknown.is_some() => {}
                (StartTag, Some("group")) => group = unsafe { self.read_group(parser)? },
                (StartTag, Some("item")) => {
                    item = unsafe { self.read_item(parser, &group, item.icon_mode)? }
                }
                (StartTag, Some("menu")) => {
                    let submenu = unsafe { self.add_submenu(menu, &group, &mut item)? };
                    unsafe { self.parse_menu(parser, cursor, Some(&submenu))? };
                }
                (StartTag, _) => unknown = event.name,
                (EndTag, name) if unknown.is_some() && unknown.as_deref() == name => unknown = None,
                (EndTag, Some("group")) => group = Group::default(),
                (EndTag, Some("item")) if !item.added => {
                    let provider_submenu = item
                        .provider
                        .as_ref()
                        .map_or(Ok(false), |provider| provider.has_submenu())?;
                    if provider_submenu {
                        unsafe {
                            self.add_submenu(menu, &group, &mut item)?;
                        }
                    } else {
                        item.added = true;
                        let menu = menu.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let entry = menu.add(group.id, item.id, item.order, item.title.clone())?;
                        unsafe {
                            self.set_item(&entry, &item)?;
                        }
                    }
                }
                (EndTag, Some("menu")) => {
                    // The original loop advances once even after recognizing the closing tag.
                    // A submenu consumes its parent's item end tag here on a well-formed menu.
                    unsafe { next(cursor)?; }
                    return Ok(());
                }
                (EndDocument, _) => return Err(runtime("Unexpected end of document")),
                _ => {}
            }
        }
    }

    unsafe fn add_submenu(
        &self,
        menu: Option<&MenuBuilder>,
        group: &Group,
        item: &mut Item,
    ) -> Result<Arc<MenuBuilder>> {
        item.added = true;
        let menu = menu.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let submenu =
            unsafe { menu.add_submenu(group.id, item.id, item.order, item.title.clone())? };
        let entry = submenu
            .parent_item()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { self.set_item(&entry, item)? };
        Ok(submenu)
    }

    unsafe fn read_group(&self, parser: &mut XmlResourceParser) -> Result<Group> {
        let theme = unsafe { self.context.view_theme()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes =
            theme.obtain_styled_attributes_xml_classified(parser, &r::MENUGROUP, 0, 0)?;
        let group = Group {
            id: attributes.get_resource_id_classified(r::MENUGROUP_ID, 0)?,
            category: attributes.get_int(r::MENUGROUP_MENUCATEGORY, 0)?,
            order: attributes.get_int(r::MENUGROUP_ORDERINCATEGORY, 0)?,
            checkable: attributes.get_int(r::MENUGROUP_CHECKABLEBEHAVIOR, 0)?,
            visible: attributes.get_boolean_classified(r::MENUGROUP_VISIBLE, true)?,
            enabled: attributes.get_boolean_classified(r::MENUGROUP_ENABLED, true)?,
        };
        attributes.recycle_classified()?;
        Ok(group)
    }

    unsafe fn read_item(
        &self,
        parser: &mut XmlResourceParser,
        group: &Group,
        previous_mode: Option<i32>,
    ) -> Result<Item> {
        let theme = unsafe { self.context.view_theme()? }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut attributes =
            theme.obtain_styled_attributes_xml_classified(parser, &r::MENUITEM, 0, 0)?;
        let text = |field| {
            unsafe { crate::native_system_resources::styled_text(&attributes, field) }
                .map(|value| value.map(|text| text.resident()))
        };
        let shortcut = |field| -> Result<u16> {
            match attributes.get_string_units_classified(field)? {
                Some(units) => units
                    .first()
                    .copied()
                    .ok_or_else(|| native_throwable_sdk::string_index_out_of_bounds_message(
                        Some(&"length=0; index=0".to_utf16_vec()),
                    )),
                None => Ok(0),
            }
        };
        let id = attributes.get_resource_id_classified(r::MENUITEM_ID, 0)?;
        let category = attributes.get_int(r::MENUITEM_MENUCATEGORY, group.category)?;
        let order = attributes.get_int(r::MENUITEM_ORDERINCATEGORY, group.order)?;
        let title = text(r::MENUITEM_TITLE)?;
        let condensed = text(r::MENUITEM_TITLECONDENSED)?;
        let icon = attributes.get_resource_id_classified(r::MENUITEM_ICON, 0)? as u32;
        let icon_mode = if attributes.has_value_classified(r::MENUITEM_ICONTINTMODE)? {
            crate::native_graphics_drawable::parse_blend_mode(
                attributes.get_int(r::MENUITEM_ICONTINTMODE, -1)?,
                previous_mode,
            )
        } else {
            None
        };
        let icon_tint = if attributes.has_value_classified(r::MENUITEM_ICONTINT)? {
            attributes.get_color_state_list(r::MENUITEM_ICONTINT)?
        } else {
            None
        };
        let alphabetic = (
            shortcut(r::MENUITEM_ALPHABETICSHORTCUT)?,
            attributes.get_int(r::MENUITEM_ALPHABETICMODIFIERS, 0x1000)?,
        );
        let numeric = (
            shortcut(r::MENUITEM_NUMERICSHORTCUT)?,
            attributes.get_int(r::MENUITEM_NUMERICMODIFIERS, 0x1000)?,
        );
        let checkable = if attributes.has_value_classified(r::MENUITEM_CHECKABLE)? {
            i32::from(attributes.get_boolean_classified(r::MENUITEM_CHECKABLE, false)?)
        } else {
            group.checkable
        };
        let checked = attributes.get_boolean_classified(r::MENUITEM_CHECKED, false)?;
        let visible = attributes.get_boolean_classified(r::MENUITEM_VISIBLE, group.visible)?;
        let enabled = attributes.get_boolean_classified(r::MENUITEM_ENABLED, group.enabled)?;
        let show_as_action = attributes.get_int(r::MENUITEM_SHOWASACTION, -1)?;
        let listener = attributes.get_string_units_classified(r::MENUITEM_ONCLICK)?;
        let action_layout = attributes.get_resource_id_classified(r::MENUITEM_ACTIONLAYOUT, 0)?;
        let action_class = attributes.get_string_units_classified(r::MENUITEM_ACTIONVIEWCLASS)?;
        let provider_class =
            attributes.get_string_units_classified(r::MENUITEM_ACTIONPROVIDERCLASS)?;
        let provider = if let Some(name) = provider_class {
            if action_layout == 0 && action_class.is_none() {
                unsafe { self.try_instantiate(&name, |owner| owner.action_provider(&name, &self.context))? }
            } else {
                warn(crate::native_view::declaration_name!(
                    "Ignoring attribute 'actionProviderClass'. Action view already specified."
                ));
                None
            }
        } else {
            None
        };
        let item = Item {
            id,
            order: (category & 0xffff0000_u32 as i32) | (order & 0xffff),
            title,
            condensed,
            icon,
            icon_mode,
            icon_tint,
            alphabetic,
            numeric,
            checkable,
            checked,
            visible,
            enabled,
            show_as_action,
            listener,
            action_layout,
            action_class,
            provider,
            description: text(r::MENUITEM_CONTENTDESCRIPTION)?,
            tooltip: text(r::MENUITEM_TOOLTIPTEXT)?,
            added: false,
        };
        attributes.recycle_classified()?;
        Ok(item)
    }

    unsafe fn set_item(&self, entry: &MenuItem, item: &Item) -> Result<()> {
        entry.set_checked(item.checked)?;
        entry.set_visible(item.visible)?;
        entry.set_enabled(item.enabled)?;
        entry.set_checkable(item.checkable >= 1)?;
        entry.set_title_condensed(item.condensed.clone())?;
        entry.set_icon(None, item.icon)?;
        entry.set_alphabetic_shortcut(item.alphabetic.0, item.alphabetic.1)?;
        entry.set_numeric_shortcut(item.numeric.0, item.numeric.1)?;
        if item.show_as_action >= 0 {
            entry.set_show_as_action(item.show_as_action as u32)?;
        }
        if let Some(mode) = item.icon_mode {
            entry.set_icon_tint_mode(Some(mode))?;
        }
        if let Some(tint) = &item.icon_tint {
            entry.set_icon_tint(Some(tint.clone()))?;
        }
        if let Some(handler) = &item.listener {
            if self.context.is_restricted()? {
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    &"The android:onClick attribute cannot be used within a restricted context"
                        .to_utf16_vec(),
                )));
            }
            let click = unsafe { self.resolve_click(handler)? };
            entry.set_click_listener(Some(click));
        }
        if item.checkable >= 2 {
            entry.set_exclusive(true);
        }
        if let Some(name) = &item.action_class {
            let view = unsafe { self.try_instantiate(name, |owner| owner.action_view(name, &self.context))? };
            entry.set_action_view(view)?;
            if item.action_layout > 0 {
                warn(crate::native_view::declaration_name!(
                    "Ignoring attribute 'itemActionViewLayout'. Action view already specified."
                ));
            }
        } else if item.action_layout > 0 {
            unsafe { entry.set_action_layout(item.action_layout as u32)? };
        }
        if let Some(provider) = &item.provider {
            entry.set_action_provider(Some(provider.clone()))?;
        }
        entry.set_content_description(item.description.clone())?;
        entry.set_tooltip_text(item.tooltip.clone())
    }

    unsafe fn resolve_click(&self, handler: &[u16]) -> Result<Arc<ClickListener>> {
        let owner = unsafe { self.real_click_owner()? };
        let activity = owner.activity.map(DeclaredMenuOwner::Activity);
        let result = self.declared.as_ref().or(activity.as_ref())
            .map_or(Ok(None), |declared| declared.click_handler(handler));
        let cause = match result {
            Ok(Some(click)) => return Ok(click),
            Ok(None) => {
                // Class.getMethod formats its original single MenuItem parameter as a Class.
                let mut method = owner.name.as_ref().clone();
                method.push(u16::from(b'.'));
                method.extend_from_slice(handler);
                method.extend(" [interface android.view.MenuItem]".encode_utf16());
                unsafe { native_throwable_sdk::from_constructor(
                    crate::native_throwable_sdk_owner::no_such_method_exception(&method))? }
                    .into_callback_failure()
            }
            Err(cause) if native_throwable_sdk::is_exception(&cause) => cause,
            Err(cause) => return Err(cause),
        };
        let mut message = "Couldn't resolve menu item onClick handler ".to_utf16_vec();
        message.extend_from_slice(handler);
        message.extend(" in class ".encode_utf16());
        message.extend_from_slice(&owner.name);
        Err(inflate_cause(&message, cause))
    }

    unsafe fn real_click_owner(&self) -> Result<ResolvedOwner> {
        if let Some(activity) = self.activity_owner() {
            return Ok(ResolvedOwner { name: activity.actual_class_metadata_name()?, activity: None });
        }
        if let Some(owner) = self.click_owner.lock().unwrap_or_else(PoisonError::into_inner).clone() {
            return Ok(owner);
        }
        let owner = unsafe { self.find_context_owner()? };
        // getBaseContext may reenter. Publish in getRealOwner's assignment order.
        *self.click_owner.lock().unwrap_or_else(PoisonError::into_inner) = Some(owner.clone());
        Ok(owner)
    }

    unsafe fn find_context_owner(&self) -> Result<ResolvedOwner> {
        let mut base: Option<(Arc<dyn ViewContext>, native_application_abi::SharedReference)> = None;
        loop {
            let context = base.as_ref().map_or(self.context.as_ref(), |(context, _)| context.as_ref());
            let class = context.context_class()?;
            if let Some(component) = class.component {
                let activity = crate::native_activity::callback_for_context_source(&component.object)?;
                return Ok(ResolvedOwner { name: class.name, activity: Some(activity) });
            }
            if !class.is_wrapper {
                return Ok(ResolvedOwner { name: class.name, activity: None });
            }
            base = Some(unsafe { context.wrapper_base_context()? }
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?);
        }
    }

    unsafe fn try_instantiate<T>(
        &self,
        name: &[u16],
        create: impl FnOnce(&DeclaredMenuOwner) -> Result<Option<T>>,
    ) -> Result<Option<T>> {
        let result = match &self.declared {
            Some(declared) => create(declared),
            None => unsafe { self.find_context_owner() }.and_then(|owner| {
                owner.activity.map(DeclaredMenuOwner::Activity).as_ref().map_or(Ok(None), create)
            }),
        };
        let cause = match result {
            Ok(Some(value)) => return Ok(Some(value)),
            Ok(None) => {
                unsafe { native_throwable_sdk::from_constructor(
                    crate::native_throwable_sdk_owner::class_not_found_exception(name))? }
                    .into_callback_failure()
            }
            Err(cause) if native_throwable_sdk::is_exception(&cause) => cause,
            Err(cause) => return Err(cause),
        };
        let mut message = "Cannot instantiate class: ".to_utf16_vec();
        message.extend_from_slice(name);
        let tag = crate::native_view::declaration_name!("MenuInflater");
        if let Some(readout) = native_throwable_sdk::borrowed_readout(&cause) {
            unsafe { crate::native_log_output::write_exception_callback_failure(
                crate::native_log_output::MAIN, 5, tag, &message, readout)? };
        } else {
            warn(&message);
        }
        Ok(None)
    }
}

unsafe fn next(cursor: &mut XmlAttributes) -> Result<CompiledXmlEvent> {
    unsafe { cursor.next_event() }.map_err(|error| match error {
        ClassifiedXmlResourceError::Parser(error) => inflate_cause(
            &"Error inflating menu XML".to_utf16_vec(), error.into_callback_failure()),
        ClassifiedXmlResourceError::Resource(error) => error.into_callback_failure(),
    })
}

fn inflate_cause(text: &[u16], original: CallbackFailure) -> CallbackFailure {
    let Some(cause) = native_throwable_sdk::retained_cause(&original) else { return original; };
    if cause.readout.context.is_null() {
        if let Some(release) = cause.release {
            unsafe { release(cause.context) };
        }
        return original;
    }
    unsafe { native_throwable_sdk::constructor_failure(
        crate::native_throwable_sdk_owner::caused_result(
            "android.view.InflateException", Some(text), cause, true,
            native_throwable_sdk::CatchMembership::InflateException)) }
}

fn runtime(text: &str) -> CallbackFailure {
    native_throwable_sdk::runtime_exception_message(Some(&text.to_utf16_vec()))
}

fn warn(text: &[u16]) {
    crate::log_println::println(5, crate::native_view::declaration_name!("MenuInflater"), text);
}

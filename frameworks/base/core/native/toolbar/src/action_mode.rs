// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/StandaloneActionMode.java
//   Copyright (C) 2010 The Android Open Source Project

//! The original StandaloneActionMode and its contextual MenuBuilder callback.
use super::context_view::ActionBarContextView;
use crate::{
    native_handler_runtime_owner::OwnerLocalValue,
    native_menu::{Callback as MenuCallback, MenuBuilder, MenuItem},
    native_spannable::PlainText,
    native_view::{OnClickListener, ViewObject, ViewReference, ViewWeakBinding},
};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;

#[path = "action_mode_abi.rs"]
pub(crate) mod abi;
#[path = "action_mode_sdk.rs"]
pub(crate) mod sdk;

/// Original ActionMode.Callback, invoked synchronously on the originating UI owner.
pub(crate) trait Callback: Send + Sync {
    fn active_view(&self) -> Option<Arc<dyn ViewObject>> { None }
    unsafe fn create(&self, mode: &Arc<StandaloneActionMode>, menu: &Arc<MenuBuilder>) -> Result<bool>;
    unsafe fn prepare(&self, mode: &Arc<StandaloneActionMode>, menu: &Arc<MenuBuilder>) -> Result<bool>;
    unsafe fn item_clicked(&self, mode: &Arc<StandaloneActionMode>, item: &Arc<MenuItem>) -> Result<bool>;
    unsafe fn destroy(&self, mode: &Arc<StandaloneActionMode>) -> Result<()>;
}

/// One primary mode. Its menu and close button refer back inward. Decor owns
/// the active mode, while callers can independently keep the actual mode alive.
pub(crate) struct StandaloneActionMode {
    owner: std::thread::ThreadId,
    focusable: bool,
    context_view: Arc<ActionBarContextView>,
    menu: Arc<MenuBuilder>,
    callback: Arc<dyn Callback>,
    fields: Mutex<Fields>,
}

/// An outward API handle keeps the same selection receiver alive. The Decor
/// and the mode's own menu keep inward links so the list can still retire.
pub(crate) struct RetainedActionMode {
    pub(super) mode: Arc<StandaloneActionMode>,
    _choice_source: Option<ViewReference>,
}

impl RetainedActionMode {
    pub(crate) fn new(mode: Arc<StandaloneActionMode>) -> Result<Self> {
        let choice_source = mode.choice_source()
            .map(|choice| choice.inherited_view().reference()).transpose()?;
        Ok(Self { mode, _choice_source: choice_source })
    }
}

struct Fields {
    finished: bool,
    custom: Option<ViewWeakBinding>,
    tag: Option<OwnerLocalValue<Reference>>,
    title_optional_hint: bool,
    mode_type: i32,
}

impl StandaloneActionMode {
    pub(crate) unsafe fn new(context_view: Arc<ActionBarContextView>, callback: Arc<dyn Callback>,
        focusable: bool) -> Result<Arc<Self>> {
        let menu = MenuBuilder::new(context_view.context()?)?;
        menu.set_default_show_as_action(1); // SHOW_AS_ACTION_IF_ROOM
        let fields = Fields { finished: false, custom: None,
            tag: None, title_optional_hint: false, mode_type: 0 };
        let mode = Arc::new(Self { owner: std::thread::current().id(), focusable, context_view, menu,
            callback, fields: Mutex::new(fields) });
        mode.menu.set_callback(Some(Arc::new(MenuEvents(Arc::downgrade(&mode)))));
        Ok(mode)
    }

    fn fields(&self) -> std::sync::MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn mode_type(&self) -> i32 { self.fields().mode_type }

    pub(crate) fn is_ui_focusable(&self) -> bool { self.focusable }

    pub(crate) fn choice_source(&self) -> Option<Arc<dyn ViewObject>> {
        self.callback.active_view()
    }

    unsafe fn set_custom_view(&self, view: Option<&ViewReference>) -> Result<()> {
        self.context_view.set_custom(view)?;
        self.fields().custom = view.map(|view| view.inward_binding().weak_binding());
        Ok(())
    }

    fn custom_view(&self) -> Result<Option<ViewReference>> {
        let view = self.fields().custom.clone();
        view.and_then(|view| view.binding()).map(|view| view.rooted()).transpose()
    }

    unsafe fn set_title_resource(&self, subtitle: bool, resource: u32) -> Result<()> {
        let text = if resource == 0 { None } else {
            let context = self.context_view.context()?;
            let resources = context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let text = crate::native_system_resources::resources_text(&resources, resource)?;
            Some(if text.text().spanned().is_some() {
                PlainText::from_value(text.text().string_value()?)
            } else {
                text.resident()
            })
        };
        self.context_view.set_title(text, subtitle)
    }

    fn set_title_optional_hint(&self, optional: bool) -> Result<()> {
        self.fields().title_optional_hint = optional;
        self.context_view.set_title_optional(optional)
    }

    fn set_tag(&self, tag: Option<&Reference>) -> Result<()> {
        let local = tag.map(|tag| OwnerLocalValue::bind(tag.clone(), None)
            .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))).transpose()?;
        let retired = std::mem::replace(&mut self.fields().tag, local);
        drop(retired);
        Ok(())
    }

    fn tag(&self) -> Result<Option<Reference>> {
        let tag = self.fields().tag.clone();
        tag.map(|tag| tag.with(Reference::clone).map_err(CallbackFailure::new)).transpose()
    }

    fn check_owner(&self) -> Result<()> {
        if std::thread::current().id() != self.owner {
            return Err(CallbackFailure::new(native_handler_runtime::LooperError::WrongThread));
        }
        Ok(())
    }

    pub(crate) unsafe fn create(self: &Arc<Self>) -> Result<bool> {
        self.callback.create(self, &self.menu)
    }

    pub(crate) unsafe fn invalidate(self: &Arc<Self>) -> Result<()> {
        self.callback.prepare(self, &self.menu)?;
        Ok(())
    }

    pub(crate) unsafe fn init_view(mode: Option<&Arc<Self>>, view: &ActionBarContextView) -> Result<()> {
        let finish = Arc::new(Close(mode.map(Arc::downgrade)));
        view.init_mode(mode.map(|mode| &mode.menu), finish)
    }

    pub(crate) unsafe fn finish(self: &Arc<Self>) -> Result<()> {
        {
            let mut fields = self.fields();
            if fields.finished { return Ok(()); }
            fields.finished = true;
        }
        // Accessibility or the destroy callback can replace the current mode
        // and retire the Decor slot before this synchronous dispatch returns.
        let _choice_source = self.choice_source();
        self.context_view.send_accessibility_event(32)?; // TYPE_WINDOW_STATE_CHANGED
        self.callback.destroy(self)
    }
}

struct MenuEvents(Weak<StandaloneActionMode>);

impl MenuCallback for MenuEvents {
    fn action_mode(&self) -> Option<Arc<StandaloneActionMode>> {
        self.0.upgrade()
    }

    fn item_selected(&self, _: &MenuBuilder, item: &Arc<MenuItem>) -> Result<bool> {
        self.0.upgrade().map_or(Ok(false), |mode| unsafe { mode.callback.item_clicked(&mode, item) })
    }

    fn mode_changed(&self, _: &MenuBuilder) -> Result<()> {
        if let Some(mode) = self.0.upgrade() {
            unsafe {
                mode.invalidate()?;
                mode.context_view.show_overflow()?;
            }
        }
        Ok(())
    }
}

struct Close(Option<Weak<StandaloneActionMode>>);

impl OnClickListener for Close {
    fn source_root(&self) -> Result<Option<native_application_abi::Reference>> { Ok(None) }

    unsafe fn on_click(&self, _: &ViewReference) -> Result<()> {
        let mode = self.0.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(mode) = mode.upgrade() { mode.finish()?; }
        Ok(())
    }
}

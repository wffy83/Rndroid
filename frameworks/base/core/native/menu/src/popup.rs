// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared operations of the original MenuPopup presenter superclass.
use super::{
    adapter::MenuRows, cascading_popup::CascadingMenuPopup, r, standard_popup::StandardMenuPopup,
    MenuBuilder, Result,
};
use crate::{
    native_adapter::list_view::ListView,
    native_layout_inflater::LayoutInflaterReference,
    native_rect::Rect,
    native_system_resources_client::{ResourceReadError, Resources},
    native_view::{AttachStateCallback, OnKeyListener},
    native_view_tree_observer::{OnGlobalLayoutListener, ViewTreeObserverLease},
};
use crate::{
    native_adapter::ListAdapter,
    native_frame_layout::FrameLayout,
    native_view::{
        ConstructorResources, MeasureSpec, ViewContext, ViewGroup, ViewObject, ViewReference,
    },
};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

/// # Safety
/// Rows, inflater, matching parent and their original UI source remain live on the owner.
pub(super) unsafe fn measure_individual_menu_width(
    adapter: &dyn ListAdapter,
    parent: Option<&ViewGroup>,
    context: &Arc<dyn ViewContext>,
    max_allowed_width: i32,
) -> Result<i32> {
    let count = adapter.count()?;
    let mut maximum = 0;
    let mut item_type = 0;
    let mut previous: Option<ViewReference> = None;
    let mut measurement_parent = None;
    for position in 0..count {
        let selected_type = adapter.item_view_type(position)?;
        if item_type != selected_type {
            item_type = selected_type;
            previous = None;
        }
        let owned_group = if parent.is_none() {
            if measurement_parent.is_none() {
                let frame = unsafe {
                    FrameLayout::new_context(
                        context.clone(),
                        crate::native_view::declaration_name!("android.widget.FrameLayout"),
                        &ConstructorResources::framework(),
                    )?
                };
                measurement_parent = Some(frame);
            }
            measurement_parent
                .as_ref()
                .and_then(|frame| frame.inherited_group())
        } else {
            None
        };
        let group = parent
            .or(owned_group.as_deref())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let row = adapter
            .view(position, previous.as_ref(), Some(group))?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { row.measure(MeasureSpec::UNSPECIFIED, MeasureSpec::UNSPECIFIED)? };
        let width = row.view().measured_width();
        if width >= max_allowed_width {
            return Ok(max_allowed_width);
        }
        maximum = maximum.max(width);
        previous = Some(row);
    }
    Ok(maximum)
}

/// # Safety
/// The menu Context and each discovered Drawable remain live on the original owner.
pub(crate) unsafe fn should_preserve_icon_spacing(menu: &MenuBuilder) -> Result<bool> {
    for position in 0..menu.size() {
        let item = menu.item(position as i32)?;
        if item.is_visible()? && unsafe { item.icon()? }.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// # Safety
/// The adapter and menu presenter callback belong to the active showing window.
pub(super) unsafe fn on_item_click(adapter: &dyn ListAdapter, position: i32) -> Result<()> {
    let (_, menu) = MenuRows::from_popup_adapter(adapter)?;
    let item = match adapter.item(position)? {
        None => None,
        Some(crate::native_adapter::AdapterItem::Object(object)) => {
            Some(super::MenuItem::from_object(&object)?)
        }
        Some(crate::native_adapter::AdapterItem::Text(_)) => {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
    };
    unsafe { menu.menu().perform_item_action(item, None, 0)? };
    Ok(())
}

pub(super) fn install_click(popup: &crate::native_popup_window::MenuPopupWindow) {
    popup.set_on_item_click(Some(Arc::new(|parent: &crate::native_view::ViewReference,
        _: Option<&crate::native_view::ViewReference>, position, _| {
        let allocation = parent.allocation()?;
        let list = allocation.list_view_superclass()
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let adapter = list
            .dropdown_adapter()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { on_item_click(adapter.as_ref(), position) }
    })));
}

/// Retires the owning presenter and delivers its normal dismissal notification when requested.
pub(super) type Dismiss = dyn Fn(bool) -> Result<()> + Send + Sync;

pub(crate) trait PresenterCallback: Send + Sync {
    fn menu_closed(&self, menu: &MenuBuilder, all: bool) -> Result<()>;
    fn submenu_opened(&self, menu: Option<&MenuBuilder>) -> Result<bool>;
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) unsafe fn resources(context: &dyn ViewContext) -> Result<Resources> {
    unsafe { context.view_resources()? }.ok_or_else(native_throwable_sdk::null_pointer_failure)
}

pub(super) unsafe fn menu_max_width(context: &dyn ViewContext) -> Result<i32> {
    let resources = unsafe { resources(context)? };
    let metrics = crate::native_system_resources::display_metrics_for_resources(&resources)
        .map_err(ResourceReadError::into_callback_failure)?;
    let width = metrics.fields().width_pixels;
    let preferred = crate::native_system_resources::ResourceReader::new(&resources)
        .dimension(r::PREF_DIALOG_WIDTH)
        .map_err(crate::native_system_resources::classify_resource_read_failure)
        .map_err(ResourceReadError::into_callback_failure)?;
    Ok((width / 2).max(preferred))
}

pub(super) unsafe fn inflater(context: &dyn ViewContext) -> Result<LayoutInflaterReference> {
    let reference = unsafe { context.layout_inflater_reference()? };
    unsafe { LayoutInflaterReference::from_borrowed_reference(&reference) }
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
}

pub(super) unsafe fn add_title(
    list: &Arc<ListView>,
    menu: &MenuBuilder,
    inflater: &LayoutInflaterReference,
    disable_first: bool,
) -> Result<()> {
    let parent = list.inherited_view().reference()?;
    let header = unsafe {
        inflater.inflate(
            r::POPUP_TITLE,
            Some(parent),
            false,
            &ConstructorResources::framework(),
        )?
    };
    let allocation = header.allocation()?;
    if allocation.frame_layout_superclass().is_none() {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    let title = header.find_view_by_id(r::TITLE as i32)?;
    let title_allocation = title.as_ref().map(ViewReference::allocation).transpose()?;
    let text = title_allocation.as_ref().map(|title| {
        title.text_view_superclass().ok_or_else(|| native_throwable_sdk::class_cast_message(None))
    }).transpose()?;
    let disable = || header.with_read(|read| unsafe { allocation.set_enabled_in_read(false, read) });
    // CascadingMenuPopup disables the row before assigning text and requires a title view.
    // StandardMenuPopup assigns text first and allows the layout to omit the title view.
    if disable_first {
        disable()?;
    }
    if let Some((view, text)) = title.as_ref().zip(text) {
        let title = menu.header_title();
        view.with_read(|read| unsafe {
            text.set_text_sequence_super(title.as_ref().map(|title| title.rooted()), read)
        })?;
    } else if disable_first {
        return Err(native_throwable_sdk::null_pointer_failure());
    }
    if !disable_first {
        disable()?;
    }
    list.add_dropdown_header(&header)
}

#[derive(Clone, Default)]
pub(super) struct Options {
    pub(super) gravity: i32,
    pub(super) offsets: Option<[i32; 2]>,
    pub(super) epicenter: Option<Rect>,
    pub(super) title: bool,
}

#[derive(Default)]
pub(super) struct AnchorWatch {
    registration: Mutex<Option<Registration>>,
}

struct Registration {
    anchor: crate::native_view::ViewBinding,
    observer: ViewTreeObserverLease,
    global: Arc<dyn OnGlobalLayoutListener>,
    attach: Arc<AttachStateCallback>,
}

// The observer and popup lists must not keep the presenter alive after dismissal.
pub(super) enum PopupCallbacks {
    Standard(Weak<StandardMenuPopup>),
    Cascading(Weak<CascadingMenuPopup>),
}

impl OnGlobalLayoutListener for PopupCallbacks {
    fn capture_callback(&self) -> Result<Option<native_application_abi::fields::CallbackSource>> {
        // The callback upgrades its original owner for the duration of the call.
        Ok(None)
    }

    unsafe fn on_global_layout(&self) -> Result<()> {
        match self {
            Self::Standard(owner) => owner.upgrade().map_or(Ok(()), |owner| owner.global_layout()),
            Self::Cascading(owner) => owner.upgrade().map_or(Ok(()), |owner| owner.global_layout()),
        }
    }
}

impl AnchorWatch {
    pub(super) unsafe fn install(
        self: &Arc<Self>,
        anchor: &ViewReference,
        callbacks: &Arc<PopupCallbacks>,
    ) -> Result<()> {
        // Reentry while measuring the same menu reuses its observer registration.
        // A replacement must retire the original anchor callbacks before publication.
        let registered = lock(&self.registration)
            .as_ref()
            .map(|value| Arc::ptr_eq(value.anchor.inherited_view(), anchor.view()));
        match registered {
            Some(true) => return Ok(()),
            Some(false) => unsafe { self.remove(None)? },
            None => {}
        }
        let observer = unsafe { anchor.view().get_view_tree_observer_super(anchor)? };
        let member = anchor.inward_binding();
        let global: Arc<dyn OnGlobalLayoutListener> = callbacks.clone();
        let owner = Arc::downgrade(self);
        let attach: Arc<AttachStateCallback> = Arc::new(move |source, attached| {
            if !attached {
                if let Some(owner) = owner.upgrade() {
                    unsafe { owner.remove(Some(source))? };
                }
            }
            Ok(())
        });
        observer.add_global_layout_callback(global.clone())?;
        if let Err(error) = anchor.view().add_attach_state_callback(attach.clone()) {
            let _ = observer.remove_global_layout_callback(&global);
            return Err(error);
        }
        *lock(&self.registration) = Some(Registration {
            anchor: member,
            observer,
            global,
            attach,
        });
        Ok(())
    }

    pub(super) unsafe fn remove(&self, source: Option<&ViewReference>) -> Result<()> {
        let registration = lock(&self.registration).take_if(|registration| {
            source.is_none_or(|source| Arc::ptr_eq(registration.anchor.inherited_view(), source.view()))
        });
        let Some(registration) = registration else {
            return Ok(());
        };
        let retained;
        let anchor = if let Some(source) = source {
            source
        } else {
            retained = registration.anchor.rooted()?;
            &retained
        };
        let observer = if registration.observer.is_alive() {
            Ok(registration.observer)
        } else {
            unsafe { anchor.view().get_view_tree_observer_super(anchor) }
        };
        let layout_result = observer
            .and_then(|observer| observer.remove_global_layout_callback(&registration.global));
        let attach_result = anchor
            .view()
            .remove_attach_state_callback(&registration.attach);
        layout_result.and(attach_result)
    }
}

impl OnKeyListener for PopupCallbacks {
    fn source_root(&self) -> Result<Option<native_application_abi::Reference>> {
        Ok(None)
    }

    unsafe fn on_key(
        &self,
        _list: &ViewReference,
        code: i32,
        event: &crate::native_key_event::KeyEvent,
    ) -> Result<bool> {
        if code == 82 && event.action() == 1 {
            match self {
                Self::Standard(owner) => {
                    if let Some(owner) = owner.upgrade() {
                        unsafe { owner.dismiss()? };
                    }
                }
                Self::Cascading(owner) => {
                    if let Some(owner) = owner.upgrade() {
                        unsafe { owner.dismiss()? };
                    }
                }
            }
            Ok(true)
        } else {
            Ok(false)
        }
    }
}

// These methods are the unchanged defaults of both MenuPopup presenters.
macro_rules! popup_presenter_methods {
    () => {
        fn init_for_menu(&self, _context: &Arc<dyn ViewContext>, _menu: &MenuBuilder) -> Result<()> {
            Ok(())
        }
        fn flag_action_items(&self) -> Result<bool> {
            Ok(false)
        }
        fn expand_item(&self, _menu: &MenuBuilder, _item: &Arc<super::MenuItem>) -> Result<bool> {
            Ok(false)
        }
        fn collapse_item(&self, _menu: &MenuBuilder, _item: &Arc<super::MenuItem>) -> Result<bool> {
            Ok(false)
        }
        fn id(&self) -> i32 {
            0
        }
        fn save_instance_state(&self) -> Result<Option<crate::native_abs_saved_state::SavedState>> {
            Ok(None)
        }
        fn restore_instance_state(
            &self,
            _state: &crate::native_abs_saved_state::SavedStateLease,
        ) -> Result<()> {
            Ok(())
        }
    };
}
pub(super) use popup_presenter_methods;

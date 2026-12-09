// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseAllAppsAdapter constructor and ordinary icon create/bind path.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{adapter_item::{VIEW_TYPE_ICON, VIEW_TYPE_EMPTY_SEARCH, VIEW_TYPE_ALL_APPS_DIVIDER,
    VIEW_TYPE_WORK_EDU_CARD, VIEW_TYPE_WORK_DISABLED_CARD}, alphabetical_apps_list::AlphabeticalAppsList,
    search::default_search_adapter_provider::DefaultSearchAdapterProvider};
use crate::{launcher::Launcher, bubble_text_view::BubbleTextView,
    config::feature_flags::FeatureFlags, utilities::Utilities};
use native_androidx_recyclerview::{adapter::AdapterFields, view_holder::{ViewHolder, RootedHolder}};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ClickListener, FocusListener, ViewResult, LongClickListener};
use native_layout_inflater_client::LayoutInflaterResident;
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}};
pub struct BaseAllAppsAdapter {
    pub recycler: AdapterFields,
    activity: Weak<Launcher>, pub apps: Rc<AlphabeticalAppsList>, inflater: LayoutInflaterResident,
    pub provider: Rc<DefaultSearchAdapterProvider>, pub apps_per_row: Cell<i32>,
    click: ClickListener, long_click: RefCell<Option<Rc<LongClickListener>>>, focus: RefCell<Option<Rc<FocusListener>>>,
    extra_text_height: i32,
    
}
impl BaseAllAppsAdapter {
    pub fn new(activity: &Rc<Launcher>, inflater: LayoutInflaterResident, apps: Rc<AlphabeticalAppsList>,
        provider: Rc<DefaultSearchAdapterProvider>) -> Result<Self, CallbackFailure> {
        let recycler = AdapterFields::new()?;
        // Original instance field initializer runs after Adapter superconstructor,
        // before the BaseAllAppsAdapter constructor's first getResources.
        let all_apps = crate::image::class_fields()?.item_long_click_all_apps();
        let long_click = LongClickListener::from_arc(all_apps);
        let _resources = activity.resources()?;
        let click = activity.item_on_click_listener()?;
        let text_size = activity.device_profile()?.layout().all_apps_icon_text_size_px;
        let extra_text_height = Utilities::calculate_text_height(text_size)?;
        Ok(Self { recycler, activity: Rc::downgrade(activity), apps, inflater, provider,
            apps_per_row: Cell::new(0), click, long_click: RefCell::new(Some(Rc::new(long_click))),
            focus: RefCell::new(None), extra_text_height })
    }
    fn activity(&self) -> Result<Rc<Launcher>, CallbackFailure> {
        self.activity.upgrade().ok_or_else(|| crate::boundary("same rooted AllApps ActivityContext required"))
    }
    pub fn set_icon_focus_listener(&self, value: Option<Rc<FocusListener>>) {
        let old=self.focus.replace(value);drop(old);
    }
    pub fn set_icon_long_click_listener(&self, value: Option<Rc<LongClickListener>>) { let old = self.long_click.replace(value); drop(old); }
    pub fn item_count(&self) -> i32 { let items = self.apps.adapter_items(); let count = items.borrow().len() as i32; count }
    pub fn item_view_type(&self, position: i32) -> Result<i32, CallbackFailure> {
        self.apps.adapter_items().borrow().get(position as usize).map(|item| item.view_type)
            .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(
                &format!("Index {position} out of bounds for length {}", self.item_count()).to_utf16_vec())))
    }
    pub fn on_create_view_holder(&self, parent: &ViewResult, kind: i32) -> Result<RootedHolder, CallbackFailure> {
        if kind == VIEW_TYPE_ICON {
            let activity = self.activity()?;
            let result=(||{
            let layout = if !FeatureFlags::enable_twoline_allapps(activity.application_context())? {
                crate::r::LAYOUT_ALL_APPS_ICON
            } else { crate::r::LAYOUT_ALL_APPS_ICON_TWOLINE };
            let result = self.inflater.inflate_with_attach(layout, Some(parent.view()), false)?;
            BubbleTextView::with_base(&result, |icon, view| {
                icon.set_long_press_timeout_factor(1.0)?;
                let focus = self.focus.borrow().clone(); view.set_focus_listener(focus.as_deref())?;
                view.set_click_listener(Some(&self.click))?;
                let long_click = self.long_click.borrow().clone(); view.set_long_click_listener(long_click.as_deref())?;
                let params = view.layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let size = params.size()?;
                let height = self.activity()?.device_profile()?.layout().all_apps_cell_height_px;
                params.set_size_fields(size[0], height)?;
                if FeatureFlags::enable_twoline_allapps(self.activity()?.application_context())? {
                    let size = params.size()?; params.set_size_fields(size[0], size[1].wrapping_add(self.extra_text_height))?;
                }
                Ok(())
            })?;
            ViewHolder::new(Some(result))
            })();
            return result;
        }
        let layout = match kind {
            VIEW_TYPE_EMPTY_SEARCH => crate::r::LAYOUT_ALL_APPS_EMPTY_SEARCH,
            VIEW_TYPE_ALL_APPS_DIVIDER => crate::r::LAYOUT_ALL_APPS_DIVIDER,
            VIEW_TYPE_WORK_EDU_CARD => crate::r::LAYOUT_WORK_APPS_EDU,
            VIEW_TYPE_WORK_DISABLED_CARD => crate::r::LAYOUT_WORK_APPS_PAUSED,
            _ => return Err(native_throwable_sdk::runtime_exception_message(Some(
                &format!("Unexpected view type{kind}").to_utf16_vec()))),
        };
        ViewHolder::new(Some(self.inflater.inflate_with_attach(layout, Some(parent.view()), false)?))
    }
    pub fn on_bind_view_holder(&self, holder: &RootedHolder, position: i32) -> Result<(), CallbackFailure> {
        match holder.item_view_type() {
            VIEW_TYPE_ICON => {
                let item = self.apps.adapter_items().borrow().get(position as usize).cloned()
                    .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(
                        &format!("Index {position} out of bounds for length {}", self.item_count()).to_utf16_vec())))?;
                BubbleTextView::with_base(holder.item_view(), |icon, view| {
                    icon.reset(view)?;
                    let info = item.item_info.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    icon.apply_from_application_info(view, info)
                })
            }
            VIEW_TYPE_ALL_APPS_DIVIDER | VIEW_TYPE_WORK_DISABLED_CARD => Ok(()),
            VIEW_TYPE_EMPTY_SEARCH => {
                let item = self.apps.adapter_items().borrow().get(position as usize).cloned()
                    .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))?;
                let info = item.item_info.borrow().clone();
                if info.is_some() { Err(crate::boundary("selected non-null empty-search label bind is not paired")) } else { Ok(()) }
            }
            VIEW_TYPE_WORK_EDU_CARD => Err(crate::boundary("selected work-education card bind is not paired")),
            _ => Ok(()), // actual default provider's isViewSupported is false
        }
    }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The XML AppsSearchContainerLayout: one real EditText, original controller,
//! hint span, same store registration, and original measure/layout arithmetic.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::all_apps_search_bar_controller::{AllAppsSearchBarController, DefaultAppSearchAlgorithm};
use crate::{extended_edit_text::ExtendedEditText, launcher::Launcher,
    all_apps::{all_apps_store::OnUpdateListener, launcher_all_apps_container_view::LauncherAllAppsContainerView},
    views::{declared_view::DeclaredClass, declared_view::cast_declared_view}};
use native_handler_runtime::CallbackFailure;
use native_spannable_client::CharSequence;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::{ViewCallback, ViewCallbacks, ViewClass, ViewOverrides};
use native_view_client::{ConstructorContext, View, ViewResult, ViewWeak};
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}};

pub struct AppsSearchContainerLayout {
    activity: Weak<Launcher>, view: RefCell<Option<ViewWeak<Self>>>,
    extended: RefCell<Option<Rc<ExtendedEditText>>>, controller: RefCell<Option<Rc<AllAppsSearchBarController>>>,
    query_builder: RefCell<Option<CharSequence>>, apps: RefCell<Option<ViewWeak<LauncherAllAppsContainerView>>>,
    update_listener: RefCell<Option<Rc<UpdateListener>>>, overlap: Cell<i32>,
}
pub(crate) static CLASS: ViewClass<AppsSearchContainerLayout> = ViewClass::new();

impl DeclaredClass for AppsSearchContainerLayout {
    const NAME: &'static str = "com.android.launcher3.allapps.search.AppsSearchContainerLayout";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}

impl AppsSearchContainerLayout {
    unsafe fn set_insets(&self, view: &View, insets: [i32; 4]) -> Result<(), CallbackFailure> {
        let params = view.layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut margins = params.margins()?; margins[1] = insets[1]; params.set_margin_fields(margins)?;
        view.request_layout()
    }

    pub unsafe fn construct(context: &ConstructorContext, attrs: Option<&XmlParserSdkView>, style: i32,
        activity: Weak<Launcher>) -> Result<ViewResult, CallbackFailure> {
        let fields = Self { activity, view: RefCell::new(None), extended: RefCell::new(None),
            controller: RefCell::new(None), query_builder: RefCell::new(None), apps: RefCell::new(None),
            update_listener: RefCell::new(None), overlap: Cell::new(0) };
        let declaration = CLASS.declare::<SearchCallbacks>(fields, Self::NAME).inherit_key_callbacks()
            .with_interfaces(&crate::views::declared_view::VIEW_INTERFACES, &INTERFACES);
        let result = native_edit_text_client::EditText::new_subclass(context, attrs, Some(style), &Self::NAME.to_utf16_vec(), declaration)?;
        let result = CLASS.own(result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let this = result.fields();
        let weak = result.downgrade()?;
        *this.view.borrow_mut() = Some(weak.clone());
        // ExtendedEditText's HashSet is initialized after its EditText super,
        // before this subclass performs ActivityContext.lookupContext.
        *this.extended.borrow_mut() = Some(Rc::new(ExtendedEditText::new(this.activity.clone())));
        let _launcher = crate::views::activity_context::lookup_launcher(Some(context), &this.activity)?;
        let controller = Rc::new(AllAppsSearchBarController::new());
        *this.controller.borrow_mut() = Some(controller);
        let builder = CharSequence::new_empty_builder()?;
        *this.query_builder.borrow_mut() = Some(builder.clone()); unsafe { builder.set_selection(0) }?;
        let hint = native_text_view_client::TextView::original_text(result.view(), true)?;
        let incoming = result.view().context()?;
        let hint = unsafe { crate::utilities::Utilities::prefix_text_with_icon(&incoming, crate::r::DRAWABLE_IC_ALLAPPS_SEARCH, hint.as_ref()) }?;
        native_text_view_client::TextView::set_hint(result.view(), Some(&hint))?;
        let resources = result.view().resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        this.overlap.set(resources.dimension(crate::r::DIMEN_ALL_APPS_SEARCH_BAR_CONTENT_OVERLAP).map_err(|error| error.into_callback_failure())?);
        *this.update_listener.borrow_mut() = Some(Rc::new(UpdateListener { view: weak }));
        Ok(result.into_result())
    }

    fn original_view_field(&self) -> Result<ViewWeak<Self>, CallbackFailure> { self.view.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure) }
    pub fn original(&self) -> Result<ViewResult, CallbackFailure> {
        self.original_view_field()?.rooted()
    }
    pub fn extended(&self) -> Result<Rc<ExtendedEditText>, CallbackFailure> { self.extended.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure) }
    fn controller(&self) -> Result<Rc<AllAppsSearchBarController>, CallbackFailure> { self.controller.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure) }
    fn with_apps<R>(&self,
        call:impl FnOnce(&LauncherAllAppsContainerView,&View)->Result<R,CallbackFailure>)->Result<R,CallbackFailure>{
        let member=self.apps.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let target = member.upgrade_on_owner()?;
        call(target.fields(), target.view())
    }
    fn launcher(&self,source:&View) -> Result<Rc<Launcher>, CallbackFailure> {
        crate::views::activity_context::lookup_launcher(Some(&source.context()?), &self.activity)
    }

    pub fn initialize_search(&self, apps: &ViewResult,source:&View) -> Result<(), CallbackFailure> {
        let result=(||{
        let apps = cast_declared_view::<LauncherAllAppsContainerView>(apps)?;
        let old = self.apps.replace(Some(apps.downgrade()?)); drop(old);
        let launcher = self.launcher(source)?;
        let algorithm = DefaultAppSearchAlgorithm::new(&launcher, true)?;
        let controller = self.controller()?;
        controller.initialize(algorithm, self.original_view_field()?, Rc::downgrade(&launcher), self.original_view_field()?)
        })();result
    }
    pub fn reset_search(&self) -> Result<(), CallbackFailure> { self.controller()?.reset() }
    pub unsafe fn clear_search_result(&self) -> Result<(), CallbackFailure> {
        let builder = self.query_builder.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { builder.clear() }?; unsafe { builder.clear_spans() }?; unsafe { builder.set_selection(0) }?;
        unsafe { self.with_apps(|apps, source| apps.on_clear_search_result(source)) }
    }
    fn attached(&self, view: &View) -> Result<(), CallbackFailure> {
        native_text_view_client::TextView::on_attached_to_window(view)?;
        let listener: Rc<dyn OnUpdateListener> = self.update_listener.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.with_apps(|apps,_source| apps.apps_store()?.add_update_listener(Some(listener)))
    }
    fn detached(&self, view: &View) -> Result<(), CallbackFailure> {
        view.on_detached_from_window_super()?;
        let listener: Rc<dyn OnUpdateListener> = self.update_listener.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.with_apps(|apps,_source| apps.apps_store()?.remove_update_listener(&Some(listener)))
    }
    fn measure(&self, view: &View, width: i32, height: i32) -> Result<(), CallbackFailure> {
        let profile = self.launcher(view)?.device_profile()?;
        let requested = width & 0x3fff_ffff;
        let padding = self.with_apps(|apps, _| apps.active_recycler_view()?.view().geometry())?;
        let row_width = requested.wrapping_sub(padding[2]).wrapping_sub(padding[4]);
        let (borders, count, icon) = { let dp = profile.layout(); (dp.cell_layout_border_space_px[0], dp.num_shown_hotseat_icons, dp.icon_size_px) };
        let cell_width = crate::device_profile::DeviceProfile::calculate_cell_width(row_width, borders, count)?;
        let visible = native_java_math_sdk::round_float(crate::icons::icon_normalizer::ICON_VISIBLE_AREA_FACTOR * icon as f32);
        let icon_padding = cell_width.wrapping_sub(visible);
        let own = view.geometry()?;
        let width = row_width.wrapping_sub(icon_padding).wrapping_add(own[2]).wrapping_add(own[4]);
        native_text_view_client::TextView::on_measure(view, (width & 0x3fff_ffff) | 0x4000_0000, height)
    }
    fn layout(&self, view: &View, changed: bool, bounds: [i32; 4]) -> Result<(), CallbackFailure> {
        native_text_view_client::TextView::layout_super(view, changed, bounds)?;
        let parent = view.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .as_view()?.ok_or_else(|| native_throwable_sdk::class_cast_message(Some(&"ViewParent cannot be cast to View".to_utf16_vec())))?;
        let parent = parent.view().geometry()?;
        let available = parent[0].wrapping_sub(parent[2]).wrapping_sub(parent[4]);
        let width = bounds[2].wrapping_sub(bounds[0]);
        let expected = parent[2].wrapping_add(available.wrapping_sub(width).wrapping_div(2));
        view.set_translation_x(expected.wrapping_sub(bounds[0]) as f32)?;
        view.offset_top_and_bottom(self.overlap.get())
    }
}
struct UpdateListener { view: ViewWeak<AppsSearchContainerLayout> }
impl OnUpdateListener for UpdateListener {
    fn on_apps_updated(&self) -> Result<(), CallbackFailure> {
        self.view.upgrade_on_owner()?.fields().controller()?.refresh_search_result()
    }
}
static INTERFACES: crate::views::declared_view::LauncherViewInterfaces =
    crate::views::declared_view::LauncherViewInterfaces {
        set_insets: Some(|result, insets| {
            let declared = CLASS.borrow(result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            unsafe { declared.fields().set_insets(declared.view(), insets) }
        }),
        ..crate::views::declared_view::LauncherViewInterfaces::INHERITED
    };

struct SearchCallbacks;

impl ViewOverrides<AppsSearchContainerLayout> for SearchCallbacks {
    const CALLBACKS: ViewCallbacks<AppsSearchContainerLayout> = ViewCallbacks {
        on_measure: Some(|entry, width, height| entry.fields().measure(entry.view(), width, height)),
        on_layout: Some(|entry, changed, l, t, r, b| entry.fields().layout(entry.view(), changed, [l,t,r,b])),
        on_attached_to_window: Some(|entry| entry.fields().attached(entry.view())),
        on_detached_from_window: Some(|entry| entry.fields().detached(entry.view())),
        dispatch_key_event_pre_ime: Some(key_pre_ime),
        ..ViewCallbacks::INHERITED
    };
}

// This EditText's dispatchKeyEventPreIme runs the original onKeyPreIme path.
fn key_pre_ime(entry: ViewCallback<'_, AppsSearchContainerLayout>, event: native_key_event_client::BorrowedKeyEvent<'_>)
    -> Result<bool, CallbackFailure> {
    let code = event.action_and_code()?.1;
    entry.fields().extended()?.on_key_pre_ime(entry.view(), code, event)
}

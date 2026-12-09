// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original OverviewActionsView, its real FrameLayout children and alpha group.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{
    device_profile::DeviceProfile,
    launcher::Launcher,
    util::multi_value_alpha::MultiValueAlpha,
    views::declared_view::DeclaredClass,
};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_view_client::{
    ConstructorContext, ScopedViewResult, View, ViewCallbacks, ViewClass, ViewClick, ViewMember,
    ViewOverrides, ViewOwner, ViewResult, ViewWeak,
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::Arc,
};
pub const HIDDEN_NON_ZERO_ROTATION: i32 = 1;
pub const HIDDEN_NO_TASKS: i32 = 2;
pub const HIDDEN_NO_RECENTS: i32 = 4;
pub const HIDDEN_ACTIONS_IN_MENU: i32 = 32;
pub const DISABLED_SCROLLING: i32 = 1;
const DISABLED_ROTATED: i32 = 2;
pub struct OverviewActionsView {
    insets: RefCell<Option<native_rect_client::Rect>>,
    task_size: RefCell<Option<native_rect_client::Rect>>,
    alphas: RefCell<Option<Rc<MultiValueAlpha>>>,
    split_button: RefCell<Option<ViewMember>>,
    hidden: Cell<i32>,
    disabled: Cell<i32>,
    split_hidden: Cell<i32>,
    split_disabled: Cell<i32>,
    callbacks: RefCell<Option<Reference>>,
    dp: RefCell<Option<Arc<DeviceProfile>>>,
    view: RefCell<Option<ViewWeak<OverviewActionsView>>>,
    activity: Weak<Launcher>,
    
}
static CLASS: ViewClass<OverviewActionsView> = ViewClass::new();

impl DeclaredClass for OverviewActionsView {
    const NAME: &'static str = "com.android.quickstep.views.OverviewActionsView";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}

impl OverviewActionsView {
    unsafe fn set_insets(&self, view: &View, insets: [i32; 4]) -> Result<(), CallbackFailure> {
        self.insets()?.set(insets)?;
        let _mode = self.navigation_mode()?;
        self.update_vertical_margin(view)?;
        let insets = self.insets()?.values()?;
        view.set_padding([insets[0], 0, insets[2], 0])
    }

    pub unsafe fn construct(
        context: &ConstructorContext,
        attrs: Option<&native_system_resources_client::XmlParserSdkView>,
        _style: i32,
        activity: Weak<Launcher>,
        
    ) -> Result<ViewResult, CallbackFailure> {
        let fields = Self {
            insets: RefCell::new(None),
            task_size: RefCell::new(None),
            alphas: RefCell::new(None),
            split_button: RefCell::new(None),
            hidden: Cell::new(0),
            disabled: Cell::new(0),
            split_hidden: Cell::new(0),
            split_disabled: Cell::new(0),
            callbacks: RefCell::new(None),
            dp: RefCell::new(None),
            view: RefCell::new(None),
            activity,
            
        };
        let declaration = CLASS.declare::<Self>(fields, Self::NAME)
            .with_interfaces(&crate::views::declared_view::VIEW_INTERFACES, &INTERFACES);
        let result = native_frame_layout_client::FrameLayout::new_subclass(
            context, attrs, &Self::NAME.to_utf16_vec(), declaration,
        )?;
        let declared = CLASS.borrow(&result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let fields = declared.fields();
        *fields.view.borrow_mut() = Some(declared.downgrade()?);
        *fields.insets.borrow_mut() = Some(native_rect_client::Rect::new()?);
        *fields.task_size.borrow_mut() = Some(native_rect_client::Rect::new()?);
        Ok(result)
    }
    fn insets(&self) -> Result<native_rect_client::Rect, CallbackFailure> {
        self.insets
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn original_view(&self) -> Result<ViewWeak<Self>, CallbackFailure> {
        self.view
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    // No field borrow crosses projection, setter callbacks or an error factory.
    fn split_button_read<'source>(&self, view: &'source View)
        -> native_view_client::ViewFieldRead<'source> {
        let member = self.split_button.borrow();
        native_view_client::ViewFieldRead::capture(view, member.as_ref())
    }
    fn navigation_mode(
        &self,
    ) -> Result<crate::util::display_controller::NavigationMode, CallbackFailure> {
        let activity = self
            .activity
            .upgrade()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(crate::image::class_fields()?
            .display_controller(activity.application_context())?
            .get_info()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .navigation_mode)
    }
    unsafe fn finish_inflate(&self, view: &View) -> Result<(), CallbackFailure> {
        let target = view
            .find_view_by_id(crate::r::ID_ACTION_BUTTONS as i32)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let target = target.weak_binding()?;
        let alphas = Rc::new(MultiValueAlpha::new(target.clone(), 6)?);
        let old = self.alphas.replace(Some(alphas));
        drop(old);
        self.alphas()?.set_update_visibility(true);
        let parent = self.original_view()?;
        let screenshot = view
            .find_view_by_id(crate::r::ID_ACTION_SCREENSHOT as i32)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        CLASS.set_child_click_listener::<Self>(&screenshot, &parent)?;
        let button = view.find_view_by_id(crate::r::ID_ACTION_SPLIT as i32)?;
        if let Some(button) = &button {
            if !button.member().is_button() {
                return Err(native_throwable_sdk::class_cast_message(None));
            }
        }
        let old = self
            .split_button
            .replace(button.as_ref().map(|button| button.member().clone()));
        drop(old);
        self.split_button_read(view).with_non_null_result(|button| {
            CLASS.set_child_click_listener::<Self>(button, &parent)
        })
    }
    pub fn update_hidden_flags(
        &self,
        
        flags: i32,
        enabled: bool,
    ) -> Result<(), CallbackFailure> {
        self.hidden.set(if enabled {
            self.hidden.get() | flags
        } else {
            self.hidden.get() & !flags
        });
        self.set_alpha_value(3,if self.hidden.get()!=0{0.0}else{1.0})
    }
    pub fn set_content_alpha(&self, value: f32) -> Result<(), CallbackFailure> {
        self.set_alpha_value(0,value)
    }
    pub fn set_visibility_alpha(&self, value: f32) -> Result<(), CallbackFailure> {
        self.set_alpha_value(1,value)
    }
    pub(super) fn visibility_alpha(&self) -> Result<f32, CallbackFailure> {
        self.alphas()?.value(1)
    }
    pub fn set_fullscreen_alpha(&self, value: f32) -> Result<(), CallbackFailure> {
        self.set_alpha_value(2,value)
    }
    pub fn set_index_scroll_alpha(&self, value: f32) -> Result<(), CallbackFailure> {
        self.set_alpha_value(5, value)
    }
    pub fn update_disabled_flags(
        &self,
        view: &ViewResult,
        flags: i32,
        enabled: bool,
    ) -> Result<(), CallbackFailure> {
        self.disabled.set(if enabled {
            self.disabled.get() | flags
        } else {
            self.disabled.get() & !flags
        });
        set_view_enabled(view, self.disabled.get() & !DISABLED_ROTATED == 0)?;
        self.update_split_button_enabled_state(view.view())
    }
    fn update_split_button_enabled_state(&self, view: &View) -> Result<(), CallbackFailure> {
        self.split_button_read(view).with_result(|button| {
            let Some(button)=button else{return Ok(());};
            button.view().set_enabled(
                self.split_disabled.get() == 0 && self.disabled.get() & !DISABLED_ROTATED == 0,
            )
        })
    }
    pub fn update_dimension(
        &self,
        view: &View,
        dp: Arc<DeviceProfile>,
        task: [i32; 4],
    ) -> Result<(), CallbackFailure> {
        let old = self.dp.replace(Some(dp.clone()));
        drop(old);
        let task_size = self
            .task_size
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        task_size.set(task)?;
        let _mode = self.navigation_mode()?;
        self.update_vertical_margin(view)?;
        view.request_layout()?;
        self.split_button_read(view).with_non_null_result(|button| {
            native_text_view_client::TextView::set_compound_drawables_relative_with_intrinsic_bounds(
                button.view(),
                &[
                    if dp.is_landscape {
                        crate::r::DRAWABLE_IC_SPLIT_HORIZONTAL as i32
                    } else {
                        crate::r::DRAWABLE_IC_SPLIT_VERTICAL as i32
                    },
                    0,
                    0,
                    0,
                ],
            )
        })
    }
    /// Actual setupQuickstep caller has already evaluated navigation mode.
    /// Original updateVerticalMargin receives it but does not read it; do not
    /// repeat DisplayController.getInfo before the original null-DP check.
    pub fn update_vertical_margin_with_mode(
        &self, view: &View, _mode: crate::util::display_controller::NavigationMode,
    ) -> Result<(), CallbackFailure> {
        self.update_vertical_margin(view)
    }
    fn update_vertical_margin(&self, view: &View) -> Result<(), CallbackFailure> {
        let dp = self.dp.borrow().clone();
        let Some(dp)=dp else{return Ok(());};
        let actions = view
            .find_view_by_id(crate::r::ID_ACTION_BUTTONS as i32)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let params = actions.view().layout_params()?;
        if let Some(params) = &params {
            native_frame_layout_client::FrameLayout::layout_params_gravity(params)?;
        }
        let params = params.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut margins = params.margins()?;
        let top = dp.overview_actions_top_margin_px;
        let bottom = if dp.is_tablet
            && crate::config::feature_flags::FeatureFlags::enable_grid_only_overview(
                self.activity
                    .upgrade()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .application_context(),
            )? {
            dp.stashed_taskbar_height
        } else {
            let task = self
                .task_size
                .borrow()
                .clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let task = task.values()?;
            dp.height_px
                .wrapping_sub(task[3])
                .wrapping_sub(top)
                .wrapping_sub(dp.overview_actions_height)
        };
        margins[1] = top;
        margins[3] = bottom;
        params.set_margin_fields(margins)
    }
    /// Caller supplies this exact Actions receiver; the alpha helper targets
    /// the actual action_buttons View. The borrow ends before UI work.
    fn set_alpha_value(&self,index:i32,value:f32)->Result<(),CallbackFailure>{
        let alphas=self.alphas()?;
        alphas.set_value(index,value)
    }
    fn alphas(&self) -> Result<Rc<MultiValueAlpha>, CallbackFailure> {
        self.alphas
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn on_click(&self, _view: &View) -> Result<(), CallbackFailure> {
        if self.callbacks.borrow().is_none() {
            return Ok(());
        }
        Err(crate::boundary(
            "OverviewActions bound overlay click callbacks are outside cold Home",
        ))
    }
}
// Original LayoutUtils.setViewEnabled, using real ViewGroup declaration facts.
fn set_view_enabled(view: &native_view_client::ScopedViewResult<'_>, enabled: bool)
    -> Result<(), CallbackFailure> {
    view.view().set_enabled(enabled)?;
    if view.is_view_group() {
        let mut index = 0;
        while index < view.view().child_count()? {
            view.view().with_child_at(index,|child|{
                set_view_enabled(child.ok_or_else(native_throwable_sdk::null_pointer_failure)?,enabled)
            })?;
            index += 1;
        }
    }
    Ok(())
}
static INTERFACES: crate::views::declared_view::LauncherViewInterfaces =
    crate::views::declared_view::LauncherViewInterfaces {
        set_insets: Some(|result, insets| {
            let actions = CLASS.borrow(result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            unsafe { actions.fields().set_insets(actions.view(), insets) }
        }),
        ..crate::views::declared_view::LauncherViewInterfaces::INHERITED
    };

impl ViewOverrides<OverviewActionsView> for OverviewActionsView {
    const CALLBACKS: ViewCallbacks<Self> = ViewCallbacks {
        on_finish_inflate: Some(|entry| unsafe { entry.fields().finish_inflate(entry.view()) }),
        ..ViewCallbacks::INHERITED
    };
}

impl ViewClick<OverviewActionsView> for OverviewActionsView {
    fn on_click(fields: &Self, clicked: &ScopedViewResult<'_>, _owner: &ViewOwner<'_>)
        -> Result<(), CallbackFailure> {
        fields.on_click(clicked.view())
    }
}

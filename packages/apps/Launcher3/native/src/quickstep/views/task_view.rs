// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TaskView/GroupedTaskView pooled cold constructors and inflated fields.
//! These are their real FrameLayout subclasses, never placeholder task Views.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{
    digital_well_being_toast::DigitalWellBeingToast,
    fullscreen_draw_params::FullscreenDrawParams,
    icon_view::IconView,
    recents_activity::{self, RecentsActivity},
    task_thumbnail_view::TaskThumbnailView,
};
use crate::{
    quickstep::util::border_animator::BorderAnimator,
    util::transforming_touch_delegate::TransformingTouchDelegate,
};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, OwnedView, ScopedViewResult, ViewWeak, View, ViewCallback,
    ViewCallbacks, ViewClass, ViewClick, ViewMember, ViewOverrides, ViewOwner, ViewResult};
use std::{cell::{Cell, OnceCell, RefCell}, sync::Arc};

pub(super) static CLASS: ViewClass<TaskView> = ViewClass::new();

pub(super) fn cast_failure() -> CallbackFailure {
    native_throwable_sdk::class_cast_message(Some(
        &"View has no required original Quickstep declaring class".to_utf16_vec(),
    ))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    Task,
    Grouped,
    Desktop,
}
impl TaskKind {
    fn name(self) -> &'static str {
        match self {
            Self::Task => "com.android.quickstep.views.TaskView",
            Self::Grouped => "com.android.quickstep.views.GroupedTaskView",
            Self::Desktop => "com.android.quickstep.views.DesktopTaskView",
        }
    }
}
#[derive(Clone, Copy)]
struct DesktopModes {
    one: bool,
    two: bool,
}
pub struct DesktopClassFields {
    supported: once_cell::sync::OnceCell<Result<DesktopModes, CallbackFailure>>,
}
impl DesktopClassFields {
    pub fn new() -> Self {
        Self {
            supported: once_cell::sync::OnceCell::new(),
        }
    }
    fn modes(&self) -> Result<DesktopModes, CallbackFailure> {
        self.supported
            .get_or_init(|| {
                // The two original static final fields are both initialized before
                // DESKTOP_MODE_SUPPORTED's OR expression is evaluated.
                let one = native_system_properties_read_sdk::get_boolean(
                    "persist.wm.debug.desktop_mode",
                    false,
                )?;
                let two = native_system_properties_read_sdk::get_boolean(
                    "persist.wm.debug.desktop_mode_2",
                    false,
                )?;
                Ok(DesktopModes { one, two })
            })
            .clone()
    }
    pub fn mode_supported(&self) -> Result<bool, CallbackFailure> {
        let modes = self.modes()?;
        Ok(modes.one || modes.two)
    }
    pub fn proto_two_enabled(&self) -> Result<bool, CallbackFailure> {
        Ok(self.modes()?.two)
    }
}
#[path = "task_view_binding.rs"]
mod binding;
pub(super) use binding::{TaskCard, TaskCardContent};
#[path = "task_view_transform.rs"]
mod transform;
#[path = "grouped_task_layout.rs"]
mod grouped_layout;

pub struct TaskView {
    kind: TaskKind,
    activity: RefCell<Option<Arc<dyn RecentsActivity>>>,
    fullscreen_params: RefCell<Option<Arc<FullscreenDrawParams>>>,
    digital_well_being: OnceCell<DigitalWellBeingToast>,
    digital_well_being_two: OnceCell<DigitalWellBeingToast>,
    border: RefCell<Option<BorderAnimator>>,
    snapshot: RefCell<Option<ViewMember<TaskThumbnailView>>>,
    icon: RefCell<Option<ViewMember<IconView>>>,
    snapshot_two: RefCell<Option<ViewMember<TaskThumbnailView>>>,
    icon_two: RefCell<Option<ViewMember<IconView>>>,
    icon_touch_delegate: RefCell<Option<TransformingTouchDelegate>>,
    icon_touch_delegate_two: RefCell<Option<TransformingTouchDelegate>>,
    task_id_container: Cell<[i32; 2]>,
    bound_tasks: RefCell<Option<TaskCardContent>>,
    own_view: OnceCell<ViewWeak<Self>>,
    task_icons: RefCell<[binding::TaskIconSlot; 2]>,
    transform: RefCell<transform::TaskTransform>,
    task_view_id: Cell<i32>,
    // Original scalar constructor prefix, before a task is bound.
    non_grid_scale: Cell<f32>,
    dismiss_scale: Cell<f32>,
    focus_transition_progress: Cell<f32>,
    stable_alpha: Cell<f32>,
    is_clickable_as_live_tile: Cell<bool>,
    icon_center_coordinates: RefCell<[f32; 2]>,
    icon_two_center_coordinates: RefCell<[f32; 2]>,
    last_touch_down: RefCell<Option<native_geometry_client::PointF>>,
    desktop: super::desktop_task_view::DesktopFields,
}
// Inward child fields retain the actual child without retaining its outward Window/Context.
pub(super) fn child<T>(
    field: &RefCell<Option<ViewMember<T>>>, view: &View,
) -> Result<OwnedView<T>, CallbackFailure> {
    let member = field.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    member.acquire(&view.owner())
}

fn assign_child<T: 'static>(
    field: &RefCell<Option<ViewMember<T>>>,
    result: Option<ViewResult>,
    class: &'static ViewClass<T>,
) -> Result<(), CallbackFailure> {
    let member = result.as_ref().map(|result| {
        class.borrow(result)?.map(|view| view.member()).ok_or_else(cast_failure)
    }).transpose()?;
    drop(field.replace(member));
    Ok(())
}

impl TaskView {
    pub(super) fn declaration_name(&self) -> &'static str { self.kind.name() }
    pub fn construct(
        context: &ConstructorContext,
        attrs: Option<&native_system_resources_client::XmlParserSdkView>,
        activity: Arc<dyn RecentsActivity>,
        
    ) -> Result<ViewResult, CallbackFailure> {
        Self::construct_kind(TaskKind::Task, context, attrs, activity)
    }
    pub fn construct_grouped(
        context: &ConstructorContext,
        attrs: Option<&native_system_resources_client::XmlParserSdkView>,
        activity: Arc<dyn RecentsActivity>,
        
    ) -> Result<ViewResult, CallbackFailure> {
        Self::construct_kind(TaskKind::Grouped, context, attrs, activity)
    }
    pub fn construct_desktop(
        context: &ConstructorContext,
        attrs: Option<&native_system_resources_client::XmlParserSdkView>,
        activity: Arc<dyn RecentsActivity>,
        
    ) -> Result<ViewResult, CallbackFailure> {
        Self::construct_kind(TaskKind::Desktop, context, attrs, activity)
    }
    fn construct_kind(
        kind: TaskKind,
        context: &ConstructorContext,
        attrs: Option<&native_system_resources_client::XmlParserSdkView>,
        expected: Arc<dyn RecentsActivity>,
        
    ) -> Result<ViewResult, CallbackFailure> {
        if kind == TaskKind::Desktop {
            // The new DesktopTaskView expression initializes that declaring
            // class even when TaskView's keyboard flag short-circuits its OR.
            crate::image::class_fields()?
                .desktop_task_fields
                .mode_supported()?;
        }
        let fields = Self {
            kind,
            activity: RefCell::new(None),
            fullscreen_params: RefCell::new(None),
            digital_well_being: OnceCell::new(),
            digital_well_being_two: OnceCell::new(),
            border: RefCell::new(None),
            snapshot: RefCell::new(None),
            icon: RefCell::new(None),
            snapshot_two: RefCell::new(None),
            icon_two: RefCell::new(None),
            icon_touch_delegate: RefCell::new(None),
            icon_touch_delegate_two: RefCell::new(None),
            task_id_container: Cell::new([-1, -1]),
            bound_tasks: RefCell::new(None),
            own_view: OnceCell::new(),
            task_icons: RefCell::new(Default::default()),
            transform: RefCell::new(transform::TaskTransform::default()),
            task_view_id: Cell::new(-1),
            non_grid_scale: Cell::new(1.0),
            dismiss_scale: Cell::new(1.0),
            focus_transition_progress: Cell::new(1.0),
            stable_alpha: Cell::new(1.0),
            is_clickable_as_live_tile: Cell::new(true),
            icon_center_coordinates: RefCell::new([0.0; 2]),
            icon_two_center_coordinates: RefCell::new([0.0; 2]),
            last_touch_down: RefCell::new(None),
            desktop: super::desktop_task_view::DesktopFields::uninitialized(),
        };
        let declaration = if kind == TaskKind::Grouped {
            CLASS.declare_movable::<GroupedTaskCallbacks>(fields, kind.name())
        } else {
            CLASS.declare_movable::<TaskCallbacks>(fields, kind.name())
        };
        let result = native_frame_layout_client::FrameLayout::new_subclass(
            context,
            attrs,
            &kind.name().to_utf16_vec(),
            declaration,
        )?;
        let task = CLASS.borrow(&result)?.ok_or_else(cast_failure)?;
        let this = task.fields();
        *this.last_touch_down.borrow_mut() = Some(native_geometry_client::PointF::new()?);
        let activity = recents_activity::from_context(context, &expected)?;
        let old = this.activity.replace(Some(activity.clone()));
        drop(old);
        let original_view = task.downgrade()?;
        this.own_view.set(original_view.clone()).map_err(|_| crate::boundary("TaskView receiver already bound"))?;
        let original_view = original_view.erase();
        CLASS.set_click_listener::<TaskClick>(&result, Some(&original_view))?;
        *this.fullscreen_params.borrow_mut() = Some(FullscreenDrawParams::new(context)?);
        let toast = DigitalWellBeingToast::new(activity.clone(), original_view.clone())?;
        this.digital_well_being.set(toast)
            .map_err(|_| crate::boundary("TaskView toast was already initialized"))?;
        let keyboard_highlight =
            crate::config::feature_flags::FeatureFlags::enable_keyboard_quick_switch(
                &activity.application_context(),
            )? || crate::image::class_fields()?
                .desktop_task_fields
                .mode_supported()?;
        result.view().set_will_not_draw(!keyboard_highlight)?;
        let theme = context
            .theme()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut parser = attrs
            .map(|attrs| {
                native_system_resources_client::XmlResourceParser::from_sdk_view(attrs.clone())
                    .map_err(|_| {
                        crate::boundary("TaskView received an invalid original AttributeSet")
                    })
            })
            .transpose()?;
        let mut values = match parser.as_mut() {
            Some(parser) => {
                theme.obtain_styled_attributes_xml_classified(parser, &crate::r::TASKVIEW, 0, 0)?
            }
            None => theme.obtain_styled_attributes_null_classified(&crate::r::TASKVIEW, 0, 0)?,
        };
        if keyboard_highlight {
            let interpolator = BorderAnimator::class_interpolator()?;
            let radius = this.fullscreen_params()?.corner_radius as i32;
            let color = values.get_color(crate::r::TASKVIEW_BORDERCOLOR, -1)? as u32;
            let resources = context
                .resources()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let width = resources
                .dimension(crate::r::DIMEN_KEYBOARD_QUICK_SWITCH_BORDER_WIDTH)
                .map_err(|error| error.into_callback_failure())?;
            *this.border.borrow_mut() = Some(BorderAnimator::new(
                radius,
                color,
                width,
                original_view.clone(),
                interpolator,
            )?);
        }
        values.recycle_classified()?;
        if kind == TaskKind::Grouped {
            let toast = DigitalWellBeingToast::new(activity, original_view)?;
            this.digital_well_being_two.set(toast)
                .map_err(|_| crate::boundary("GroupedTaskView secondary toast was already initialized"))?;
        }
        if kind == TaskKind::Desktop {
            this.desktop.initialize();
        }
        drop(task);
        Ok(result)
    }
    fn fullscreen_params(&self) -> Result<Arc<FullscreenDrawParams>, CallbackFailure> {
        self.fullscreen_params.borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(super) unsafe fn launch_recents_task(
        &self,
        card: &View,
        launcher: &crate::launcher::Launcher,
        completed: Option<crate::quickstep_transition_manager::LaunchCompleted>,
    ) -> Result<Option<crate::quickstep_transition_manager::app_launch::TaskLaunch>, CallbackFailure> {
        let Some(task_id) = self.fullscreen_launch_task_id()? else { return Ok(None); };
        let (bounds, radius) = self.fullscreen_launch_geometry(card)?;
        let display = card.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { launcher.app_transition_manager()?.launch_recents_task(task_id, display.id(), bounds, radius, completed) }
    }

    pub(super) fn fullscreen_launch_task_id(&self) -> Result<Option<i32>, CallbackFailure> {
        if self.kind != TaskKind::Task {
            return Err(crate::boundary("This task card requires its own launch path"));
        }
        Ok(self.task_identity()[0].map(|(task, _user)| task))
    }

    pub(super) fn fullscreen_launch_geometry(&self, view: &View) -> Result<([i32; 4], f32), CallbackFailure> {
        let snapshot = child(&self.snapshot, view)?;
        let bounds = snapshot.view().bounds_on_screen()?;
        let radius = self.fullscreen_params()?.current_drawn_corner_radius();
        Ok((bounds, radius))
    }
    unsafe fn finish_inflate(&self, view: &View) -> Result<(), CallbackFailure> {
        // FrameLayout/ViewGroup do not override onFinishInflate.
        assign_child(
            &self.snapshot, view.find_view_by_id(crate::r::ID_SNAPSHOT as i32)?,
            &super::task_thumbnail_view::CLASS,
        )?;
        assign_child(
            &self.icon, view.find_view_by_id(crate::r::ID_ICON as i32)?, &super::icon_view::CLASS,
        )?;
        let icon = self.icon.borrow().clone();
        let icon = icon.map(|member| member.acquire(&view.owner())).transpose()?;
        *self.icon_touch_delegate.borrow_mut() = Some(TransformingTouchDelegate::new(
            icon.as_ref().map(OwnedView::result),
        )?);
        if self.kind == TaskKind::Grouped {
            assign_child(
                &self.snapshot_two, view.find_view_by_id(crate::r::ID_BOTTOMRIGHT_SNAPSHOT as i32)?,
                &super::task_thumbnail_view::CLASS,
            )?;
            assign_child(
                &self.icon_two, view.find_view_by_id(crate::r::ID_BOTTOMRIGHT_ICON as i32)?,
                &super::icon_view::CLASS,
            )?;
            let icon = self.icon_two.borrow().clone();
            let icon = icon.map(|member| member.acquire(&view.owner())).transpose()?;
            *self.icon_touch_delegate_two.borrow_mut() = Some(TransformingTouchDelegate::new(
                icon.as_ref().map(OwnedView::result),
            )?);
        }
        if self.kind == TaskKind::Desktop {
            let activity = self.activity.borrow()
                .clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { self.desktop.finish_inflate(
                view,
                &activity,
                self.fullscreen_params()?.corner_radius,
                &self.icon,
            ) }?;
        }
        Ok(())
    }
}

struct TaskCallbacks;
impl ViewOverrides<TaskView> for TaskCallbacks {
    const CALLBACKS: ViewCallbacks<TaskView> = ViewCallbacks {
        on_finish_inflate: Some(on_finish_inflate),
        ..ViewCallbacks::INHERITED
    };
}

struct GroupedTaskCallbacks;
impl ViewOverrides<TaskView> for GroupedTaskCallbacks {
    const CALLBACKS: ViewCallbacks<TaskView> = ViewCallbacks {
        on_measure: Some(grouped_layout::measure),
        ..TaskCallbacks::CALLBACKS
    };
}

fn on_finish_inflate(receiver: ViewCallback<'_, TaskView>) -> Result<(), CallbackFailure> {
    unsafe { receiver.fields().finish_inflate(receiver.view()) }
}

struct TaskClick;
impl ViewClick<TaskView> for TaskClick {
    fn on_click(task: &TaskView, card: &ScopedViewResult<'_>, _owner: &ViewOwner<'_>)
        -> Result<(), CallbackFailure> {
        if task.bound_tasks.borrow().is_none() {
            return Ok(());
        }
        let Some(parent) = card.view().parent()? else { return Ok(()); };
        let Some(parent) = parent.as_view()? else { return Ok(()); };
        let overview = super::recents_view::CLASS.borrow(&parent)?.ok_or_else(cast_failure)?;
        unsafe { overview.fields().launch_task_card(card, None) }.map(|_| ())
    }
}

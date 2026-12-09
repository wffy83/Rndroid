// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original invisible Home drop bar: same children, arrays, listener registration,
//! insets and first two-button measure/layout. No advanced drag entry is supplied.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{
    button_drop_target::{Button, TOOLTIP_DEFAULT},
    dragndrop::launcher_drag_controller::LauncherDragController,
    launcher::Launcher,
    views::declared_view::DeclaredClass,
};
use native_application_abi::Reference;
use native_frame_layout_client::FrameLayout;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::XmlParserSdkView;
use native_text_view_client::TextView;
use native_view_client::{
    ConstructorContext, View, ViewCallbacks, ViewClass, ViewOverrides, ViewResult, ViewWeak,
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::Mutex,
};

pub struct DropTargetBarClassFields {
    default_interpolator: Mutex<Option<native_interpolator_client::Interpolator>>,
}
impl DropTargetBarClassFields {
    pub fn new() -> Self {
        Self {
            default_interpolator: Mutex::new(None),
        }
    }
    pub fn initialize(&self) -> Result<(), CallbackFailure> {
        let present = self.default_interpolator.lock().unwrap().is_some();
        if !present {
            let value = crate::image::class_fields()?.interpolator_fields.accel();
            let mut field = self.default_interpolator.lock().unwrap();
            if field.is_none() {
                *field = Some(value);
            }
        }
        Ok(())
    }
}
struct FadeEnd {
    view: ViewWeak<DropTargetBar>,
}
impl FadeEnd {
    fn run(&self) -> Result<(), CallbackFailure> {
        crate::anim::alpha_update_listener::update_visibility(&self.view.rooted()?)
    }
}
pub struct DropTargetBar {
    activity: RefCell<Option<Weak<Launcher>>>,
    view: RefCell<Option<ViewWeak<Self>>>,
    fade_end: RefCell<Option<Rc<FadeEnd>>>,
    defer_on_drag_end: Cell<bool>,
    visible: Cell<bool>,
    is_vertical: Cell<bool>,
    drop_targets: RefCell<Option<Vec<Option<Button>>>>,
    temp_targets: RefCell<Option<Vec<Option<Button>>>>,
    current_animation: RefCell<Option<Reference>>,
}
pub(crate) static CLASS: ViewClass<DropTargetBar> = ViewClass::new();

impl DeclaredClass for DropTargetBar {
    const NAME: &'static str = "com.android.launcher3.DropTargetBar";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}

impl DropTargetBar {
    pub unsafe fn construct(
        context: &ConstructorContext,
        attrs: Option<&XmlParserSdkView>,
        style: i32,
        expected: Weak<Launcher>,
        
    ) -> Result<ViewResult, CallbackFailure> {
        crate::image::class_fields()?
            .drop_target_bar_fields
            .initialize()?;
        if style != 0 {
            return Err(crate::boundary(
                "DropTargetBar nonzero-style constructor is outside initial XML",
            ));
        }
        let fields = Self {
            activity: RefCell::new(None),
            view: RefCell::new(None),
            fade_end: RefCell::new(None),
            defer_on_drag_end: Cell::new(false),
            visible: Cell::new(false),
            is_vertical: Cell::new(false),
            drop_targets: RefCell::new(None),
            temp_targets: RefCell::new(None),
            current_animation: RefCell::new(None),
        };
        let declaration = CLASS.declare::<Self>(fields, Self::NAME)
            .with_interfaces(&crate::views::declared_view::VIEW_INTERFACES, &INTERFACES);
        let result = FrameLayout::new_subclass(context, attrs, &Self::NAME.to_utf16_vec(), declaration)?;
        let declared = CLASS.borrow(&result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let this = declared.fields();
        let original = declared.downgrade()?;
        *this.view.borrow_mut() = Some(original.clone());
        // Original first instance initializer captures this before Launcher lookup.
        let fade = Rc::new(FadeEnd {
            view: original.clone(),
        });
        let old = this.fade_end.replace(Some(fade));
        drop(old);
        this.is_vertical.set(true);
        let launcher = crate::views::activity_context::lookup_launcher(Some(context), &expected)?;
        let old = this.activity.replace(Some(Rc::downgrade(&launcher)));
        drop(old);
        Ok(result)
    }
    fn original_view_field(&self) -> Result<ViewWeak<Self>, CallbackFailure> {
        self.view
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn launcher(&self) -> Result<Rc<Launcher>, CallbackFailure> {
        self.activity
            .borrow()
            .as_ref()
            .and_then(Weak::upgrade)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn targets(&self) -> Result<Vec<Option<Button>>, CallbackFailure> {
        self.drop_targets
            .borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn temp(&self, index: usize) -> Result<Button, CallbackFailure> {
        self.temp_targets
            .borrow()
            .as_ref()
            .and_then(|values| values.get(index))
            .and_then(Clone::clone)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn finish(&self, view: &View) -> Result<(), CallbackFailure> {
        // FrameLayout inherits the original empty View.onFinishInflate.
        let owner = view.owner();
        let count = view.child_count()? as usize;
        let old = self.drop_targets.replace(Some(vec![None; count]));
        drop(old);
        for index in 0..count {
            let child = view
                .child_at(index as i32)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let button = Button::from_result(&child)?;
            let mut values = self.targets()?;
            values[index] = Some(button.clone());
            let old = self.drop_targets.replace(Some(values));
            drop(old);
            button.with_view(&owner, |button, _| {
                button.set_drop_target_bar(&self.original_view_field()?)
            })?;
        }
        let count = view.child_count()? as usize;
        let old = self.temp_targets.replace(Some(vec![None; count]));
        drop(old);
        Ok(())
    }
    pub(crate) fn setup(
        bar: &native_view_client::OwnedView<Self>,
        controller: &Rc<LauncherDragController>,
    ) -> Result<(), CallbackFailure> {
        controller.add_bar_drag_listener(bar.member())?;
        for target in bar.fields().targets()? {
            let target = target.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            controller.add_button_target(target)?;
        }
        Ok(())
    }
    pub fn set_insets(&self, view: &View, insets: [i32; 4]) -> Result<(), CallbackFailure> {
        let params = view
            .layout_params()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // The real FrameLayout cast precedes any original mutation.
        FrameLayout::layout_params_gravity(&params)?;
        let grid = self.launcher()?.device_profile()?;
        self.is_vertical.set(grid.is_vertical_bar_layout());
        params.set_margin_fields(insets)?;
        let margin = if grid.is_tablet {
            let columns = grid.invariant_profile()?.fields().num_columns;
            let cell_width = grid.layout().cell_width_px;
            (grid
                .width_px
                .wrapping_sub(2i32.wrapping_mul(grid.edge_margin_px))
                .wrapping_sub(columns.wrapping_mul(cell_width)))
            .wrapping_div(2i32.wrapping_mul(columns.wrapping_add(1)))
            .wrapping_add(grid.edge_margin_px)
        } else {
            view.context()?
                .resources()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .dimension(crate::r::DROP_TARGET_BAR_MARGIN_HORIZONTAL)
                .map_err(|e| e.into_callback_failure())?
        };
        let (top, bottom, bar_size) = {
            let fields = grid.layout();
            (
                fields.drop_target_bar_top_margin_px,
                fields.drop_target_bar_bottom_margin_px,
                fields.drop_target_bar_size_px,
            )
        };
        let mut margins = params.margins()?;
        margins[1] = margins[1].wrapping_add(top);
        margins[3] = margins[3].wrapping_add(bottom);
        let width = grid
            .available_width_px
            .wrapping_sub(2i32.wrapping_mul(margin));
        params.set_size_fields(width, bar_size)?;
        if self.is_vertical.get() {
            margins[0] = grid.width_px.wrapping_sub(width) / 2;
            margins[2] = grid.width_px.wrapping_sub(width) / 2;
        }
        params.set_margin_fields(margins)?;
        FrameLayout::set_layout_params_gravity(&params, 0x31)?;
        let dp = self.launcher()?.device_profile()?;
        let (horizontal, vertical) = {
            let fields = dp.layout();
            (
                fields.drop_target_horizontal_padding_px,
                fields.drop_target_vertical_padding_px,
            )
        };
        view.set_layout_params(Some(&params))?;
        let owner = view.owner();
        for button in self.targets()? {
            let button = button.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            button.with_view(&owner, |button, view| {
                let size = grid.layout().drop_target_text_size_px;
                TextView::set_text_size(view, 0, size as f32)?;
                button.set_tooltip_location(TOOLTIP_DEFAULT)?;
                view.set_padding([horizontal, vertical, horizontal, vertical])
            })?;
        }
        Ok(())
    }
    fn visible_buttons(&self) -> Result<usize, CallbackFailure> {
        let mut count = 0;
        for target in self.targets()? {
            let target = target.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if target.result()?.view().visibility()? != 8 {
                let mut values = self
                    .temp_targets
                    .borrow()
                    .clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                values[count] = Some(target);
                let old = self.temp_targets.replace(Some(values));
                drop(old);
                count += 1;
            }
        }
        Ok(count)
    }
    unsafe fn measure(&self, view: &View, width: i32, height: i32) -> Result<(), CallbackFailure> {
        let owner = view.owner();
        let width = width & 0x3fff_ffff;
        let height = height & 0x3fff_ffff;
        let height_spec = height | 0x4000_0000;
        let count = self.visible_buttons()?;
        if count == 1 {
            let first = self.temp(0)?;
            unsafe { first.with_view(&owner, |button, view| {
                let size = self
                    .launcher()?
                    .device_profile()?
                    .layout()
                    .drop_target_text_size_px;
                TextView::set_text_size(view, 0, size as f32)?;
                button.set_text_visible(view, true)?;
                button.set_icon_visible(view, true)?;
                view.measure(spec_at_most(width), height_spec)?;
                button.resize_text_to_fit(view)?;
                Ok(())
            }) }?;
        } else if count == 2 {
            let dp = self.launcher()?.device_profile()?;
            let (vertical, horizontal) = {
                let fields = dp.layout();
                (
                    fields.drop_target_vertical_padding_px,
                    fields.drop_target_horizontal_padding_px,
                )
            };
            let first = self.temp(0)?;
            let second = self.temp(1)?;
            for target in [&first, &second] {
                unsafe { target.with_view(&owner, |button, view| {
                    let size = dp.layout().drop_target_text_size_px;
                    TextView::set_text_size(view, 0, size as f32)?;
                    button.set_text_visible(view, true)?;
                    button.set_icon_visible(view, true)?;
                    button.set_text_multi_line(view, false)?;
                    view.set_padding([horizontal, vertical, horizontal, vertical])
                }) }?;
            }
            let gap = dp.layout().drop_target_gap_px;
            let mut available = dp.available_width_px.wrapping_sub(gap);
            if dp.is_two_panels {
                available /= 2;
            }
            let mut width_spec = spec_at_most(available);
            first.result()?.view().measure(width_spec, height_spec)?;
            if !self.is_vertical.get()
                && unsafe { first.with_view(&owner, |button, view| button.is_text_truncated(view, available)) }?
            {
                unsafe { first.with_view(&owner, |button, view| button.set_icon_visible(view, false)) }?;
                unsafe { second.with_view(&owner, |button, view| button.set_icon_visible(view, false)) }?;
                first.with_view(&owner, |button, view| {
                    button.set_text_multi_line(view, true)?;
                    view.set_padding([horizontal, vertical / 2, horizontal, vertical / 2])
                })?;
            }
            if !dp.is_two_panels {
                available = available.wrapping_sub(
                    first.result()?.view().measured_size()?[0]
                        .wrapping_add(dp.layout().drop_target_gap_px),
                );
                width_spec = spec_at_most(available);
            }
            second.result()?.view().measure(width_spec, height_spec)?;
            if !self.is_vertical.get()
                && unsafe { second.with_view(&owner, |button, view| button.is_text_truncated(view, available)) }?
            {
                unsafe { second.with_view(&owner, |button, view| button.set_icon_visible(view, false)) }?;
                unsafe { first.with_view(&owner, |button, view| button.set_icon_visible(view, false)) }?;
                second.with_view(&owner, |button, view| {
                    button.set_text_multi_line(view, true)?;
                    view.set_padding([horizontal, vertical / 2, horizontal, vertical / 2])
                })?;
            }
            let a = unsafe { first.with_view(&owner, |button, view| button.resize_text_to_fit(view)) }?;
            let b = unsafe { second.with_view(&owner, |button, view| button.resize_text_to_fit(view)) }?;
            let size = java_min(a, b);
            if TextView::text_size(first.result()?.view())? != size
                || TextView::text_size(second.result()?.view())? != size
            {
                TextView::set_text_size(first.result()?.view(), 2, size)?;
                TextView::set_text_size(second.result()?.view(), 2, size)?;
            }
        }
        view.set_measured_dimension(width, height)
    }
    fn layout(
        &self,
        view: &View,
        _changed: bool,
        bounds: [i32; 4],
    ) -> Result<(), CallbackFailure> {
        let count = self.visible_buttons()?;
        if count == 0 {
            return Ok(());
        }
        let launcher = self.launcher()?;
        let dp = launcher.device_profile()?;
        let scale = dp.workspace_spring_load_scale(&launcher.base.constructor_context()?)?;
        let workspace = launcher.workspace()?;
        let center = if dp.is_two_panels {
            bounds[2].wrapping_sub(bounds[0]) / 2
        } else {
            let workspace = workspace.acquire(&view.owner())?.view().bounds()?;
            let workspace_center = workspace[0].wrapping_add(workspace[2]) / 2;
            let insets = dp.insets();
            let padding = dp.layout().workspace_padding;
            let cell_center = (insets[0]
                .wrapping_add(padding[0])
                .wrapping_add(dp.width_px.wrapping_sub(insets[2]).wrapping_sub(padding[2])))
                / 2;
            let offset = (cell_center.wrapping_sub(workspace_center) as f32 * scale) as i32;
            workspace_center
                .wrapping_add(offset)
                .wrapping_sub(bounds[0])
        };
        if count == 1 {
            let first = self.temp(0)?.result()?;
            let size = first.view().measured_size()?;
            first.view().layout([
                center.wrapping_sub(size[0] / 2),
                0,
                center.wrapping_add(size[0] / 2),
                size[1],
            ])?;
        } else if count == 2 {
            let gap = dp.layout().drop_target_gap_px;
            let left = self.temp(0)?.result()?;
            let right = self.temp(1)?.result()?;
            let ls = left.view().measured_size()?;
            let rs = right.view().measured_size()?;
            if dp.is_two_panels {
                left.view().layout([
                    center.wrapping_sub(ls[0]).wrapping_sub(gap / 2),
                    0,
                    center.wrapping_sub(gap / 2),
                    ls[1],
                ])?;
                right.view().layout([
                    center.wrapping_add(gap / 2),
                    0,
                    center.wrapping_add(gap / 2).wrapping_add(rs[0]),
                    rs[1],
                ])?;
            } else {
                let panel = (dp.get_cell_layout_width() as f32 * scale) as i32;
                let extra = panel
                    .wrapping_sub(ls[0])
                    .wrapping_sub(rs[0])
                    .wrapping_sub(gap);
                let start = center.wrapping_sub(panel / 2).wrapping_add(extra / 2);
                let end = start.wrapping_add(ls[0]);
                let rstart = end.wrapping_add(gap);
                left.view().layout([start, 0, end, ls[1]])?;
                right
                    .view()
                    .layout([rstart, 0, rstart.wrapping_add(rs[0]), rs[1]])?;
            }
        }
        Ok(())
    }
    pub fn animate_to_visibility(
        &self,
        _view: &View,
        visible: bool,
    ) -> Result<(), CallbackFailure> {
        if self.visible.get() == visible {
            return Ok(());
        }
        Err(crate::boundary(
            "DropTargetBar active drag fade is outside initial Home",
        ))
    }
}
fn spec_at_most(size: i32) -> i32 {
    (size & 0x3fff_ffff) | i32::MIN
}
fn java_min(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        a
    } else if b.is_nan() {
        b
    } else if a == 0. && b == 0. {
        f32::from_bits(a.to_bits() | b.to_bits())
    } else if a <= b {
        a
    } else {
        b
    }
}
static INTERFACES: crate::views::declared_view::LauncherViewInterfaces =
    crate::views::declared_view::LauncherViewInterfaces {
        set_insets: Some(|result, insets| {
            let bar = CLASS.borrow(result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            bar.fields().set_insets(bar.view(), insets)
        }),
        ..crate::views::declared_view::LauncherViewInterfaces::INHERITED
    };

impl ViewOverrides<DropTargetBar> for DropTargetBar {
    const CALLBACKS: ViewCallbacks<Self> = ViewCallbacks {
        on_finish_inflate: Some(|entry| entry.fields().finish(entry.view())),
        on_measure: Some(|entry, width, height| unsafe { entry.fields().measure(entry.view(), width, height) }),
        on_layout: Some(|entry, changed, l, t, r, b| entry.fields().layout(entry.view(), changed, [l,t,r,b])),
        ..ViewCallbacks::INHERITED
    };
}

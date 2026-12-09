// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Declared AndroidX and Material Views inflated by SettingsHomepageActivity and TopLevelSettings:
//! - androidx.coordinatorlayout.widget.CoordinatorLayout
//! - androidx.core.widget.NestedScrollView
//! - com.google.android.material.appbar.AppBarLayout
//! - com.google.android.material.card.MaterialCardView
//! - com.google.android.material.appbar.CollapsingToolbarLayout (title and fade collapse only)
//! - androidx.preference.internal.PreferenceImageView
use crate::homepage_resources as r;
use native_frame_layout_client::FrameLayout;
use native_handler_runtime::CallbackFailure;
use native_image_view_client::ImageView;
use native_linear_layout_client::LinearLayout;
use native_motion_event_client::BorrowedMotionEvent;
use native_over_scroller_client::OverScroller;
use native_text_view_client::TextView;
use native_system_resources_client::XmlParserSdkView;
use native_view_client::{
    ConstructorContext, LayoutParams, View, ViewCallback, ViewCallbacks,
    ViewClass, ViewOverrides, ViewResult,
};
use native_view_configuration_client::ViewConfiguration;
use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        atomic::{AtomicI32, Ordering},
        Arc,
    },
};

const MEASURE_SPEC_MODE_MASK: i32 = 0x3 << 30;
const MEASURE_SPEC_SIZE_MASK: i32 = !MEASURE_SPEC_MODE_MASK;
const MEASURE_SPEC_UNSPECIFIED: i32 = 0;
const MEASURE_SPEC_EXACTLY: i32 = 1 << 30;
const MEASURE_SPEC_AT_MOST: i32 = 2 << 30;

fn spec_mode(spec: i32) -> i32 { spec & MEASURE_SPEC_MODE_MASK }
fn spec_size(spec: i32) -> i32 { spec & MEASURE_SPEC_SIZE_MASK }
fn make_spec(size: i32, mode: i32) -> i32 { (size.max(0) & MEASURE_SPEC_SIZE_MASK) | (mode & MEASURE_SPEC_MODE_MASK) }

fn utf16(text: &str) -> Vec<u16> { text.encode_utf16().collect() }

/// Shared scroll-collapse coordination between CoordinatorLayout (AppBarLayout) and NestedScrollView.
#[derive(Default)]
pub struct AppBarScrollCoordinator {
    app_bar_offset: AtomicI32,
    app_bar_scroll_range: AtomicI32,
}

impl AppBarScrollCoordinator {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn offset(&self) -> i32 { self.app_bar_offset.load(Ordering::Relaxed) }
    pub fn scroll_range(&self) -> i32 { self.app_bar_scroll_range.load(Ordering::Relaxed) }

    /// Consumes vertical scroll delta `dy` (>0 scrolling down/collapsing, <0 scrolling up/expanding)
    /// into the AppBarLayout collapse offset, requesting parent CoordinatorLayout relayout if changed.
    pub fn consume_app_bar_scroll(&self, scroll_view: &View, dy: i32) -> Result<i32, CallbackFailure> {
        let range = self.app_bar_scroll_range.load(Ordering::Relaxed);
        if range <= 0 || dy == 0 {
            return Ok(0);
        }
        let old = self.app_bar_offset.load(Ordering::Relaxed);
        let next = (old + dy).clamp(0, range);
        let consumed = next - old;
        if consumed != 0 {
            self.app_bar_offset.store(next, Ordering::Relaxed);
            if let Some(parent) = scroll_view.parent()? {
                if let Some(coord) = parent.as_view()? {
                    coord.view().request_layout()?;
                }
            }
            // AppBarLayout.OnOffsetChangedListener of a CollapsingToolbarLayout in this hierarchy.
            let root = scroll_view.root_view()?;
            if let Some(collapsing) = root.view().find_view_by_id(r::ID_COLLAPSING_TOOLBAR as i32)? {
                CollapsingToolbarLayout::on_offset_changed(collapsing.view(), next, range)?;
            }
        }
        Ok(consumed)
    }
}

/// Dispatch declared XML custom View classes for SettingsHomepageActivity.
pub fn create_declared_view(
    name: &[u16],
    context: &ConstructorContext,
    attributes: &XmlParserSdkView,
    coordinator: &Arc<AppBarScrollCoordinator>,
) -> Result<Option<ViewResult>, CallbackFailure> {
    let Ok(class_name) = String::from_utf16(name) else {
        return Ok(None);
    };
    match class_name.as_str() {
        "androidx.coordinatorlayout.widget.CoordinatorLayout" => {
            CoordinatorLayout::construct(context, attributes, coordinator.clone()).map(Some)
        }
        "androidx.core.widget.NestedScrollView" => {
            NestedScrollView::construct(context, attributes, coordinator.clone()).map(Some)
        }
        "com.google.android.material.appbar.AppBarLayout" => {
            AppBarLayout::construct(context, attributes).map(Some)
        }
        "com.google.android.material.appbar.CollapsingToolbarLayout" => {
            CollapsingToolbarLayout::construct(context, attributes).map(Some)
        }
        "com.android.settings.widget.SettingsMainSwitchBar" => {
            SettingsMainSwitchBar::construct(context, attributes).map(Some)
        }
        "com.google.android.material.card.MaterialCardView" => {
            MaterialCardView::construct(context, attributes).map(Some)
        }
        "androidx.preference.internal.PreferenceImageView" => {
            PreferenceImageView::construct(context, attributes).map(Some)
        }
        // Existing MainSwitchBar and usage row layout limitations are documented below.
        "com.android.settingslib.widget.MainSwitchBar" => {
            static CLASS: ViewClass<()> = ViewClass::new();
            let name = "com.android.settingslib.widget.MainSwitchBar";
            LinearLayout::new_subclass(context, Some(attributes), &utf16(name), CLASS.declare_inherited((), name)).map(Some)
        }
        "androidx.constraintlayout.widget.ConstraintLayout" => {
            static CLASS: ViewClass<()> = ViewClass::new();
            let name = "androidx.constraintlayout.widget.ConstraintLayout";
            LinearLayout::new_subclass(context, Some(attributes), &utf16(name), CLASS.declare_inherited((), name)).map(Some)
        }
        "com.android.settingslib.widget.LinkTextView" => {
            // LinkTextView(Context, AttributeSet): TextView with textViewStyle; its
            // link-movement/accessibility delegate is unused while the learn-more link is GONE.
            static CLASS: ViewClass<()> = ViewClass::new();
            let name = "com.android.settingslib.widget.LinkTextView";
            TextView::new_styled_subclass(context, Some(attributes), TEXT_VIEW_STYLE,
                &utf16(name), CLASS.declare_inherited((), name)).map(Some)
        }
        _ => Ok(None),
    }
}

/// com.android.internal.R.attr.textViewStyle.
const TEXT_VIEW_STYLE: i32 = 0x0101_0084;

// Local deviation (BACKLOG): MainSwitchBar's constructor-time inflation of
// settingslib_main_switch_bar runs when MainSwitchPreference binds the bar
// (preference_screen::bind_main_switch); UsageProgressBarPreference's ConstraintLayout row is a
// horizontal LinearLayout (its start/end/baseline constraints reduce to that order while
// total_summary and custom_content stay empty/GONE).
// ---------------------------------------------------------------------------
// androidx.coordinatorlayout.widget.CoordinatorLayout
// ---------------------------------------------------------------------------

struct CoordinatorLayout {
    coordinator: Arc<AppBarScrollCoordinator>,
}

impl CoordinatorLayout {
    const NAME: &'static str = "androidx.coordinatorlayout.widget.CoordinatorLayout";

    fn construct(
        context: &ConstructorContext,
        attributes: &XmlParserSdkView,
        coordinator: Arc<AppBarScrollCoordinator>,
    ) -> Result<ViewResult, CallbackFailure> {
        static CLASS: ViewClass<CoordinatorLayout> = ViewClass::new();
        let declaration = CLASS.declare::<Self>(Self { coordinator }, Self::NAME);
        View::new_group_subclass(context, Some(attributes), 0, &utf16(Self::NAME), declaration)
    }

    fn generate_layout_params(_entry: ViewCallback<'_, Self>, context: Option<&ConstructorContext>,
        attrs: Option<&XmlParserSdkView>) -> Result<LayoutParams, CallbackFailure> {
        let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let attrs = attrs.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { FrameLayout::new_layout_params(context, attrs, None, None) }
    }

    fn generate_default_layout_params(_entry: ViewCallback<'_, Self>) -> Result<Option<LayoutParams>, CallbackFailure> {
        FrameLayout::layout_params(-2, -2).map(Some)
    }

    fn on_measure(
        entry: ViewCallback<'_, Self>,

        width_spec: i32,
        height_spec: i32,
    ) -> Result<(), CallbackFailure> {
        let this = entry.fields();
        let group = entry.view();
        let padding = group.padding()?;
        let parent_w = spec_size(width_spec);
        let parent_h = spec_size(height_spec);
        let avail_w = (parent_w - padding[0] - padding[2]).max(0);
        let avail_h = (parent_h - padding[1] - padding[3]).max(0);

        let child_w_spec = make_spec(avail_w, MEASURE_SPEC_EXACTLY);
        let count = group.child_count()?;

        // 1. Measure AppBarLayout first to determine full height & collapse range.
        let mut app_bar_height = 0i32;
        let mut app_bar_min_height = 0i32;
        for i in 0..count {
            if let Some(child) = group.child_at(i)? {
                if child.view().visibility()? == 8 {
                    continue;
                }
                if child.view().id()? == r::ID_APP_BAR as i32 {
                    let bar_h_spec = make_spec(avail_h, MEASURE_SPEC_AT_MOST);
                    child.view().measure(child_w_spec, bar_h_spec)?;
                    app_bar_height = child.view().measured_size()?[1];
                    app_bar_min_height = child.view().minimum_height()?;
                    if let Some(container) = child.view().find_view_by_id(r::ID_APP_BAR_CONTAINER as i32)? {
                        app_bar_min_height = app_bar_min_height.max(container.view().minimum_height()?);
                    }
                    // exitUntilCollapsed keeps the pinned Toolbar of a CollapsingToolbarLayout.
                    if let Some(toolbar) = child.view().find_view_by_id(r::ID_ACTION_BAR as i32)? {
                        app_bar_min_height = app_bar_min_height.max(toolbar.view().measured_size()?[1]);
                    }
                }
            }
        }

        let scroll_range = (app_bar_height - app_bar_min_height).max(0);
        this.coordinator.app_bar_scroll_range.store(scroll_range, Ordering::Relaxed);
        let clamped_offset = this.coordinator.offset().clamp(0, scroll_range);
        this.coordinator.app_bar_offset.store(clamped_offset, Ordering::Relaxed);

        // 2. Measure remaining children (NestedScrollView fills space below collapsed/current app bar).
        let visible_bar_h = (app_bar_height - clamped_offset).max(0);
        let scroll_h = (avail_h - visible_bar_h).max(0);
        for i in 0..count {
            if let Some(child) = group.child_at(i)? {
                if child.view().visibility()? == 8 || child.view().id()? == r::ID_APP_BAR as i32 {
                    continue;
                }
                let h_spec = if is_scrolling_child(child.view())? {
                    make_spec(scroll_h, MEASURE_SPEC_EXACTLY)
                } else {
                    make_spec(avail_h, MEASURE_SPEC_AT_MOST)
                };
                child.view().measure(child_w_spec, h_spec)?;
            }
        }

        group.set_measured_dimension(parent_w, parent_h)
    }

    fn on_layout(
        entry: ViewCallback<'_, Self>,

        _changed: bool,
        l: i32,
        t: i32,
        r_bound: i32,
        b: i32,
    ) -> Result<(), CallbackFailure> {
        let this = entry.fields();
        let group = entry.view();
        let padding = group.padding()?;
        let left = padding[0];
        let top = padding[1];
        let right = (r_bound - l - padding[2]).max(left);
        let bottom = (b - t - padding[3]).max(top);

        let count = group.child_count()?;
        let mut app_bar_height = 0i32;
        for i in 0..count {
            if let Some(child) = group.child_at(i)? {
                if child.view().visibility()? != 8 && child.view().id()? == r::ID_APP_BAR as i32 {
                    app_bar_height = child.view().measured_size()?[1];
                }
            }
        }
        let offset = this.coordinator.offset().clamp(0, this.coordinator.scroll_range());
        let app_bar_bottom = top + app_bar_height - offset;

        for i in 0..count {
            if let Some(child) = group.child_at(i)? {
                if child.view().visibility()? == 8 {
                    continue;
                }
                let [cw, ch] = child.view().measured_size()?;
                if child.view().id()? == r::ID_APP_BAR as i32 {
                    let bar_top = top - offset;
                    child.view().layout([left, bar_top, left + cw, bar_top + ch])?;
                } else if is_scrolling_child(child.view())? {
                    child.view().layout([left, app_bar_bottom, right, bottom])?;
                } else {
                    child.view().layout([left, top, left + cw, top + ch])?;
                }
            }
        }
        Ok(())
    }
}

/// The CoordinatorLayout child with appbar_scrolling_view_behavior in these layouts.
fn is_scrolling_child(view: &View) -> Result<bool, CallbackFailure> {
    let id = view.id()?;
    Ok(id == r::ID_MAIN_CONTENT_SCROLLABLE_CONTAINER as i32 || id == r::ID_CONTENT_FRAME as i32)
}

// ---------------------------------------------------------------------------
// androidx.core.widget.NestedScrollView
// ---------------------------------------------------------------------------

pub struct NestedScrollView {
    coordinator: Arc<AppBarScrollCoordinator>,
    scroller: OverScroller,
    touch_slop: i32,
    min_fling_velocity: i32,
    max_fling_velocity: i32,
    is_being_dragged: Cell<bool>,
    last_motion_y: Cell<f32>,
    last_event_time: Cell<i64>,
    velocity_y: Cell<f32>,
    last_fling_y: Cell<i32>,
}

impl NestedScrollView {
    const NAME: &'static str = "androidx.core.widget.NestedScrollView";

    fn construct(
        context: &ConstructorContext,
        attributes: &XmlParserSdkView,
        coordinator: Arc<AppBarScrollCoordinator>,
    ) -> Result<ViewResult, CallbackFailure> {
        Self::construct_with(context, Some(attributes), coordinator)
    }

    /// Original NestedScrollView(Context) constructor, without an AttributeSet.
    pub fn new_programmatic(
        context: &ConstructorContext,
        coordinator: Arc<AppBarScrollCoordinator>,
    ) -> Result<ViewResult, CallbackFailure> {
        Self::construct_with(context, None, coordinator)
    }

    fn construct_with(
        context: &ConstructorContext,
        attributes: Option<&XmlParserSdkView>,
        coordinator: Arc<AppBarScrollCoordinator>,
    ) -> Result<ViewResult, CallbackFailure> {
        let scroller = OverScroller::new(context, None)?;
        let config = ViewConfiguration::get(context)?;
        static CLASS: ViewClass<NestedScrollView> = ViewClass::new();
        let fields = Self {
            coordinator,
            scroller,
            touch_slop: config.scaled_touch_slop()?,
            min_fling_velocity: config.scaled_minimum_fling_velocity()?,
            max_fling_velocity: config.scaled_maximum_fling_velocity()?,
            is_being_dragged: Cell::new(false),
            last_motion_y: Cell::new(0.0),
            last_event_time: Cell::new(0),
            velocity_y: Cell::new(0.0),
            last_fling_y: Cell::new(0),
        };
        let declaration = CLASS.declare::<Self>(fields, Self::NAME).with_delayed_child_pressed_state(true);
        let result = FrameLayout::new_subclass(context, attributes, &utf16(Self::NAME), declaration)?;
        result.view().set_scroll_container(true)?;
        Ok(result)
    }

    fn scroll_range(view: &View) -> Result<i32, CallbackFailure> {
        if view.child_count()? == 0 {
            return Ok(0);
        }
        let Some(child) = view.child_at(0)? else {
            return Ok(0);
        };
        let geom = view.geometry()?; // [w, h, pl, pt, pr, pb]
        let content_h = (geom[1] - geom[3] - geom[5]).max(0);
        let child_h = child.view().measured_size()?[1];
        Ok((child_h - content_h).max(0))
    }

    fn scroll_by_delta(&self, view: &View, dy: i32) -> Result<(), CallbackFailure> {
        if dy == 0 {
            return Ok(());
        }
        let mut remaining = dy;
        let cur_scroll_y = view.scroll()?[1];
        if remaining > 0 {
            // Scrolling down: collapse AppBar first, then scroll content.
            let consumed = self.coordinator.consume_app_bar_scroll(view, remaining)?;
            remaining -= consumed;
            if remaining > 0 {
                let range = Self::scroll_range(view)?;
                let next_y = (cur_scroll_y + remaining).clamp(0, range);
                if next_y != cur_scroll_y {
                    view.scroll_to(0, next_y)?;
                }
            }
        } else {
            // Scrolling up: scroll content back to 0 first, then expand AppBar.
            if cur_scroll_y > 0 {
                let next_y = (cur_scroll_y + remaining).max(0);
                let consumed = next_y - cur_scroll_y; // negative
                if consumed != 0 {
                    view.scroll_to(0, next_y)?;
                    remaining -= consumed;
                }
            }
            if remaining < 0 {
                let _ = self.coordinator.consume_app_bar_scroll(view, remaining)?;
            }
        }
        Ok(())
    }

    fn on_measure(
        entry: ViewCallback<'_, Self>,

        width_spec: i32,
        height_spec: i32,
    ) -> Result<(), CallbackFailure> {
        let view = entry.view();
        let padding = view.padding()?;
        let width = spec_size(width_spec);
        let height = spec_size(height_spec);
        let child_w_spec = make_spec((width - padding[0] - padding[2]).max(0), MEASURE_SPEC_EXACTLY);
        let child_h_spec = make_spec(0, MEASURE_SPEC_UNSPECIFIED);
        if view.child_count()? > 0 {
            if let Some(child) = view.child_at(0)? {
                child.view().measure(child_w_spec, child_h_spec)?;
            }
        }
        view.set_measured_dimension(width, height)
    }

    fn on_layout(
        entry: ViewCallback<'_, Self>,

        changed: bool,
        l: i32,
        t: i32,
        r_bound: i32,
        b: i32,
    ) -> Result<(), CallbackFailure> {
        let view = entry.view();
        FrameLayout::on_layout(view, changed, [l, t, r_bound, b])?;
        let range = Self::scroll_range(view)?;
        let [sx, sy] = view.scroll()?;
        let clamped = sy.clamp(0, range);
        if clamped != sy {
            view.scroll_to(sx, clamped)?;
        }
        Ok(())
    }

    fn on_intercept_touch_event(
        entry: ViewCallback<'_, Self>,

        ev: BorrowedMotionEvent<'_>,
    ) -> Result<bool, CallbackFailure> {
        let this = entry.fields();
        let view = entry.view();

        let action = ev.action_masked()?;
        let y = ev.raw_y()?;
        match action {
            0 => { // ACTION_DOWN
                this.last_motion_y.set(y);
                this.last_event_time.set(ev.event_time()?);
                this.velocity_y.set(0.0);
                let scrolling = !this.scroller.is_finished()?;
                this.is_being_dragged.set(scrolling);
                if scrolling {
                    this.scroller.abort_animation()?;
                }
            }
            2 => { // ACTION_MOVE
                let delta = (y - this.last_motion_y.get()).abs();
                if delta > this.touch_slop as f32 {
                    this.is_being_dragged.set(true);
                    this.last_motion_y.set(y);
                    this.last_event_time.set(ev.event_time()?);
                    if let Some(parent) = view.parent()? {
                        parent.request_disallow_intercept_touch_event(true)?;
                    }
                }
            }
            1 | 3 => { // ACTION_UP | ACTION_CANCEL
                this.is_being_dragged.set(false);
            }
            _ => {}
        }
        Ok(this.is_being_dragged.get())
    }

    fn on_touch_event(
        entry: ViewCallback<'_, Self>,

        ev: BorrowedMotionEvent<'_>,
    ) -> Result<bool, CallbackFailure> {
        let this = entry.fields();
        let view = entry.view();

        let action = ev.action_masked()?;
        let y = ev.raw_y()?;
        let now = ev.event_time()?;
        match action {
            0 => { // ACTION_DOWN
                if !this.scroller.is_finished()? {
                    this.scroller.abort_animation()?;
                }
                this.last_motion_y.set(y);
                this.last_event_time.set(now);
                this.velocity_y.set(0.0);
            }
            2 => { // ACTION_MOVE
                let prev_y = this.last_motion_y.get();
                let dy_f = prev_y - y;
                if !this.is_being_dragged.get() && dy_f.abs() > this.touch_slop as f32 {
                    this.is_being_dragged.set(true);
                    if let Some(parent) = view.parent()? {
                        parent.request_disallow_intercept_touch_event(true)?;
                    }
                }
                if this.is_being_dragged.get() {
                    let dt = (now - this.last_event_time.get()).max(1) as f32 / 1000.0;
                    let inst_vel = (y - prev_y) / dt;
                    let smoothed = this.velocity_y.get() * 0.4 + inst_vel * 0.6;
                    this.velocity_y.set(smoothed);
                    this.last_motion_y.set(y);
                    this.last_event_time.set(now);
                    this.scroll_by_delta(view, dy_f.round() as i32)?;
                }
            }
            1 => { // ACTION_UP
                if this.is_being_dragged.get() {
                    let vy = this.velocity_y.get()
                        .clamp(-(this.max_fling_velocity as f32), this.max_fling_velocity as f32) as i32;
                    if vy.abs() >= this.min_fling_velocity {
                        let total_y = this.coordinator.offset() + view.scroll()?[1];
                        let total_range = this.coordinator.scroll_range() + Self::scroll_range(view)?;
                        this.last_fling_y.set(total_y);
                        this.scroller.fling(0, total_y, 0, -vy, [0, 0, 0, total_range], [0, 0])?;
                        view.post_invalidate_on_animation()?;
                    }
                    this.is_being_dragged.set(false);
                }
            }
            3 => { // ACTION_CANCEL
                this.is_being_dragged.set(false);
            }
            _ => {}
        }
        Ok(true)
    }

    fn compute_scroll(
        entry: ViewCallback<'_, Self>,

    ) -> Result<(), CallbackFailure> {
        let this = entry.fields();
        if this.scroller.compute_scroll_offset()? {
            let view = entry.view();
            let cur_y = this.scroller.current_y()?;
            let dy = cur_y - this.last_fling_y.get();
            this.last_fling_y.set(cur_y);
            if dy != 0 {
                this.scroll_by_delta(view, dy)?;
            }
            if !this.scroller.is_finished()? {
                view.post_invalidate_on_animation()?;
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// com.google.android.material.appbar.AppBarLayout
// ---------------------------------------------------------------------------

struct AppBarLayout;

impl AppBarLayout {
    const NAME: &'static str = "com.google.android.material.appbar.AppBarLayout";

    fn construct(
        context: &ConstructorContext,
        attributes: &XmlParserSdkView,
    ) -> Result<ViewResult, CallbackFailure> {
        static CLASS: ViewClass<AppBarLayout> = ViewClass::new();
        let declaration = CLASS.declare_inherited(Self, Self::NAME);
        let result = LinearLayout::new_subclass(context, Some(attributes), &utf16(Self::NAME), declaration)?;
        LinearLayout::set_orientation(result.view(), 1)?;
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// com.google.android.material.appbar.CollapsingToolbarLayout
// ---------------------------------------------------------------------------

/// Local deviation (BACKLOG): the expanded and collapsed titles are TextViews styled with
/// the layout's expanded/collapsed text appearances, and titleCollapseMode="fade" is applied
/// from the AppBarLayout offset. CollapsingTextHelper scaling, scrims and insets are not ported.
pub struct CollapsingToolbarLayout;

impl CollapsingToolbarLayout {
    const NAME: &'static str = "com.google.android.material.appbar.CollapsingToolbarLayout";
    const EXPANDED_TITLE_INDEX: i32 = 0;
    const COLLAPSED_TITLE_INDEX: i32 = 1;
    /// Material's default expandedTitleMargin (Widget.Design.CollapsingToolbar).
    const EXPANDED_TITLE_MARGIN_BOTTOM_DP: f32 = 32.0;

    fn construct(
        context: &ConstructorContext,
        attributes: &XmlParserSdkView,
    ) -> Result<ViewResult, CallbackFailure> {
        static CLASS: ViewClass<CollapsingToolbarLayout> = ViewClass::new();
        let declaration = CLASS.declare_inherited(Self, Self::NAME);
        let result = FrameLayout::new_subclass(context, Some(attributes), &utf16(Self::NAME), declaration)?;
        let resources = context.resources()?;
        let dimen = |id: u32| resources.as_ref().and_then(|res| res.dimension(id).ok()).unwrap_or(0);
        let start = dimen(r::DIMEN_EXPANDED_TITLE_MARGIN_START);
        let end = dimen(r::DIMEN_EXPANDED_TITLE_MARGIN_END);
        let density = resources.as_ref().and_then(|res| res.density().ok()).unwrap_or(1.0);
        let bottom = (Self::EXPANDED_TITLE_MARGIN_BOTTOM_DP * density).round() as i32;
        for (style, gravity, padding) in [
            (r::STYLE_COLLAPSING_TOOLBAR_TITLE_EXPANDED, 0x50 | 0x0080_0003, [start, 0, end, bottom]),
            (r::STYLE_COLLAPSING_TOOLBAR_TITLE_COLLAPSED, 0x30 | 0x0080_0003, [start, 0, end, 0]),
        ] {
            let title = TextView::new_styled(context, None, 0)?;
            TextView::set_text_appearance(title.view(), style as i32)?;
            title.view().set_padding_relative(padding[0], padding[1], padding[2], padding[3])?;
            let params = FrameLayout::layout_params(-1, -2)?;
            FrameLayout::set_layout_params_gravity(&params, gravity)?;
            result.view().add_view(Some(title.view()), -1, &params)?;
        }
        if let Some(collapsed) = result.view().child_at(Self::COLLAPSED_TITLE_INDEX)? {
            collapsed.view().set_alpha(0.0)?;
        }
        Ok(result)
    }

    /// Original setTitle: both title states show the same text.
    pub fn set_title(view: &View, title: &[u16]) -> Result<(), CallbackFailure> {
        for index in [Self::EXPANDED_TITLE_INDEX, Self::COLLAPSED_TITLE_INDEX] {
            if let Some(child) = view.child_at(index)? {
                TextView::set_text(child.view(), Some(title))?;
            }
        }
        Ok(())
    }

    /// OffsetUpdateListener: the pinned Toolbar and collapsed title stay at the top while
    /// the expanded title fades out (titleCollapseMode="fade").
    fn on_offset_changed(view: &View, offset: i32, range: i32) -> Result<(), CallbackFailure> {
        let fraction = if range > 0 { (offset as f32 / range as f32).clamp(0.0, 1.0) } else { 0.0 };
        if let Some(expanded) = view.child_at(Self::EXPANDED_TITLE_INDEX)? {
            expanded.view().set_alpha(1.0 - fraction)?;
        }
        let mut toolbar_height = 0;
        if let Some(toolbar) = view.find_view_by_id(r::ID_ACTION_BAR as i32)? {
            toolbar.view().set_translation_y(offset as f32)?;
            toolbar_height = toolbar.view().measured_size()?[1];
        }
        if let Some(collapsed) = view.child_at(Self::COLLAPSED_TITLE_INDEX)? {
            let height = collapsed.view().measured_size()?[1];
            collapsed.view().set_translation_y((offset + (toolbar_height - height).max(0) / 2) as f32)?;
            collapsed.view().set_alpha(fraction)?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// com.android.settings.widget.SettingsMainSwitchBar
// ---------------------------------------------------------------------------

/// Local deviation (BACKLOG): settings_main_prefs declares this bar GONE and the ported pages
/// never show it, so only its LinearLayout base is constructed; MainSwitchBar's inflated
/// settingslib_main_switch_bar content and listeners are not ported.
struct SettingsMainSwitchBar;

impl SettingsMainSwitchBar {
    const NAME: &'static str = "com.android.settings.widget.SettingsMainSwitchBar";

    fn construct(context: &ConstructorContext, attributes: &XmlParserSdkView)
        -> Result<ViewResult, CallbackFailure> {
        static CLASS: ViewClass<SettingsMainSwitchBar> = ViewClass::new();
        let declaration = CLASS.declare_inherited(Self, Self::NAME);
        LinearLayout::new_subclass(context, Some(attributes), &utf16(Self::NAME), declaration)
    }
}

// ---------------------------------------------------------------------------
// com.google.android.material.card.MaterialCardView
// ---------------------------------------------------------------------------

struct MaterialCardView;

struct RoundRectOutline(f32);

impl native_view_client::OutlineAction for RoundRectOutline {
    fn outline(&self, view: &native_view_client::ScopedViewResult<'_>, outline: &native_outline_client::Outline)
        -> Result<(), CallbackFailure> {
        let geometry = view.view().geometry()?;
        outline.set_round_rect([0, 0, geometry[0], geometry[1]], self.0)
    }
}

impl MaterialCardView {
    const NAME: &'static str = "com.google.android.material.card.MaterialCardView";

    fn construct(
        context: &ConstructorContext,
        attributes: &XmlParserSdkView,
    ) -> Result<ViewResult, CallbackFailure> {
        static CLASS: ViewClass<MaterialCardView> = ViewClass::new();
        let declaration = CLASS.declare_inherited(Self, Self::NAME);
        let result = FrameLayout::new_subclass(context, Some(attributes), &utf16(Self::NAME), declaration)?;

        // Read MaterialCardView's cardCornerRadius & cardElevation from theme/attrs.
        if let Some(theme) = context.theme()? {
            if let Ok(mut parser) = native_system_resources_client::XmlResourceParser::from_sdk_view(attributes.clone()) {
                let mut ta = theme.obtain_styled_attributes_xml_classified(
                    &mut parser,
                    &[r::ATTR_CARD_CORNER_RADIUS, r::ATTR_CARD_ELEVATION],
                    0,
                    0,
                )?;
                let radius = ta.get_dimension_pixel_size(0, 0)? as f32;
                let elevation = ta.get_dimension_pixel_size(1, 0)? as f32;
                ta.recycle_classified()?;

                if elevation > 0.0 {
                    result.view().set_elevation(elevation)?;
                }
                if radius > 0.0 {
                    result.view().set_outline_action(Some(Rc::new(RoundRectOutline(radius))), None)?;
                    result.view().set_clip_to_outline(true)?;
                }
            }
        }
        Ok(result)
    }
}

// ---------------------------------------------------------------------------
// androidx.preference.internal.PreferenceImageView
// ---------------------------------------------------------------------------

struct PreferenceImageView {
    max_width: i32,
    max_height: i32,
}

impl PreferenceImageView {
    const NAME: &'static str = "androidx.preference.internal.PreferenceImageView";

    fn construct(
        context: &ConstructorContext,
        attributes: &XmlParserSdkView,
    ) -> Result<ViewResult, CallbackFailure> {
        let mut max_w = i32::MAX;
        let mut max_h = i32::MAX;
        if let Some(theme) = context.theme()? {
            if let Ok(mut parser) = native_system_resources_client::XmlResourceParser::from_sdk_view(attributes.clone()) {
                let mut ta = theme.obtain_styled_attributes_xml_classified(
                    &mut parser,
                    &[r::ATTR_MAX_WIDTH, r::ATTR_MAX_HEIGHT],
                    0,
                    0,
                )?;
                max_w = ta.get_dimension_pixel_size(0, i32::MAX)?;
                max_h = ta.get_dimension_pixel_size(1, i32::MAX)?;
                ta.recycle_classified()?;
            }
        }
        static CLASS: ViewClass<PreferenceImageView> = ViewClass::new();
        let fields = Self { max_width: max_w, max_height: max_h };
        let declaration = CLASS.declare::<Self>(fields, Self::NAME);
        ImageView::new_styled_subclass(context, Some(attributes), &utf16(Self::NAME), declaration)
    }

    fn on_measure(
        entry: ViewCallback<'_, Self>,

        mut width_spec: i32,
        mut height_spec: i32,
    ) -> Result<(), CallbackFailure> {
        let this = entry.fields();
        let w_mode = spec_mode(width_spec);
        if w_mode == MEASURE_SPEC_AT_MOST || w_mode == MEASURE_SPEC_UNSPECIFIED {
            let w_size = spec_size(width_spec);
            if this.max_width != i32::MAX && (this.max_width < w_size || w_mode == MEASURE_SPEC_UNSPECIFIED) {
                width_spec = make_spec(this.max_width, MEASURE_SPEC_AT_MOST);
            }
        }
        let h_mode = spec_mode(height_spec);
        if h_mode == MEASURE_SPEC_AT_MOST || h_mode == MEASURE_SPEC_UNSPECIFIED {
            let h_size = spec_size(height_spec);
            if this.max_height != i32::MAX && (this.max_height < h_size || h_mode == MEASURE_SPEC_UNSPECIFIED) {
                height_spec = make_spec(this.max_height, MEASURE_SPEC_AT_MOST);
            }
        }
        let view = entry.view();
        view.on_measure_super(width_spec, height_spec)
    }
}

impl ViewOverrides<Self> for CoordinatorLayout {
    const CALLBACKS: ViewCallbacks<Self> = ViewCallbacks {
        on_measure: Some(Self::on_measure),
        on_layout: Some(Self::on_layout),
        generate_layout_params: Some(Self::generate_layout_params),
        generate_default_layout_params: Some(Self::generate_default_layout_params),
        ..ViewCallbacks::INHERITED
    };
}

impl ViewOverrides<Self> for NestedScrollView {
    const CALLBACKS: ViewCallbacks<Self> = ViewCallbacks {
        on_measure: Some(Self::on_measure),
        on_layout: Some(Self::on_layout),
        intercept_touch_event: Some(Self::on_intercept_touch_event),
        on_touch_event: Some(Self::on_touch_event),
        compute_scroll: Some(Self::compute_scroll),
        ..ViewCallbacks::INHERITED
    };
}

impl ViewOverrides<Self> for PreferenceImageView {
    const CALLBACKS: ViewCallbacks<Self> = ViewCallbacks {
        on_measure: Some(Self::on_measure),
        ..ViewCallbacks::INHERITED
    };
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original status_bar.xml declarations needed during collapsed-bar inflation.
use crate::status_bar_content_insets_provider::ids;
use native_frame_layout_client::FrameLayout;
use native_handler_runtime::CallbackFailure;
use native_linear_layout_client::LinearLayout;
use native_system_resources_client::XmlParserSdkView;
use native_text_view_client::{Chronometer, TextView};
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{
    ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass, ViewMember, ViewOverrides, ViewResult,
};
use std::{cell::{Cell, RefCell}, rc::Rc};

pub(super) const HEADS_UP: &str = "com.android.systemui.statusbar.HeadsUpStatusBarView";
pub(super) const ALPHA_FRAME: &str = "com.android.systemui.statusbar.AlphaOptimizedFrameLayout";
pub(super) const CALL_BACKGROUND: &str =
    "com.android.systemui.statusbar.phone.ongoingcall.OngoingCallBackgroundContainer";
pub(super) const CALL_CHRONOMETER: &str =
    "com.android.systemui.statusbar.phone.ongoingcall.OngoingCallChronometer";
pub(super) const USER_SWITCHER: &str =
    "com.android.systemui.statusbar.phone.userswitcher.StatusBarUserSwitcherContainer";

static HEADS_UP_CLASS: ViewClass<Fields> = ViewClass::new();
static ALPHA_CLASS: ViewClass<Fields> = ViewClass::new();
static CALL_BACKGROUND_CLASS: ViewClass<Fields> = ViewClass::new();
static CALL_CHRONOMETER_CLASS: ViewClass<Fields> = ViewClass::new();
static USER_SWITCHER_CLASS: ViewClass<Fields> = ViewClass::new();

const VISIBLE: i32 = 0;
const INVISIBLE: i32 = 4;
const GONE: i32 = 8;

#[derive(Default)]
struct LaunchableViewDelegate {
    blocked: Cell<bool>,
    last_visibility: Cell<i32>,
}

impl LaunchableViewDelegate {
    fn set_visibility(&self, view: &View, visibility: i32) -> Result<(), CallbackFailure> {
        if self.blocked.get() {
            self.last_visibility.set(visibility);
            return Ok(());
        }
        view.set_visibility_super(visibility)
    }

    fn set_blocked(&self, view: &View, blocked: bool) -> Result<(), CallbackFailure> {
        if self.blocked.replace(blocked) == blocked {
            return Ok(());
        }
        if blocked {
            self.last_visibility.set(view.visibility()?);
        } else {
            let visibility = self.last_visibility.get();
            // The alternate flag triggers the original accessibility update on restore.
            view.set_visibility_super(if visibility == VISIBLE { INVISIBLE } else { VISIBLE })?;
            view.set_visibility_super(visibility)?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct HeadsUpStatusBarView {
    icon: RefCell<Option<ViewMember>>,
    text: RefCell<Option<ViewMember>>,
    icon_drawing_rect: Cell<[i32; 4]>,
    on_drawing_rect_changed: RefCell<Option<Rc<dyn Fn() -> Result<(), CallbackFailure>>>>,
}

#[derive(Default)]
struct StatusBarUserSwitcherContainer {
    text: RefCell<Option<ViewMember>>,
    avatar: RefCell<Option<ViewMember>>,
}

#[derive(Default)]
struct OngoingCallBackgroundContainer {
    max_height_fetcher: RefCell<Option<Rc<dyn Fn() -> Result<i32, CallbackFailure>>>>,
}

#[derive(Default)]
struct OngoingCallChronometer {
    minimum_text_width: Cell<i32>,
    should_hide_text: Cell<bool>,
}

enum Fields {
    HeadsUp(HeadsUpStatusBarView),
    NotificationIconArea(LaunchableViewDelegate),
    CallBackground(LaunchableViewDelegate, OngoingCallBackgroundContainer),
    CallChronometer(OngoingCallChronometer),
    UserSwitcher(LaunchableViewDelegate, StatusBarUserSwitcherContainer),
}

impl Fields {
    fn launchable(&self) -> Option<&LaunchableViewDelegate> {
        match self {
            Self::NotificationIconArea(delegate) | Self::CallBackground(delegate, _)
            | Self::UserSwitcher(delegate, _) => Some(delegate),
            Self::HeadsUp(_) | Self::CallChronometer(_) => None,
        }
    }
}

/// Inflates the actual subclasses over shared Framework layouts.
pub(super) fn construct(class: &'static str, name: &[u16], context: &ConstructorContext,
    attributes: &XmlParserSdkView) -> Result<ViewResult, CallbackFailure> {
    let fields = match class {
        HEADS_UP => Fields::HeadsUp(HeadsUpStatusBarView::default()),
        ALPHA_FRAME => Fields::NotificationIconArea(LaunchableViewDelegate::default()),
        CALL_BACKGROUND => Fields::CallBackground(LaunchableViewDelegate::default(),
            OngoingCallBackgroundContainer::default()),
        CALL_CHRONOMETER => Fields::CallChronometer(OngoingCallChronometer::default()),
        USER_SWITCHER => Fields::UserSwitcher(LaunchableViewDelegate::default(),
            StatusBarUserSwitcherContainer::default()),
        _ => unreachable!("caller matched a collapsed status bar declaration"),
    };
    match class {
        HEADS_UP => LinearLayout::new_subclass(context, Some(attributes), name,
            HEADS_UP_CLASS.declare::<HeadsUpCallbacks>(fields, class).with_overlapping_rendering(false)),
        ALPHA_FRAME => FrameLayout::new_subclass(context, Some(attributes), name,
            ALPHA_CLASS.declare::<AlphaCallbacks>(fields, class).with_overlapping_rendering(false)),
        CALL_BACKGROUND => LinearLayout::new_subclass(context, Some(attributes), name,
            CALL_BACKGROUND_CLASS.declare::<CallBackgroundCallbacks>(fields, class)),
        CALL_CHRONOMETER => Chronometer::new_subclass(context, Some(attributes), name,
            CALL_CHRONOMETER_CLASS.declare::<CallChronometerCallbacks>(fields, class)),
        USER_SWITCHER => LinearLayout::new_subclass(context, Some(attributes), name,
            USER_SWITCHER_CLASS.declare::<UserSwitcherCallbacks>(fields, class)),
        _ => unreachable!("caller matched a collapsed status bar declaration"),
    }
}

struct HeadsUpCallbacks;

impl ViewOverrides<Fields> for HeadsUpCallbacks {
    const CALLBACKS: ViewCallbacks<Fields> = ViewCallbacks {
        on_finish_inflate: Some(finish_inflate),
        on_layout: Some(layout_heads_up),
        ..ViewCallbacks::INHERITED
    };
}

struct AlphaCallbacks;

impl ViewOverrides<Fields> for AlphaCallbacks {
    const CALLBACKS: ViewCallbacks<Fields> = ViewCallbacks {
        set_visibility: Some(set_visibility),
        ..ViewCallbacks::INHERITED
    };
}

struct CallBackgroundCallbacks;

impl ViewOverrides<Fields> for CallBackgroundCallbacks {
    const CALLBACKS: ViewCallbacks<Fields> = ViewCallbacks {
        set_visibility: Some(set_visibility),
        on_measure: Some(measure_call_background),
        ..ViewCallbacks::INHERITED
    };
}

struct CallChronometerCallbacks;

impl ViewOverrides<Fields> for CallChronometerCallbacks {
    const CALLBACKS: ViewCallbacks<Fields> = ViewCallbacks {
        on_measure: Some(measure_call_chronometer),
        ..ViewCallbacks::INHERITED
    };
}

struct UserSwitcherCallbacks;

impl ViewOverrides<Fields> for UserSwitcherCallbacks {
    const CALLBACKS: ViewCallbacks<Fields> = ViewCallbacks {
        on_finish_inflate: Some(finish_inflate),
        set_visibility: Some(set_visibility),
        ..ViewCallbacks::INHERITED
    };
}

fn finish_inflate(entry: ViewCallback<'_, Fields>) -> Result<(), CallbackFailure> {
    let view = entry.view();
    let child = |id| Ok::<_, CallbackFailure>(view.find_view_by_id(id as i32)?
        .map(|view| view.into_member()));
    match entry.fields() {
        Fields::HeadsUp(fields) => {
            drop(fields.icon.replace(child(ids::ICON_PLACEHOLDER)?));
            drop(fields.text.replace(child(ids::HEADS_UP_TEXT)?));
        }
        Fields::UserSwitcher(_, fields) => {
            drop(fields.text.replace(child(ids::CURRENT_USER_NAME)?));
            drop(fields.avatar.replace(child(ids::CURRENT_USER_AVATAR)?));
        }
        _ => unreachable!(),
    }
    Ok(())
}

fn layout_heads_up(entry: ViewCallback<'_, Fields>, changed: bool, left: i32, top: i32, right: i32, bottom: i32) -> Result<(), CallbackFailure> {
    let view = entry.view();
    LinearLayout::on_layout_super(view, changed, [left, top, right, bottom])?;
    let Fields::HeadsUp(fields) = entry.fields() else { unreachable!() };
    let icon = fields.icon.borrow().clone().ok_or_else(null_pointer_failure)?;
    let rect = icon.with_rooted(|icon| {
        let mut location = [0; 2];
        icon.view().location_on_screen(Some(&mut location))?;
        let [left, top, right, bottom] = icon.view().bounds()?;
        Ok::<_, CallbackFailure>([location[0], location[1],
            location[0].wrapping_add(right.wrapping_sub(left)),
            location[1].wrapping_add(bottom.wrapping_sub(top))])
    })?;
    let previous = fields.icon_drawing_rect.replace(rect);
    if previous[0] as f32 != rect[0] as f32 {
        let listener = fields.on_drawing_rect_changed.borrow().clone();
        if let Some(listener) = listener { listener()?; }
    }
    Ok(())
}

fn measure_call_background(entry: ViewCallback<'_, Fields>, width: i32, height: i32) -> Result<(), CallbackFailure> {
    let view = entry.view();
    LinearLayout::on_measure_super(view, width, height)?;
    let Fields::CallBackground(_, fields) = entry.fields() else { unreachable!() };
    let fetch = fields.max_height_fetcher.borrow().clone();
    let [measured_width, measured_height] = view.measured_size()?;
    let chosen_height = if let Some(fetch) = fetch {
        measured_height.min(fetch()?.wrapping_sub(1))
    } else { measured_height };
    view.set_measured_dimension(measured_width, chosen_height)
}

fn measure_call_chronometer(entry: ViewCallback<'_, Fields>, width: i32, height: i32) -> Result<(), CallbackFailure> {
    let view = entry.view();
    let Fields::CallChronometer(fields) = entry.fields() else { unreachable!() };
    if fields.should_hide_text.get() {
        return view.set_measured_dimension(0, 0);
    }
    TextView::on_measure(view, 0, height)?;
    let desired = view.measured_size()?[0];
    let width_size = width & 0x3fff_ffff;
    let enforced = match width as u32 >> 30 {
        1 => width_size,
        2 => desired.min(width_size),
        _ => desired,
    };
    if desired > enforced {
        fields.should_hide_text.set(true);
        view.set_visibility(GONE)?;
        view.set_measured_dimension(0, 0)
    } else {
        let widest = desired.max(fields.minimum_text_width.get());
        fields.minimum_text_width.set(widest);
        view.set_measured_dimension(widest, height & 0x3fff_ffff)
    }
}

fn set_visibility(entry: ViewCallback<'_, Fields>, visibility: i32) -> Result<(), CallbackFailure> {
    entry.fields().launchable().unwrap().set_visibility(entry.view(), visibility)
}

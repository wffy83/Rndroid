// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/packages/SystemUI/src/com/android/systemui/navigationbar/buttons/NearestTouchFrame.java
// Copyright (C) 2020 The Android Open Source Project

//! NearestTouchFrame's original clickable descendants and window-relative touch regions.
use crate::navigation_bar::layout_ids::IS_VERTICAL;
use native_frame_layout_client::FrameLayout;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_resources_client::{XmlParserSdkView, XmlResourceParser};
use native_throwable_sdk::null_pointer_failure;
use native_view_client::{
    ConstructorContext, OwnedView, View, ViewCallbacks, ViewClass, ViewMember, ViewOverrides, ViewResult,
};
use std::cell::{Cell, RefCell};

pub(crate) const NAME: &str = "com.android.systemui.navigationbar.buttons.NearestTouchFrame";
const ACTION_DOWN: i32 = 0;
const VISIBLE: i32 = 0;

struct Child {
    view: ViewMember,
    bounds: [i32; 4],
    region: Option<[i32; 4]>,
}

static CLASS: ViewClass<NearestTouchFrame> = ViewClass::new();

pub(crate) struct NearestTouchFrame {
    active: Cell<bool>,
    axis: Cell<usize>,
    // Original child list and current touching child are held inward. Keep
    // actual hierarchy/image leases only for each active leaf or return value.
    children: RefCell<Vec<Child>>,
    touching: RefCell<Option<ViewMember>>,
}

/// Original constructor uses the resource Configuration and the actual XML attribute.
pub(crate) fn construct(context: &ConstructorContext, xml: &XmlParserSdkView)
    -> Result<ViewResult, CallbackFailure> {
    let resources = context.resources()?.ok_or_else(null_pointer_failure)?;
    let configuration = resources.configuration()?;
    // Frame's inherited XML constructor may fail before reading the custom attr.
    let fields = NearestTouchFrame {
        active: Cell::new(false),
        axis: Cell::new(0),
        children: RefCell::new(Vec::new()),
        touching: RefCell::new(None),
    };
    let view = FrameLayout::new_subclass(context, Some(xml), &NAME.encode_utf16().collect::<Vec<_>>(),
        CLASS.declare::<TouchFrameCallbacks>(fields, NAME))?;
    let declared = CLASS.borrow(&view)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
    let fields = declared.fields();
    fields.active.set(configuration.smallest_screen_width_dp()? < 600);
    let theme = context.theme()?.ok_or_else(null_pointer_failure)?;
    let mut parser = XmlResourceParser::from_sdk_view(xml.clone())
        .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
    let mut attributes = theme.obtain_styled_attributes_xml_classified(
        &mut parser, &[IS_VERTICAL], 0, 0)?;
    let vertical = attributes.get_boolean_classified(0, false)?;
    attributes.recycle_classified()?;
    // This field is fixed at construction, including for descendants reached on rotation.
    fields.axis.set(usize::from(vertical));
    Ok(view)
}

impl NearestTouchFrame {
    unsafe fn update_regions(&self, frame: &View, changed: bool, bounds: [i32; 4])
        -> Result<(), CallbackFailure> {
        FrameLayout::on_layout(frame, changed, bounds)?;
        let previous = std::mem::take(&mut *self.children.borrow_mut());
        drop(previous);
        let mut children = Vec::new();
        unsafe { collect_clickable(frame, &mut children) }?;
        let mut offset = [0; 2];
        frame.location_in_window(Some(&mut offset))?;
        let frame_size = dimensions(frame)?;
        if frame_size[0] != 0 && frame_size[1] != 0 {
            for child in &mut children {
                child.bounds = child.view.with_rooted(|child| {
                    let mut origin = [0; 2];
                    child.view().location_in_window(Some(&mut origin))?;
                    let [w, h] = dimensions(child.view())?;
                    let [x, y] = [origin[0].wrapping_sub(offset[0]), origin[1].wrapping_sub(offset[1])];
                    Ok([x, y, x.wrapping_add(w), y.wrapping_add(h)])
                })?;
            }
            let axis = self.axis.get();
            // Java sort is stable for children at the same coordinate.
            children.sort_by_key(|child| child.bounds[axis]);
            assign_regions(&mut children, axis, frame_size[axis])?;
        }
        *self.children.borrow_mut() = children;
        Ok(())
    }

    fn handle_touch(&self, frame: &View, event: BorrowedMotionEvent<'_>)
        -> Result<bool, CallbackFailure> {
        if self.active.get() {
            let x = event.x(0)? as i32;
            let y = event.y(0)? as i32;
            if event.action()? == ACTION_DOWN {
                let mut selected = None;
                let children: Vec<_> = self.children.borrow().iter()
                    .map(|child| (child.view.clone(), child.region)).collect();
                for (view, region) in children {
                    if view.with_rooted(|child| child.view().is_attached_to_window())?
                        && contains(region.ok_or_else(null_pointer_failure)?, x, y) {
                        selected = Some(view);
                        break;
                    }
                }
                let previous = self.touching.replace(selected);
                drop(previous);
            }
            let selected = self.touching.borrow().clone();
            if let Some(selected) = selected {
                return selected.with_rooted(|target| {
                    let view = target.view();
                    let [w, h] = dimensions(view)?;
                    event.offset_location((w / 2).wrapping_sub(x) as f32,
                        (h / 2).wrapping_sub(y) as f32)?;
                    Ok(view.visibility()? == VISIBLE && view.dispatch_touch_event(event)?)
                });
            }
        }
        frame.super_on_touch_event(event)
    }
}

fn assign_regions(children: &mut [Child], axis: usize, size: i32)
    -> Result<(), CallbackFailure> {
    let end = axis + 2;
    let count = children.len();
    let mut previous: Option<usize> = None;
    let mut attached_index = 0;
    for index in 0..count {
        if !children[index].view.with_rooted(|child| child.view().is_attached_to_window())? {
            continue;
        }
        let mut region = children[index].bounds;
        if let Some(previous_index) = previous {
            let previous_region = children[previous_index].region.as_mut().expect("previous attached child");
            let distance = region[axis].wrapping_sub(previous_region[end]);
            let midpoint = distance / 2;
            region[axis] = region[axis].wrapping_sub(midpoint);
            previous_region[end] = previous_region[end].wrapping_add(
                midpoint.wrapping_sub(i32::from(distance % 2 == 0)));
            if attached_index == count - 1 {
                region[end] = size;
            }
        } else {
            region[axis] = 0;
        }
        children[index].region = Some(region);
        previous = Some(index);
        attached_index += 1;
    }
    Ok(())
}

unsafe fn collect_clickable(group: &View, children: &mut Vec<Child>) -> Result<(), CallbackFailure> {
    for index in 0..group.child_count()? {
        let child = group.child_at(index)?.ok_or_else(null_pointer_failure)?;
        if child.view().is_clickable()? {
            children.push(Child { view: child.into_member(), bounds: [0; 4], region: None });
        } else if child.is_view_group() {
            unsafe { collect_clickable(child.view(), children) }?;
        }
    }
    Ok(())
}

pub(crate) fn admit(result: ViewResult) -> Result<OwnedView<NearestTouchFrame>, CallbackFailure> {
    CLASS.own(result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))
}

/// Copies each original cached region with the frame's current screen offset.
pub(crate) fn full_touchable_child_regions(
    frame: &OwnedView<NearestTouchFrame>,
) -> Result<Vec<(ViewResult, [i32; 4])>, CallbackFailure> {
    let mut origin = [0; 2];
    frame.view().location_on_screen(Some(&mut origin))?;
    let snapshot: Vec<_> = frame.fields().children.borrow().iter().filter_map(|child|
        child.region.map(|region| (child.view.clone(), region))).collect();
    snapshot.into_iter().map(|(child, [l, t, r, b])| Ok((child.rooted()?, [
        l.wrapping_add(origin[0]), t.wrapping_add(origin[1]),
        r.wrapping_add(origin[0]), b.wrapping_add(origin[1]),
    ]))).collect()
}

fn dimensions(view: &View) -> Result<[i32; 2], CallbackFailure> {
    let [l, t, r, b] = view.bounds()?;
    Ok([r.wrapping_sub(l), b.wrapping_sub(t)])
}

fn contains([l, t, r, b]: [i32; 4], x: i32, y: i32) -> bool {
    l <= x && x < r && t <= y && y < b
}

struct TouchFrameCallbacks;

impl ViewOverrides<NearestTouchFrame> for TouchFrameCallbacks {
    const CALLBACKS: ViewCallbacks<NearestTouchFrame> = ViewCallbacks {
        on_layout: Some(|entry, changed, left, top, right, bottom| {
            unsafe { entry.fields().update_regions(entry.view(), changed, [left, top, right, bottom]) }
        }),
        on_touch_event: Some(|entry, motion| entry.fields().handle_touch(entry.view(), motion)),
        ..ViewCallbacks::INHERITED
    };
}

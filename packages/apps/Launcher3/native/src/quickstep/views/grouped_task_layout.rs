// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! GroupedTaskView uses the same split percentages and rotation as the Shell task pair.
use super::{child, TaskView};
use crate::{
    device_profile::DeviceProfile,
    quickstep::{
        util::recents_oriented_state::Handler,
        views::{task_view::cast_failure, recents_view},
    },
};
use native_handler_runtime::CallbackFailure;
use native_shell_recent_tasks_wire::SplitBounds;
use native_view_client::View;

#[derive(Clone, Copy)]
struct ThumbnailGeometry {
    size: [i32; 2],
    translation: [i32; 2],
    top_margin: Option<i32>,
}

fn java_round(value: f32) -> i32 {
    (value + 0.5).floor() as i32
}

fn geometry(orientation: Handler, profile: &DeviceProfile, split: &SplitBounds,
    width: i32, height: i32, rtl: bool) -> [ThumbnailGeometry; 2] {
    let top = profile.layout().overview_task_thumbnail_top_margin_px;
    let content_height = height - top;
    let (percent, divider_percent) = if split.apps_stacked_vertically {
        (split.top_task_percent, split.divider_height_percent)
    } else {
        (split.left_task_percent, split.divider_width_percent)
    };

    if orientation == Handler::Portrait && profile.is_landscape {
        let divider = java_round(width as f32 * divider_percent);
        let primary = java_round(width as f32 * percent);
        let secondary = width - primary - divider;
        let shift = primary + divider;
        return [
            ThumbnailGeometry {
                size: [primary, content_height],
                translation: [if rtl { -shift } else { 0 }, 0],
                top_margin: Some(top),
            },
            ThumbnailGeometry {
                size: [secondary, content_height],
                translation: [if rtl { 0 } else { shift }, top],
                top_margin: Some(0),
            },
        ];
    }

    let divider = java_round(content_height as f32 * divider_percent);
    let primary = if orientation == Handler::Portrait {
        let available = profile.available_height_px as f32;
        let unscaled = available * percent;
        java_round(unscaled * (content_height as f32 / available))
    } else {
        (content_height as f32 * percent) as i32
    };
    let secondary = content_height - primary - divider;
    if orientation == Handler::Seascape {
        return [
            ThumbnailGeometry {
                size: [width, primary],
                translation: [0, secondary + top + divider],
                top_margin: Some(0),
            },
            ThumbnailGeometry {
                size: [width, secondary],
                translation: [0, 0],
                top_margin: Some(top),
            },
        ];
    }
    [
        ThumbnailGeometry { size: [width, primary], translation: [0, 0], top_margin: Some(top) },
        ThumbnailGeometry {
            size: [width, secondary],
            translation: [0, primary + top + divider],
            top_margin: Some(0),
        },
    ]
}

impl TaskView {
    fn measure_group(&self, view: &View, width_spec: i32, height_spec: i32)
        -> Result<(), CallbackFailure> {
        native_frame_layout_client::FrameLayout::on_measure(view, width_spec, height_spec)?;
        let width = width_spec & 0x3fff_ffff;
        let height = height_spec & 0x3fff_ffff;
        view.set_measured_dimension(width, height)?;
        let split = self.bound_tasks.borrow().as_ref().and_then(|card| card.split_bounds());
        let Some(split) = split else { return Ok(()); };
        let parent = view.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .as_view()?.ok_or_else(cast_failure)?;
        let recents = recents_view::CLASS.borrow(&parent)?.ok_or_else(cast_failure)?;
        let (orientation, profile) = recents.fields().card_layout_profile()?;
        let layouts = geometry(orientation, profile.as_ref(), &split, width, height,
            view.layout_direction()? == 1);
        for (field, layout) in [&self.snapshot, &self.snapshot_two].into_iter().zip(layouts) {
            let child = child(field, view)?;
            let child_view = child.view();
            let Some(params) = child_view.layout_params()? else {
                return Err(native_throwable_sdk::null_pointer_failure());
            };
            if let Some(top_margin) = layout.top_margin {
                let mut margins = params.margins()?;
                margins[1] = top_margin;
                params.set_margin_fields(margins)?;
            }
            child_view.set_translation_x(layout.translation[0] as f32)?;
            child_view.set_translation_y(layout.translation[1] as f32)?;
            child_view.measure(layout.size[0] & 0x3fff_ffff | 0x4000_0000,
                layout.size[1] & 0x3fff_ffff | 0x4000_0000)?;
            if orientation == Handler::Portrait {
                child_view.set_scale_x(1.0)?;
                child_view.set_scale_y(1.0)?;
            }
            child.fields().set_split_select_translation(layout.translation.map(|value| value as f32));
        }
        Ok(())
    }
}

pub(super) fn measure(
    receiver: native_view_client::ViewCallback<'_, super::TaskView>, width: i32, height: i32,
) -> Result<(), CallbackFailure> {
    receiver.fields().measure_group(receiver.view(), width, height)
}

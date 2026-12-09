// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LauncherDragController's touch state and shortcut drag lifecycle.
use crate::button_drop_target::Button;
use crate::drop_target_bar::DropTargetBar;
use crate::hybridhotseat::hotseat_prediction_controller::HotseatPredictionController;
use crate::launcher::Launcher;
use crate::launcher_state::LauncherState;
use crate::model::data::{item_info_ref::ItemInfoRef, workspace_item_info::WorkspaceItemInfo};
use crate::views::base_drag_layer::BaseDragLayerLayoutParams;
use crate::workspace::Workspace;
use super::fling_to_delete_helper::FlingToDeleteHelper;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use native_view_client::{ScopedViewResult, View, ViewMember, ViewResult, ViewWeak};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak},sync::{Arc,Mutex}};

struct DragOptions{is_accessible_drag:bool}

struct ShortcutDrag {
    item: Arc<Mutex<WorkspaceItemInfo>>,
    source: ViewWeak,
    preview: ViewMember,
    from_all_apps: bool,
    down: [i32; 2],
    pointer_id: i32,
    touch_slop: i32,
    moved: bool,
    intercepted: bool,
}

enum DropTarget {
    Workspace { _owner: ViewMember<Workspace> },
    Button { _owner: Button },
}

impl DropTarget {
    fn from_view(view: &ViewResult) -> Result<Self, CallbackFailure> {
        if let Some(workspace) = crate::workspace::CLASS.borrow(view)? {
            return Ok(Self::Workspace { _owner: workspace.member() });
        }
        Button::try_from_result(view)?
            .map(|button| Self::Button { _owner: button })
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
    }
}

enum DragListener {
    Target { _owner: DropTarget },
    Bar { _owner: ViewMember<DropTargetBar> },
    HotseatPrediction { _owner: Rc<HotseatPredictionController> },
}

pub struct LauncherDragController{
    activity:Weak<Launcher>,
    rect_temp:native_rect_client::Rect,_coordinates_temp:Cell<[i32;2]>,
    drag_driver:RefCell<Option<Reference>>,options:RefCell<Option<DragOptions>>,
    motion_down:Cell<[i32;2]>,last_touch:Cell<[i32;2]>,_tmp_point:Cell<[i32;2]>,
    drag_object:RefCell<Option<Reference>>,
    shortcut_drag: RefCell<Option<ShortcutDrag>>,
    down_pointer: Cell<i32>,
    // The two lists own their declaring listener objects directly.
    drop_targets: RefCell<Vec<DropTarget>>,
    listeners: RefCell<Vec<DragListener>>,
    _last_drop_target:RefCell<Option<ViewMember>>,
    last_touch_classification:Cell<i32>,_distance_since_scroll:Cell<i32>,_is_in_pre_drag:Cell<bool>,
    _fling_to_delete_helper:FlingToDeleteHelper,
}
impl LauncherDragController{
    /// The same Launcher owns this field. Its weak activity relation is inward,
    /// not a public substitute for the original complete Activity reference.
    pub fn new(activity:&Rc<Launcher>)->Result<Rc<Self>,CallbackFailure>{
        // DragController's two original field initializers run before its
        // mActivity assignment and LauncherDragController's helper constructor.
        let rect_temp=native_rect_client::Rect::new()?;
        let drop_targets = RefCell::new(Vec::new());
        let listeners = RefCell::new(Vec::new());
        let helper=FlingToDeleteHelper::new(activity);
        Ok(Rc::new(Self{activity:Rc::downgrade(activity),rect_temp,
            _coordinates_temp:Cell::new([0;2]),drag_driver:RefCell::new(None),options:RefCell::new(None),
            motion_down:Cell::new([0;2]),last_touch:Cell::new([0;2]),_tmp_point:Cell::new([0;2]),
            drag_object:RefCell::new(None),shortcut_drag:RefCell::new(None),
            down_pointer:Cell::new(0),drop_targets,
            listeners,_last_drop_target:RefCell::new(None),
            last_touch_classification:Cell::new(0),_distance_since_scroll:Cell::new(0),
            _is_in_pre_drag:Cell::new(false),_fling_to_delete_helper:helper}))
    }
    pub fn is_dragging(&self)->bool{
        self.shortcut_drag.borrow().is_some()||self.drag_driver.borrow().is_some()
            ||self.options.borrow().as_ref().map_or(false,|v|v.is_accessible_drag)
    }

    pub(crate) fn begin_shortcut_drag(&self, source: &ScopedViewResult<'_>,
        item: Arc<Mutex<WorkspaceItemInfo>>, from_all_apps: bool) -> Result<bool, CallbackFailure> {
        let activity = self.activity()?;
        let layer = activity.drag_layer()?.rooted()?;
        let source_view = source.view();
        let [left, top, right, bottom] = source_view.bounds_on_screen()?;
        if right <= left || bottom <= top { return Ok(false); }
        let touch_slop = native_view_configuration_client::ViewConfiguration::get(&source_view.context()?)?
            .scaled_touch_slop()?;
        let source = source.weak_binding()?;
        let mut origin = [0; 2];
        layer.view().location_on_screen(Some(&mut origin))?;
        let preview = activity.create_shortcut_drag_preview(item.clone())?;
        let params = BaseDragLayerLayoutParams::sized(right - left, bottom - top)?;
        BaseDragLayerLayoutParams::with(&params, |fields| {
            let fields = fields.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            fields.x.set(left - origin[0]);
            fields.y.set(top - origin[1]);
            fields.custom_position.set(true);
            Ok(())
        })?;
        preview.view().set_elevation(32.0)?;
        layer.view().add_view(Some(preview.view()), -1, &params)?;
        self.shortcut_drag.replace(Some(ShortcutDrag {
            item, source, preview: preview.into_member(), from_all_apps,
            down: self.motion_down.get(), pointer_id: self.down_pointer.get(), touch_slop,
            moved: false, intercepted: false,
        }));
        Ok(true)
    }

    pub(crate) fn dispatch_shortcut_drag(&self, layer: &View, event: BorrowedMotionEvent<'_>)
        -> Result<bool, CallbackFailure> {
        let Some(mut drag) = self.shortcut_drag.take() else { return Ok(false); };
        let result = self.handle_shortcut_motion(layer, event, &mut drag);
        match result {
            Ok(true) => {
                self.shortcut_drag.replace(Some(drag));
                Ok(true)
            }
            result => {
                let cleanup = self.remove_shortcut_preview(&drag);
                crate::util::io_utils::finish_resource(result.map(|_| true), cleanup)
            }
        }
    }

    fn handle_shortcut_motion(&self, layer: &View, event: BorrowedMotionEvent<'_>, drag: &mut ShortcutDrag)
        -> Result<bool, CallbackFailure> {
        let action = event.action_masked()?;
        if !drag.intercepted {
            let original = event.action()?;
            event.set_action(3)?;
            let canceled = layer.super_dispatch_touch_event(event);
            crate::util::io_utils::finish_resource(canceled, event.set_action(original))?;
            drag.intercepted = true;
        }
        if action == 0 || action == 3 || (action == 6 && event.pointer_id(event.action()? >> 8)? == drag.pointer_id) {
            return Ok(false);
        }
        let index = event.find_pointer_index(drag.pointer_id)?;
        if index < 0 { return Ok(false); }
        let point = [event.x(index)? as i32, event.y(index)? as i32];
        let delta = [point[0] - drag.down[0], point[1] - drag.down[1]];
        if !drag.moved && action == 2 && delta.iter().any(|offset| offset.abs() > drag.touch_slop) {
            drag.moved = true;
            if drag.from_all_apps {
                unsafe { self.activity()?.state_manager()?.go_to_state_with_animation(LauncherState::Normal, false, None) }?;
            } else if drag.source.is_alive() {
                drag.source.rooted()?.view().set_visibility(4)?;
            }
        }
        if drag.moved {
            if action == 1 {
                self.drop_shortcut(layer, drag, point)?;
            } else if action == 2 {
                let preview = drag.preview.rooted()?;
                preview.view().set_translation_x(delta[0] as f32)?;
                preview.view().set_translation_y(delta[1] as f32)?;
            }
        }
        Ok(action != 1)
    }

    fn remove_shortcut_preview(&self, drag: &ShortcutDrag) -> Result<(), CallbackFailure> {
        let layer = self.activity()?.drag_layer()?.rooted()?;
        let removed = layer.view().remove_view(Some(drag.preview.rooted()?.view()));
        let restored = if !drag.from_all_apps && drag.moved && drag.source.is_alive() {
            drag.source.rooted().and_then(|source| source.view().set_visibility(0))
        } else { Ok(()) };
        crate::util::io_utils::finish_resource(removed, restored)
    }

    fn drop_shortcut(&self, layer: &View, drag: &ShortcutDrag, point: [i32; 2]) -> Result<(), CallbackFailure> {
        let activity = self.activity()?;
        let workspace = activity.workspace()?.acquire(&layer.owner())?;
        let fields = workspace.fields();
        let current = fields.paged.current_page();
        let screen = fields.screen_order()?.screen_id_for_page_index(current)?;
        if screen < 0 { return Ok(()); }
        let Some(layout) = fields.screen_with_id(screen)? else { return Ok(()); };
        let mut location = [0; 2];
        layer.location_on_screen(Some(&mut location))?;
        let point = [point[0] + location[0], point[1] + location[1]];
        let Some([x, y]) = layout.fields().vacant_cell_at(layout.view(), point)? else { return Ok(()); };
        let writer = activity.model_writer.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        writer.drop_shortcut(&drag.item, drag.from_all_apps, screen, x, y)
    }
    pub(crate) fn add_workspace_drag_listener(&self, workspace: ViewMember<Workspace>)
        -> Result<(), CallbackFailure> {
        Self::append_listener(&self.listeners, DragListener::Target {
            _owner: DropTarget::Workspace { _owner: workspace },
        })
    }

    pub(crate) fn add_bar_drag_listener(&self, bar: ViewMember<DropTargetBar>) -> Result<(), CallbackFailure> {
        Self::append_listener(&self.listeners, DragListener::Bar { _owner: bar })
    }

    pub(crate) fn add_button_target(&self, button: Button) -> Result<(), CallbackFailure> {
        Self::append_listener(&self.listeners, DragListener::Target {
            _owner: DropTarget::Button { _owner: button.clone() },
        })?;
        Self::append_listener(&self.drop_targets, DropTarget::Button { _owner: button })
    }
    pub fn add_hotseat_prediction_listener(&self, listener: &Rc<HotseatPredictionController>)
        -> Result<(), CallbackFailure> {
        Self::append_listener(&self.listeners, DragListener::HotseatPrediction { _owner: listener.clone() })
    }
    /// Original separate mDropTargets.add; no deduplication or listener-list
    /// merge. Positive drag hit testing remains a different original entry.
    pub fn add_drop_target(&self, target: &ViewResult) -> Result<(), CallbackFailure> {
        let target = DropTarget::from_view(target)?;
        Self::append_listener(&self.drop_targets, target)
    }

    fn append_listener<T>(list: &RefCell<Vec<T>>, listener: T)
        -> Result<(), CallbackFailure> {
        let mut list = list.borrow_mut();
        list.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        list.push(listener);
        Ok(())
    }
    /// Original cancelDrag always reaches endDrag; on the actual cold fields its
    /// two isDragging checks are false. A selected positive drag is not erased.
    pub fn cancel_drag(&self)->Result<(),CallbackFailure>{
        let drag = self.shortcut_drag.take();
        if let Some(drag) = drag { return self.remove_shortcut_preview(&drag); }
        if self.is_dragging(){return Err(crate::boundary("LauncherDragController selected active cancel/endDrag is not paired"));}
        Ok(())
    }
    pub fn force_touch_move(&self)->Result<(),CallbackFailure>{
        Err(crate::boundary("LauncherDragController selected active forceTouchMove is not paired"))
    }
    pub fn on_apps_removed(&self,matcher:&crate::util::item_info_matcher::ItemInfoMatcher)
        ->Result<(),CallbackFailure>{
        if self.shortcut_drag.borrow().as_ref().is_some_and(|drag|
            matcher.test(Some(&ItemInfoRef::Workspace(drag.item.clone())))) {
            return self.cancel_drag();
        }
        // Original only inspects dragInfo when the actual mDragObject exists.
        if self.drag_object.borrow().is_some(){return Err(crate::boundary(
            "LauncherDragController selected active onAppsRemoved is not paired"));}Ok(())
    }
    pub fn activity(&self)->Result<Rc<Launcher>,CallbackFailure>{
        self.activity.upgrade().ok_or_else(||crate::boundary("DragController escaped its complete Activity field source"))
    }
}
impl crate::views::base_drag_layer::TouchController for LauncherDragController{
    fn on_controller_touch_event(&self,_event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{
        // Original onControllerTouchEvent returns before touching the event
        // when its actual mDragDriver is null, even for accessible drag state.
        if self.drag_driver.borrow().is_none(){return Ok(false);}
        Err(crate::boundary("DragController actual active DragDriver touch is not paired"))
    }
    fn on_controller_intercept_touch_event(&self,event:native_motion_event_client::BorrowedMotionEvent<'_>)->Result<bool,CallbackFailure>{{
        if self.options.borrow().as_ref().map_or(false,|options|options.is_accessible_drag){return Ok(false);}
        let x=event.x(0)?;let y=event.y(0)?;
        self.activity()?.drag_layer()?.rooted()?.view().get_local_visible_rect(Some(&self.rect_temp))?;
        let rect=self.rect_temp.values()?;
        // Original Java min/max propagate NaN before the narrowing cast.
        let clamp=|v:f32,low:i32,high:i32|if v.is_nan(){0}else{v.min(high as f32).max(low as f32)as i32};
        let point=[clamp(x,rect[0],rect[2].wrapping_sub(1)),clamp(y,rect[1],rect[3].wrapping_sub(1))];
        self._tmp_point.set(point);self.last_touch.set(point);
        if event.action()?==0{self.motion_down.set(point);self.down_pointer.set(event.pointer_id(0)?);}
        if crate::utilities::Utilities::get()?.atleast_q{self.last_touch_classification.set(event.classification()?);}
        if self.drag_driver.borrow().is_none(){return Ok(false);}
        Err(crate::boundary("DragController actual active DragDriver intercept is not paired"))
    }}
}

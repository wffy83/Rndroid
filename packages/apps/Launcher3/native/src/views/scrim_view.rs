// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ScrimView on the SAME Framework View and same BaseActivity context.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::declared_view::DeclaredClass;
use crate::util::system_ui_controller::{SystemUiController, SystemUiControllerOwner, UI_STATE_SCRIM_VIEW};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult};
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}};

pub(crate) type OpaquenessCallback = Rc<dyn Fn() -> Result<(), CallbackFailure>>;

/// Original optional drawing-controller field. Its selected actual implementation
/// supplies its own same-View source roots; there is no anonymous payload scanning.
pub trait ScrimDrawingController {
    unsafe fn draw_on_scrim_with_scale(&self, canvas: &native_canvas_sdk::Canvas, scale: f32)
        -> Result<(), CallbackFailure>;
}

static CLASS: ViewClass<ScrimView> = ViewClass::new();

pub struct ScrimView {
    // Constructor context metadata, not another Android BaseActivity field.
    activity: Weak<dyn SystemUiControllerOwner>,
    opaqueness_listeners: RefCell<Option<Vec<OpaquenessCallback>>>,
    system_ui_controller: RefCell<Option<Rc<SystemUiController>>>,
    drawing_controller: RefCell<Option<Rc<dyn ScrimDrawingController>>>,
    background_color: Cell<u32>,
    is_visible: Cell<bool>,
    last_dispatched_opaqueness: Cell<bool>,
    header_scale: Cell<f32>,
}
impl DeclaredClass for ScrimView {
    const NAME: &'static str = "com.android.launcher3.views.ScrimView";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}

impl ScrimView {
    /// Original identity comparison and invalidation of this same ScrimView.
    pub fn set_drawing_controller(&self,view:&View,value:Option<Rc<dyn ScrimDrawingController>>)
        ->Result<(),CallbackFailure>{
        let old=self.drawing_controller.borrow().clone();
        // Both Rc values keep the actual allocation alive. Java reference
        // identity compares that allocation, never Rust's nonunique trait vtable.
        let same=match(&old,&value){(None,None)=>true,(Some(old),Some(value))=>std::ptr::eq(Rc::as_ptr(old).cast::<()>(),Rc::as_ptr(value).cast::<()>()),_=>false};
        if same{return Ok(());}
        let retired=self.drawing_controller.replace(value);drop(retired);drop(old);view.invalidate()
    }
    /// # Safety
    /// Original XML constructor/main owner and declaring image code lease.
    pub unsafe fn construct(context: &ConstructorContext,
        attributes: Option<&native_system_resources_client::XmlParserSdkView>,
        activity: Weak<dyn SystemUiControllerOwner>)
        -> Result<ViewResult, CallbackFailure> {
        // Java field initializers execute AFTER View(Context, attrs). Its
        // overridden callbacks during super therefore see the original zeros/nulls.
        let fields = Self { activity, opaqueness_listeners: RefCell::new(None),
            system_ui_controller: RefCell::new(None), drawing_controller: RefCell::new(None),
            background_color: Cell::new(0), is_visible: Cell::new(false),
            last_dispatched_opaqueness: Cell::new(false), header_scale: Cell::new(0.0) };
        let declaration = CLASS.declare::<ScrimCallbacks>(fields, Self::NAME).with_overlapping_rendering(false)
            .with_interfaces(&crate::views::declared_view::VIEW_INTERFACES, &INTERFACES);
        let result = View::new_subclass(context, attributes, &Self::NAME.to_utf16_vec(), declaration)?;
        let declared = CLASS.borrow(&result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let fields = declared.fields();
        let mut listeners = Vec::new();
        listeners.try_reserve_exact(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        *fields.opaqueness_listeners.borrow_mut() = Some(listeners);
        fields.is_visible.set(true);
        fields.header_scale.set(1.0);
        result.view().set_focusable(false)?;
        Ok(result)
    }

    unsafe fn update_sys_ui_colors(&self, view: &View) -> Result<(), CallbackFailure> {
        // Preserve original short-circuit evaluation and same inherited fields.
        let force = view.visibility()? == 0 && view.alpha()? > 0.9
            && ((self.background_color.get() >> 24) as f32 / 255.0) > 0.9;
        if force {
            self.system_ui_controller()?.update_light(UI_STATE_SCRIM_VIEW, !unsafe { self.is_scrim_dark(view) }?)
        } else {
            self.system_ui_controller()?.update(UI_STATE_SCRIM_VIEW, 0)
        }
    }

    fn system_ui_controller(&self) -> Result<Rc<SystemUiController>, CallbackFailure> {
        if let Some(controller) = self.system_ui_controller.borrow().as_ref() { return Ok(controller.clone()); }
        let activity = self.activity.upgrade().ok_or_else(|| CallbackFailure::new(ReleasedActivity))?;
        let controller = activity.system_ui_controller()?;
        *self.system_ui_controller.borrow_mut() = Some(controller.clone());
        Ok(controller)
    }

    unsafe fn is_scrim_dark(&self, view: &View) -> Result<bool, CallbackFailure> {
        let background = view.background()?;
        let color = match background.as_ref().map(|value| value.color_drawable_color()).transpose()? {
            Some(Some(color)) => color,
            None => return Err(native_throwable_sdk::illegal_state_message(Some(
                &"ScrimView must have a ColorDrawable background, this one has: null"
                    .to_utf16_vec()))),
            Some(None) => return Err(CallbackFailure::new(UnpairedDrawableString)),
        };
        // ColorUtils.calculateLuminance -> colorToXYZ, same sRGB transfer/matrix.
        fn linear(value: u32) -> f64 {
            let value = value as f64 / 255.0;
            if value < 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        }
        Ok((linear((color >> 16) & 255) * 0.2126 + linear((color >> 8) & 255) * 0.7152
            + linear(color & 255) * 0.0722) < 0.5)
    }

    pub fn is_fully_opaque(&self,view:&View)->Result<bool,CallbackFailure>{
        Ok(self.is_visible.get()&&view.alpha()?==1.0&&self.background_color.get()>>24==255)
    }
    pub fn background_color(&self)->u32{self.background_color.get()}
    pub(crate) fn add_opaqueness_listener(&self, callback: &OpaquenessCallback) -> Result<(), CallbackFailure> {
        let mut listeners = self.opaqueness_listeners.borrow_mut();
        let listeners = listeners.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        listeners.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        listeners.push(callback.clone());
        Ok(())
    }
    pub(crate) fn remove_opaqueness_listener(&self, callback: &OpaquenessCallback) -> Result<(), CallbackFailure> {
        let removed = {
            let mut listeners = self.opaqueness_listeners.borrow_mut();
            let listeners = listeners.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            listeners.iter().position(|entry| Rc::ptr_eq(entry, callback)).map(|index| listeners.remove(index))
        };
        drop(removed);
        Ok(())
    }
    fn dispatch_visibility_listeners(&self,view:&View)->Result<(),CallbackFailure>{
        let fully_opaque=self.is_fully_opaque(view)?;
        if self.last_dispatched_opaqueness.get()==fully_opaque{return Ok(());}
        self.last_dispatched_opaqueness.set(fully_opaque);
        let mut index = 0;
        loop {
            // Original forward loop observes listener mutations at the next index.
            let listener = self.opaqueness_listeners.borrow().as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.get(index).cloned();
            let Some(listener) = listener else { return Ok(()); };
            listener()?;
            index += 1;
        }
    }
}

static INTERFACES: crate::views::declared_view::LauncherViewInterfaces =
    crate::views::declared_view::LauncherViewInterfaces { set_insets: Some(|_, _| Ok(())), ..crate::views::declared_view::LauncherViewInterfaces::INHERITED };

struct ScrimCallbacks;

impl ViewOverrides<ScrimView> for ScrimCallbacks {
    const CALLBACKS: ViewCallbacks<ScrimView> = ViewCallbacks {
        on_set_alpha: Some(on_set_alpha),
        set_background_color: Some(set_background_color),
        on_visibility_aggregated: Some(on_visibility_aggregated),
        on_visibility_changed: Some(|entry, _, _| unsafe { entry.fields().update_sys_ui_colors(entry.view()) }),
        on_draw: Some(on_draw),
        ..ViewCallbacks::INHERITED
    };
}

fn on_set_alpha(entry: ViewCallback<'_, ScrimView>, _alpha: i32) -> Result<bool, CallbackFailure> {
    let fields = entry.fields();
    let view = entry.view();
    unsafe { fields.update_sys_ui_colors(view) }?;
    fields.dispatch_visibility_listeners(view)?;
    Ok(false)
}

fn set_background_color(entry: ViewCallback<'_, ScrimView>, color: u32) -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    let view = entry.view();
    fields.background_color.set(color);
    unsafe { fields.update_sys_ui_colors(view) }?;
    fields.dispatch_visibility_listeners(view)?;
    view.super_set_background_color(color)
}

fn on_visibility_aggregated(entry: ViewCallback<'_, ScrimView>, visible: bool) -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    let view = entry.view();
    view.super_on_visibility_aggregated(visible)?;
    fields.is_visible.set(visible);
    fields.dispatch_visibility_listeners(view)
}

fn on_draw(entry: ViewCallback<'_, ScrimView>, canvas: &native_canvas_sdk::Canvas) -> Result<(), CallbackFailure> {
    let fields = entry.fields();
    let controller = fields.drawing_controller.borrow().clone();
    if let Some(controller) = controller {
        unsafe { controller.draw_on_scrim_with_scale(canvas, fields.header_scale.get()) }?;
    }
    Ok(())
}

#[derive(Debug)]
struct ReleasedActivity;
impl std::fmt::Display for ReleasedActivity {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("ScrimView's same constructor BaseActivity is no longer alive")
    }
}
impl std::error::Error for ReleasedActivity {}

#[derive(Debug)]
struct UnpairedDrawableString;
impl std::fmt::Display for UnpairedDrawableString {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("ScrimView's non-ColorDrawable error needs that actual Drawable's Object.toString")
    }
}
impl std::error::Error for UnpairedDrawableString {}

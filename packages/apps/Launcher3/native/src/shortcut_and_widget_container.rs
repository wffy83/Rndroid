// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ShortcutAndWidgetContainer's selected creation/measure/layout path.
//! The real child View/parameters stay in Framework; this APP only owns its
//! original cell dimensions and original ActivityContext field.
use crate::{launcher::Launcher,celllayout::cell_layout_layout_params::CellLayoutLayoutParams,
    views::declared_view::{DeclaredClass,is_navigable_widget}};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak}};

#[derive(Clone,Copy,Default)]
struct Dimensions{cell_width:i32,cell_height:i32,count_x:i32,count_y:i32,border:[i32;2]}
pub struct ShortcutAndWidgetContainer{
    activity:RefCell<Option<Weak<Launcher>>>,
    container_type:Cell<i32>,
    dimensions:Cell<Dimensions>,
    invert_if_rtl:Cell<bool>,
    // Original getInstance happens at construction even when no drag/drop is
    // selected. Store only its SAME inward member, not a Context self-cycle.
    _wallpaper:RefCell<Option<native_wallpaper_manager_client::WallpaperManagerBinding>>,
}
static CLASS: ViewClass<ShortcutAndWidgetContainer> = ViewClass::new();

impl DeclaredClass for ShortcutAndWidgetContainer{
    const NAME:&'static str="com.android.launcher3.ShortcutAndWidgetContainer";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}
impl ShortcutAndWidgetContainer{
    const NAME_UTF16: [u16; Self::NAME.len()] =
        native_activity_client::image::ascii_class(Self::NAME);

    /// Original one-argument ViewGroup super returns before Activity lookup,
    /// WallpaperManager.getInstance and the container type assignment.
    /// # Safety
    /// Same original Context, Application image and actual MAIN hierarchy owner.
    pub fn construct(context:&ConstructorContext,container_type:i32,activity:Weak<Launcher>)
        ->Result<ViewResult,CallbackFailure>{
        // The original fields are not exposed before their actual superclass
        // constructor returns; its onSetAlpha inherits the real View body.
        let fields=Self{activity:RefCell::new(None),container_type:Cell::new(0),
            dimensions:Cell::new(Dimensions::default()),invert_if_rtl:Cell::new(false),_wallpaper:RefCell::new(None)};
        let declaration = CLASS.declare::<Self>(fields, Self::NAME).with_delayed_child_pressed_state(false);
        let result = View::new_group_subclass(context, None, 0, &Self::NAME_UTF16, declaration)?;
        let declared = CLASS.borrow(&result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let this = declared.fields();
        // Original ActivityContext.lookupContext is this factory's same
        // Context ancestry, not a currentActivity/process lookup.
        let _activity=activity.upgrade().ok_or_else(||CallbackFailure::new(LostOriginalActivity))?;
        let old=this.activity.replace(Some(activity));drop(old);
        let manager=context.wallpaper_manager()?.map(|manager|manager.into_inward_binding());
        let old=this._wallpaper.replace(manager);drop(old);
        this.container_type.set(container_type);
        Ok(result)
    }
    fn activity(&self)->Result<Rc<Launcher>,CallbackFailure>{
        self.activity.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .upgrade().ok_or_else(||CallbackFailure::new(LostOriginalActivity))
    }
    pub fn set_cell_dimensions(&self,cell_width:i32,cell_height:i32,count_x:i32,count_y:i32,border:[i32;2]){
        self.dimensions.set(Dimensions{cell_width,cell_height,count_x,count_y,border});
    }
    pub fn set_invert_if_rtl(&self,value:bool){self.invert_if_rtl.set(value);}
    pub(crate) fn invert_layout_horizontally(&self,view:&View)->Result<bool,CallbackFailure>{
        if !self.invert_if_rtl.get(){return Ok(false);}
        // Original Utilities.isRtl uses Resources.getConfiguration, not the
        // inherited View's independently resolved layoutDirection field.
        let resources=view.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::utilities::Utilities::is_rtl(&resources)
    }
    pub fn child_at_cell(&self,view:&View,x:i32,y:i32)->Result<Option<ViewResult>,CallbackFailure>{
        let count=view.child_count()?;
        for index in 0..count{
            let child=view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let params=child.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let fields=CellLayoutLayoutParams::with(&params,|params|Ok(params.fields()))?;
            if fields.cell_x<=x&&x<fields.cell_x.wrapping_add(fields.cell_h_span)
                &&fields.cell_y<=y&&y<fields.cell_y.wrapping_add(fields.cell_v_span){return Ok(Some(child));}
        }
        Ok(None)
    }
    pub fn measure_child(&self,view:&View,child:&ViewResult)->Result<(),CallbackFailure>{
        let params=child.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let profile=self.activity()?.device_profile()?;
        if is_navigable_widget(child)?{return Err(CallbackFailure::new(UnpairedWidgetLayout));}
        let dims=self.dimensions.get();
        let invert=self.invert_layout_horizontally(view)?;
        CellLayoutLayoutParams::with(&params,|original|original.setup(&params,
            crate::celllayout::cell_layout_layout_params::SetupMetrics{cell:[dims.cell_width,dims.cell_height],
                scale:[1.0,1.0],border:dims.border},invert,dims.count_x,dims.count_y,None))?;
        let height=params.size()?[1];
        let content_height=view.measured_size()?[1].min(profile.cell_content_height(self.container_type.get()));
        let (padding_y,padding_x)={
            let fields=profile.layout();
            let y=if profile.is_scalable_grid&&self.container_type.get()==0{fields.cell_y_padding_px}
                else{native_java_math_sdk::max_float(0.0,height.wrapping_sub(content_height) as f32/2.0) as i32};
            let no_x=fields.cell_layout_border_space_px[0]>0&&self.container_type.get()==0
                ||fields.folder_cell_layout_border_space_px>0&&self.container_type.get()==2
                ||fields.hotseat_border_space>0&&self.container_type.get()==1;
            let x=if no_x{0}else if self.container_type.get()==0{fields.workspace_cell_padding_x_px}
                else{(profile.edge_margin_px as f32/2.0) as i32};
            (y,x)
        };
        child.view().set_padding([padding_x,padding_y,padding_x,0])?;
        let size=params.size()?;
        child.view().measure(exact(size[0]),exact(size[1]))
    }
    fn measure(&self,view:&View,width:i32,height:i32)->Result<(),CallbackFailure>{
        let count=view.child_count()?;
        view.set_measured_dimension(width&0x3fff_ffff,height&0x3fff_ffff)?;
        for index in 0..count{
            let child=view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if child.view().visibility()?!=8{self.measure_child(view,&child)?;}
        }
        Ok(())
    }
    pub fn layout_child(&self,child:&ViewResult)->Result<(),CallbackFailure>{
        let params=child.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if is_navigable_widget(child)?{return Err(CallbackFailure::new(UnpairedWidgetLayout));}
        let fields=CellLayoutLayoutParams::with(&params,|params|Ok(params.fields()))?;
        let size=params.size()?;
        child.view().layout([fields.x,fields.y,fields.x.wrapping_add(size[0]),fields.y.wrapping_add(size[1])])?;
        let dropped=CellLayoutLayoutParams::with(&params,|params|{
            let dropped=params.fields().dropped;if dropped{params.set_dropped(false);}Ok(dropped)
        })?;
        if dropped{return Err(CallbackFailure::new(UnpairedWallpaperDrop));}
        Ok(())
    }
    fn layout(&self,view:&View)->Result<(),CallbackFailure>{
        let count=view.child_count()?;
        for index in 0..count{
            let child=view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if child.view().visibility()?!=8{self.layout_child(&child)?;}
        }
        Ok(())
    }
}
fn exact(size:i32)->i32{(size&0x3fff_ffff)|0x4000_0000}
impl ViewOverrides<ShortcutAndWidgetContainer> for ShortcutAndWidgetContainer {
    const CALLBACKS: ViewCallbacks<Self> = ViewCallbacks {
        on_measure: Some(|entry, width, height| entry.fields().measure(entry.view(), width, height)),
        on_layout: Some(|entry, _, _, _, _, _| entry.fields().layout(entry.view())),
        cancel_long_press: Some(cancel_long_press),
        ..ViewCallbacks::INHERITED
    };
}

#[derive(Debug)]struct LostOriginalActivity;
#[derive(Debug)]struct UnpairedWidgetLayout;
#[derive(Debug)]struct UnpairedWallpaperDrop;
impl std::fmt::Display for LostOriginalActivity{fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    out.write_str("ShortcutAndWidgetContainer escaped its original Activity Context source")}}
impl std::error::Error for LostOriginalActivity{}
impl std::fmt::Display for UnpairedWidgetLayout{fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    out.write_str("Native Widget HostView layout/apply is outside this metadata/listening-only component group")}}
impl std::error::Error for UnpairedWidgetLayout{}
impl std::fmt::Display for UnpairedWallpaperDrop{fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    out.write_str("Native drag-drop Wallpaper command is outside the first normal Home bind")}}
impl std::error::Error for UnpairedWallpaperDrop{}

fn cancel_long_press(entry: ViewCallback<'_, ShortcutAndWidgetContainer>) -> Result<(), CallbackFailure> {
    let view = entry.view();
    view.super_cancel_long_press()?;
    let count = view.child_count()?;
    for index in 0..count {
        view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.view().cancel_long_press()?;
    }
    Ok(())
}

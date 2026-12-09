// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original CellLayout fields and actual initial child measure/layout/bind.
//! GridOccupancy remains the same APP class shared with Loader; ViewGroup owns
//! the real hierarchy and each child keeps its original LayoutParams object.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{device_profile::DeviceProfile,
    launcher::Launcher,shortcut_and_widget_container::ShortcutAndWidgetContainer,
    celllayout::cell_layout_layout_params::CellLayoutLayoutParams,
    util::grid_occupancy::GridOccupancy,
    views::{declared_view::{DeclaredClass,cast_declared_view,is_navigable_widget}}};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ViewCallback, ViewCallbacks, ViewClass, ViewOverrides};
use native_view_client::{View,ViewMember,ViewResult,ViewWeak,ConstructorContext,LayoutParams};
use native_graphics_paint_client::Paint;
use crate::{folder::preview_background::PreviewBackground,interruptible_in_out_animator::InterruptibleInOutAnimator};
use std::{cell::{Cell,RefCell},rc::{Rc,Weak},sync::Arc};

/// Original CellLayout.sPaint, owned once by this Application image's class statics.
pub struct CellLayoutClassFields{paint:once_cell::sync::OnceCell<Result<Paint,CallbackFailure>>}
impl CellLayoutClassFields{
    pub fn new()->Self{Self{paint:once_cell::sync::OnceCell::new()}}
    pub fn paint(&self)->Result<Paint,CallbackFailure>{
        self.paint.get_or_init(|| Paint::new(1)).clone()
    }
}
pub const WORKSPACE:i32=0;
pub const HOTSEAT:i32=1;
pub const FOLDER:i32=2;
/// Borrowed original constructor style inputs; no ownership or argument order is changed.
#[derive(Clone,Copy)]
pub(crate) struct StyleInputs<'a>{
    pub attributes:Option<&'a native_system_resources_client::XmlParserSdkView>,
    pub default_style:i32,
}
#[derive(Clone,Copy,Default)]
struct Dimensions{cell_width:i32,cell_height:i32,fixed_cell_width:i32,fixed_cell_height:i32,
    count_x:i32,count_y:i32,border:[i32;2]}
/// Original CellLayout.DelegatedCellDrawing. The initial array is genuinely
/// empty; traversal reads this same array at each original loop position.
pub trait DelegatedCellDrawing{
    fn delegate_cell(&self)->[i32;2];
    unsafe fn draw_under_item(&self,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>;
    unsafe fn draw_over_item(&self,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>;
}
pub struct CellLayout{
    activity:RefCell<Option<Weak<Launcher>>>,
    container_type:Cell<i32>,
    drop_pending:Cell<bool>,
    dimensions:Cell<Dimensions>,
    occupied:RefCell<Option<GridOccupancy>>,
    tmp_occupied:RefCell<Option<GridOccupancy>>,
    shortcuts:RefCell<Option<ViewMember<ShortcutAndWidgetContainer>>>,
    // Parent Workspace backedge (OnInterceptTouchListener), kept weak.
    intercept_listener: RefCell<Option<ViewWeak<crate::workspace::Workspace>>>,
    background:RefCell<Option<native_drawable_client::Drawable>>,
    fixed_width:Cell<i32>,fixed_height:Cell<i32>,
    temp_rect:Cell<[i32;4]>,
    folder_leave_behind:RefCell<Option<PreviewBackground>>,
    delegated_drawings:RefCell<Vec<Rc<dyn DelegatedCellDrawing>>>,
    temp_location:Cell<[i32;2]>,
    drag_outlines:RefCell<[Option<LayoutParams>;4]>,
    drag_outline_alphas:Cell<[f32;4]>,
    drag_outline_anims:RefCell<[Option<Rc<InterruptibleInOutAnimator>>;4]>,
    drag_outline_paint:RefCell<Option<Paint>>,visualize_grid_paint:RefCell<Option<Paint>>,
    visualize_cells:Cell<bool>,visualize_drop_location:Cell<bool>,visualize_grid_rect:Cell<[f32;4]>,
    grid_alpha:Cell<f32>,grid_color:Cell<i32>,grid_rounding:Cell<i32>,
    spring_loaded_progress:Cell<f32>,scroll_progress:Cell<f32>,
    reorder_preview_magnitude:Cell<f32>,drag_cell:Cell<[i32;2]>,drag_cell_span:Cell<[i32;2]>,
    ease_out:RefCell<Option<native_interpolator_client::Interpolator>>,
    
}
pub(crate) static CLASS: ViewClass<CellLayout> = ViewClass::new();

impl DeclaredClass for CellLayout {
    const NAME: &'static str = "com.android.launcher3.CellLayout";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}
impl CellLayout{
    const NAME_UTF16: [u16; Self::NAME.len()] =
        native_activity_client::image::ascii_class(Self::NAME);

    /// Original constructor leaves DragAndDropAccessibilityDelegate null; its enabling
    /// entry is still unpaired. Invoke the actual stored Workspace listener when present.
    pub fn intercept_touch(&self,view:&View)->Result<bool,CallbackFailure>{
        let listener=self.intercept_listener.borrow().clone();
        let Some(listener)=listener else{return Ok(false);};
        // The parent Workspace is a weak backedge; a retired parent has no
        // attached child touch to intercept.
        if !listener.is_alive(){return Ok(false);}
        let workspace = listener.upgrade(&view.owner())?;
        workspace.fields().should_consume_child_touch(workspace.view(), view)
    }
    /// Original superclass first, then fixed-count/live-index child cancellation.
    pub fn cancel_long_press(&self,view:&View)->Result<(),CallbackFailure>{
        view.super_cancel_long_press()?;let count=view.child_count()?;
        for index in 0..count{view.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?.view().cancel_long_press()?;}
        Ok(())
    }
    /// Same original static Paint and actual ShortcutAndWidgetContainer layer.
    pub fn enable_hardware_layer(&self,view:&View,enabled:bool)->Result<(),CallbackFailure>{
        let paint=crate::image::class_fields()?.cell_layout_fields.paint()?;
        self.shortcuts_read(view).with_result_fields(|_,child|
            child.view().set_layer_type(if enabled{2}else{0},Some(&paint)))
    }

    /// Original mDropPending field, shared with the real Workspace page checks.
    pub fn is_drop_pending(&self)->bool{self.drop_pending.get()}
    /// Original field assignment; it does not start or complete a drag.
    pub fn set_drop_pending(&self,pending:bool){self.drop_pending.set(pending);}
    /// Original OnInterceptTouchListener field. The selected listener is the
    /// parent Workspace, so it is kept as a weak backedge (Java's strong field
    /// would form a parent/child cycle here).
    pub fn set_on_intercept_touch_listener(&self, listener: ViewWeak<crate::workspace::Workspace>) {
        let old = self.intercept_listener.replace(Some(listener));
        drop(old);
    }
    // Original zero values and instance initializers. This is NOT a usable
    // substitute constructor: the real styled constructor still must perform
    // its Resources/background/outline-animator/child sequence before return.
    pub(crate) fn zeroed()->Self{Self{activity:RefCell::new(None),container_type:Cell::new(0),drop_pending:Cell::new(false),
        dimensions:Cell::new(Dimensions::default()),occupied:RefCell::new(None),
        tmp_occupied:RefCell::new(None),shortcuts:RefCell::new(None),
        intercept_listener:RefCell::new(None),background:RefCell::new(None),
        fixed_width:Cell::new(0),fixed_height:Cell::new(0),temp_rect:Cell::new([0;4]),
        folder_leave_behind:RefCell::new(None),delegated_drawings:RefCell::new(Vec::new()),
        temp_location:Cell::new([0;2]),drag_outlines:RefCell::new([None,None,None,None]),
        drag_outline_alphas:Cell::new([0.;4]),drag_outline_anims:RefCell::new([None,None,None,None]),
        drag_outline_paint:RefCell::new(None),visualize_grid_paint:RefCell::new(None),
        visualize_cells:Cell::new(false),visualize_drop_location:Cell::new(false),visualize_grid_rect:Cell::new([0.;4]),
        grid_alpha:Cell::new(0.),grid_color:Cell::new(0),grid_rounding:Cell::new(0),
        spring_loaded_progress:Cell::new(0.),scroll_progress:Cell::new(0.),
        reorder_preview_magnitude:Cell::new(0.),drag_cell:Cell::new([0;2]),drag_cell_span:Cell::new([0;2]),
        ease_out:RefCell::new(None)}}
    /// Actual styled superclass followed by the original instance initializers,
    /// Resources, inactive outline animators and real child hierarchy store.
    /// # Safety
    /// Same MAIN Activity/Context/parser/image and complete constructing source.
    pub unsafe fn construct(context:&ConstructorContext,attrs:Option<&native_system_resources_client::XmlParserSdkView>,
        style:i32,activity:Weak<Launcher>)->Result<ViewResult,CallbackFailure>{
        crate::image::class_fields()?.cell_layout_fields.paint()?;
        let declaration = CLASS.declare::<Self>(Self::zeroed(), Self::NAME)
            .with_delayed_child_pressed_state(false);
        let result = View::new_group_subclass(context, attrs, style as u32, &Self::NAME_UTF16, declaration)?;
        let declared = CLASS.borrow(&result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        unsafe { declared.fields().initialize_after_group(&result, context,
            StyleInputs{attributes:attrs,default_style:style}, activity) }?;
        Ok(result)
    }
    /// The actual CellLayout superclass fields, also embedded once in Hotseat's
    /// same declaring allocation. This never constructs a second View/facet or
    /// casts the Hotseat declaration to a different class.
    pub(crate) unsafe fn initialize_after_group(&self,result:&ViewResult,context:&ConstructorContext,
        style_inputs:StyleInputs<'_>,
        activity:Weak<Launcher>)->Result<(),CallbackFailure>{
        let StyleInputs{attributes:attrs,default_style:style}=style_inputs;
        let fields=self;
        let old=fields.folder_leave_behind.replace(Some(PreviewBackground::new()?));drop(old);
        fields.fixed_width.set(-1);fields.fixed_height.set(-1);
        let old=fields.drag_outline_paint.replace(Some(Paint::new(0)?));drop(old);
        fields.visualize_drop_location.set(true);
        let old=fields.visualize_grid_paint.replace(Some(Paint::new(0)?));drop(old);
        let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut parser=attrs.map(|attrs|native_system_resources_client::XmlResourceParser::from_sdk_view(attrs.clone())
            .map_err(|_|crate::boundary("CellLayout received an invalid original AttributeSet"))).transpose()?;
        let mut array=match parser.as_mut(){
            Some(parser)=>theme.obtain_styled_attributes_xml_classified(parser,&crate::r::CELLLAYOUT,style as u32,0)?,
            None=>theme.obtain_styled_attributes_null_classified(&crate::r::CELLLAYOUT,style as u32,0)?,
        };
        fields.container_type.set(array.get_integer(crate::r::CELLLAYOUT_CONTAINERTYPE,WORKSPACE)?);
        array.recycle_classified()?;
        result.view().set_will_not_draw(false)?;result.view().set_clip_to_padding(false)?;
        let owner=activity.upgrade().ok_or_else(||crate::boundary("same CellLayout ActivityContext source retired"))?;
        let old=fields.activity.replace(Some(activity.clone()));drop(old);
        let profile=owner.device_profile()?;fields.reset_cell_size_internal(&profile);
        let grid=profile.invariant_profile()?.fields();
        let mut dims=fields.dimensions.get();dims.count_x=grid.num_columns;dims.count_y=grid.num_rows;
        fields.dimensions.set(dims);
        let old=fields.occupied.replace(Some(GridOccupancy::new(dims.count_x,dims.count_y)?));drop(old);
        let old=fields.tmp_occupied.replace(Some(GridOccupancy::new(dims.count_x,dims.count_y)?));drop(old);
        {let folder=fields.folder_leave_behind.borrow();let folder=folder.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            folder.delegate_cell_x.set(-1);folder.delegate_cell_y.set(-1);}
        result.view().set_always_drawn_with_cache_enabled(false)?;
        let resources=result.view().resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let drawable=result.view().context()?.drawable(crate::r::BG_CELLLAYOUT)?;
        let old=fields.background.replace(drawable);drop(old);
        // Original nullable assignment precedes this real dereference. No empty
        // Drawable is substituted for a legal Resources decoder null.
        let background=fields.background.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        native_view_client::set_drawable_view_callback(&background, Some(result.view()))?;unsafe { background.set_alpha(0) }?;
        let current_context=result.view().context()?;
        let theme=current_context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        fields.grid_color.set(crate::graphics::graphics_utils::attr_color(&theme,crate::r::WORKSPACEACCENTCOLOR)?);
        fields.grid_rounding.set(resources.dimension(crate::r::GRID_VISUALIZATION_ROUNDING_RADIUS)
            .map_err(|error|error.into_callback_failure())?);
        fields.reorder_preview_magnitude.set(0.12*profile.layout().icon_size_px as f32);
        let ease_out=crate::image::class_fields()?.interpolator_fields.deaccel_2_5();
        let old=fields.ease_out.replace(Some(ease_out.clone()));drop(old);
        fields.drag_cell.set([-1;2]);fields.drag_cell_span.set([-1;2]);
        for index in 0..4{
            let params=CellLayoutLayoutParams::new_layout_params(0,0,0,0)?;
            let old=fields.drag_outlines.borrow_mut()[index].replace(params);drop(old);
        }
        let theme=context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let color=crate::graphics::graphics_utils::attr_color(&theme,crate::r::WORKSPACETEXTCOLOR)?;
        fields.drag_outline_paint.borrow_mut().as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_color(color as u32);
        let duration=resources.integer(crate::r::CONFIG_DRAGOUTLINEFADETIME).map_err(|error|error.into_callback_failure())?;
        let to=resources.integer(crate::r::CONFIG_DRAGOUTLINEMAXALPHA).map_err(|error|error.into_callback_failure())?as f32;
        fields.drag_outline_alphas.set([0.;4]);
        let enclosing=result.weak_binding()?;
        for index in 0..4{
            let anim=InterruptibleInOutAnimator::new(duration as i64,0.,to,enclosing.clone())?;
            anim.animator()?.set_interpolator(Some(&ease_out))?;
            let listener=Arc::new(OutlineUpdate{cell:enclosing.clone(),index});
            anim.animator()?.add_update_listener(native_value_animator_client::ValueUpdateListener::shared(listener))?;
            let old=fields.drag_outline_anims.borrow_mut()[index].replace(anim);drop(old);
        }
        let child=ShortcutAndWidgetContainer::construct(context,fields.container_type.get(),activity)?;
        fields.assign_shortcuts(&child)?;drop(child);
        fields.update_child_dimensions(result.view())?;
        fields.shortcuts_read(result.view()).with_result_fields(|_,child|
            result.view().add_view_default(Some(child.view())))?;
        Ok(())
    }
    
    pub(crate) fn activity(&self)->Result<Rc<Launcher>,CallbackFailure>{
        self.activity.borrow().as_ref().and_then(Weak::upgrade)
            .ok_or_else(||crate::boundary("CellLayout escaped same Activity constructor/source"))
    }
    pub(crate) fn shortcuts(&self)->Result<ViewMember<ShortcutAndWidgetContainer>,CallbackFailure>{
        self.shortcuts.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    // Same original field, captured before any SDK/class callback.
    pub(crate) fn shortcuts_read<'source>(&self,view:&'source View)
        ->native_view_client::ViewFieldRead<'source,ShortcutAndWidgetContainer>{
        let member=self.shortcuts.borrow();
        native_view_client::ViewFieldRead::capture(view, member.as_ref())
    }
    /// Actual mShortcutsAndWidgets constructor assignment, before original addView.
    fn assign_shortcuts(&self,value:&ViewResult)->Result<(),CallbackFailure>{
        let child=cast_declared_view::<ShortcutAndWidgetContainer>(value)?.member();
        let old=self.shortcuts.replace(Some(child));drop(old);Ok(())
    }
    fn reset_cell_size_internal(&self,profile:&DeviceProfile){
        let layout=profile.layout();
        let border=match self.container_type.get(){
            FOLDER=>[layout.folder_cell_layout_border_space_px;2],
            HOTSEAT=>[layout.hotseat_border_space;2],
            _=>layout.cell_layout_border_space_px,
        };
        let mut dims=self.dimensions.get();dims.border=border;
        dims.cell_width = -1;dims.cell_height = -1;dims.fixed_cell_width = -1;dims.fixed_cell_height = -1;
        self.dimensions.set(dims);
    }
    pub fn reset_cell_size(&self,view:&View,profile:&DeviceProfile)->Result<(),CallbackFailure>{
        self.reset_cell_size_internal(profile);view.request_layout()
    }
    pub fn count_x(&self)->i32{self.dimensions.get().count_x}
    pub fn count_y(&self)->i32{self.dimensions.get().count_y}
    /// Original CellLayout override, not removal of Hotseat's inherited QSB.
    pub(crate) fn remove_all_views_in_layout(&self,view:&View)->Result<(),CallbackFailure>{
        self.shortcuts_read(view).with_result_fields(|_,shortcuts|{
            if shortcuts.view().child_count()?>0{
                self.occupied.borrow_mut().as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clear();
                shortcuts.view().remove_all_views_in_layout()?;
            }Ok(())
        })
    }
    pub fn set_fixed_size(&self,width:i32,height:i32){self.fixed_width.set(width);self.fixed_height.set(height);}
    pub unsafe fn set_spring_loaded_progress(&self,view:&View,progress:f32)->Result<(),CallbackFailure>{
        fn bits(value:f32)->u32{if value.is_nan(){0x7fc0_0000}else{value.to_bits()}}
        if bits(progress)!=bits(self.spring_loaded_progress.get()){
            self.spring_loaded_progress.set(progress);
            if !self.activity()?.is_in_edit_mode()?{
                unsafe { self.background.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .set_alpha((self.spring_loaded_progress.get()*255.0) as i32) }?;
            }
            if bits(progress)!=bits(self.grid_alpha.get()){
                self.grid_alpha.set(progress);view.invalidate()?;
            }
        }Ok(())
    }
    /// Same original page-progress field and background-alpha suffix. This is
    /// not a private shadow of Workspace's progress or a cached drag flag.
    pub(crate) unsafe fn set_scroll_progress(&self,_view:&View,progress:f32,
        workspace: &crate::workspace::Workspace)
        ->Result<(),CallbackFailure>{
        fn canonical(value:f32)->u32{if value.is_nan(){0x7fc0_0000}else{value.to_bits()}}
        if canonical(native_java_math_sdk::abs_float(progress))!=canonical(self.scroll_progress.get()){
            self.scroll_progress.set(native_java_math_sdk::abs_float(progress));
            let member = self.activity()?.workspace()?;
            let editing = if workspace.is_current_member(&member) {
                workspace.activity()?.is_in_edit_mode()?
            } else {
                member.acquire(&_view.owner())?.fields().activity()?.is_in_edit_mode()?
            };
            if !editing{
                let background=self.background.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                unsafe { background.set_alpha((self.spring_loaded_progress.get()*255.0) as i32) }?;
            }
        }Ok(())
    }
    pub fn set_grid_size(&self,view:&View,x:i32,y:i32)->Result<(),CallbackFailure>{
        let mut dims=self.dimensions.get();dims.count_x=x;dims.count_y=y;self.dimensions.set(dims);
        // Two separate original allocations/assignments: a failure constructing
        // mTmpOccupied retains the already replaced mOccupied prefix.
        let value=GridOccupancy::new(x,y)?;let old=self.occupied.replace(Some(value));drop(old);
        let value=GridOccupancy::new(x,y)?;let old=self.tmp_occupied.replace(Some(value));drop(old);
        self.update_child_dimensions(view)?;view.request_layout()
    }
    fn update_child_dimensions(&self,view:&View)->Result<(),CallbackFailure>{
        let dims=self.dimensions.get();self.shortcuts_read(view).with_fields(|child,_|{
            child.set_cell_dimensions(dims.cell_width,dims.cell_height,dims.count_x,dims.count_y,dims.border);Ok(())})
    }
    pub fn set_cell_dimensions(&self,view:&View,width:i32,height:i32)->Result<(),CallbackFailure>{
        let mut dims=self.dimensions.get();dims.fixed_cell_width=width;dims.cell_width=width;
        dims.fixed_cell_height=height;dims.cell_height=height;self.dimensions.set(dims);self.update_child_dimensions(view)
    }
    pub fn child_at_cell(&self,x:i32,y:i32)->Result<Option<ViewResult>,CallbackFailure>{
        let child = self.shortcuts()?.acquire_on_owner()?;
        child.fields().child_at_cell(child.view(), x, y)
    }
    pub fn is_occupied(&self,x:i32,y:i32)->Result<bool,CallbackFailure>{
        let dims=self.dimensions.get();
        if x<dims.count_x&&y<dims.count_y{
            self.occupied.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.cell(x,y)
        }else{Err(native_throwable_sdk::runtime_exception_message(Some(
            &"Position exceeds the bound of this CellLayout".to_utf16_vec())))}
    }
    pub(crate) fn vacant_cell_at(&self, view: &View, point: [i32; 2])
        -> Result<Option<[i32; 2]>, CallbackFailure> {
        let dims = self.dimensions.get();
        let mut origin = [0; 2];
        view.location_on_screen(Some(&mut origin))?;
        let shortcuts = self.shortcuts()?.acquire(&view.owner())?;
        let invert = shortcuts.fields().invert_layout_horizontally(shortcuts.view())?;
        for x in 0..dims.count_x {
            for y in 0..dims.count_y {
                self.cell_to_point(view, [x, y])?;
                let [left, top, right, bottom] = self.temp_rect.get();
                if (left..right).contains(&(point[0] - origin[0]))
                    && (top..bottom).contains(&(point[1] - origin[1]))
                {
                    let cell_x = if invert { dims.count_x - x - 1 } else { x };
                    return Ok((!self.is_occupied(cell_x, y)?).then_some([cell_x, y]));
                }
            }
        }
        Ok(None)
    }
    pub fn measure(&self,view:&View,width_spec:i32,height_spec:i32)->Result<(),CallbackFailure>{
        let width=width_spec&0x3fff_ffff;let height=height_spec&0x3fff_ffff;
        let geometry=view.geometry()?;
        let child_width=width.wrapping_sub(geometry[2].wrapping_add(geometry[4]));
        let child_height=height.wrapping_sub(geometry[3].wrapping_add(geometry[5]));
        let dims=self.dimensions.get();
        if dims.fixed_cell_width<0||dims.fixed_cell_height<0{
            // Both local calculations precede either original dimension store.
            let cw=cell_dimension(child_width,dims.border[0],dims.count_x)?;
            let ch=cell_dimension(child_height,dims.border[1],dims.count_y)?;
            let mut dims=self.dimensions.get();
            if cw!=dims.cell_width||ch!=dims.cell_height{
                dims.cell_width=cw;dims.cell_height=ch;self.dimensions.set(dims);self.update_child_dimensions(view)?;
            }
        }
        let mut new_width=child_width;let mut new_height=child_height;
        if self.fixed_width.get()>0&&self.fixed_height.get()>0{
            new_width=self.fixed_width.get();new_height=self.fixed_height.get();
        }else if width_spec&0xc000_0000_u32 as i32==0||height_spec&0xc000_0000_u32 as i32==0{
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &"CellLayout cannot have UNSPECIFIED dimensions".to_utf16_vec())));
        }
        self.shortcuts_read(view).with_result_fields(|_,child|{
            child.view().measure(exact(new_width),exact(new_height))?;
            let measured=child.view().measured_size()?;
            if self.fixed_width.get()>0&&self.fixed_height.get()>0{view.set_measured_dimension(measured[0],measured[1])}
            else{view.set_measured_dimension(width,height)}
        })
    }
    pub fn unused_horizontal_space(&self,view:&View)->Result<i32,CallbackFailure>{
        let measured=view.measured_size()?[0];let geometry=view.geometry()?;let dims=self.dimensions.get();
        Ok(measured.wrapping_sub(geometry[2]).wrapping_sub(geometry[4])
            .wrapping_sub(dims.count_x.wrapping_mul(dims.cell_width))
            .wrapping_sub(dims.count_x.wrapping_sub(1).wrapping_mul(dims.border[0])))
    }
    pub unsafe fn layout(&self,view:&View,bounds:[i32;4])->Result<(),CallbackFailure>{
        let geometry=view.geometry()?;
        let left=geometry[2].wrapping_add(native_java_math_sdk::ceil((self.unused_horizontal_space(view)? as f32/2.0)as f64)as i32);
        let right=bounds[2].wrapping_sub(bounds[0]).wrapping_sub(geometry[4])
            .wrapping_sub(native_java_math_sdk::ceil((self.unused_horizontal_space(view)? as f32/2.0)as f64)as i32);
        let top=geometry[3];let bottom=bounds[3].wrapping_sub(bounds[1]).wrapping_sub(geometry[5]);
        let background=self.background.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut padding=self.temp_rect.get();let result=background.padding(&mut padding);
        self.temp_rect.set(padding);result?;
        let padding=self.temp_rect.get();
        background.set_bounds([left.wrapping_sub(padding[0]).wrapping_sub(geometry[2]),
            top.wrapping_sub(padding[1]).wrapping_sub(geometry[3]),
            right.wrapping_add(padding[2]).wrapping_add(geometry[4]),
            bottom.wrapping_add(padding[3]).wrapping_add(geometry[5])])?;
        self.shortcuts_read(view).with_result_fields(|_,child|child.view().layout([left,top,right,bottom]))
    }
    pub fn verify_drawable(&self,view:&View,who:&native_drawable_client::Drawable)->Result<bool,CallbackFailure>{
        if view.verify_drawable_super(who)?{return Ok(true);}
        let background=self.background.borrow().clone();
        match background{None=>Ok(false),Some(background)=>background.is_same_instance(who)}
    }
    pub(crate) unsafe fn draw(&self,view:&View,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>{
        let background=self.background.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if background.alpha()?>0{background.draw(canvas)?;}
        unsafe { self.draw_delegates(view,canvas,false) }?;
        // Folder-open/drag setup is deliberately not implemented as an empty draw.
        let folder_active={let folder=self.folder_leave_behind.borrow();let folder=folder.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            folder.delegate_cell_x.get()>=0&&folder.delegate_cell_y.get()>=0};
        if folder_active{return Err(crate::boundary("actual folder leave-behind setup/drawing is outside initial Home bind"));}
        if self.visualize_cells.get()||self.visualize_drop_location.get(){unsafe { self.visualize_grid(view,canvas) }?;}
        Ok(())
    }
    pub(crate) unsafe fn draw_delegates(&self,view:&View,canvas:&native_canvas_sdk::Canvas,over:bool)->Result<(),CallbackFailure>{
        let mut index=0;
        loop{
            let drawing=self.delegated_drawings.borrow().get(index).cloned();
            let Some(drawing)=drawing else{break;};
            let cell=drawing.delegate_cell();self.cell_to_point(view,cell)?;
            let point=self.temp_location.get();
            let _save=canvas.save()?;canvas.translate(point[0]as f32,point[1]as f32)?;
            if over{unsafe { drawing.draw_over_item(canvas) }?;}else{unsafe { drawing.draw_under_item(canvas) }?;}
            // The original restore is normal-only, not a Native finally guard.
            canvas.restore()?;index+=1;
        }
        Ok(())
    }
    fn cell_to_point(&self,view:&View,cell:[i32;2])->Result<(),CallbackFailure>{
        let dims=self.dimensions.get();let geometry=view.geometry()?;
        let left=geometry[2].wrapping_add(native_java_math_sdk::ceil((self.unused_horizontal_space(view)?as f32/2.)as f64)as i32)
            .wrapping_add(cell[0].wrapping_mul(dims.border[0])).wrapping_add(cell[0].wrapping_mul(dims.cell_width));
        let top=geometry[3].wrapping_add(cell[1].wrapping_mul(dims.cell_height.wrapping_add(dims.border[1])));
        self.temp_rect.set([left,top,left.wrapping_add(dims.cell_width),top.wrapping_add(dims.cell_height)]);
        self.temp_location.set([left,top]);Ok(())
    }
    unsafe fn visualize_grid(&self,view:&View,canvas:&native_canvas_sdk::Canvas)->Result<(),CallbackFailure>{
        let profile=self.activity()?.device_profile()?;let dims=self.dimensions.get();
        let (icon,padding_limit_x,padding_limit_y)={let profile=profile.layout();
            (profile.icon_size_px,profile.grid_visualization_padding_x,profile.grid_visualization_padding_y)};
        let padding_x=(dims.cell_width.wrapping_sub(icon)/2).min(padding_limit_x);
        let padding_y=(dims.cell_height.wrapping_sub(icon)/2).min(padding_limit_y);
        self.visualize_grid_rect.set([padding_x as f32,padding_y as f32,
            dims.cell_width.wrapping_sub(padding_x)as f32,dims.cell_height.wrapping_sub(padding_y)as f32]);
        let paint_alpha=(120.*self.grid_alpha.get())as i32;
        // Original AndroidX ColorUtils.setAlphaComponent checks the public
        // alpha before writing this same Paint; no clamping approximation.
        if !(0..=255).contains(&paint_alpha){return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"alpha must be between 0 and 255.".to_utf16_vec())));}
        {let mut paint=self.visualize_grid_paint.borrow_mut();let paint=paint.as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            paint.set_stroke_width(8.);paint.set_color((self.grid_color.get()as u32&0x00ff_ffff)|(paint_alpha as u32)<<24);}
        if self.visualize_cells.get(){
            for x in 0..dims.count_x{for y in 0..dims.count_y{
                let geometry=view.geometry()?;
                let left=x.wrapping_mul(dims.cell_width).wrapping_add(x.wrapping_mul(dims.border[0]))
                    .wrapping_add(geometry[2]).wrapping_add(padding_x);
                let top=y.wrapping_mul(dims.cell_height).wrapping_add(y.wrapping_mul(dims.border[1]))
                    .wrapping_add(geometry[3]).wrapping_add(padding_y);
                self.offset_visual_rect(left,top);
                let mut paint=self.visualize_grid_paint.borrow_mut();let paint=paint.as_mut()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                paint.set_fill_style();
                // These same-owner Canvas primitives synchronously call mature
                // HWUI, not an APP virtual callback under this Paint field loan.
                canvas.draw_round_rect(Some(self.visualize_grid_rect.get()),self.grid_rounding.get()as f32,
                    self.grid_rounding.get()as f32,Some(paint))?;
            }}
        }
        if self.visualize_drop_location.get(){
            for index in 0..4{
                let alpha=self.drag_outline_alphas.get()[index];if alpha<=0.{continue;}
                self.visualize_grid_paint.borrow_mut().as_mut()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_alpha(255)?;
                let params=self.drag_outlines.borrow()[index].clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let params=CellLayoutLayoutParams::with(&params,|params|Ok(params.fields()))?;
                self.visualize_grid_rect.set([padding_x as f32,padding_y as f32,
                    dims.cell_width.wrapping_mul(params.cell_h_span).wrapping_add(dims.border[0]
                        .wrapping_mul(params.cell_h_span.wrapping_sub(1))).wrapping_sub(padding_x)as f32,
                    dims.cell_height.wrapping_mul(params.cell_v_span).wrapping_add(dims.border[1]
                        .wrapping_mul(params.cell_v_span.wrapping_sub(1))).wrapping_sub(padding_y)as f32]);
                let geometry=view.geometry()?;
                let left=params.cell_x.wrapping_mul(dims.cell_width).wrapping_add(params.cell_x.wrapping_mul(dims.border[0]))
                    .wrapping_add(geometry[2]).wrapping_add(padding_x);
                let top=params.cell_y.wrapping_mul(dims.cell_height).wrapping_add(params.cell_y.wrapping_mul(dims.border[1]))
                    .wrapping_add(geometry[3]).wrapping_add(padding_y);
                self.offset_visual_rect(left,top);
                let mut paint=self.visualize_grid_paint.borrow_mut();let paint=paint.as_mut()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                paint.set_stroke_style();paint.set_color(((alpha as i32)as u32).wrapping_shl(24)|(self.grid_color.get()as u32&0x00ff_ffff));
                canvas.draw_round_rect(Some(self.visualize_grid_rect.get()),self.grid_rounding.get()as f32,
                    self.grid_rounding.get()as f32,Some(paint))?;
            }
        }
        Ok(())
    }
    fn offset_visual_rect(&self,left:i32,top:i32){
        let rect=self.visualize_grid_rect.get();let left=left as f32;let top=top as f32;
        // Original RectF.offsetTo adds the delta to right/bottom BEFORE setting
        // left/top, retaining its float rounding rather than recomputing width.
        self.visualize_grid_rect.set([left,top,rect[2]+(left-rect[0]),rect[3]+(top-rect[1])]);
    }
    /// The actual CellLayout/Hotseat receiver supports its direct child-field
    /// read. Only the already accepted child argument enters the new hierarchy;
    /// no borrowed receiver/source escapes this synchronous operation.
    pub fn add_view_to_cell_layout(&self,view:&View,child:&ViewResult,index:i32,child_id:i32,
        params:&LayoutParams,mark_cells:bool)->Result<bool,CallbackFailure>{
        if crate::bubble_text_view::BubbleTextView::is_instance(child) {
            crate::bubble_text_view::BubbleTextView::with_base(child, |base, view|
                base.set_text_visibility(view, self.container_type.get() != HOTSEAT))?;
        }
        child.view().set_scale_x(1.0)?;child.view().set_scale_y(1.0)?;
        let lp=CellLayoutLayoutParams::with(params,|params|Ok(params.fields()))?;
        let dims=self.dimensions.get();
        if lp.cell_x>=0&&lp.cell_x<=dims.count_x.wrapping_sub(1)&&lp.cell_y>=0&&lp.cell_y<=dims.count_y.wrapping_sub(1){
            CellLayoutLayoutParams::with(params,|params|{
                params.set_span(if lp.cell_h_span<0{dims.count_x}else{lp.cell_h_span},
                    if lp.cell_v_span<0{dims.count_y}else{lp.cell_v_span});Ok(())})?;
            child.view().set_id(child_id)?;
            self.shortcuts_read(view).with_result_fields(|_,shortcuts|
                shortcuts.view().add_view(Some(child.view()),index,params))?;
            if mark_cells{self.mark_cells_as_occupied_for_view(child)?;}
            return Ok(true);
        }
        Ok(false)
    }
    fn mark_cells_as_occupied_for_view(&self,child:&ViewResult)->Result<(),CallbackFailure>{
        if is_navigable_widget(child)?{
            return Err(crate::boundary("selected widget occupancy mapping requires actual HostView/ItemInfo class"));
        }
        let shortcuts=self.shortcuts()?;let parent=child.view().parent()?;
        let binding=shortcuts.weak_binding()?.into_erased();
        if !parent.as_ref().map_or(false,|parent|parent.is_same_view(&binding)){return Ok(());}
        let params=child.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let lp=CellLayoutLayoutParams::with(&params,|params|Ok(params.fields()))?;
        self.occupied.borrow_mut().as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .mark_cells(lp.cell_x,lp.cell_y,lp.cell_h_span,lp.cell_v_span,true);Ok(())
    }
}
fn exact(size:i32)->i32{(size&0x3fff_ffff)|0x4000_0000}
fn cell_dimension(size:i32,border:i32,count:i32)->Result<i32,CallbackFailure>{
    if count==0{return Err(native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec())));}
    Ok(size.wrapping_sub(count.wrapping_sub(1).wrapping_mul(border)).wrapping_div(count))
}
struct OutlineUpdate{cell:ViewWeak,index:usize}
impl native_value_animator_client::ValueUpdateAction for OutlineUpdate {
    fn update(&self, animator: &native_value_animator_client::ValueAnimator) -> Result<(), CallbackFailure> {
        let cell = self.cell.rooted()?;
        let declared = CLASS.borrow(&cell)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let value = animator.animated_value()?;
        let fields = declared.fields();
        let mut alphas = fields.drag_outline_alphas.get();
        alphas[self.index] = value;
        fields.drag_outline_alphas.set(alphas);
        declared.view().invalidate()
    }
}
impl AsRef<CellLayout> for CellLayout {
    fn as_ref(&self) -> &CellLayout { self }
}

impl ViewOverrides<CellLayout> for CellLayout {
    const CALLBACKS: ViewCallbacks<Self> = ViewCallbacks {
        on_measure: Some(|entry, width, height| entry.fields().measure(entry.view(), width, height)),
        on_layout: Some(|entry, _, l, t, r, b| unsafe { entry.fields().layout(entry.view(), [l,t,r,b]) }),
        intercept_touch_event: Some(|entry, _| entry.fields().intercept_touch(entry.view())),
        ..cell_callbacks()
    };
}

pub(crate) const fn cell_callbacks<T: AsRef<CellLayout>>() -> ViewCallbacks<T> {
    ViewCallbacks {
        on_draw: Some(|entry, canvas| unsafe { entry.fields().as_ref().draw(entry.view(), canvas) }),
        dispatch_draw: Some(dispatch_draw::<T>),
        verify_drawable: Some(|entry, drawable| {
            let drawable = native_drawable_client::Drawable::from_callback(drawable);
            entry.fields().as_ref().verify_drawable(entry.view(), &drawable)
        }),
        generate_layout_params: Some(generate_layout_params::<T>),
        check_layout_params: Some(|_, params| CellLayoutLayoutParams::is_declared(params)),
        copy_layout_params: Some(|_, params| CellLayoutLayoutParams::copied(params, false)),
        cancel_long_press: Some(|entry| entry.fields().as_ref().cancel_long_press(entry.view())),
        ..ViewCallbacks::INHERITED
    }
}

fn dispatch_draw<T: AsRef<CellLayout>>(entry: ViewCallback<'_, T>, canvas: &native_canvas_sdk::Canvas)
    -> Result<(), CallbackFailure> {
    let view = entry.view();
    view.super_dispatch_draw(canvas)?;
    unsafe { entry.fields().as_ref().draw_delegates(view, canvas, true) }
}

fn generate_layout_params<T>(_: ViewCallback<'_, T>, context: Option<&ConstructorContext>,
    attrs: Option<&native_system_resources_client::XmlParserSdkView>) -> Result<LayoutParams, CallbackFailure> {
    let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let attrs = attrs.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    CellLayoutLayoutParams::from_xml(context, attrs)
}

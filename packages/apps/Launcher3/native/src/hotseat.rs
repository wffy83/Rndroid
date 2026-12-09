// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Hotseat, embedding ONE CellLayout superclass on the same declared
//! ViewGroup. Its QSB is the actual resource inflation, not a replacement view.
use crate::{cell_layout::CellLayout,launcher::Launcher,workspace::Workspace,
    views::declared_view::DeclaredClass};
use native_handler_runtime::CallbackFailure;
use native_view_client::{View,ViewResult,ViewMember,
    ConstructorContext,ViewCallbacks,ViewClass,ViewOverrides};
use std::{cell::{Cell,RefCell},rc::Weak};

pub struct Hotseat{
    pub(crate) cell:CellLayout,
    has_vertical_hotseat:Cell<bool>,
    // Sibling Workspace; Workspace keeps no Hotseat field, so no cycle forms.
    workspace:RefCell<Option<ViewMember<Workspace>>>,
    #[allow(dead_code)] send_touch_to_workspace:Cell<bool>,
    qsb:RefCell<Option<ViewMember>>,
}
pub(crate) static CLASS: ViewClass<Hotseat> = ViewClass::new();

impl DeclaredClass for Hotseat {
    const NAME: &'static str = "com.android.launcher3.Hotseat";
    const VIEW_CLASS: &'static ViewClass<Self> = &CLASS;
}

impl Hotseat{
    const NAME_UTF16: [u16; Self::NAME.len()] =
        native_activity_client::image::ascii_class(Self::NAME);

    /// Original Hotseat(Context,attrs,style) calls the same CellLayout superclass.
    /// # Safety
    /// Actual MAIN Context/Activity/parser/image and same constructing root.
    pub unsafe fn construct(context:&ConstructorContext,
        attrs:Option<&native_system_resources_client::XmlParserSdkView>,style:i32,
        activity:Weak<Launcher>)->Result<ViewResult,CallbackFailure>{
        crate::image::class_fields()?.cell_layout_fields.paint()?;
        let fields=Self{cell:CellLayout::zeroed(),
            has_vertical_hotseat:Cell::new(false),workspace:RefCell::new(None),
            send_touch_to_workspace:Cell::new(false),qsb:RefCell::new(None)};
        let declaration = CLASS.declare::<Self>(fields, Self::NAME)
            .with_interfaces(&crate::views::declared_view::VIEW_INTERFACES, &INTERFACES);
        let view = View::new_group_subclass(context, attrs, style as u32, &Self::NAME_UTF16, declaration)?;
        let declared = CLASS.borrow(&view)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let this = declared.fields();
        unsafe { this.cell.initialize_after_group(&view,context,crate::cell_layout::StyleInputs{attributes:attrs,default_style:style},activity) }?;
        // The original constructor passes its incoming Context, not getContext
        // or Application, and attaches only in the subsequent addView call.
        let qsb=native_layout_inflater_client::LayoutInflater::from_context(context)?
            .inflate_with_attach(crate::r::LAYOUT_SEARCH_CONTAINER_HOTSEAT,Some(view.view()),false)?;
        this.assign_qsb(qsb)?;
        let qsb=this.qsb()?;view.view().add_view_default(Some(qsb.view()))?;
        Ok(view)
    }
    fn qsb(&self) -> Result<ViewResult, CallbackFailure> {
        let value = self.qsb.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        value.rooted()
    }
    // Same final QSB member, captured at the original field read. End the
    // borrow before projection or callbacks.
    // The incoming View is this callback's already complete Hotseat receiver.
    fn qsb_read<'source>(&self,view:&'source View)
        ->native_view_client::ViewFieldRead<'source>{
        let member=self.qsb.borrow();
        native_view_client::ViewFieldRead::capture(view,member.as_ref())
    }
    fn assign_qsb(&self,value:ViewResult)->Result<(),CallbackFailure>{
        let value=value.into_member();
        let old=self.qsb.replace(Some(value));drop(old);Ok(())
    }
    pub fn set_workspace(&self,value:&ViewMember<Workspace>)->Result<(),CallbackFailure>{
        let old=self.workspace.replace(Some(value.clone()));drop(old);Ok(())
    }
    pub fn cell_x_from_order(&self,rank:i32)->i32{if self.has_vertical_hotseat.get(){0}else{rank}}
    pub fn cell_y_from_order(&self,rank:i32)->i32{
        if self.has_vertical_hotseat.get(){self.cell.count_y().wrapping_sub(rank.wrapping_add(1))}else{0}
    }
    pub fn reset_layout(&self,view:&View,vertical:bool)->Result<(),CallbackFailure>{
        self.cell.remove_all_views_in_layout(view)?;
        self.has_vertical_hotseat.set(vertical);
        let profile=self.activity()?.device_profile()?;
        self.cell.reset_cell_size(view,&profile)?;
        let count=profile.num_shown_hotseat_icons();
        if vertical{self.cell.set_grid_size(view,1,count)}else{self.cell.set_grid_size(view,count,1)}
    }
    fn apply_insets(&self,view:&View,insets:[i32;4])->Result<(),CallbackFailure>{
        let params=view.layout_params()?;
        // Original cast precedes the profile and visibility calls. This is the
        // same object's public-field projection, not parameter reconstruction.
        if let Some(params)=params.as_ref(){native_frame_layout_client::FrameLayout::layout_params_gravity(params)?;}
        let profile=self.activity()?.device_profile()?;
        if profile.is_vertical_bar_layout(){
            self.qsb_read(view).with_non_null_result(|qsb|qsb.view().set_visibility(8))?;
            let params=params.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            params.set_size_fields(params.size()?[0],-1)?;
            if profile.is_seascape(){
                native_frame_layout_client::FrameLayout::set_layout_params_gravity(params,3)?;
                let width=profile.layout().hotseat_bar_size_px.wrapping_add(insets[0]);
                params.set_size_fields(width,-1)?;
            }else{
                native_frame_layout_client::FrameLayout::set_layout_params_gravity(params,5)?;
                let width=profile.layout().hotseat_bar_size_px.wrapping_add(insets[2]);
                params.set_size_fields(width,-1)?;
            }
        }else{
            self.qsb_read(view).with_non_null_result(|qsb|qsb.view().set_visibility(0))?;
            let params=params.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            native_frame_layout_client::FrameLayout::set_layout_params_gravity(params,80)?;
            let height=profile.layout().hotseat_bar_size_px;
            params.set_size_fields(-1,height)?;
        }
        let context=view.context()?;
        let padding=profile.hotseat_layout_padding_from_resources(&||context.resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure))?;
        view.set_padding(padding)?;view.set_layout_params(params.as_ref())?;
        crate::insettable_frame_layout::InsettableFrameLayout::dispatch_insets(view,insets)
    }
    fn measure(&self,view:&View,width:i32,height:i32)->Result<(),CallbackFailure>{
        self.cell.measure(view,width,height)?;
        let profile=self.activity()?.device_profile()?;
        let width=profile.layout().hotseat_qsb_width;let height=profile.hotseat_qsb_height;
        self.qsb_read(view).with_non_null_result(|qsb|qsb.view().measure(exact(width),exact(height)))
    }
    unsafe fn layout(&self,view:&View,bounds:[i32;4])->Result<(),CallbackFailure>{
        unsafe { self.cell.layout(view,bounds) }?;
        self.qsb_read(view).with_non_null_result(|qsb|{
        let width=qsb.view().measured_size()?[0];
        let profile=self.activity()?.device_profile()?;
        let left=if profile.is_qsb_inline{
            let space=profile.layout().hotseat_border_space;
            let resources=view.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if crate::utilities::Utilities::is_rtl(&resources)?{
                bounds[2].wrapping_sub(view.geometry()?[4]).wrapping_add(space)
            }else{bounds[0].wrapping_add(view.geometry()?[2]).wrapping_sub(width).wrapping_sub(space)}
        }else{bounds[2].wrapping_sub(bounds[0]).wrapping_sub(width)/2};
        let right=left.wrapping_add(width);
        let bottom=bounds[3].wrapping_sub(bounds[1]).wrapping_sub(profile.qsb_offset_y());
        qsb.view().layout([left,bottom.wrapping_sub(profile.hotseat_qsb_height),right,bottom])
        })
    }
    pub fn set_icons_alpha(&self,alpha:f32)->Result<(),CallbackFailure>{
        self.cell.shortcuts()?.rooted()?.view().set_alpha(alpha)
    }
    pub fn set_qsb_alpha(&self,view:&View,alpha:f32)->Result<(),CallbackFailure>{
        self.qsb_read(view).with_non_null_result(|qsb|qsb.view().set_alpha(alpha))
    }
    pub fn qsb_view(&self) -> Result<ViewResult, CallbackFailure> { self.qsb() }
}
impl std::ops::Deref for Hotseat{
    type Target=CellLayout;
    fn deref(&self)->&Self::Target{&self.cell}
}
fn exact(value:i32)->i32{value&0x3fff_ffff|0x4000_0000}
static INTERFACES: crate::views::declared_view::LauncherViewInterfaces =
    crate::views::declared_view::LauncherViewInterfaces {
        set_insets: Some(|result, insets| {
            let hotseat = CLASS.borrow(result)?.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            hotseat.fields().apply_insets(hotseat.view(), insets)
        }),
        ..crate::views::declared_view::LauncherViewInterfaces::INHERITED
    };

impl AsRef<CellLayout> for Hotseat {
    fn as_ref(&self) -> &CellLayout { &self.cell }
}

impl ViewOverrides<Hotseat> for Hotseat {
    const CALLBACKS: ViewCallbacks<Self> = ViewCallbacks {
        on_measure: Some(|entry, width, height| entry.fields().measure(entry.view(), width, height)),
        on_layout: Some(|entry, _, l, t, r, b| unsafe { entry.fields().layout(entry.view(), [l,t,r,b]) }),
        ..crate::cell_layout::cell_callbacks()
    };
}

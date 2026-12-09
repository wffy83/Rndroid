// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Launcher3 DeviceProfile. Display/Resources are original SDK objects; the
//! mutable layout fields belong to this same APP object, not a second grid cache.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::invariant_device_profile::{GridFields,InvariantDeviceProfile};
use crate::notification_dot::dot_renderer::DotRenderer;
use crate::util::{display_controller::Info,window_bounds::WindowBounds};
use native_context_sdk::Context;
use native_display_metrics_object_client::DisplayMetrics;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
use std::sync::{Arc,Mutex,MutexGuard,Weak};

mod dot_renderer_cache;
pub use dot_renderer_cache::DotRendererCache;
const ICON_OVERLAP_FACTOR:f32=1.0+0.25/2.0;
const MIN_FOLDER_TEXT_SIZE_SP:f32=16.0;
const MIN_WIDGET_PADDING_DP:f32=6.0;

/// Original fields which can change after construction. Constructor work uses
/// an exclusive local value; published DP operations borrow these same fields.
#[derive(Default)]
pub struct LayoutFields{
    pub desired_workspace_horizontal_margin_original_px:i32,
    pub desired_workspace_horizontal_margin_px:i32,
    pub grid_visualization_padding_x:i32,
    pub grid_visualization_padding_y:i32,
    pub cell_layout_border_space_original_px:[i32;2],
    pub cell_layout_border_space_px:[i32;2],
    pub cell_layout_padding_px:[i32;4],
    pub workspace_top_padding:i32,
    pub workspace_bottom_padding:i32,
    pub workspace_padding:[i32;4],
    pub widget_padding:[i32;4],
    pub extra_space:i32,
    pub max_empty_space:i32,
    pub icon_scale:f32,
    pub icon_size_px:i32,
    pub icon_text_size_px:i32,
    pub icon_drawable_padding_px:i32,
    pub icon_drawable_padding_original_px:i32,
    pub cell_scale_to_fit:f32,
    pub cell_width_px:i32,
    pub cell_height_px:i32,
    pub cell_y_padding_px:i32,
    pub workspace_cell_padding_x_px:i32,
    pub folder_label_text_scale:f32,
    pub folder_label_text_size_px:i32,
    pub folder_footer_height_px:i32,
    pub folder_icon_size_px:i32,
    pub folder_icon_offset_y_px:i32,
    pub folder_cell_layout_border_space_px:i32,
    pub folder_content_padding_left_right:i32,
    pub folder_content_padding_top:i32,
    pub folder_cell_width_px:i32,
    pub folder_cell_height_px:i32,
    pub folder_child_icon_size_px:i32,
    pub folder_child_text_size_px:i32,
    pub folder_child_drawable_padding_px:i32,
    pub num_shown_hotseat_icons:i32,
    pub hotseat_cell_height_px:i32,
    pub hotseat_bar_size_px:i32,
    pub hotseat_bar_bottom_space_px:i32,
    pub hotseat_bar_end_offset:i32,
    pub hotseat_qsb_space:i32,
    pub spring_loaded_hotseat_bar_top_margin_px:i32,
    pub hotseat_qsb_width:i32,
    pub hotseat_border_space:i32,
    pub all_apps_border_space_px:[i32;2],
    pub all_apps_shift_range:i32,
    pub all_apps_top_padding:i32,
    pub all_apps_open_duration:i32,
    pub all_apps_close_duration:i32,
    pub all_apps_cell_height_px:i32,
    pub all_apps_cell_width_px:i32,
    pub all_apps_icon_size_px:i32,
    pub all_apps_icon_drawable_padding_px:i32,
    pub all_apps_left_right_padding:i32,
    pub all_apps_left_right_margin:i32,
    pub all_apps_icon_text_size_px:f32,
    pub bottom_sheet_top_padding:i32,
    pub bottom_sheet_open_duration:i32,
    pub bottom_sheet_close_duration:i32,
    pub bottom_sheet_workspace_scale:f32,
    pub bottom_sheet_depth:f32,
    pub overview_task_margin_px:i32,
    pub overview_task_icon_size_px:i32,
    pub overview_task_icon_drawable_size_px:i32,
    pub overview_task_icon_drawable_size_grid_px:i32,
    pub overview_task_thumbnail_top_margin_px:i32,
    pub overview_page_spacing:i32,
    pub overview_row_spacing:i32,
    pub overview_grid_side_margin:i32,
    pub split_placeholder_inset:i32,
    pub drop_target_bar_size_px:i32,
    pub drop_target_bar_top_margin_px:i32,
    pub drop_target_bar_bottom_margin_px:i32,
    pub drop_target_drag_padding_px:i32,
    pub drop_target_text_size_px:i32,
    pub drop_target_horizontal_padding_px:i32,
    pub drop_target_vertical_padding_px:i32,
    pub drop_target_gap_px:i32,
    pub drop_target_button_workspace_edge_gap_px:i32,
    pub fling_to_delete_threshold_velocity:i32,
    pub is_seascape:bool,
}

pub struct DeviceProfile{
    inv:Weak<InvariantDeviceProfile>,
    info:Arc<Info>,
    metrics:DisplayMetrics,
    pub is_tablet:bool,
    pub is_phone:bool,
    pub transpose_layout_with_orientation:bool,
    pub is_multi_display:bool,
    pub is_two_panels:bool,
    pub is_qsb_inline:bool,
    pub is_landscape:bool,
    pub is_multi_window_mode:bool,
    pub is_gesture_mode:bool,
    pub window_x:i32,
    pub window_y:i32,
    pub width_px:i32,
    pub height_px:i32,
    pub available_width_px:i32,
    pub available_height_px:i32,
    pub rotation_hint:i32,
    pub aspect_ratio:f32,
    pub is_scalable_grid:bool,
    type_index:usize,
    insets:Mutex<[i32;4]>,
    layout:Mutex<LayoutFields>,
    pub edge_margin_px:i32,
    pub workspace_content_scale:f32,
    pub workspace_spring_loaded_min_next_page_visible_px:i32,
    pub workspace_page_indicator_height:i32,
    workspace_page_indicator_overlap_workspace:i32,
    pub are_nav_buttons_inline:bool,
    pub hotseat_bar_side_padding_start_px:i32,
    pub hotseat_bar_side_padding_end_px:i32,
    pub hotseat_qsb_height:i32,
    pub hotseat_qsb_visual_height:i32,
    hotseat_qsb_shadow_height:i32,
    min_hotseat_icon_space_px:i32,
    min_hotseat_qsb_width_px:i32,
    max_hotseat_icon_space_px:i32,
    pub inline_nav_buttons_end_spacing_px:i32,
    pub num_shown_all_apps_columns:i32,
    pub overview_actions_height:i32,
    pub overview_actions_top_margin_px:i32,
    pub overview_actions_button_spacing:i32,
    pub is_taskbar_present:bool,
    pub taskbar_height:i32,
    pub stashed_taskbar_height:i32,
    pub taskbar_bottom_margin:i32,
    pub taskbar_icon_size:i32,
    pub start_align_taskbar:bool,
    // Java fields start null and are assigned last, after the dimensions
    // override. No constructor caller sees this object before returning.
    dot_renderers:Mutex<Option<[Arc<DotRenderer>;2]>>,
}

pub struct Builder{
    context:Context,
    inv:Weak<InvariantDeviceProfile>,
    info:Arc<Info>,
    window_bounds:Option<WindowBounds>,
    is_multi_display:bool,
    is_multi_window_mode:bool,
    transpose_layout_with_orientation:Option<bool>,
    is_gesture_mode:Option<bool>,
    dot_renderer_cache:Option<DotRendererCache>,
}
impl Builder{
    pub fn new(context:Context,inv:Weak<InvariantDeviceProfile>,info:Arc<Info>)->Self{
        Self{context,inv,info,window_bounds:None,is_multi_display:false,is_multi_window_mode:false,
            transpose_layout_with_orientation:None,is_gesture_mode:None,dot_renderer_cache:None}
    }
    pub fn set_is_multi_display(&mut self,value:bool)->&mut Self{self.is_multi_display=value;self}
    pub fn set_multi_window_mode(&mut self,value:bool)->&mut Self{self.is_multi_window_mode=value;self}
    pub fn set_window_bounds(&mut self,value:WindowBounds)->&mut Self{self.window_bounds=Some(value);self}
    pub fn set_dot_renderer_cache(&mut self,value:DotRendererCache)->&mut Self{self.dot_renderer_cache=Some(value);self}
    pub fn set_transpose_layout_with_orientation(&mut self,value:bool)->&mut Self{
        self.transpose_layout_with_orientation=Some(value);self
    }
    pub fn set_gesture_mode(&mut self,value:bool)->&mut Self{self.is_gesture_mode=Some(value);self}
    pub fn build(&mut self)->Result<Arc<DeviceProfile>,CallbackFailure>{
        let bounds=self.window_bounds.as_ref().ok_or_else(||native_throwable_sdk::illegal_argument_message(
            Some(&"Window bounds not set".to_utf16_vec())))?;
        if self.transpose_layout_with_orientation.is_none(){
            self.transpose_layout_with_orientation=Some(!self.info.is_tablet(bounds));
        }
        if self.is_gesture_mode.is_none(){self.is_gesture_mode=Some(self.info.navigation_mode.has_gestures());}
        if self.dot_renderer_cache.is_none(){self.dot_renderer_cache=Some(DotRendererCache::new());}
        DeviceProfile::new(&self.context,self.inv.clone(),self.info.clone(),bounds,
            self.dot_renderer_cache.as_ref().expect("original Builder initialization"),
            ProfileOptions{is_multi_window_mode:self.is_multi_window_mode,
                transpose_layout_with_orientation:self.transpose_layout_with_orientation.expect("original nonnull Boolean"),
                is_multi_display:self.is_multi_display,is_gesture_mode:self.is_gesture_mode.expect("original nonnull Boolean")}).map(Arc::new)
    }
}
#[derive(Clone,Copy)]
struct ProfileOptions{
    is_multi_window_mode:bool,transpose_layout_with_orientation:bool,
    is_multi_display:bool,is_gesture_mode:bool,
}
impl DeviceProfile{
    fn new(original_context:&Context,inv:Weak<InvariantDeviceProfile>,info:Arc<Info>,bounds:&WindowBounds,
        dot_renderer_cache:&DotRendererCache,options:ProfileOptions)->Result<Self,CallbackFailure>{
        let ProfileOptions{is_multi_window_mode,transpose_layout_with_orientation,
            is_multi_display,is_gesture_mode}=options;
        let same_inv=inv.upgrade().ok_or_else(||CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,"Native DeviceProfile Builder lost its original Application root")))?;
        let grid=same_inv.fields();
        let is_landscape=bounds.is_landscape();
        let vertical=is_landscape&&transpose_layout_with_orientation;
        let is_scalable_grid=grid.is_scalable&&!vertical&&!is_multi_window_mode;
        let is_tablet=info.is_tablet(bounds);
        let is_two_panels=is_tablet&&is_multi_display;
        // Quickstep's original ApiWrapper.TASKBAR_DRAWN_IN_PROCESS is true.
        let is_taskbar_present=is_tablet;
        let context=configuration_context(original_context,&info,
            if vertical||is_tablet&&is_landscape{2}else{1},bounds)?;
        let res=context.context_resources().map_err(|error|error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let metrics=res.display_metrics()?;
        let width_px=bounds.width();let height_px=bounds.height();
        let aspect_ratio=width_px.max(height_px) as f32/width_px.min(height_px) as f32;
        let type_index=match(is_two_panels,is_landscape){(true,true)=>3,(true,false)=>2,(false,true)=>1,(false,false)=>0};
        // The actual source FeatureFlags prevents constructing WorkspaceSpecs
        // when disabled: IDP preserves INVALID_RESOURCE_HANDLE in this field.
        // Its non-default selected consumer is implemented in the same owner,
        // not replaced by fixed responsive dimensions.
        if grid.workspace_specs_id!=-1{
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Responsive WorkspaceSpecs is outside this original release-debug-flag selection")));
        }
        let (taskbar_icon_size,taskbar_height,stashed_taskbar_height,taskbar_bottom_margin,start_align_taskbar)=
            if crate::util::display_controller::DisplayController::is_transient_taskbar(same_inv.application_context())?{
                let icon=px_from_dp_metrics(grid.transient_taskbar_icon_size[type_index],&metrics,1.0);
                let height=native_java_math_sdk::round_float(icon as f32*0.92
                    +(2*dim(&res,crate::r::TRANSIENT_TASKBAR_PADDING)?) as f32);
                (icon,height,dim(&res,crate::r::TRANSIENT_TASKBAR_STASHED_HEIGHT)?,
                    dim(&res,crate::r::TRANSIENT_TASKBAR_BOTTOM_MARGIN)?,false)
            }else{
                let icon_dp=res.float(crate::r::TASKBAR_ICON_SIZE).map_err(|error|error.into_callback_failure())?;
                (px_from_dp_metrics(icon_dp,&metrics,1.0),dim(&res,crate::r::TASKBAR_SIZE)?,
                    dim(&res,crate::r::TASKBAR_STASHED_SIZE)?,0,grid.start_align_taskbar[type_index])
            };
        let edge_margin_px=dim(&res,crate::r::DYNAMIC_GRID_EDGE_MARGIN)?;
        let workspace_content_scale=res.float(crate::r::WORKSPACE_CONTENT_SCALE).map_err(|error|error.into_callback_failure())?;
        let mut fields=LayoutFields::default();
        fields.desired_workspace_horizontal_margin_px=if vertical{0}else if is_scalable_grid{
            px_from_dp_metrics(grid.horizontal_margin[type_index],&metrics,1.0)
        }else{dim(&res,crate::r::DYNAMIC_GRID_LEFT_RIGHT_MARGIN)?};
        fields.desired_workspace_horizontal_margin_original_px=fields.desired_workspace_horizontal_margin_px;
        fields.grid_visualization_padding_x=dim(&res,crate::r::GRID_VISUALIZATION_HORIZONTAL_CELL_SPACING)?;
        fields.grid_visualization_padding_y=dim(&res,crate::r::GRID_VISUALIZATION_VERTICAL_CELL_SPACING)?;
        fields.bottom_sheet_top_padding=bounds.insets[1]+dim(&res,crate::r::BOTTOM_SHEET_EXTRA_TOP_PADDING)?
            +if is_tablet{0}else{edge_margin_px};
        fields.bottom_sheet_open_duration=integer(&res,crate::r::CONFIG_BOTTOMSHEETOPENDURATION)?;
        fields.bottom_sheet_close_duration=integer(&res,crate::r::CONFIG_BOTTOMSHEETCLOSEDURATION)?;
        if is_tablet{
            fields.bottom_sheet_workspace_scale=workspace_content_scale;
            fields.bottom_sheet_depth=if is_multi_display
                &&!crate::config::feature_flags::FeatureFlags::enable_multi_display_partial_depth(
                    same_inv.application_context())?{1.0}
            else{
                let max=res.float(crate::r::CONFIG_WALLPAPERMAXSCALE).map_err(|error|error.into_callback_failure())?;
                map_to_range(max*workspace_content_scale,max,1.0,0.0,1.0)
            };
        }else{fields.bottom_sheet_workspace_scale=1.0;fields.bottom_sheet_depth=0.0;}
        fields.folder_label_text_scale=res.float(crate::r::FOLDER_LABEL_TEXT_SCALE).map_err(|error|error.into_callback_failure())?;
        if is_scalable_grid&&grid.folder_style!=-1{
            let mut style=context.theme()?.obtain_styled_attributes_null_classified(
                &crate::r::FOLDERSTYLE,0,grid.folder_style as u32)?;
            fields.folder_cell_height_px=style.get_dimension_pixel_size(crate::r::FOLDERSTYLE_FOLDERCELLHEIGHT,0)?;
            fields.folder_cell_width_px=style.get_dimension_pixel_size(crate::r::FOLDERSTYLE_FOLDERCELLWIDTH,0)?;
            fields.folder_content_padding_top=style.get_dimension_pixel_size(crate::r::FOLDERSTYLE_FOLDERTOPPADDING,0)?;
            fields.folder_cell_layout_border_space_px=style.get_dimension_pixel_size(crate::r::FOLDERSTYLE_FOLDERBORDERSPACE,0)?;
            fields.folder_footer_height_px=style.get_dimension_pixel_size(crate::r::FOLDERSTYLE_FOLDERFOOTERHEIGHT,0)?;
            style.recycle_classified()?;
        }else{
            fields.folder_cell_layout_border_space_px=0;
            fields.folder_footer_height_px=dim(&res,crate::r::FOLDER_FOOTER_HEIGHT_DEFAULT)?;
            fields.folder_content_padding_top=dim(&res,crate::r::FOLDER_TOP_PADDING_DEFAULT)?;
        }
        fields.cell_layout_border_space_px=if is_scalable_grid{
            [px_from_dp_metrics(grid.border_spaces[type_index][0],&metrics,1.0),
                px_from_dp_metrics(grid.border_spaces[type_index][1],&metrics,1.0)]
        }else{[0;2]};
        fields.cell_layout_border_space_original_px=fields.cell_layout_border_space_px;
        fields.all_apps_border_space_px=[px_from_dp_metrics(grid.all_apps_border_spaces[type_index][0],&metrics,1.0),
            px_from_dp_metrics(grid.all_apps_border_spaces[type_index][1],&metrics,1.0)];
        let style=if grid.all_apps_style!=-1{grid.all_apps_style as u32}else{crate::r::STYLE_ALLAPPSSTYLEDEFAULT};
        let mut style=context.theme()?.obtain_styled_attributes_null_classified(&crate::r::ALLAPPSSTYLE,0,style)?;
        fields.all_apps_left_right_padding=style.get_dimension_pixel_size(crate::r::ALLAPPSSTYLE_HORIZONTALPADDING,0)?;
        style.recycle_classified()?;
        let workspace_page_indicator_height=dim(&res,crate::r::WORKSPACE_PAGE_INDICATOR_HEIGHT)?;
        let workspace_page_indicator_overlap_workspace=dim(&res,crate::r::WORKSPACE_PAGE_INDICATOR_OVERLAP_WORKSPACE)?;
        let style=if grid.cell_style!=-1{grid.cell_style as u32}else{crate::r::STYLE_CELLSTYLEDEFAULT};
        let mut style=context.theme()?.obtain_styled_attributes_null_classified(&crate::r::CELLSTYLE,0,style)?;
        fields.icon_drawable_padding_original_px=style.get_dimension_pixel_size(crate::r::CELLSTYLE_ICONDRAWABLEPADDING,0)?;
        style.recycle_classified()?;
        fields.drop_target_bar_size_px=dim(&res,crate::r::DYNAMIC_GRID_DROP_TARGET_SIZE)?;
        fields.drop_target_bar_top_margin_px=dim(&res,crate::r::DROP_TARGET_TOP_MARGIN)?;
        fields.drop_target_bar_bottom_margin_px=dim(&res,crate::r::DROP_TARGET_BOTTOM_MARGIN)?;
        fields.drop_target_drag_padding_px=dim(&res,crate::r::DROP_TARGET_DRAG_PADDING)?;
        fields.drop_target_text_size_px=dim(&res,crate::r::DROP_TARGET_TEXT_SIZE)?;
        fields.drop_target_horizontal_padding_px=dim(&res,crate::r::DROP_TARGET_BUTTON_DRAWABLE_HORIZONTAL_PADDING)?;
        fields.drop_target_vertical_padding_px=dim(&res,crate::r::DROP_TARGET_BUTTON_DRAWABLE_VERTICAL_PADDING)?;
        fields.drop_target_gap_px=dim(&res,crate::r::DROP_TARGET_BUTTON_GAP)?;
        fields.drop_target_button_workspace_edge_gap_px=dim(&res,crate::r::DROP_TARGET_BUTTON_WORKSPACE_EDGE_GAP)?;
        let workspace_spring_loaded_min_next_page_visible_px=dim(&res,crate::r::DYNAMIC_GRID_SPRING_LOADED_MIN_NEXT_SPACE_VISIBLE)?;
        fields.workspace_cell_padding_x_px=dim(&res,crate::r::DYNAMIC_GRID_CELL_PADDING_X)?;
        let hotseat_qsb_height=dim(&res,crate::r::QSB_WIDGET_HEIGHT)?;
        let hotseat_qsb_shadow_height=dim(&res,crate::r::QSB_SHADOW_HEIGHT)?;
        let hotseat_qsb_visual_height=hotseat_qsb_height-2*hotseat_qsb_shadow_height;
        let can_qsb_inline=(if is_two_panels{grid.inline_qsb[2]||grid.inline_qsb[3]}
            else{grid.inline_qsb[0]||grid.inline_qsb[1]})&&hotseat_qsb_height>0;
        let is_qsb_inline=is_scalable_grid&&grid.inline_qsb[type_index]&&can_qsb_inline;
        let are_nav_buttons_inline=is_taskbar_present&&!is_gesture_mode;
        fields.num_shown_hotseat_icons=if is_two_panels{grid.num_database_hotseat_icons}else{grid.num_shown_hotseat_icons};
        let num_shown_all_apps_columns=if is_two_panels{grid.num_database_all_apps_columns}else{grid.num_all_apps_columns};
        let hotseat_bottom=px_from_dp_metrics(grid.hotseat_bar_bottom_space[type_index],&metrics,1.0);
        let mut min_qsb_margin=dim(&res,crate::r::MIN_QSB_MARGIN)?;
        fields.hotseat_qsb_space=px_from_dp_metrics(grid.hotseat_qsb_space[type_index],&metrics,1.0);
        if bounds.insets[3]+min_qsb_margin>hotseat_bottom{
            let space=fields.hotseat_qsb_space-(bounds.insets[3]-hotseat_bottom);
            if space>0{
                if space<min_qsb_margin*2{min_qsb_margin=space/2;fields.hotseat_qsb_space=min_qsb_margin;}
                else{fields.hotseat_qsb_space-=min_qsb_margin;}
            }
            fields.hotseat_bar_bottom_space_px=bounds.insets[3]+min_qsb_margin;
        }else{fields.hotseat_bar_bottom_space_px=hotseat_bottom;}
        fields.spring_loaded_hotseat_bar_top_margin_px=dim(&res,crate::r::SPRING_LOADED_HOTSEAT_TOP_MARGIN)?;
        let hotseat_bar_side_padding_end_px=dim(&res,crate::r::DYNAMIC_GRID_HOTSEAT_SIDE_PADDING)?;
        let hotseat_bar_side_padding_start_px=if vertical{workspace_page_indicator_height}else{0};
        // This original call precedes nav-offset and all overview reads.
        let default_icon=px_from_dp_metrics(grid.icon_size[0],&metrics,1.0);
        fields.hotseat_cell_height_px=native_java_math_sdk::ceil((default_icon as f32*ICON_OVERLAP_FACTOR) as f64) as i32;
        fields.hotseat_bar_size_px=if vertical{default_icon+hotseat_bar_side_padding_start_px+hotseat_bar_side_padding_end_px}
            else if is_qsb_inline{default_icon.max(hotseat_qsb_visual_height)+fields.hotseat_bar_bottom_space_px}
            else{default_icon+fields.hotseat_qsb_space+hotseat_qsb_visual_height+fields.hotseat_bar_bottom_space_px};
        let inline_nav_buttons_end_spacing_px=if are_nav_buttons_inline&&is_tablet{
            let spacing=dim(&res,grid.inline_nav_buttons_end_spacing as u32)?;
            fields.hotseat_bar_end_offset=3*dim(&res,crate::r::TASKBAR_NAV_BUTTONS_SIZE)?
                +2*dim(&res,crate::r::TASKBAR_BUTTON_SPACE_INBETWEEN)?+spacing;spacing
        }else{fields.hotseat_bar_end_offset=0;0};
        fields.overview_task_margin_px=dim(&res,crate::r::OVERVIEW_TASK_MARGIN)?;
        fields.overview_task_icon_size_px=dim(&res,crate::r::TASK_THUMBNAIL_ICON_SIZE)?;
        fields.overview_task_icon_drawable_size_px=dim(&res,crate::r::TASK_THUMBNAIL_ICON_DRAWABLE_SIZE)?;
        fields.overview_task_icon_drawable_size_grid_px=dim(&res,crate::r::TASK_THUMBNAIL_ICON_DRAWABLE_SIZE_GRID)?;
        fields.overview_task_thumbnail_top_margin_px=fields.overview_task_icon_size_px+fields.overview_task_margin_px;
        let overview_actions_top_margin_px=dim(&res,crate::r::OVERVIEW_ACTIONS_TOP_MARGIN)?;
        fields.overview_page_spacing=dim(&res,crate::r::OVERVIEW_PAGE_SPACING)?;
        let overview_actions_button_spacing=dim(&res,crate::r::OVERVIEW_ACTIONS_BUTTON_SPACING)?;
        let overview_actions_height=dim(&res,crate::r::OVERVIEW_ACTIONS_HEIGHT)?;
        fields.overview_row_spacing=dim(&res,crate::r::OVERVIEW_GRID_ROW_SPACING)?;
        fields.overview_grid_side_margin=dim(&res,crate::r::OVERVIEW_GRID_SIDE_MARGIN)?;
        fields.split_placeholder_inset=dim(&res,crate::r::SPLIT_PLACEHOLDER_INSET)?;
        let mut value=Self{inv,info,metrics,is_tablet,is_phone:!is_tablet,transpose_layout_with_orientation,
            is_multi_display,is_two_panels,is_qsb_inline,is_landscape,is_multi_window_mode,is_gesture_mode,
            window_x:bounds.bounds[0],window_y:bounds.bounds[1],width_px,height_px,
            available_width_px:bounds.available_size[0],available_height_px:bounds.available_size[1],
            rotation_hint:bounds.rotation_hint,aspect_ratio,is_scalable_grid,type_index,
            insets:Mutex::new(bounds.insets),layout:Mutex::new(LayoutFields::default()),edge_margin_px,
            workspace_content_scale,workspace_spring_loaded_min_next_page_visible_px,workspace_page_indicator_height,
            workspace_page_indicator_overlap_workspace,are_nav_buttons_inline,hotseat_bar_side_padding_start_px,
            hotseat_bar_side_padding_end_px,hotseat_qsb_height,hotseat_qsb_visual_height,hotseat_qsb_shadow_height,
            min_hotseat_icon_space_px:0,min_hotseat_qsb_width_px:0,max_hotseat_icon_space_px:0,
            inline_nav_buttons_end_spacing_px,num_shown_all_apps_columns,overview_actions_height,
            overview_actions_top_margin_px,overview_actions_button_spacing,is_taskbar_present,taskbar_height,
            stashed_taskbar_height,taskbar_bottom_margin,taskbar_icon_size,start_align_taskbar,
            dot_renderers:Mutex::new(None)};
        fields.extra_space=value.update_available_dimensions(&mut fields,&grid,&res)?;
        if is_scalable_grid&&grid.device_padding_id!=-1{
            let extra=(fields.extra_space as f32/fields.cell_scale_to_fit) as i32;
            let paddings=crate::device_paddings::DevicePaddings::new(&context,grid.device_padding_id as u32)?;
            let padding=paddings.device_padding(extra)?;
            fields.max_empty_space=padding.max_empty_space_px();
            let top=padding.workspace_top_padding(extra)?;
            let bottom=padding.workspace_bottom_padding(extra)?;
            // Original calls this getter although its local is unused.
            let _hotseat=padding.hotseat_bottom_padding(extra)?;
            fields.workspace_top_padding=native_java_math_sdk::round_float(top as f32*fields.cell_scale_to_fit);
            fields.workspace_bottom_padding=native_java_math_sdk::round_float(bottom as f32*fields.cell_scale_to_fit);
        }
        let padding=if is_two_panels{fields.cell_layout_border_space_px[0]/2}else{dim(&res,crate::r::CELL_LAYOUT_PADDING)?};
        fields.cell_layout_padding_px=[padding;4];
        value.update_workspace_padding(&mut fields);
        value.update_available_folder_cell_dimensions(&mut fields,&grid,&res)?;
        value.min_hotseat_icon_space_px=dim(&res,crate::r::MIN_HOTSEAT_ICON_SPACE)?;
        value.min_hotseat_qsb_width_px=dim(&res,crate::r::MIN_HOTSEAT_QSB_WIDTH)?;
        value.max_hotseat_icon_space_px=if are_nav_buttons_inline{dim(&res,crate::r::MAX_HOTSEAT_ICON_SPACE)?}else{i32::MAX};
        value.recalculate_hotseat(&mut fields,&grid);
        if is_tablet{
            // getDimensionPixelOffset truncates, unlike getDimensionPixelSize.
            let handle=res.dimension_float(crate::r::BOTTOM_SHEET_HANDLE_AREA_HEIGHT)
                .map_err(|error|error.into_callback_failure())? as i32;
            let height=height_px-handle-hotseat_qsb_height;
            let content=(fields.all_apps_cell_height_px as f32*5.5) as i32;
            fields.all_apps_top_padding=bounds.insets[1].max(height-content);
            fields.all_apps_shift_range=height_px-fields.all_apps_top_padding;
        }else{
            fields.all_apps_top_padding=0;
            fields.all_apps_shift_range=dim(&res,crate::r::ALL_APPS_STARTING_VERTICAL_TRANSLATE)?;
        }
        fields.all_apps_open_duration=integer(&res,crate::r::CONFIG_ALLAPPSOPENDURATION)?;
        fields.all_apps_close_duration=integer(&res,crate::r::CONFIG_ALLAPPSCLOSEDURATION)?;
        fields.fling_to_delete_threshold_velocity=dim(&res,crate::r::DRAG_FLINGTODELETEMINVELOCITY)?;
        // IDP/normal Launcher use original DEFAULT_PROVIDER and default no-op
        // dimensions override. No user callback or empty initial bind is added.
        let workspace_size=fields.icon_size_px;let all_apps_size=fields.all_apps_icon_size_px;
        *lock(&value.layout)=fields;
        let workspace=create_dot_renderer(&context,workspace_size,dot_renderer_cache)?;
        let all_apps=create_dot_renderer(&context,all_apps_size,dot_renderer_cache)?;
        *lock(&value.dot_renderers)=Some([workspace,all_apps]);
        Ok(value)
    }
    pub fn layout(&self)->MutexGuard<'_,LayoutFields>{lock(&self.layout)}
    pub fn display_info(&self)->Arc<Info>{self.info.clone()}
    pub fn to_builder(&self,context:Context)->Result<Builder,CallbackFailure>{
        let bounds=WindowBounds::from_sizes(self.width_px,self.height_px,
            self.available_width_px,self.available_height_px,self.rotation_hint)
            .positioned_for_builder(self.window_x,self.window_y,self.insets());
        let cache=DotRendererCache::new();
        let (workspace_size,all_apps_size,dots)={
            let fields=lock(&self.layout);let dots=lock(&self.dot_renderers);
            (fields.icon_size_px,fields.all_apps_icon_size_px,
                dots.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone())
        };
        cache.put(workspace_size,dots[0].clone())?;
        cache.put(all_apps_size,dots[1].clone())?;
        let mut builder=Builder::new(context,self.inv.clone(),self.info.clone());
        builder.set_window_bounds(bounds).set_is_multi_display(self.is_multi_display)
            .set_multi_window_mode(self.is_multi_window_mode)
            .set_dot_renderer_cache(cache).set_gesture_mode(self.is_gesture_mode);
        Ok(builder)
    }
    pub fn copy(&self,context:Context)->Result<Arc<Self>,CallbackFailure>{self.to_builder(context)?.build()}
    pub fn dot_renderer_workspace(&self)->Result<Arc<DotRenderer>,CallbackFailure>{
        lock(&self.dot_renderers).as_ref().map(|value|value[0].clone())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub fn dot_renderer_all_apps(&self)->Result<Arc<DotRenderer>,CallbackFailure>{
        lock(&self.dot_renderers).as_ref().map(|value|value[1].clone())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub fn num_shown_hotseat_icons(&self)->i32{lock(&self.layout).num_shown_hotseat_icons}
    pub fn set_num_shown_hotseat_icons(&self,value:i32){lock(&self.layout).num_shown_hotseat_icons=value;}
    pub fn is_vertical_bar_layout(&self)->bool{self.is_landscape&&self.transpose_layout_with_orientation}
    pub fn should_fade_adjacent_workspace_screens(&self)->bool{self.is_vertical_bar_layout()}
    pub fn cell_content_height(&self,container_type:i32)->i32{
        let fields=lock(&self.layout);
        match container_type{0=>fields.cell_height_px,2=>fields.folder_cell_height_px,
            1=>fields.icon_size_px,_=>0}
    }
    /// Original updateIsSeascape obtains the same DisplayController singleton
    /// only in vertical-bar layout, then updates the original mutable padding.
    pub fn update_is_seascape(&self)->Result<bool,CallbackFailure>{
        if self.is_vertical_bar_layout(){
            let inv=self.invariant_profile()?;
            let info=crate::image::class_fields()?.display_controller(inv.application_context())?.get_info()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let seascape=info.rotation==3;
            let mut fields=lock(&self.layout);
            if fields.is_seascape!=seascape{
                fields.is_seascape=seascape;
                self.update_workspace_padding(&mut fields);
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub fn is_seascape(&self)->bool{self.is_vertical_bar_layout()&&lock(&self.layout).is_seascape}
    pub fn panel_count(&self)->i32{if self.is_two_panels{2}else{1}}
    pub fn insets(&self)->[i32;4]{*lock(&self.insets)}
    pub fn update_insets(&self,value:[i32;4]){*lock(&self.insets)=value;}
    pub(crate) fn invariant_profile(&self)->Result<Arc<InvariantDeviceProfile>,CallbackFailure>{
        self.inv.upgrade().ok_or_else(||CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData,
                "Native DeviceProfile escaped its original Application source")))
    }
    fn inv_fields(&self)->Result<Arc<GridFields>,CallbackFailure>{
        // Only original complete Application/Activity sources can expose a DP;
        // they retain the singleton which owns this inward reference.
        Ok(self.invariant_profile()?.fields())
    }
    pub fn cell_size(&self)->Result<[i32;2],CallbackFailure>{
        let inv=self.inv_fields()?;let fields=lock(&self.layout);
        Ok(self.cell_size_with(&fields,&inv))
    }
    fn total_workspace_padding(fields:&LayoutFields)->[i32;2]{
        [fields.workspace_padding[0]+fields.workspace_padding[2],
            fields.workspace_padding[1]+fields.workspace_padding[3]]
    }
    fn cell_layout_width(&self,fields:&LayoutFields)->i32{
        (self.available_width_px-Self::total_workspace_padding(fields)[0])/self.panel_count()
    }
    pub fn get_cell_layout_width(&self)->i32{self.cell_layout_width(&lock(&self.layout))}
    /// Same original getWorkspaceSpringLoadScale, preserving Resources access
    /// only in its vertical-hotseat branch and rereading fields afterwards.
    pub fn workspace_spring_load_scale(&self,context:&native_view_client::ConstructorContext)
        ->Result<f32,CallbackFailure>{
        let top_of_hotseat={let fields=lock(&self.layout);
            fields.hotseat_bar_size_px+fields.spring_loaded_hotseat_bar_top_margin_px};
        let bottom_offset=if self.is_vertical_bar_layout(){
            let padding=self.hotseat_layout_padding_from_resources(&||context.resources()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure))?;
            let fields=lock(&self.layout);
            let cell=calculate_cell_size(self.height_px-padding[1]-padding[3],fields.hotseat_border_space,
                fields.num_shown_hotseat_icons);
            (cell-fields.icon_size_px)/2+padding[3]
        }else{top_of_hotseat};
        let bottom=self.height_px-bottom_offset;
        let top={let insets=self.insets();let fields=lock(&self.layout);
            insets[1]+fields.drop_target_bar_top_margin_px+fields.drop_target_bar_size_px+fields.drop_target_bar_bottom_margin_px};
        let height=self.cell_layout_height(&lock(&self.layout));
        let mut scale=(bottom-top)as f32/height as f32;
        scale=native_java_math_sdk::min_float(scale,1.0);
        let width=self.available_width_px as f32;
        let scaled=width*scale;
        let max_width=(self.available_width_px-2*self.workspace_spring_loaded_min_next_page_visible_px)as f32;
        if scaled>max_width{scale*=max_width/scaled;}
        Ok(scale)
    }
    fn cell_layout_height(&self,fields:&LayoutFields)->i32{
        self.available_height_px-Self::total_workspace_padding(fields)[1]
    }
    pub fn get_cell_layout_height(&self) -> i32 {
        self.cell_layout_height(&lock(&self.layout))
    }
    fn cell_size_with(&self,fields:&LayoutFields,inv:&GridFields)->[i32;2]{
        let width=self.cell_layout_width(fields)-fields.cell_layout_padding_px[0]-fields.cell_layout_padding_px[2];
        let height=self.cell_layout_height(fields)-fields.cell_layout_padding_px[1]-fields.cell_layout_padding_px[3];
        [calculate_cell_size(width,fields.cell_layout_border_space_px[0],inv.num_columns),
            calculate_cell_size(height,fields.cell_layout_border_space_px[1],inv.num_rows)]
    }
    fn border_space(&self,inv:&GridFields,scale:f32)->[i32;2]{
        if !self.is_scalable_grid{return [0;2];}
        let space=inv.border_spaces[self.type_index];
        [self.px_from_dp(space[0],scale),self.px_from_dp(space[1],scale)]
    }
    fn px_from_dp(&self,value:f32,scale:f32)->i32{
        // Same normal DisplayMetrics object read at every original applyDimension.
        px_from_dp_metrics(value,&self.metrics,scale)
    }
    fn px_from_sp(&self,value:f32,scale:f32)->i32{
        round_pixels(scale*(value*self.metrics.scaled_density()))
    }
    fn update_workspace_padding(&self,fields:&mut LayoutFields){
        let mut padding=if self.is_vertical_bar_layout(){
            if fields.is_seascape{[fields.hotseat_bar_size_px,0,self.hotseat_bar_side_padding_start_px,self.edge_margin_px]}
            else{[self.hotseat_bar_side_padding_start_px,0,fields.hotseat_bar_size_px,self.edge_margin_px]}
        }else{[
            fields.desired_workspace_horizontal_margin_px,
            fields.workspace_top_padding+if self.is_scalable_grid{0}else{self.edge_margin_px},
            fields.desired_workspace_horizontal_margin_px,
            fields.hotseat_bar_size_px+fields.workspace_bottom_padding+self.workspace_page_indicator_height
                -self.workspace_page_indicator_overlap_workspace-self.insets()[3],
        ]};
        // Original insetPadding mutates BOTH Rects, not just the output padding.
        for (padding,inset) in padding.iter_mut().zip(&mut fields.cell_layout_padding_px){
            *inset=(*inset).min(*padding);*padding-=*inset;
        }
        fields.workspace_padding=padding;
    }
    fn update_hotseat_sizes(&self,fields:&mut LayoutFields,icon_size:i32){
        fields.hotseat_cell_height_px=native_java_math_sdk::ceil((icon_size as f32*ICON_OVERLAP_FACTOR) as f64) as i32;
        fields.hotseat_bar_size_px=if self.is_vertical_bar_layout(){
            icon_size+self.hotseat_bar_side_padding_start_px+self.hotseat_bar_side_padding_end_px
        }else if self.is_qsb_inline{icon_size.max(self.hotseat_qsb_visual_height)+fields.hotseat_bar_bottom_space_px}
        else{icon_size+fields.hotseat_qsb_space+self.hotseat_qsb_visual_height+fields.hotseat_bar_bottom_space_px};
    }
    fn auto_resize_all_apps_cells(fields:&mut LayoutFields)->Result<(),CallbackFailure>{
        let text_height=text_height(fields.all_apps_icon_text_size_px)?;
        fields.all_apps_cell_height_px=fields.all_apps_icon_size_px+fields.all_apps_icon_drawable_padding_px
            +text_height+text_height*2;
        Ok(())
    }
    fn hide_workspace_labels_if_not_enough_space(&self,fields:&mut LayoutFields,inv:&GridFields)
        ->Result<(),CallbackFailure>{
        let text_height=text_height(fields.icon_text_size_px as f32)? as f32;
        let padding=self.cell_size_with(fields,inv)[1] as f32-fields.icon_size_px as f32
            -fields.icon_drawable_padding_px as f32-text_height;
        if padding<text_height{
            fields.icon_text_size_px=0;fields.icon_drawable_padding_px=0;
            fields.cell_height_px=native_java_math_sdk::ceil((fields.icon_size_px as f32*ICON_OVERLAP_FACTOR) as f64) as i32;
            Self::auto_resize_all_apps_cells(fields)?;
        }
        Ok(())
    }
    fn update_all_apps_container_width(&self,fields:&mut LayoutFields){
        let horizontal=(fields.cell_layout_padding_px[0]+fields.cell_layout_padding_px[2])/2;
        if self.is_tablet{
            let width=fields.all_apps_cell_width_px*self.num_shown_all_apps_columns
                +fields.all_apps_border_space_px[0]*(self.num_shown_all_apps_columns-1)
                +fields.all_apps_left_right_padding*2;
            fields.all_apps_left_right_margin=1.max((self.available_width_px-width)/2);
        }else{fields.all_apps_left_right_padding=fields.desired_workspace_horizontal_margin_px+horizontal;}
    }
    fn update_all_apps_icon_size(&self,fields:&mut LayoutFields,inv:&GridFields,scale:f32,res:&Resources)
        ->Result<(),CallbackFailure>{
        let index=self.type_index;
        fields.all_apps_border_space_px=[self.px_from_dp(inv.all_apps_border_spaces[index][0],scale),
            self.px_from_dp(inv.all_apps_border_spaces[index][1],scale)];
        fields.all_apps_cell_height_px=self.px_from_dp(inv.all_apps_cell_size[index][1],1.0)
            +fields.all_apps_border_space_px[1];
        if self.is_scalable_grid{
            fields.all_apps_icon_size_px=self.px_from_dp(inv.all_apps_icon_size[index],1.0);
            fields.all_apps_icon_text_size_px=self.px_from_sp(inv.all_apps_icon_text_size[index],1.0) as f32;
            fields.all_apps_icon_drawable_padding_px=fields.icon_drawable_padding_original_px;
            fields.all_apps_cell_width_px=self.px_from_dp(inv.all_apps_cell_size[index][0],scale);
            if fields.all_apps_cell_width_px<fields.all_apps_icon_size_px{
                let borders=inv.num_all_apps_columns-1;
                let extra=(fields.all_apps_icon_size_px-fields.all_apps_cell_width_px)*inv.num_all_apps_columns;
                if fields.all_apps_border_space_px[0]*borders>=extra{
                    fields.all_apps_cell_width_px=fields.all_apps_icon_size_px;
                    fields.all_apps_border_space_px[0]-=extra/borders;
                }else{
                    fields.all_apps_cell_width_px=(fields.all_apps_cell_width_px*inv.num_all_apps_columns
                        +fields.all_apps_border_space_px[0]*borders)/inv.num_all_apps_columns;
                    fields.all_apps_icon_size_px=fields.all_apps_icon_size_px.min(fields.all_apps_cell_width_px);
                    fields.all_apps_border_space_px[0]=0;
                }
            }
            let content=fields.all_apps_icon_size_px+text_height(fields.all_apps_icon_text_size_px)?
                +fields.all_apps_border_space_px[1];
            if fields.all_apps_cell_height_px<content{fields.all_apps_cell_height_px=content;}
        }else{
            fields.all_apps_icon_size_px=1.max(self.px_from_dp(inv.all_apps_icon_size[index],scale));
            fields.all_apps_icon_text_size_px=(self.px_from_sp(inv.all_apps_icon_text_size[index],1.0) as f32*scale) as i32 as f32;
            fields.all_apps_icon_drawable_padding_px=dim(res,crate::r::ALL_APPS_ICON_DRAWABLE_PADDING)?;
            fields.all_apps_cell_width_px=fields.all_apps_icon_size_px+2*fields.all_apps_icon_drawable_padding_px;
        }
        self.update_all_apps_container_width(fields);
        if self.is_vertical_bar_layout(){self.hide_workspace_labels_if_not_enough_space(fields,inv)?;}
        Ok(())
    }
    fn update_icon_size(&self,fields:&mut LayoutFields,inv:&GridFields,scale:f32,res:&Resources)
        ->Result<(),CallbackFailure>{
        fields.icon_scale=native_java_math_sdk::min_float(1.0,scale);
        fields.cell_scale_to_fit=scale;
        let vertical=self.is_vertical_bar_layout();
        fields.icon_drawable_padding_px=(fields.icon_drawable_padding_original_px as f32*fields.icon_scale) as i32;
        fields.cell_layout_border_space_px=self.border_space(inv,scale);
        if self.is_scalable_grid{
            fields.cell_width_px=self.px_from_dp(inv.min_cell_size[self.type_index][0],scale);
            fields.cell_height_px=self.px_from_dp(inv.min_cell_size[self.type_index][1],scale);
            if fields.cell_width_px<fields.icon_size_px{
                let columns=self.panel_count()*inv.num_columns;
                let borders=columns-1;
                let extra=(fields.icon_size_px-fields.cell_width_px)*columns;
                if fields.cell_layout_border_space_px[0]*borders>=extra{
                    fields.cell_width_px=fields.icon_size_px;
                    fields.cell_layout_border_space_px[0]-=extra/borders;
                }else{
                    fields.cell_width_px=(fields.cell_width_px*columns
                        +fields.cell_layout_border_space_px[0]*borders)/columns;
                    fields.icon_size_px=fields.icon_size_px.min(fields.cell_width_px);
                    fields.cell_layout_border_space_px[0]=0;
                }
            }
            let mut text_and_padding=fields.icon_drawable_padding_px+text_height(fields.icon_text_size_px as f32)?;
            let mut content=fields.icon_size_px+text_and_padding;
            if fields.cell_height_px<content{
                let borders=inv.num_rows-1;
                let extra=(content-fields.cell_height_px)*inv.num_rows;
                if fields.cell_layout_border_space_px[1]*borders>=extra{
                    fields.cell_height_px=content;
                    fields.cell_layout_border_space_px[1]-=extra/borders;
                }else{
                    fields.cell_height_px=(fields.cell_height_px*inv.num_rows
                        +fields.cell_layout_border_space_px[1]*borders)/inv.num_rows;
                    fields.cell_layout_border_space_px[1]=0;
                    let without_padding=content-fields.icon_drawable_padding_px;
                    if without_padding<=fields.cell_height_px{
                        fields.icon_drawable_padding_px=content-fields.cell_height_px;
                    }else{
                        fields.icon_drawable_padding_px=0;
                        let ratio=fields.cell_height_px as f32/without_padding as f32;
                        fields.icon_size_px=(fields.icon_size_px as f32*ratio) as i32;
                        fields.icon_text_size_px=(fields.icon_text_size_px as f32*ratio) as i32;
                    }
                    text_and_padding=fields.icon_drawable_padding_px+text_height(fields.icon_text_size_px as f32)?;
                }
                content=fields.icon_size_px+text_and_padding;
            }
            fields.cell_y_padding_px=0.max(fields.cell_height_px-content)/2;
            fields.desired_workspace_horizontal_margin_px=
                (fields.desired_workspace_horizontal_margin_original_px as f32*scale) as i32;
        }else{
            fields.cell_width_px=fields.icon_size_px+fields.icon_drawable_padding_px;
            fields.cell_height_px=native_java_math_sdk::ceil((fields.icon_size_px as f32*ICON_OVERLAP_FACTOR) as f64) as i32
                +fields.icon_drawable_padding_px+text_height(fields.icon_text_size_px as f32)?;
            let padding_y=(self.cell_size_with(fields,inv)[1]-fields.cell_height_px)/2;
            if fields.icon_drawable_padding_px>padding_y&&!vertical&&!self.is_multi_window_mode{
                fields.cell_height_px-=fields.icon_drawable_padding_px-padding_y;
                fields.icon_drawable_padding_px=padding_y;
            }
        }
        self.update_all_apps_icon_size(fields,inv,scale,res)?;
        self.update_hotseat_sizes(fields,fields.icon_size_px);
        // IconNormalizer.getNormalizedCircleSize: int multiplication before
        // conversion to float; (4 * area) then double Math.PI division.
        let area=fields.icon_size_px.wrapping_mul(fields.icon_size_px) as f32*(380.0/576.0);
        fields.folder_icon_size_px=native_java_math_sdk::round_double(
            native_java_math_sdk::sqrt((4.0f32*area) as f64/std::f64::consts::PI)) as i32;
        fields.folder_icon_offset_y_px=(fields.icon_size_px-fields.folder_icon_size_px)/2;
        let min_spacing=self.px_from_dp(MIN_WIDGET_PADDING_DP,1.0) as f32;
        if (fields.cell_layout_border_space_px[0] as f32)<min_spacing
            ||(fields.cell_layout_border_space_px[1] as f32)<min_spacing{
            let x=native_java_math_sdk::round_float(native_java_math_sdk::max_float(0.0,
                min_spacing-fields.cell_layout_border_space_px[0] as f32));
            let y=native_java_math_sdk::round_float(native_java_math_sdk::max_float(0.0,
                min_spacing-fields.cell_layout_border_space_px[1] as f32));
            fields.widget_padding=[x,y,x,y];
        }else{fields.widget_padding=[0;4];}
        Ok(())
    }
    fn cell_layout_height_specification(&self,fields:&LayoutFields,inv:&GridFields)->i32{
        fields.cell_height_px*inv.num_rows+fields.cell_layout_border_space_px[1]*(inv.num_rows-1)
            +fields.cell_layout_padding_px[1]+fields.cell_layout_padding_px[3]
    }
    fn cell_layout_width_specification(&self,fields:&LayoutFields,inv:&GridFields)->i32{
        let columns=self.panel_count()*inv.num_columns;
        fields.cell_width_px*columns+fields.cell_layout_border_space_px[0]*(columns-1)
            +fields.cell_layout_padding_px[0]+fields.cell_layout_padding_px[2]
    }
    fn update_available_dimensions(&self,fields:&mut LayoutFields,inv:&GridFields,res:&Resources)
        ->Result<i32,CallbackFailure>{
        fields.icon_size_px=1.max(self.px_from_dp(inv.icon_size[self.type_index],1.0));
        fields.icon_text_size_px=self.px_from_sp(inv.icon_text_size[self.type_index],1.0);
        self.update_icon_size(fields,inv,1.0,res)?;
        self.update_workspace_padding(fields);
        let used_height=self.cell_layout_height_specification(fields,inv) as f32;
        let max_height=self.cell_layout_height(fields);
        let mut extra=native_java_math_sdk::max_float(0.0,max_height as f32-used_height);
        let scale_y=max_height as f32/used_height;
        let mut should_scale=scale_y<1.0;
        let mut scale_x=1.0;
        if self.is_scalable_grid{
            let used_width=(self.cell_layout_width_specification(fields,inv)
                +fields.desired_workspace_horizontal_margin_px*2) as f32;
            scale_x=self.available_width_px as f32/used_width;should_scale=true;
        }
        if should_scale{
            self.update_icon_size(fields,inv,native_java_math_sdk::min_float(scale_x,scale_y),res)?;
            extra=native_java_math_sdk::max_float(0.0,
                (max_height-self.cell_layout_height_specification(fields,inv)) as f32);
        }
        Ok(native_java_math_sdk::round_float(extra))
    }
    fn update_folder_cell_size(&self,fields:&mut LayoutFields,inv:&GridFields,scale:f32,res:&Resources)
        ->Result<(),CallbackFailure>{
        fields.folder_child_icon_size_px=1.max(self.px_from_dp(inv.icon_size[self.type_index],scale));
        fields.folder_child_text_size_px=self.px_from_sp(inv.icon_text_size[self.type_index],scale);
        fields.folder_label_text_size_px=self.px_from_sp(MIN_FOLDER_TEXT_SIZE_SP,scale)
            .max((fields.folder_child_text_size_px as f32*fields.folder_label_text_scale) as i32);
        let text_height=text_height(fields.folder_child_text_size_px as f32)?;
        if self.is_scalable_grid{
            if inv.folder_style==-1{
                let size=self.cell_size_with(fields,inv);
                fields.folder_cell_width_px=round_pixels(size[0] as f32*scale);
                fields.folder_cell_height_px=round_pixels(size[1] as f32*scale);
            }else{
                fields.folder_cell_width_px=round_pixels(fields.folder_cell_width_px as f32*scale);
                fields.folder_cell_height_px=round_pixels(fields.folder_cell_height_px as f32*scale);
            }
            fields.folder_content_padding_top=round_pixels(fields.folder_content_padding_top as f32*scale);
            fields.folder_cell_layout_border_space_px=round_pixels(fields.folder_cell_layout_border_space_px as f32*scale);
            fields.folder_footer_height_px=round_pixels(fields.folder_footer_height_px as f32*scale);
            fields.folder_content_padding_left_right=fields.folder_cell_layout_border_space_px;
        }else{
            let x=(dim(res,crate::r::FOLDER_CELL_X_PADDING)? as f32*scale) as i32;
            let y=(dim(res,crate::r::FOLDER_CELL_Y_PADDING)? as f32*scale) as i32;
            fields.folder_cell_width_px=fields.folder_child_icon_size_px+2*x;
            fields.folder_cell_height_px=fields.folder_child_icon_size_px+2*y+text_height;
            fields.folder_content_padding_top=round_pixels(fields.folder_content_padding_top as f32*scale);
            fields.folder_content_padding_left_right=dim(res,crate::r::FOLDER_CONTENT_PADDING_LEFT_RIGHT)?;
            fields.folder_footer_height_px=round_pixels(dim(res,crate::r::FOLDER_FOOTER_HEIGHT_DEFAULT)? as f32*scale);
        }
        fields.folder_child_drawable_padding_px=0.max(
            (fields.folder_cell_height_px-fields.folder_child_icon_size_px-text_height)/3);
        Ok(())
    }
    fn update_available_folder_cell_dimensions(&self,fields:&mut LayoutFields,inv:&GridFields,res:&Resources)
        ->Result<(),CallbackFailure>{
        self.update_folder_cell_size(fields,inv,1.0,res)?;
        let padding=Self::total_workspace_padding(fields);
        let used_height=(fields.folder_cell_height_px*inv.num_folder_rows
            +(inv.num_folder_rows-1)*fields.folder_cell_layout_border_space_px
            +fields.folder_footer_height_px+fields.folder_content_padding_top) as f32;
        let scale_y=(self.available_height_px-padding[1]) as f32/used_height;
        let used_width=(fields.folder_cell_width_px*inv.num_folder_columns
            +(inv.num_folder_columns-1)*fields.folder_cell_layout_border_space_px
            +fields.folder_content_padding_left_right*2) as f32;
        let scale_x=(self.available_width_px-padding[0]) as f32/used_width;
        let scale=native_java_math_sdk::min_float(scale_x,scale_y);
        if scale<1.0{self.update_folder_cell_size(fields,inv,scale,res)?;}
        Ok(())
    }
    fn icon_to_icon_width_for_columns(&self,fields:&LayoutFields,inv:&GridFields,columns:i32)->i32{
        let width=self.cell_size_with(fields,inv)[0];
        columns*width+(columns-1)*fields.cell_layout_border_space_px[0]-(width-fields.icon_size_px)
    }
    fn calculate_qsb_width(&self,fields:&LayoutFields,inv:&GridFields,border:i32)->i32{
        if self.is_qsb_inline{
            self.icon_to_icon_width_for_columns(fields,inv,self.panel_count()*inv.num_columns)
                -fields.icon_size_px*fields.num_shown_hotseat_icons-border*fields.num_shown_hotseat_icons
        }else{self.icon_to_icon_width_for_columns(fields,inv,inv.hotseat_column_span[self.type_index])}
    }
    fn calculate_hotseat_border_space(&self,fields:&LayoutFields,width:f32,extra:i32)->i32{
        let icons=(fields.icon_size_px*fields.num_shown_hotseat_icons) as f32;
        let value=(width-icons) as i32/(fields.num_shown_hotseat_icons-1+extra);
        value.min(self.max_hotseat_icon_space_px)
    }
    fn additional_qsb_space(&self,fields:&LayoutFields)->i32{
        if self.is_qsb_inline{fields.hotseat_qsb_width+fields.hotseat_border_space}else{0}
    }
    fn hotseat_required_width(&self,fields:&LayoutFields)->i32{
        fields.icon_size_px*fields.num_shown_hotseat_icons+fields.hotseat_border_space
            *(fields.num_shown_hotseat_icons-if self.are_nav_buttons_inline{0}else{1})
            +self.additional_qsb_space(fields)
    }
    fn hotseat_bar_bottom_padding(&self,fields:&LayoutFields)->i32{
        if self.is_taskbar_present{
            let difference=fields.hotseat_cell_height_px-fields.icon_size_px;
            let absolute=if difference<0{difference.wrapping_neg()}else{difference};
            fields.hotseat_bar_bottom_space_px-absolute/2
        }else{fields.hotseat_bar_size_px-fields.hotseat_cell_height_px}
    }
    pub fn qsb_offset_y(&self)->i32{
        let fields=lock(&self.layout);
        if self.is_qsb_inline{self.hotseat_bar_bottom_padding(&fields)
            -(self.hotseat_qsb_height-fields.hotseat_cell_height_px)/2}
        else if self.is_taskbar_present{fields.hotseat_bar_size_px-self.hotseat_qsb_height+self.hotseat_qsb_shadow_height}
        else{fields.hotseat_bar_bottom_space_px-self.hotseat_qsb_shadow_height}
    }
    pub fn taskbar_offset_y(&self)->i32{
        let fields=lock(&self.layout);
        let taskbar=(self.taskbar_height-fields.icon_size_px)/2;
        let launcher=((fields.hotseat_cell_height_px-fields.icon_size_px)/2).min(fields.grid_visualization_padding_y);
        self.hotseat_bar_bottom_padding(&fields)+launcher-taskbar
    }
    pub fn hotseat_layout_padding(&self,context:&Context)->Result<[i32;4],CallbackFailure>{
        self.hotseat_layout_padding_from_resources(&||context.context_resources()
            .map_err(|error|error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure))
    }
    /// Same original Context.getResources virtual, supplied by the actual
    /// themed View receiver rather than substituting an Application Context.
    pub(crate) fn hotseat_layout_padding_from_resources(&self,
        resources:&dyn Fn()->Result<Resources,CallbackFailure>)->Result<[i32;4],CallbackFailure>{
        let inv=self.inv_fields()?;
        let insets=self.insets();let fields=lock(&self.layout);
        let output=if self.is_vertical_bar_layout(){
            let overlap=fields.icon_size_px as f32*(ICON_OVERLAP_FACTOR-1.0)/2.0;
            let top=0.max((insets[1] as f32+fields.cell_layout_padding_px[1] as f32-overlap) as i32);
            let bottom=0.max((insets[3] as f32+fields.cell_layout_padding_px[3] as f32+overlap) as i32);
            if fields.is_seascape{[insets[0]+self.hotseat_bar_side_padding_start_px,top,self.hotseat_bar_side_padding_end_px,bottom]}
            else{[self.hotseat_bar_side_padding_end_px,top,insets[2]+self.hotseat_bar_side_padding_start_px,bottom]}
        }else if self.is_taskbar_present{
            let bottom=self.hotseat_bar_bottom_padding(&fields);
            let top=fields.hotseat_bar_size_px-bottom-fields.hotseat_cell_height_px;
            let width=self.hotseat_required_width(&fields);
            let (mut start,end)=if fields.hotseat_bar_end_offset>0{
                (self.inline_nav_buttons_end_spacing_px,self.available_width_px-width
                    -self.inline_nav_buttons_end_spacing_px+fields.hotseat_border_space)
            }else{let start=(self.available_width_px-width)/2;(start,start)};
            start+=self.additional_qsb_space(&fields);
            // All original layout computations/reads precede isRtl. Do not
            // keep the Native field guard over Resources/Configuration APIs.
            drop(fields);
            let rtl=resources()?.configuration()?.layout_direction()?==1;
            return Ok(if rtl{[end,top,start,bottom]}else{[start,top,end,bottom]});
        }else if self.is_scalable_grid{
            let side=(self.available_width_px-fields.hotseat_qsb_width)/2;
            [side,0,side,self.hotseat_bar_bottom_padding(&fields)]
        }else{
            let workspace_cell=self.width_px as f32/inv.num_columns as f32;
            let hotseat_cell=self.width_px as f32/fields.num_shown_hotseat_icons as f32;
            let adjustment=native_java_math_sdk::round_float((workspace_cell-hotseat_cell)/2.0);
            [adjustment+fields.workspace_padding[0]+fields.cell_layout_padding_px[0]+insets[0],0,
                adjustment+fields.workspace_padding[2]+fields.cell_layout_padding_px[2]+insets[2],
                self.hotseat_bar_bottom_padding(&fields)]
        };
        Ok(output)
    }
    fn recalculate_hotseat(&self,fields:&mut LayoutFields,inv:&GridFields){
        if !self.is_scalable_grid{return;}
        let width=self.icon_to_icon_width_for_columns(fields,inv,inv.hotseat_column_span[self.type_index]) as f32;
        fields.hotseat_border_space=self.calculate_hotseat_border_space(fields,width,0);
        fields.hotseat_qsb_width=self.calculate_qsb_width(fields,inv,fields.hotseat_border_space);
        if !self.are_nav_buttons_inline{return;}
        let max_width=self.available_width_px-self.inline_nav_buttons_end_spacing_px-fields.hotseat_bar_end_offset;
        let mut max_icons=max_width-if self.is_qsb_inline{fields.hotseat_qsb_width}else{0};
        let extra=if self.is_qsb_inline{2}else{1};
        fields.hotseat_border_space=self.calculate_hotseat_border_space(fields,max_icons as f32,extra);
        if fields.hotseat_border_space>=self.min_hotseat_icon_space_px{return;}
        fields.hotseat_border_space=self.min_hotseat_icon_space_px;
        let required=self.hotseat_required_width(fields);
        if self.is_qsb_inline{
            fields.hotseat_qsb_width-=required-max_width;
            if fields.hotseat_qsb_width>=self.min_hotseat_qsb_width_px{return;}
            fields.hotseat_qsb_width=self.min_hotseat_qsb_width_px;
        }
        max_icons=max_width-if self.is_qsb_inline{fields.hotseat_qsb_width}else{0};
        loop{
            fields.num_shown_hotseat_icons-=1;
            fields.hotseat_border_space=self.calculate_hotseat_border_space(fields,max_icons as f32,extra);
            if fields.hotseat_border_space>=self.min_hotseat_icon_space_px||fields.num_shown_hotseat_icons<=1{break;}
        }
    }
    pub fn recalculate_hotseat_width_and_border_space(&self)->Result<(),CallbackFailure>{
        let inv=self.inv_fields()?;self.recalculate_hotseat(&mut lock(&self.layout),&inv);Ok(())
    }
}

fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}
fn dim(res:&Resources,id:u32)->Result<i32,CallbackFailure>{res.dimension(id).map_err(|error|error.into_callback_failure())}
fn integer(res:&Resources,id:u32)->Result<i32,CallbackFailure>{res.integer(id).map_err(|error|error.into_callback_failure())}
fn configuration_context(context:&Context,info:&Info,orientation:i32,bounds:&WindowBounds)
    ->Result<Context,CallbackFailure>{
    let resources=context.context_resources().map_err(|error|error.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let configuration=resources.configuration()?.copy_of()?;
    configuration.set_orientation(orientation)?;
    configuration.set_density_dpi(info.density_dpi())?;
    configuration.set_smallest_screen_width_dp(info.smallest_size_dp(bounds) as i32)?;
    context.create_configuration_context(Some(&configuration)).map_err(|error|error.into_callback_failure())
}
fn map_to_range(value:f32,from_min:f32,from_max:f32,to_min:f32,to_max:f32)->f32{
    if from_min==from_max||to_min==to_max{
        native_log_output::error(native_log_output::MAIN,"Launcher.Utilities","mapToRange: range has 0 length");
        return to_min;
    }
    let progress=native_java_math_sdk::abs_float(value-from_min)/native_java_math_sdk::abs_float(from_max-from_min);
    to_min+progress*(to_max-to_min)
}
fn create_dot_renderer(context:&Context,size:i32,cache:&DotRendererCache)->Result<Arc<DotRenderer>,CallbackFailure>{
    if let Some(renderer)=cache.get(size){return Ok(renderer);}
    let path=crate::graphics::graphics_utils::get_dot_shape_path(context)?;
    let renderer=Arc::new(unsafe{DotRenderer::new(size,&path,100)?});
    cache.put(size,renderer.clone())?;
    Ok(renderer)
}
fn text_height(size:f32)->Result<i32,CallbackFailure>{
    let mut paint=native_graphics_paint_client::Paint::new(0)?;
    paint.set_text_size(size);let metrics=paint.font_metrics();
    Ok(native_java_math_sdk::ceil((metrics.bottom-metrics.top) as f64) as i32)
}
fn calculate_cell_size(size:i32,borders:i32,count:i32)->i32{(size-(count-1)*borders)/count}
fn round_pixels(mut value:f32)->i32{
    let fraction=(value as f64-native_java_math_sdk::floor(value as f64)) as f32;
    if native_java_math_sdk::abs_float(0.5-fraction)<0.0001{value+=0.0001;}
    native_java_math_sdk::round_float(value)
}
fn px_from_dp_metrics(value:f32,metrics:&DisplayMetrics,scale:f32)->i32{
    let converted=scale*(value*metrics.density());
    if value<0.0{-1}else{round_pixels(converted)}
}

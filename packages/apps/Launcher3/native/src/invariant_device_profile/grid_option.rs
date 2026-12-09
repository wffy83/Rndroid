// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IDP.GridOption / DisplayOption: read the current XmlBlock through
//! the current Context Theme, retaining original getter/default/recycle order.
use super::{COUNT_SIZES, TYPE_MULTI_DISPLAY, TYPE_PHONE, TYPE_TABLET};
use crate::r;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{Resources, XmlResourceParser};
use std::sync::Arc;

pub struct GridOption {
    pub name: Option<Vec<u16>>,
    pub num_rows: i32,
    pub num_columns: i32,
    pub num_search_container_columns: i32,
    pub device_category: i32,
    pub num_folder_rows: i32,
    pub num_folder_columns: i32,
    pub folder_style: i32,
    pub cell_style: i32,
    pub all_apps_style: i32,
    pub num_all_apps_columns: i32,
    pub num_database_all_apps_columns: i32,
    pub num_hotseat_icons: i32,
    pub num_database_hotseat_icons: i32,
    pub hotseat_column_span: [i32; COUNT_SIZES],
    pub inline_qsb: [bool; COUNT_SIZES],
    pub inline_nav_buttons_end_spacing: i32,
    pub db_file: Option<Vec<u16>>,
    pub default_layout_id: i32,
    pub demo_mode_layout_id: i32,
    pub is_scalable: bool,
    pub device_padding_id: i32,
    pub workspace_specs_id: i32,
}
impl GridOption {
    pub fn read(context: &Context, parser: &mut XmlResourceParser,
        application: &native_application_client::InwardApplicationContext) -> Result<Arc<Self>, CallbackFailure> {
        let mut a = context.theme()?.obtain_styled_attributes_xml_classified(
            parser, &r::GRIDDISPLAYOPTION, 0, 0)?;
        macro_rules! int { ($key:ident, $default:expr) => {
            a.get_int(r::$key as usize, $default)?
        }; }
        macro_rules! resource { ($key:ident, $default:expr) => {
            a.get_resource_id_classified(r::$key as usize, $default)?
        }; }
        let name = a.get_string_units_classified(r::GRIDDISPLAYOPTION_NAME)?;
        let num_rows = int!(GRIDDISPLAYOPTION_NUMROWS, 0);
        let num_columns = int!(GRIDDISPLAYOPTION_NUMCOLUMNS, 0);
        let num_search_container_columns = int!(GRIDDISPLAYOPTION_NUMSEARCHCONTAINERCOLUMNS, num_columns);
        let db_file = a.get_string_units_classified(r::GRIDDISPLAYOPTION_DBFILE)?;
        let default_layout_id = resource!(GRIDDISPLAYOPTION_DEFAULTLAYOUTID, 0);
        let demo_mode_layout_id = resource!(GRIDDISPLAYOPTION_DEMOMODELAYOUTID, default_layout_id);
        let all_apps_style = resource!(GRIDDISPLAYOPTION_ALLAPPSSTYLE, r::STYLE_ALLAPPSSTYLEDEFAULT as i32);
        let num_all_apps_columns = int!(GRIDDISPLAYOPTION_NUMALLAPPSCOLUMNS, num_columns);
        let num_database_all_apps_columns = int!(GRIDDISPLAYOPTION_NUMEXTENDEDALLAPPSCOLUMNS,
            num_all_apps_columns.wrapping_mul(2));
        let num_hotseat_icons = int!(GRIDDISPLAYOPTION_NUMHOTSEATICONS, num_columns);
        let num_database_hotseat_icons = int!(GRIDDISPLAYOPTION_NUMEXTENDEDHOTSEATICONS,
            num_hotseat_icons.wrapping_mul(2));
        // The source reads two-panel landscape before portrait, despite index order.
        let mut hotseat_column_span = [0; COUNT_SIZES];
        hotseat_column_span[0] = int!(GRIDDISPLAYOPTION_HOTSEATCOLUMNSPAN, num_columns);
        hotseat_column_span[1] = int!(GRIDDISPLAYOPTION_HOTSEATCOLUMNSPANLANDSCAPE, num_columns);
        hotseat_column_span[3] = int!(GRIDDISPLAYOPTION_HOTSEATCOLUMNSPANTWOPANELLANDSCAPE, num_columns);
        hotseat_column_span[2] = int!(GRIDDISPLAYOPTION_HOTSEATCOLUMNSPANTWOPANELPORTRAIT, num_columns);
        let inline_nav_buttons_end_spacing = resource!(GRIDDISPLAYOPTION_INLINENAVBUTTONSENDSPACING,
            r::TASKBAR_BUTTON_MARGIN_DEFAULT as i32);
        let num_folder_rows = int!(GRIDDISPLAYOPTION_NUMFOLDERROWS, num_rows);
        let num_folder_columns = int!(GRIDDISPLAYOPTION_NUMFOLDERCOLUMNS, num_columns);
        let folder_style = resource!(GRIDDISPLAYOPTION_FOLDERSTYLE, -1);
        let cell_style = resource!(GRIDDISPLAYOPTION_CELLSTYLE, r::STYLE_CELLSTYLEDEFAULT as i32);
        let is_scalable = a.get_boolean_classified(r::GRIDDISPLAYOPTION_ISSCALABLE, false)?;
        let device_padding_id = resource!(GRIDDISPLAYOPTION_DEVICEPADDINGID, -1);
        let device_category = int!(GRIDDISPLAYOPTION_DEVICECATEGORY, 7);
        let workspace_specs_id = if crate::config::feature_flags::FeatureFlags::enable_responsive_workspace(application)? {
            resource!(GRIDDISPLAYOPTION_WORKSPACESPECSID, -1)
        } else { -1 };
        let inline = int!(GRIDDISPLAYOPTION_INLINEQSB, 0);
        let inline_qsb = [inline & 1 == 1, inline & 2 == 2, inline & 4 == 4, inline & 8 == 8];
        a.recycle_classified()?;
        Ok(Arc::new(Self { name, num_rows, num_columns, num_search_container_columns,
            device_category, num_folder_rows, num_folder_columns, folder_style, cell_style,
            all_apps_style, num_all_apps_columns, num_database_all_apps_columns,
            num_hotseat_icons, num_database_hotseat_icons, hotseat_column_span, inline_qsb,
            inline_nav_buttons_end_spacing, db_file, default_layout_id, demo_mode_layout_id,
            is_scalable, device_padding_id, workspace_specs_id }))
    }
    pub fn is_enabled(&self, device_type: i32) -> bool {
        let bit = match device_type {
            TYPE_PHONE => 1, TYPE_TABLET => 2, TYPE_MULTI_DISPLAY => 4, _ => return false,
        };
        self.device_category & bit == bit
    }
}

#[derive(Clone)]
pub struct DisplayOption {
    pub grid: Option<Arc<GridOption>>,
    pub min_width_dps: f32,
    pub min_height_dps: f32,
    pub can_be_default: bool,
    pub min_cell_size: [[f32; 2]; COUNT_SIZES],
    pub border_spaces: [[f32; 2]; COUNT_SIZES],
    pub horizontal_margin: [f32; COUNT_SIZES],
    pub hotseat_bar_bottom_space: [f32; COUNT_SIZES],
    pub hotseat_qsb_space: [f32; COUNT_SIZES],
    pub icon_sizes: [f32; COUNT_SIZES],
    pub text_sizes: [f32; COUNT_SIZES],
    pub all_apps_cell_size: [[f32; 2]; COUNT_SIZES],
    pub all_apps_icon_sizes: [f32; COUNT_SIZES],
    pub all_apps_icon_text_sizes: [f32; COUNT_SIZES],
    pub all_apps_border_spaces: [[f32; 2]; COUNT_SIZES],
    pub transient_taskbar_icon_size: [f32; COUNT_SIZES],
    pub start_align_taskbar: [bool; COUNT_SIZES],
}
impl DisplayOption {
    pub fn zero(grid: Option<Arc<GridOption>>) -> Self {
        Self { grid, min_width_dps: 0.0, min_height_dps: 0.0, can_be_default: false,
            min_cell_size: [[0.0; 2]; COUNT_SIZES], border_spaces: [[0.0; 2]; COUNT_SIZES],
            horizontal_margin: [0.0; COUNT_SIZES], hotseat_bar_bottom_space: [0.0; COUNT_SIZES],
            hotseat_qsb_space: [0.0; COUNT_SIZES], icon_sizes: [0.0; COUNT_SIZES],
            text_sizes: [0.0; COUNT_SIZES], all_apps_cell_size: [[0.0; 2]; COUNT_SIZES],
            all_apps_icon_sizes: [0.0; COUNT_SIZES], all_apps_icon_text_sizes: [0.0; COUNT_SIZES],
            all_apps_border_spaces: [[0.0; 2]; COUNT_SIZES],
            transient_taskbar_icon_size: [0.0; COUNT_SIZES], start_align_taskbar: [false; COUNT_SIZES] }
    }
    pub fn read(grid: Arc<GridOption>, context: &Context, resources: &Resources,
        parser: &mut XmlResourceParser) -> Result<Self, CallbackFailure> {
        let mut result = Self::zero(Some(grid));
        let mut a = context.theme()?.obtain_styled_attributes_xml_classified(
            parser, &r::PROFILEDISPLAYOPTION, 0, 0)?;
        macro_rules! float { ($key:ident, $default:expr) => {
            a.get_float_classified(r::$key as usize, $default)?
        }; }
        result.min_width_dps = float!(PROFILEDISPLAYOPTION_MINWIDTHDPS, 0.0);
        result.min_height_dps = float!(PROFILEDISPLAYOPTION_MINHEIGHTDPS, 0.0);
        result.can_be_default = a.get_boolean_classified(r::PROFILEDISPLAYOPTION_CANBEDEFAULT, false)?;
        result.min_cell_size[0] = [float!(PROFILEDISPLAYOPTION_MINCELLWIDTH, 0.0),
            float!(PROFILEDISPLAYOPTION_MINCELLHEIGHT, 0.0)];
        result.min_cell_size[1] = [float!(PROFILEDISPLAYOPTION_MINCELLWIDTHLANDSCAPE, result.min_cell_size[0][0]),
            float!(PROFILEDISPLAYOPTION_MINCELLHEIGHTLANDSCAPE, result.min_cell_size[0][1])];
        result.min_cell_size[2] = [float!(PROFILEDISPLAYOPTION_MINCELLWIDTHTWOPANELPORTRAIT, result.min_cell_size[0][0]),
            float!(PROFILEDISPLAYOPTION_MINCELLHEIGHTTWOPANELPORTRAIT, result.min_cell_size[0][1])];
        result.min_cell_size[3] = [float!(PROFILEDISPLAYOPTION_MINCELLWIDTHTWOPANELLANDSCAPE, result.min_cell_size[0][0]),
            float!(PROFILEDISPLAYOPTION_MINCELLHEIGHTTWOPANELLANDSCAPE, result.min_cell_size[0][1])];
        let border = float!(PROFILEDISPLAYOPTION_BORDERSPACE, 0.0);
        let border_landscape = float!(PROFILEDISPLAYOPTION_BORDERSPACELANDSCAPE, border);
        let border_portrait = float!(PROFILEDISPLAYOPTION_BORDERSPACETWOPANELPORTRAIT, border);
        let border_two_landscape = float!(PROFILEDISPLAYOPTION_BORDERSPACETWOPANELLANDSCAPE, border);
        result.border_spaces[0] = [float!(PROFILEDISPLAYOPTION_BORDERSPACEHORIZONTAL, border),
            float!(PROFILEDISPLAYOPTION_BORDERSPACEVERTICAL, border)];
        result.border_spaces[1] = [float!(PROFILEDISPLAYOPTION_BORDERSPACELANDSCAPEHORIZONTAL, border_landscape),
            float!(PROFILEDISPLAYOPTION_BORDERSPACELANDSCAPEVERTICAL, border_landscape)];
        result.border_spaces[2] = [float!(PROFILEDISPLAYOPTION_BORDERSPACETWOPANELPORTRAITHORIZONTAL, border_portrait),
            float!(PROFILEDISPLAYOPTION_BORDERSPACETWOPANELPORTRAITVERTICAL, border_portrait)];
        result.border_spaces[3] = [float!(PROFILEDISPLAYOPTION_BORDERSPACETWOPANELLANDSCAPEHORIZONTAL, border_two_landscape),
            float!(PROFILEDISPLAYOPTION_BORDERSPACETWOPANELLANDSCAPEVERTICAL, border_two_landscape)];
        result.all_apps_cell_size[0] = [float!(PROFILEDISPLAYOPTION_ALLAPPSCELLWIDTH, result.min_cell_size[0][0]),
            float!(PROFILEDISPLAYOPTION_ALLAPPSCELLHEIGHT, result.min_cell_size[0][1])];
        result.all_apps_cell_size[1] = [float!(PROFILEDISPLAYOPTION_ALLAPPSCELLWIDTHLANDSCAPE, result.all_apps_cell_size[0][0]),
            float!(PROFILEDISPLAYOPTION_ALLAPPSCELLHEIGHTLANDSCAPE, result.all_apps_cell_size[0][1])];
        result.all_apps_cell_size[2] = [float!(PROFILEDISPLAYOPTION_ALLAPPSCELLWIDTHTWOPANELPORTRAIT, result.all_apps_cell_size[0][0]),
            float!(PROFILEDISPLAYOPTION_ALLAPPSCELLHEIGHTTWOPANELPORTRAIT, result.all_apps_cell_size[0][1])];
        result.all_apps_cell_size[3] = [float!(PROFILEDISPLAYOPTION_ALLAPPSCELLWIDTHTWOPANELLANDSCAPE, result.all_apps_cell_size[0][0]),
            float!(PROFILEDISPLAYOPTION_ALLAPPSCELLHEIGHTTWOPANELLANDSCAPE, result.all_apps_cell_size[0][1])];
        let all_apps_border = float!(PROFILEDISPLAYOPTION_ALLAPPSBORDERSPACE, border);
        let all_apps_landscape = float!(PROFILEDISPLAYOPTION_ALLAPPSBORDERSPACELANDSCAPE, all_apps_border);
        let all_apps_portrait = float!(PROFILEDISPLAYOPTION_ALLAPPSBORDERSPACETWOPANELPORTRAIT, all_apps_border);
        let all_apps_two_landscape = float!(PROFILEDISPLAYOPTION_ALLAPPSBORDERSPACETWOPANELLANDSCAPE, all_apps_border);
        result.all_apps_border_spaces[0] = [float!(PROFILEDISPLAYOPTION_ALLAPPSBORDERSPACEHORIZONTAL, all_apps_border),
            float!(PROFILEDISPLAYOPTION_ALLAPPSBORDERSPACEVERTICAL, all_apps_border)];
        result.all_apps_border_spaces[1] = [float!(PROFILEDISPLAYOPTION_ALLAPPSBORDERSPACELANDSCAPEHORIZONTAL, all_apps_landscape),
            float!(PROFILEDISPLAYOPTION_ALLAPPSBORDERSPACELANDSCAPEVERTICAL, all_apps_landscape)];
        result.all_apps_border_spaces[2] = [float!(PROFILEDISPLAYOPTION_ALLAPPSBORDERSPACETWOPANELPORTRAITHORIZONTAL, all_apps_portrait),
            float!(PROFILEDISPLAYOPTION_ALLAPPSBORDERSPACETWOPANELPORTRAITVERTICAL, all_apps_portrait)];
        result.all_apps_border_spaces[3] = [float!(PROFILEDISPLAYOPTION_ALLAPPSBORDERSPACETWOPANELLANDSCAPEHORIZONTAL, all_apps_two_landscape),
            float!(PROFILEDISPLAYOPTION_ALLAPPSBORDERSPACETWOPANELLANDSCAPEVERTICAL, all_apps_two_landscape)];
        result.icon_sizes[0] = float!(PROFILEDISPLAYOPTION_ICONIMAGESIZE, 0.0);
        result.icon_sizes[1] = float!(PROFILEDISPLAYOPTION_ICONSIZELANDSCAPE, result.icon_sizes[0]);
        result.icon_sizes[2] = float!(PROFILEDISPLAYOPTION_ICONSIZETWOPANELPORTRAIT, result.icon_sizes[0]);
        result.icon_sizes[3] = float!(PROFILEDISPLAYOPTION_ICONSIZETWOPANELLANDSCAPE, result.icon_sizes[0]);
        result.all_apps_icon_sizes[0] = float!(PROFILEDISPLAYOPTION_ALLAPPSICONSIZE, result.icon_sizes[0]);
        result.all_apps_icon_sizes[1] = float!(PROFILEDISPLAYOPTION_ALLAPPSICONSIZELANDSCAPE, result.all_apps_icon_sizes[0]);
        result.all_apps_icon_sizes[2] = float!(PROFILEDISPLAYOPTION_ALLAPPSICONSIZETWOPANELPORTRAIT, result.all_apps_icon_sizes[0]);
        result.all_apps_icon_sizes[3] = float!(PROFILEDISPLAYOPTION_ALLAPPSICONSIZETWOPANELLANDSCAPE, result.all_apps_icon_sizes[0]);
        result.text_sizes[0] = float!(PROFILEDISPLAYOPTION_ICONTEXTSIZE, 0.0);
        result.text_sizes[1] = float!(PROFILEDISPLAYOPTION_ICONTEXTSIZELANDSCAPE, result.text_sizes[0]);
        result.text_sizes[2] = float!(PROFILEDISPLAYOPTION_ICONTEXTSIZETWOPANELPORTRAIT, result.text_sizes[0]);
        result.text_sizes[3] = float!(PROFILEDISPLAYOPTION_ICONTEXTSIZETWOPANELLANDSCAPE, result.text_sizes[0]);
        result.all_apps_icon_text_sizes[0] = float!(PROFILEDISPLAYOPTION_ALLAPPSICONTEXTSIZE, result.text_sizes[0]);
        result.all_apps_icon_text_sizes[1] = result.all_apps_icon_text_sizes[0];
        result.all_apps_icon_text_sizes[2] = float!(PROFILEDISPLAYOPTION_ALLAPPSICONTEXTSIZETWOPANELPORTRAIT, result.all_apps_icon_text_sizes[0]);
        result.all_apps_icon_text_sizes[3] = float!(PROFILEDISPLAYOPTION_ALLAPPSICONTEXTSIZETWOPANELLANDSCAPE, result.all_apps_icon_text_sizes[0]);
        result.horizontal_margin[0] = float!(PROFILEDISPLAYOPTION_HORIZONTALMARGIN, 0.0);
        result.horizontal_margin[1] = float!(PROFILEDISPLAYOPTION_HORIZONTALMARGINLANDSCAPE, result.horizontal_margin[0]);
        result.horizontal_margin[3] = float!(PROFILEDISPLAYOPTION_HORIZONTALMARGINTWOPANELLANDSCAPE, result.horizontal_margin[0]);
        result.horizontal_margin[2] = float!(PROFILEDISPLAYOPTION_HORIZONTALMARGINTWOPANELPORTRAIT, result.horizontal_margin[0]);
        result.hotseat_bar_bottom_space[0] = float!(PROFILEDISPLAYOPTION_HOTSEATBARBOTTOMSPACE,
            resources.float(r::HOTSEAT_BAR_BOTTOM_SPACE_DEFAULT)
                .map_err(|error| error.into_callback_failure())?);
        result.hotseat_bar_bottom_space[1] = float!(PROFILEDISPLAYOPTION_HOTSEATBARBOTTOMSPACELANDSCAPE, result.hotseat_bar_bottom_space[0]);
        result.hotseat_bar_bottom_space[3] = float!(PROFILEDISPLAYOPTION_HOTSEATBARBOTTOMSPACETWOPANELLANDSCAPE, result.hotseat_bar_bottom_space[0]);
        result.hotseat_bar_bottom_space[2] = float!(PROFILEDISPLAYOPTION_HOTSEATBARBOTTOMSPACETWOPANELPORTRAIT, result.hotseat_bar_bottom_space[0]);
        result.hotseat_qsb_space[0] = float!(PROFILEDISPLAYOPTION_HOTSEATQSBSPACE,
            resources.float(r::HOTSEAT_QSB_SPACE_DEFAULT)
                .map_err(|error| error.into_callback_failure())?);
        result.hotseat_qsb_space[1] = float!(PROFILEDISPLAYOPTION_HOTSEATQSBSPACELANDSCAPE, result.hotseat_qsb_space[0]);
        result.hotseat_qsb_space[3] = float!(PROFILEDISPLAYOPTION_HOTSEATQSBSPACETWOPANELLANDSCAPE, result.hotseat_qsb_space[0]);
        result.hotseat_qsb_space[2] = float!(PROFILEDISPLAYOPTION_HOTSEATQSBSPACETWOPANELPORTRAIT, result.hotseat_qsb_space[0]);
        result.transient_taskbar_icon_size[0] = float!(PROFILEDISPLAYOPTION_TRANSIENTTASKBARICONSIZE,
            resources.float(r::TASKBAR_ICON_SIZE).map_err(|error| error.into_callback_failure())?);
        result.transient_taskbar_icon_size[1] = float!(PROFILEDISPLAYOPTION_TRANSIENTTASKBARICONSIZELANDSCAPE, result.transient_taskbar_icon_size[0]);
        result.transient_taskbar_icon_size[3] = float!(PROFILEDISPLAYOPTION_TRANSIENTTASKBARICONSIZETWOPANELLANDSCAPE, result.transient_taskbar_icon_size[0]);
        result.transient_taskbar_icon_size[2] = float!(PROFILEDISPLAYOPTION_TRANSIENTTASKBARICONSIZETWOPANELPORTRAIT, result.transient_taskbar_icon_size[0]);
        result.start_align_taskbar[0] = a.get_boolean_classified(r::PROFILEDISPLAYOPTION_STARTALIGNTASKBAR, false)?;
        result.start_align_taskbar[1] = a.get_boolean_classified(r::PROFILEDISPLAYOPTION_STARTALIGNTASKBARLANDSCAPE, result.start_align_taskbar[0])?;
        result.start_align_taskbar[3] = a.get_boolean_classified(r::PROFILEDISPLAYOPTION_STARTALIGNTASKBARTWOPANELLANDSCAPE, result.start_align_taskbar[1])?;
        result.start_align_taskbar[2] = a.get_boolean_classified(r::PROFILEDISPLAYOPTION_STARTALIGNTASKBARTWOPANELPORTRAIT, result.start_align_taskbar[0])?;
        a.recycle_classified()?;
        Ok(result)
    }
    pub fn multiply(&mut self, weight: f32) -> &mut Self {
        for index in 0..COUNT_SIZES {
            self.icon_sizes[index] *= weight;
            self.text_sizes[index] *= weight;
            self.border_spaces[index][0] *= weight;
            self.border_spaces[index][1] *= weight;
            self.min_cell_size[index][0] *= weight;
            self.min_cell_size[index][1] *= weight;
            self.horizontal_margin[index] *= weight;
            self.hotseat_bar_bottom_space[index] *= weight;
            self.hotseat_qsb_space[index] *= weight;
            self.all_apps_cell_size[index][0] *= weight;
            self.all_apps_cell_size[index][1] *= weight;
            self.all_apps_icon_sizes[index] *= weight;
            self.all_apps_icon_text_sizes[index] *= weight;
            self.all_apps_border_spaces[index][0] *= weight;
            self.all_apps_border_spaces[index][1] *= weight;
            self.transient_taskbar_icon_size[index] *= weight;
        }
        self
    }
    pub fn add(&mut self, other: &Self) -> &mut Self {
        for index in 0..COUNT_SIZES {
            self.icon_sizes[index] += other.icon_sizes[index];
            self.text_sizes[index] += other.text_sizes[index];
            self.border_spaces[index][0] += other.border_spaces[index][0];
            self.border_spaces[index][1] += other.border_spaces[index][1];
            self.min_cell_size[index][0] += other.min_cell_size[index][0];
            self.min_cell_size[index][1] += other.min_cell_size[index][1];
            self.horizontal_margin[index] += other.horizontal_margin[index];
            self.hotseat_bar_bottom_space[index] += other.hotseat_bar_bottom_space[index];
            self.hotseat_qsb_space[index] += other.hotseat_qsb_space[index];
            self.all_apps_cell_size[index][0] += other.all_apps_cell_size[index][0];
            self.all_apps_cell_size[index][1] += other.all_apps_cell_size[index][1];
            self.all_apps_icon_sizes[index] += other.all_apps_icon_sizes[index];
            self.all_apps_icon_text_sizes[index] += other.all_apps_icon_text_sizes[index];
            self.all_apps_border_spaces[index][0] += other.all_apps_border_spaces[index][0];
            self.all_apps_border_spaces[index][1] += other.all_apps_border_spaces[index][1];
            self.transient_taskbar_icon_size[index] += other.transient_taskbar_icon_size[index];
            self.start_align_taskbar[index] |= other.start_align_taskbar[index];
        }
        self
    }
}

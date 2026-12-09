// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IDP singleton fields; supported DeviceProfiles point inward to this
//! same APP-owned instance. Complete Application/Activity roots own public escapes.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::device_profile::DeviceProfile;
use crate::util::display_controller::Info;
use native_systemui_shared::listener_list::{ListenerError, ListenerList, Traversal};
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{ClassifiedXmlResourceError, Resources};
use std::sync::{Arc, Mutex, MutexGuard};
mod grid_option;
pub(crate) use grid_option::{DisplayOption, GridOption};

pub const COUNT_SIZES: usize = 4;
pub const INDEX_DEFAULT: usize = 0;
pub const INDEX_LANDSCAPE: usize = 1;
pub const INDEX_TWO_PANEL_PORTRAIT: usize = 2;
pub const INDEX_TWO_PANEL_LANDSCAPE: usize = 3;
pub const TYPE_PHONE: i32 = 0;
pub const TYPE_MULTI_DISPLAY: i32 = 1;
pub const TYPE_TABLET: i32 = 2;

pub trait OnIdpChangeListener: Send + Sync {
    fn original_identity(&self)->Option<u64>{None}
    fn on_idp_changed(&self, model_properties_changed: bool) -> Result<(), CallbackFailure>;
}

fn listener_identity(listener: &Arc<dyn OnIdpChangeListener>) -> u64 {
    listener.original_identity().unwrap_or_else(|| Arc::as_ptr(listener) as *const () as usize as u64)
}

/// Fields published together by the original initGrid invocation. A retained read
/// is an immutable value view, not another grid cache or Display authority.
#[derive(Clone, Default)]
pub struct GridFields {
    pub num_rows: i32,
    pub num_columns: i32,
    pub num_search_container_columns: i32,
    pub num_folder_rows: i32,
    pub num_folder_columns: i32,
    pub icon_size: [f32; COUNT_SIZES],
    pub icon_text_size: [f32; COUNT_SIZES],
    pub icon_bitmap_size: i32,
    pub fill_res_icon_dpi: i32,
    pub device_type: i32,
    pub min_cell_size: [[f32; 2]; COUNT_SIZES],
    pub border_spaces: [[f32; 2]; COUNT_SIZES],
    pub inline_nav_buttons_end_spacing: i32,
    pub folder_style: i32,
    pub cell_style: i32,
    pub horizontal_margin: [f32; COUNT_SIZES],
    pub all_apps_cell_size: [[f32; 2]; COUNT_SIZES],
    pub all_apps_icon_size: [f32; COUNT_SIZES],
    pub all_apps_icon_text_size: [f32; COUNT_SIZES],
    pub all_apps_border_spaces: [[f32; 2]; COUNT_SIZES],
    pub transient_taskbar_icon_size: [f32; COUNT_SIZES],
    pub start_align_taskbar: [bool; COUNT_SIZES],
    pub num_shown_hotseat_icons: i32,
    pub num_database_hotseat_icons: i32,
    pub hotseat_column_span: [i32; COUNT_SIZES],
    pub hotseat_bar_bottom_space: [f32; COUNT_SIZES],
    pub hotseat_qsb_space: [f32; COUNT_SIZES],
    pub num_all_apps_columns: i32,
    pub num_database_all_apps_columns: i32,
    pub all_apps_style: i32,
    pub is_scalable: bool,
    pub device_padding_id: i32,
    pub workspace_specs_id: i32,
    pub db_file: Option<Vec<u16>>,
    pub default_layout_id: i32,
    pub demo_mode_layout_id: i32,
    pub inline_qsb: [bool; COUNT_SIZES],
}

pub struct InvariantDeviceProfile {
    context: native_application_client::InwardApplicationContext,
    fields: Mutex<Arc<GridFields>>,
    supported_profiles: Mutex<Arc<Vec<Arc<DeviceProfile>>>>,
    default_wallpaper_size: Mutex<[i32; 2]>,
    change_listeners: ListenerList<dyn OnIdpChangeListener>,
}
impl InvariantDeviceProfile {
    pub fn new(context: native_application_client::InwardApplicationContext)
        -> Result<Arc<Self>, CallbackFailure> {
        let application = context.rooted()?;
        let original_context = Context::from(&application);
        let supported_profiles = Arc::new(Vec::new());
        let change_listeners = ListenerList::default();
        let this = Arc::new(Self { context: context.clone(), fields: Mutex::new(Arc::new(GridFields::default())),
            supported_profiles: Mutex::new(supported_profiles), default_wallpaper_size: Mutex::new([0, 0]),
            change_listeners });
        let grid = crate::image::class_fields()?.launcher_prefs(&context)?.get(&crate::launcher_prefs::GRID_NAME)?;
        let grid_units = grid.as_deref().map(|name| name.to_utf16_vec());
        let new_grid = this.init_grid(&original_context, grid_units.as_deref())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if Some(new_grid.as_slice()) != grid_units.as_deref() {
            let name = String::from_utf16(&new_grid).map_err(CallbackFailure::new)?;
            crate::image::class_fields()?.launcher_prefs(&context)?.put(&crate::launcher_prefs::GRID_NAME, Some(name))?;
        }
        let after_unlock = this.clone();
        let unlock_context = context.clone();
        crate::image::class_fields()?.locked_user_state(&context)?.run_on_user_unlocked(Box::new(move || {
            crate::model::device_grid_state::DeviceGridState::from_idp(&after_unlock).write_to_prefs(&unlock_context)
        }))?;
        crate::image::class_fields()?.display_controller(&context)?.set_priority_listener(
            Some(Arc::new(IdpDisplayListener(this.clone()))));
        Ok(this)
    }

    fn update_fields(&self, change: impl FnOnce(&mut GridFields)) {
        let mut fields = lock(&self.fields);
        change(Arc::make_mut(&mut *fields));
    }
    fn init_grid(self: &Arc<Self>, context: &Context, grid_name: Option<&[u16]>)
        -> Result<Option<Vec<u16>>, CallbackFailure> {
        let info = crate::image::class_fields()?.display_controller(&self.context)?.get_info()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let device_type = get_device_type(&info,&self.context)?;
        let allow_disabled_grid = crate::image::class_fields()?.launcher_prefs(&self.context)?
            .has(&crate::launcher_prefs::RESTORE_DEVICE)?;
        let resources = context.context_resources().map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let options = get_predefined_device_profiles(context, &resources, grid_name,
            device_type, allow_disabled_grid, &self.context)?;
        let option = inv_dist_weighted_interpolate(&info, options, device_type)?;
        self.init_grid_for_option(context, &info, &option, device_type)?;
        Ok(option.grid.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.name.clone())
    }

    fn init_grid_for_option(self: &Arc<Self>, context: &Context, info: &Arc<Info>,
        option: &DisplayOption, device_type: i32) -> Result<(), CallbackFailure> {
        let metrics = context.context_resources().map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.display_metrics()?;
        let grid = option.grid.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // No native field borrow spans a Framework/Math/Partner/DP call. The
        // original initialized prefix remains published if a later call fails.
        self.update_fields(|fields| {
            fields.num_rows = grid.num_rows; fields.num_columns = grid.num_columns;
            fields.num_search_container_columns = grid.num_search_container_columns;
            fields.db_file = grid.db_file.clone(); fields.default_layout_id = grid.default_layout_id;
            fields.demo_mode_layout_id = grid.demo_mode_layout_id;
            fields.num_folder_rows = grid.num_folder_rows; fields.num_folder_columns = grid.num_folder_columns;
            fields.folder_style = grid.folder_style; fields.cell_style = grid.cell_style;
            fields.is_scalable = grid.is_scalable; fields.device_padding_id = grid.device_padding_id;
            fields.workspace_specs_id = grid.workspace_specs_id; fields.device_type = device_type;
            fields.inline_nav_buttons_end_spacing = grid.inline_nav_buttons_end_spacing;
            fields.icon_size = option.icon_sizes;
        });
        let mut max_icon_size = option.icon_sizes[0];
        for size in option.icon_sizes.iter().skip(1) {
            max_icon_size = native_java_math_sdk::max_float(max_icon_size, *size);
        }
        let bitmap_size = crate::util::resource_utils::px_from_dp(max_icon_size, &metrics);
        self.update_fields(|fields| {
            fields.icon_bitmap_size = bitmap_size; fields.fill_res_icon_dpi = launcher_icon_density(bitmap_size);
            fields.icon_text_size = option.text_sizes; fields.min_cell_size = option.min_cell_size;
            fields.border_spaces = option.border_spaces; fields.horizontal_margin = option.horizontal_margin;
            fields.num_shown_hotseat_icons = grid.num_hotseat_icons;
            fields.num_database_hotseat_icons = if device_type == TYPE_MULTI_DISPLAY {
                grid.num_database_hotseat_icons } else { grid.num_hotseat_icons };
            fields.hotseat_column_span = grid.hotseat_column_span;
            fields.hotseat_bar_bottom_space = option.hotseat_bar_bottom_space;
            fields.hotseat_qsb_space = option.hotseat_qsb_space; fields.all_apps_style = grid.all_apps_style;
            fields.num_all_apps_columns = grid.num_all_apps_columns;
            fields.num_database_all_apps_columns = if device_type == TYPE_MULTI_DISPLAY {
                grid.num_database_all_apps_columns } else { grid.num_all_apps_columns };
            fields.all_apps_cell_size = option.all_apps_cell_size;
            fields.all_apps_border_spaces = option.all_apps_border_spaces;
            fields.all_apps_icon_size = option.all_apps_icon_sizes;
            fields.all_apps_icon_text_size = option.all_apps_icon_text_sizes;
            fields.inline_qsb = grid.inline_qsb; fields.transient_taskbar_icon_size = option.transient_taskbar_icon_size;
            fields.start_align_taskbar = option.start_align_taskbar;
        });
        self.apply_partner_overrides(context, &metrics)?;
        let mut profiles = Vec::new();
        *lock(&self.default_wallpaper_size) = info.current_size;
        let dots = crate::device_profile::DotRendererCache::new();
        for bounds in info.supported_bounds.values() {
            let mut builder = crate::device_profile::Builder::new(context.clone(), Arc::downgrade(self), info.clone());
            builder.set_is_multi_display(device_type == TYPE_MULTI_DISPLAY)
                .set_window_bounds(bounds.clone()).set_dot_renderer_cache(dots.clone());
            let profile = builder.build()?;
            profiles.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            profiles.push(profile);
            let width = bounds.width(); let height = bounds.height();
            {
                let mut size = lock(&self.default_wallpaper_size);
                size[1] = size[1].max(height);
            }
            let parallax = if width.min(height) as f32 / (info.density_dpi() as f32 / 160.0) < 720.0 {
                2.0 } else { wallpaper_travel_ratio(width, height) };
            let width = native_java_math_sdk::round_float(parallax * width as f32);
            {
                let mut size = lock(&self.default_wallpaper_size);
                size[0] = size[0].max(width);
            }
        }
        let published = Arc::new(profiles);
        let retired = std::mem::replace(&mut *lock(&self.supported_profiles), published);
        drop(retired);
        let profiles=self.supported_profiles()?;
        let min_hotseat = profiles.iter().filter(|profile| profile.is_tablet)
            .map(|profile| profile.num_shown_hotseat_icons()).min().unwrap_or(0);
        for profile in profiles.iter().filter(|profile| profile.is_tablet) {
            profile.set_num_shown_hotseat_icons(min_hotseat);
            profile.recalculate_hotseat_width_and_border_space()?;
        }
        Ok(())
    }

    fn apply_partner_overrides(&self, context: &Context,
        metrics: &native_display_metrics_object_client::DisplayMetrics) -> Result<(), CallbackFailure> {
        let Some(partner) = crate::util::partner::Partner::get(context)? else { return Ok(()); };
        let result = (|| {
            let rows = partner.int_value("grid_num_rows", -1)?;
            let columns = partner.int_value("grid_num_columns", -1)?;
            let icon_px = partner.dimen_value("grid_icon_size_dp", -1)?;
            if rows > 0 && columns > 0 {
                self.update_fields(|fields| { fields.num_rows = rows; fields.num_columns = columns; });
            }
            if icon_px > 0.0 {
                let icon_size = icon_px / (metrics.density_dpi() as f32 / 160.0);
                self.update_fields(|fields| fields.icon_size[0] = icon_size);
            }
            Ok::<_, CallbackFailure>(())
        })();
        match result {
            Ok(()) => Ok(()),
            Err(original) if native_throwable_sdk::has_catch_membership(&original,
                native_throwable_sdk::CatchMembership::ResourcesNotFound) => {
                let Some(exception) = native_throwable_sdk::failure_throwable(&original) else { return Err(original); };
                native_log_output::write_failure_throwable(native_log_output::MAIN, 6,
                    &"IDP".to_utf16_vec(),
                    &"Invalid Partner grid resource!".to_utf16_vec(), &exception)?;
                Ok(())
            },
            Err(original) => Err(original),
        }
    }

    fn on_config_changed(self: &Arc<Self>, context: &Context) -> Result<(), CallbackFailure> {
        let before = self.model_state();
        let grid = crate::image::class_fields()?.launcher_prefs(&self.context)?.get(&crate::launcher_prefs::GRID_NAME)?;
        let grid = grid.as_deref().map(|name| name.to_utf16_vec());
        self.init_grid(context, grid.as_deref())?;
        let changed = before != self.model_state();
        // Original ArrayList iterator, not a CopyOnWrite snapshot. Reentrant
        // structural mutation is tracked by the actual registration methods.
        self.notify_changed(changed)
    }
    fn model_state(&self) -> (i32, i32, i32, i32, i32, i32, i32, Option<Vec<u16>>) {
        let fields = self.fields();
        (fields.num_columns, fields.num_rows, fields.num_search_container_columns,
            fields.num_database_hotseat_icons, fields.icon_bitmap_size, fields.fill_res_icon_dpi,
            fields.num_database_all_apps_columns, fields.db_file.clone())
    }
    pub fn add_on_change_listener(&self, listener: Option<Arc<dyn OnIdpChangeListener>>)
        -> Result<(),CallbackFailure> {
        if listener.is_some() && !native_handler_runtime::Looper::is_current_main_thread() {
            return Err(crate::boundary("MAIN declaring-field construction outside its actual owner"));
        }
        let entry = listener.map(|listener| (listener_identity(&listener), listener));
        self.change_listeners.add(entry).map_err(|_| native_throwable_sdk::out_of_memory_failure())
    }
    pub fn remove_on_change_listener(&self, listener: &Option<Arc<dyn OnIdpChangeListener>>)
        -> Result<(),CallbackFailure> {
        self.change_listeners.remove(listener.as_ref().map(listener_identity));
        Ok(())
    }
    fn notify_changed(&self, changed: bool) -> Result<(), CallbackFailure> {
        self.change_listeners.visit(Traversal::FailFast, ListenerError::into_callback_failure, |listener| {
            if !native_handler_runtime::Looper::is_current_main_thread() {
                return Err(crate::boundary("MAIN field value borrowed outside its actual owner"));
            }
            listener.on_idp_changed(changed)
        })
    }
    /// Same original constructor's Application issuer, held inward so the
    /// Application/class-static root does not acquire a reverse strong edge.
    pub fn application_context(&self) -> &native_application_client::InwardApplicationContext {
        &self.context
    }
    /// Read from the same initialized singleton. No business lock is held over
    /// Resources/Binder/UI callbacks; each read keeps the original selected values.
    pub fn fields(&self) -> Arc<GridFields> { lock(&self.fields).clone() }
    pub fn supported_profiles(&self) -> Result<Vec<Arc<DeviceProfile>>,CallbackFailure> {
        let profiles = lock(&self.supported_profiles).clone();
        let mut values = Vec::new();
        values.try_reserve_exact(profiles.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.extend(profiles.iter().cloned());
        Ok(values)
    }
    /// Original Activity-configuration selection from the same supported list.
    pub fn get_device_profile(&self, context: &Context) -> Result<Arc<DeviceProfile>, CallbackFailure> {
        self.get_device_profile_from_resources(&|| context.context_resources()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure))
    }
    /// Same original Context virtual getResources calls, including Activity's
    /// actual override; this getter does not carry a second Resources cache.
    pub fn get_device_profile_from_resources(&self,
        get_resources: &dyn Fn() -> Result<Resources, CallbackFailure>)
        -> Result<Arc<DeviceProfile>, CallbackFailure> {
        let resources = get_resources()?;
        // Java performs the second getResources before reading Configuration.
        let configuration = get_resources()?.configuration()?;
        let screen_width = configuration.screen_width_dp()? as f32 * resources.density()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let screen_height = configuration.screen_height_dp()? as f32 * resources.density()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let rotation = crate::image::class_fields()?.window_manager_proxy(&self.context)?
            .rotation_from_resources(get_resources)?;
        self.best_match(screen_width, screen_height, rotation)
    }
    pub fn best_match(&self, screen_width: f32, screen_height: f32, rotation: i32)
        -> Result<Arc<DeviceProfile>, CallbackFailure> {
        let profiles = self.supported_profiles()?;
        let mut best = profiles.first().cloned()
            .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(
                &"Index: 0, Size: 0".to_utf16_vec())))?;
        let mut min_diff = f32::MAX;
        for profile in profiles {
            let difference = native_java_math_sdk::abs_float(profile.width_px as f32 - screen_width)
                + native_java_math_sdk::abs_float(profile.height_px as f32 - screen_height);
            if difference < min_diff {
                min_diff = difference;
                best = profile;
            } else if difference == min_diff && profile.rotation_hint == rotation {
                best = profile;
            }
        }
        Ok(best)
    }
    pub fn default_wallpaper_size(&self) -> [i32; 2] { *lock(&self.default_wallpaper_size) }
}
struct IdpDisplayListener(Arc<InvariantDeviceProfile>);
impl crate::util::display_controller::DisplayInfoChangeListener for IdpDisplayListener {
    fn on_display_info_changed(&self, context: &Context, _: Arc<Info>, flags: i32)
        -> Result<(), CallbackFailure> {
        use crate::util::display_controller::{CHANGE_DENSITY, CHANGE_NAVIGATION_MODE, CHANGE_SUPPORTED_BOUNDS};
        if flags & (CHANGE_DENSITY | CHANGE_SUPPORTED_BOUNDS | CHANGE_NAVIGATION_MODE) != 0 {
            self.0.on_config_changed(context)?;
        }
        Ok(())
    }
}

fn launcher_icon_density(required_size: i32) -> i32 {
    let mut density = 640;
    for bucket in [120, 160, 213, 240, 320, 480, 640].into_iter().rev() {
        let expected_size = 48.0_f32 * bucket as f32 / 160.0;
        if expected_size >= required_size as f32 { density = bucket; }
    }
    density
}
fn wallpaper_travel_ratio(width: i32, height: i32) -> f32 {
    let aspect_ratio = width as f32 / height as f32;
    let x = (1.5_f32 - 1.2) / (16.0_f32 / 10.0 - 10.0_f32 / 16.0);
    let y = 1.2_f32 - x * (10.0_f32 / 16.0);
    x * aspect_ratio + y
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn get_device_type(info: &Info,context:&native_application_client::InwardApplicationContext) -> Result<i32,CallbackFailure> {
    let types = info.supported_bounds.values().iter().fold(0, |types, bounds|
        types | if info.is_tablet(bounds) { 2 } else { 1 });
    Ok(if types == 3 && crate::config::feature_flags::FeatureFlags::enable_two_panel_home(context)? { TYPE_MULTI_DISPLAY }
    else if types == 2 { TYPE_TABLET }
    else { TYPE_PHONE })
}

/// The same Context.Resources XML parser is advanced by both nested constructors;
/// no reconstructed fragment/parser or textual attribute decoding is involved.
fn get_predefined_device_profiles(context: &Context, resources: &Resources,
    grid_name: Option<&[u16]>, device_type: i32, allow_disabled_grid: bool,
    application: &native_application_client::InwardApplicationContext) -> Result<Vec<Arc<DisplayOption>>, CallbackFailure> {
    let mut profiles = Vec::new();
    let mut parser = resources.xml(crate::r::DEVICE_PROFILES)
        .map_err(|error| error.into_callback_failure())?;
    let parsed = (|| {
        // This getXml result is a fresh XmlBlock.Parser, before its first next:
        // the original parser constructor's getDepth is exactly zero here.
        let initial_depth = 0;
        loop {
            let event = parser.next_event_typed().map_err(xml_read_failure)?;
            if event.event_type == 1 || event.event_type == 3 && event.depth <= initial_depth { break; }
            if event.event_type != 2 || event.name.as_deref() != Some("grid-option") { continue; }
            let grid = GridOption::read(context, &mut parser, application)
                .map_err(ProfileReadFailure::Original)?;
            if !grid.is_enabled(device_type) && !allow_disabled_grid { continue; }
            let display_depth = event.depth;
            loop {
                let event = parser.next_event_typed().map_err(xml_read_failure)?;
                if event.event_type == 1 || event.event_type == 3 && event.depth <= display_depth { break; }
                if event.event_type == 2 && event.name.as_deref() == Some("display-option") {
                    let option=DisplayOption::read(grid.clone(), context, resources, &mut parser)
                        .map_err(ProfileReadFailure::Original)?;
                    profiles.try_reserve(1).map_err(|_| ProfileReadFailure::Original(
                        native_throwable_sdk::out_of_memory_failure()))?;
                    profiles.push(Arc::new(option));
                }
            }
        }
        Ok::<_, ProfileReadFailure>(())
    })();
    // Original try-with-resources closes on normal completion and on every
    // getter/parser failure, before either catch wrapping or profile filtering.
    parser.close();
    parsed.map_err(ProfileReadFailure::into_callback_failure)?;
    let mut filtered = Vec::new();
    if let Some(name) = grid_name.filter(|name| !name.is_empty()) {
        for option in &profiles {
            let grid = option.grid.as_ref().expect("XML display-option has its parent grid");
            if grid.name.as_deref() == Some(name) && (grid.is_enabled(device_type) || allow_disabled_grid) {
                filtered.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                filtered.push(option.clone());
            }
        }
    }
    if filtered.is_empty() {
        for option in profiles.iter().filter(|option| option.can_be_default) {
            filtered.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            filtered.push(option.clone());
        }
    }
    if filtered.is_empty() {
        return Err(native_throwable_sdk::runtime_exception_message(Some(
            &"No display option with canBeDefault=true".to_utf16_vec())));
    }
    Ok(filtered)
}

enum ProfileReadFailure {
    Parser(native_system_resources_client::ResourceReadError),
    Original(CallbackFailure),
}
impl ProfileReadFailure {
    fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Parser(error) => {
                let original = error.into_callback_failure();
                native_throwable_sdk::runtime_exception_declared_cause("java.lang.RuntimeException", &original)
            }
            Self::Original(original) => original,
        }
    }
}
fn xml_read_failure(error: ClassifiedXmlResourceError) -> ProfileReadFailure {
    match error {
        ClassifiedXmlResourceError::Parser(error) => ProfileReadFailure::Parser(error),
        ClassifiedXmlResourceError::Resource(error) => ProfileReadFailure::Original(error.into_callback_failure()),
    }
}

fn inv_dist_weighted_interpolate(info: &Info, mut points: Vec<Arc<DisplayOption>>, device_type: i32)
    -> Result<Arc<DisplayOption>,CallbackFailure> {
    let (mut width_px, mut height_px) = (i32::MAX, i32::MAX);
    for bounds in info.supported_bounds.values() {
        let tablet = info.is_tablet(bounds);
        if tablet && device_type == TYPE_MULTI_DISPLAY {
            width_px = width_px.min(bounds.available_size[0] / 2);
            height_px = height_px.min(bounds.available_size[1]);
        } else if !tablet && bounds.is_landscape() {
            width_px = width_px.min(bounds.available_size[1]);
            height_px = height_px.min(bounds.available_size[0]);
        } else {
            width_px = width_px.min(bounds.available_size[0]);
            height_px = height_px.min(bounds.available_size[1]);
        }
    }
    let width = width_px as f32 / (info.density_dpi as f32 / 160.0);
    let height = height_px as f32 / (info.density_dpi as f32 / 160.0);
    // Java Collections.sort is stable. Distances are nonnegative (including
    // +0/Infinity); NaNs follow finite/infinite values and compare equal.
    points.sort_by(|first, second| {
        native_java_float_sdk::compare(
            dist(width, height, first.min_width_dps, first.min_height_dps),
            dist(width, height, second.min_width_dps, second.min_height_dps),
        ).cmp(&0)
    });
    let closest = points.first().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(0))?;
    if dist(width, height, closest.min_width_dps, closest.min_height_dps) == 0.0 {
        return Ok(closest.clone());
    }
    let mut out = DisplayOption::zero(closest.grid.clone());
    let mut weights = 0.0_f32;
    for point in points.iter().take(3) {
        let d = dist(width, height, point.min_width_dps, point.min_height_dps);
        let weight = if d == 0.0 { f32::INFINITY }
            else { (100000.0 / native_java_math_sdk::pow(f64::from(d), 5.0)) as f32 };
        weights += weight;
        let mut weighted = DisplayOption::zero(None);
        weighted.add(point).multiply(weight);
        out.add(&weighted);
    }
    out.multiply(1.0 / weights);
    for index in 0..COUNT_SIZES {
        out.icon_sizes[index] = native_java_math_sdk::min_float(out.icon_sizes[index], closest.icon_sizes[index]);
    }
    Ok(Arc::new(out))
}
fn dist(x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    // Original float subtraction is performed before widening into Math.hypot.
    native_java_math_sdk::hypot(f64::from(x1 - x0), f64::from(y1 - y0)) as f32
}

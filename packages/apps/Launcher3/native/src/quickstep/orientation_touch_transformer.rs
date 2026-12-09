// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Quickstep swipe regions and the rotation selected for the current gesture.
use super::orientation_rect_f::OrientationRectF;
use crate::util::{display_controller::{Info,NavigationMode},resource_utils,
    window::cached_display_info::CachedDisplayInfo};

use native_geometry_client::RectF;
use native_handler_runtime::CallbackFailure;
use native_motion_event_client::BorrowedMotionEvent;
use native_system_resources_client::Resources;
use std::sync::{Arc,Mutex,MutexGuard};
type Result<T>=std::result::Result<T,CallbackFailure>;
type CornerRadius=Arc<dyn Fn()->Result<f32>+Send+Sync>;
struct State{
    cached_display:CachedDisplayInfo,nav_bar_gestural_height:i32,
    enable_multiple_regions:bool,resources:Resources,last_touched:Option<Arc<OrientationRectF>>,
    active_rotation:i32,mode:NavigationMode,quick_step_starting_rotation:i32,
}
pub struct OrientationTouchTransformer{
    regions:native_hash_map_sdk::ResidentHashMap,
    assistant_left:RectF,assistant_right:RectF,one_handed:RectF,
    nav_bar_larger_gestural_height:i32,contract:CornerRadius,state:Mutex<State>,
}
impl OrientationTouchTransformer{
    pub fn new(resources:Resources,mode:NavigationMode,contract:CornerRadius)->Result<Arc<Self>>{
        // These are the original independent field initializers, before body.
        let regions=native_hash_map_sdk::ResidentHashMap::new()?;
        let assistant_left=RectF::new()?;let assistant_right=RectF::new()?;let one_handed=RectF::new()?;
        let cached_display=CachedDisplayInfo::new([0;2],0,[0;4]);
        let nav_bar_gestural_height=resource_utils::get_navbar_size(resource_utils::NAVBAR_BOTTOM_GESTURE_SIZE,&resources)?;
        let nav_bar_larger_gestural_height=resource_utils::get_dimen_by_name(
            resource_utils::NAVBAR_BOTTOM_GESTURE_LARGER_SIZE,&resources,nav_bar_gestural_height)?;
        Ok(Arc::new(Self{regions,assistant_left,assistant_right,one_handed,nav_bar_larger_gestural_height,
            contract,state:Mutex::new(State{cached_display,nav_bar_gestural_height,enable_multiple_regions:false,
                resources,last_touched:None,active_rotation:0,mode,quick_step_starting_rotation:-1})}))
    }
    fn get(&self,key:&CachedDisplayInfo)->Result<Option<Arc<OrientationRectF>>>{
        self.regions.get_object(Some(&key.hash_map_key()))?.as_ref()
            .map(|value|unsafe{OrientationRectF::from_reference(value.as_reference())}).transpose()
    }
    fn put(&self,key:&CachedDisplayInfo,value:&Arc<OrientationRectF>)->Result<()>{
        drop(unsafe { self.regions.put_object(Some(&key.hash_map_key()), Some(&value.reference()))? });
        Ok(())
    }
    fn new_display(&self,info:&Info)->CachedDisplayInfo{
        // Original two-argument CachedDisplayInfo has an empty cutout.
        CachedDisplayInfo::new(info.current_size,info.rotation,[0;4])
    }
    pub fn create_or_add_touch_region(&self,info:&Info)->Result<()>{
        let cached=self.new_display(info);
        let (starting,multiple)={let mut state=lock(&self.state);state.cached_display=cached.clone();
            (state.quick_step_starting_rotation,state.enable_multiple_regions)};
        if starting>-1&&cached.rotation==starting{return self.reset_swipe_regions(info);}
        if self.get(&cached)?.is_some(){return Ok(());}
        if multiple{self.put(&cached,&self.create_region_for_display(info)?)?;}
        else{self.reset_swipe_regions(info)?;}Ok(())
    }
    pub fn set_navigation_mode(&self,mode:NavigationMode,info:&Info,resources:Resources)->Result<()>{
        {let mut state=lock(&self.state);if state.mode==mode{return Ok(());}state.mode=mode;}
        self.refresh_touch_region(info, resources)
    }

    pub fn set_gestural_height(&self, height: i32, info: &Info, resources: Resources) -> Result<()> {
        {
            let mut state = lock(&self.state);
            if state.nav_bar_gestural_height == height { return Ok(()); }
            state.nav_bar_gestural_height = height;
        }
        self.refresh_touch_region(info, resources)
    }

    fn refresh_touch_region(&self, info: &Info, resources: Resources) -> Result<()> {
        let old = std::mem::replace(&mut lock(&self.state).resources, resources);
        drop(old);
        self.regions.clear_objects()?;
        self.reset_swipe_regions(info)
    }

    fn reset_swipe_regions(&self,info:&Info)->Result<()>{
        let cached=self.new_display(info);lock(&self.state).cached_display=cached.clone();
        let region=match self.get(&cached)?{Some(region)=>region,None=>self.create_region_for_display(info)?};
        self.regions.clear_objects()?;self.put(&cached,&region)?;self.update_assistant_regions(&region)
    }
    pub fn enable_multiple_regions(&self,enable:bool,info:&Info)->Result<()>{
        {let mut state=lock(&self.state);state.enable_multiple_regions=enable&&state.mode!=NavigationMode::TwoButtons;
            if state.enable_multiple_regions{state.quick_step_starting_rotation=info.rotation;}
            else{state.active_rotation=0;state.quick_step_starting_rotation = -1;}}
        self.reset_swipe_regions(info)
    }
    pub fn set_single_active_region(&self,info:&Info)->Result<()>{
        lock(&self.state).active_rotation=info.rotation;
        self.reset_swipe_regions(info)
    }
    fn create_region_for_display(&self,info:&Info)->Result<Arc<OrientationRectF>>{
        let [width,height]=info.current_size;
        let (touch_height,mode,resources)={let state=lock(&self.state);
            (state.nav_bar_gestural_height,state.mode,state.resources.clone())};
        let region=OrientationRectF::new(0.0,0.0,width as f32,height as f32,info.rotation)?;
        let mut bounds=region.rect.fields()?;
        if mode==NavigationMode::NoButton{
            bounds[1]=bounds[3]-touch_height as f32;region.rect.set_fields(bounds)?;
            self.update_assistant_regions(&region)?;
        }else{
            self.assistant_left.set_empty()?;self.assistant_right.set_empty()?;
            let navbar=resource_utils::get_navbar_size(resource_utils::NAVBAR_LANDSCAPE_LEFT_RIGHT_SIZE,&resources)? as f32;
            match info.rotation{1=>bounds[0]=bounds[2]-navbar,3=>bounds[2]=bounds[0]+navbar,
                _=>bounds[1]=bounds[3]-touch_height as f32};region.rect.set_fields(bounds)?;
        }
        self.one_handed.set(0.0,bounds[3]-self.nav_bar_larger_gestural_height as f32,width as f32,height as f32)?;
        Ok(region)
    }
    fn update_assistant_regions(&self,region:&OrientationRectF)->Result<()>{
        let resources=lock(&self.state).resources.clone();
        let navbar=resource_utils::get_navbar_size(resource_utils::NAVBAR_BOTTOM_GESTURE_SIZE,&resources)?;
        let assistant_width=resources.dimension(crate::r::DIMEN_GESTURES_ASSISTANT_WIDTH)
            .map_err(|error|error.into_callback_failure())? as f32;
        let corner=(self.contract)()?;
        // Math.max(float,float) propagates NaN, unlike Rust's f32::max.
        let height=if corner.is_nan(){corner}else{(navbar as f32).max(corner)};
        let [_,_,right,bottom]=region.rect.fields()?;
        // Original order: both bottom, both top, then each side's left/right.
        let mut left=self.assistant_left.fields()?;let mut right_region=self.assistant_right.fields()?;
        right_region[3]=bottom;self.assistant_right.set_fields(right_region)?;left[3]=bottom;self.assistant_left.set_fields(left)?;
        right_region[1]=bottom-height;self.assistant_right.set_fields(right_region)?;left[1]=bottom-height;self.assistant_left.set_fields(left)?;
        left[0]=0.0;left[2]=assistant_width;self.assistant_left.set_fields(left)?;
        right_region[2]=right;right_region[0]=right-assistant_width;self.assistant_right.set_fields(right_region)
    }
    pub fn current_active_rotation(&self)->i32{lock(&self.state).active_rotation}
    pub fn quick_step_starting_rotation(&self)->i32{lock(&self.state).quick_step_starting_rotation}

    pub(super) fn begin_swipe(&self, event: BorrowedMotionEvent<'_>) -> Result<Option<i32>> {
        let (display, multiple) = {
            let state = lock(&self.state);
            (state.cached_display.clone(), state.enable_multiple_regions)
        };
        // Display updates and gesture dispatch run on the same Launcher main
        // Looper. The iterator retires before the selected region changes the map.
        let entries = unsafe { self.regions.object_entries_serialized()? };
        for (_, value) in entries {
            let Some(value) = value else { continue; };
            let region = unsafe { OrientationRectF::from_reference(value.as_reference())? };
            if !region.apply_from_rotation(event, display.rotation, false)? { continue; }
            let active = region.rotation();
            let keep_current = multiple && display.rotation == active;
            {
                let mut state = lock(&self.state);
                state.active_rotation = active;
                state.last_touched = Some(region.clone());
                if keep_current { state.quick_step_starting_rotation = active; }
            }
            if keep_current {
                self.regions.clear_objects()?;
                self.put(&display, &region)?;
                self.update_assistant_regions(&region)?;
            }
            return Ok(Some(active));
        }
        Ok(None)
    }

    pub(super) fn transform_swipe(&self, event: BorrowedMotionEvent<'_>, surface_rotation: bool)
        -> Result<()> {
        let (region, display_rotation) = {
            let state = lock(&self.state);
            (state.last_touched.clone(), state.cached_display.rotation)
        };
        if let Some(region) = region {
            let rotation = if surface_rotation { event.surface_rotation()? } else { display_rotation };
            region.apply_from_rotation(event, rotation, true)?;
        }
        Ok(())
    }

    pub(super) fn active_region_contains(&self, x: f32, y: f32) -> Result<bool> {
        let region = lock(&self.state).last_touched.clone();
        region.map_or(Ok(false), |region| region.contains(x, y))
    }

    pub(super) fn end_swipe(&self) {
        let previous = lock(&self.state).last_touched.take();
        drop(previous);
    }
}
fn lock<T>(value:&Mutex<T>)->MutexGuard<'_,T>{value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)}

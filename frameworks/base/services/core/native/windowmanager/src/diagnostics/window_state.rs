// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/WindowState.java
// Copyright (C) 2011 The Android Open Source Project

//! Original WindowState.dump body, on the same Window and Global monitor.
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::window_manager::wms_instance::anr_diagnostics::{print,print_str,line,line_str,line_prefix_str};
use native_framework::native_fast_print_writer::FastPrintWriter;

fn labelled_line(writer:&FastPrintWriter<'_>,prefix:&[u16],label:&str,value:&[u16])->Result<(),CallbackFailure>{
    let mut text=prefix.to_vec();text.extend(label.encode_utf16());text.extend_from_slice(value);line(writer,&text)
}

impl WindowState {
    /// Original full diagnostic output. A field loan never spans a foreign
    /// formatter, writer, error factory, callback or final escaping reference drop.
    pub(in crate::window_manager) fn dump_anr(&self,writer:&FastPrintWriter<'_>,prefix:&[u16],dump_all:bool)->Result<(),CallbackFailure>{
        macro_rules! field {($member:ident)=>{{let value={let storage=self.fields.lock();
            storage.as_ref().map(|fields|fields.$member)};value.ok_or_else(native_throwable_sdk::null_pointer_failure)?}};}
        macro_rules! cloned {($member:ident)=>{{let value={let storage=self.fields.lock();
            storage.as_ref().map(|fields|fields.$member.clone())};value.ok_or_else(native_throwable_sdk::null_pointer_failure)?}};}
        macro_rules! first {($label:expr)=>{{print(writer,prefix)?;print_str(writer,$label)?;}};}
        macro_rules! scalar {($value:expr)=>{print_str(writer,&($value).to_string())?};}
        let display=self.display()?.map_or(-1,|display|display.display_id_for_root());
        let mut text=prefix.to_vec();text.extend(format!("mDisplayId={display}").encode_utf16());print(writer,&text)?;
        if self.root_task_id_for_anr()?.is_some(){let id=self.root_task_id_for_anr()?.unwrap_or(-1);print_str(writer,&format!(" rootTaskId={id}"))?;}
        let mut text=format!(" mSession={} mClient=",self.session.anr_description()).to_utf16_vec();
        text.extend(crate::window_manager::window_token::window_binder_diagnostic_text(&self.client)?);line(writer,&text)?;
        let mut text=prefix.to_vec();text.extend(format!("mOwnerUid={} showForAllUsers={} package=",self.owner_uid,self.show_for_all_users()).encode_utf16());
        let package=self.attributes.package_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match package{Some(package)=>text.extend_from_slice(package.as_ref()),None=>text.extend("null".encode_utf16()),}
        text.extend(" appop=".encode_utf16());
        let op=native_framework::native_appops_framework_metadata::op_to_debug_name(self.app_op)
            .map_err(|length|native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &format!("length={length}; index={}",self.app_op).to_utf16_vec())))?;text.extend(op.encode_utf16());line(writer,&text)?;
        labelled_line(writer,prefix,"mAttrs=",&self.attributes.diagnostic_text(prefix)?)?;
        line_prefix_str(writer,prefix,&format!("Requested w={} h={} mLayoutSeq={}",field!(requested_width),field!(requested_height),field!(layout_seq)))?;
        if field!(requested_width)!=field!(last_requested_width)||field!(requested_height)!=field!(last_requested_height){
            line_prefix_str(writer,prefix,&format!("LastRequested w={} h={}",field!(last_requested_width),field!(last_requested_height)))?;
        }
        if self.is_child_window.load(Ordering::Relaxed)||self.layout_attached.load(Ordering::Relaxed){
            let mut text=prefix.to_vec();text.extend("mParentWindow=".encode_utf16());
            match self.parent_window(){Some(parent)=>text.extend(parent.diagnostic_string()),None=>text.extend("null".encode_utf16()),}
            text.extend(format!(" mLayoutAttached={}",self.layout_attached.load(Ordering::Relaxed)).encode_utf16());line(writer,&text)?;
        }
        if self.is_im_window.load(Ordering::Relaxed)||self.is_wallpaper.load(Ordering::Relaxed)||self.is_floating_layer.load(Ordering::Relaxed){
            line_prefix_str(writer,prefix,&format!("mIsImWindow={} mIsWallpaper={} mIsFloatingLayer={}",self.is_im_window.load(Ordering::Relaxed),
                self.is_wallpaper.load(Ordering::Relaxed),self.is_floating_layer.load(Ordering::Relaxed)))?;
        }
        if dump_all{first!("mBaseLayer=");scalar!(self.base_layer.load(Ordering::Relaxed));print_str(writer," mSubLayer=")?;scalar!(self.sub_layer.load(Ordering::Relaxed));}
        if dump_all{
            let token=self.token.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            labelled_line(writer,prefix,"mToken=",&token.name_utf16()?)?;
            if let Some(activity)=self.activity_record()?{
                line_prefix_str(writer,prefix,&format!("mActivityRecord={}",activity.diagnostic_string()?))?;
                let mut text=prefix.to_vec();text.extend(format!("drawnStateEvaluated={}",self.drawn_state_evaluated()).encode_utf16());print(writer,&text)?;
                line_str(writer,&format!("mightAffectAllDrawn={}",self.might_affect_all_drawn()?))?;
            }
            line_prefix_str(writer,prefix,&format!("mViewVisibility=0x{:x} mHaveFrame={} mObscured={}",self.view_visibility.load(Ordering::Relaxed),field!(have_frame),field!(obscured)))?;
            if self.disable_flags.load(Ordering::Relaxed)!=0{
                line_prefix_str(writer,prefix,&format!("mDisableFlags={}",native_framework::native_view_debug::flags_to_string(
                    native_framework::native_view_debug::FlagField::ViewSystemUiVisibility,self.disable_flags.load(Ordering::Relaxed))))?;
            }
        }
        if !self.visible_by_policy()||!field!(legacy_policy_visibility_after_animation)||!field!(app_op_visibility)||self.is_parent_window_hidden()
            ||field!(permanently_hidden)||field!(force_hide_non_system_overlay_window)||field!(hidden_while_suspended){
            line_prefix_str(writer,prefix,&format!("mPolicyVisibility={} mLegacyPolicyVisibilityAfterAnim={} mAppOpVisibility={} parentHidden={} mPermanentlyHidden={} mHiddenWhileSuspended={} mForceHideNonSystemOverlayWindow={}",
                self.visible_by_policy(),field!(legacy_policy_visibility_after_animation),field!(app_op_visibility),self.is_parent_window_hidden(),field!(permanently_hidden),field!(hidden_while_suspended),field!(force_hide_non_system_overlay_window)))?;
        }
        if !field!(relayout_called)||field!(layout_needed){line_prefix_str(writer,prefix,&format!("mRelayoutCalled={} mLayoutNeeded={}",field!(relayout_called),field!(layout_needed)))?;}
        if dump_all{
            line_prefix_str(writer,prefix,&format!("mGivenContentInsets={} mGivenVisibleInsets={}",field!(given_content_insets).to_short_string_native(),field!(given_visible_insets).to_short_string_native()))?;
            if field!(touchable_insets)!=0||field!(given_insets_pending){
                line_prefix_str(writer,prefix,&format!("mTouchableInsets={} mGivenInsetsPending={}",field!(touchable_insets),field!(given_insets_pending)))?;
                let mut region=Region::new();self.touchable_region(&mut region)?;
                let units=region.diagnostic_buffer().into_units()?.unwrap_or_else(||"null".to_utf16_vec());
                labelled_line(writer,prefix,"touchable region=",&units)?;
            }
            let configuration={let storage=self.fields.lock();
                storage.as_ref().map(|fields|fields.container.full_configuration_reference())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            labelled_line(writer,prefix,"mFullConfiguration=",&configuration.diagnostic_text()?)?;
            labelled_line(writer,prefix,"mLastReportedConfiguration=",&cloned!(last_reported_configuration).merged_reference().diagnostic_text()?)?;
        }
        line_prefix_str(writer,prefix,&format!("mHasSurface={} isReadyForDisplay()={} mWindowRemovalAllowed={}",field!(has_surface),self.is_ready_for_display()?,field!(removal_allowed)))?;
        if f32::from_bits(self.inv_global_scale.load(Ordering::Relaxed))!=1.0{
            let frame={let storage=self.fields.lock();
                storage.as_ref().map(|fields|fields.window_frames.compat_frame)}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            line_prefix_str(writer,prefix,&format!("mCompatFrame={}",frame.to_short_string_native()))?;
        }
        if dump_all{
            let values={let storage=self.fields.lock();storage.as_ref().map(|fields|{
                let frames=&fields.window_frames;(frames.parent_frame,frames.display_frame,frames.frame,frames.last_frame,frames.has_insets_changed())})}
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            line_prefix_str(writer,prefix,&format!("Frames: parent={} display={} frame={} last={} insetsChanged={}",values.0.to_short_string_native(),values.1.to_short_string_native(),values.2.to_short_string_native(),values.3.to_short_string_native(),values.4))?;
            let surface=*self.attributes.surface_insets.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            line_prefix_str(writer,prefix,&format!(" surface={}",surface.to_short_string_native()))?;
        }
        crate::window_manager::display_area::dump_token_container_anr(writer,prefix,&mut|visit|{
            let mut storage=self.fields.lock();
            if storage.is_none(){drop(storage);return Err(native_throwable_sdk::null_pointer_failure());}
            visit(&mut storage.as_mut().expect("checked original WindowState superclass").container);Ok(())
        })?;
        let animator=self.animator.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let animator=animator.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut text=prefix.to_vec();text.extend(animator.anr_description()?);text.push(58);line(writer,&text)?;
        let mut inner=prefix.to_vec();inner.extend([32,32]);animator.dump_anr(writer,&inner,dump_all)?;
        if field!(animating_exit)||field!(remove_on_exit)||field!(destroying)||field!(removed){
            line_prefix_str(writer,prefix,&format!("mAnimatingExit={} mRemoveOnExit={} mDestroying={} mRemoved={}",field!(animating_exit),field!(remove_on_exit),field!(destroying),field!(removed)))?;
        }
        if self.orientation_changing()?||field!(app_freezing){
            let changing=field!(orientation_changing);
            let last=cloned!(last_reported_configuration).merged_reference().with_fields_mut(|configuration|configuration.orientation);
            let current={let storage=self.fields.lock();
                storage.as_ref().map(|fields|fields.container.full_configuration_reference())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            line_prefix_str(writer,prefix,&format!("mOrientationChanging={} configOrientationChanging={} mAppFreezing={}",changing,
                last!=current.with_fields_mut(|configuration|configuration.orientation),field!(app_freezing)))?;
        }
        if field!(last_freeze_duration)!=0{
            first!("mLastFreezeDuration=");let mut units=Vec::new();native_framework::native_time_utils::append_duration(i64::from(field!(last_freeze_duration)),&mut units)?;line(writer,&units)?;
        }
        let mut text=prefix.to_vec();text.extend(format!("mForceSeamlesslyRotate={} seamlesslyRotate: pending=",self.force_seamlessly_rotate).encode_utf16());print(writer,&text)?;
        if cloned!(pending_seamless_rotate).is_some(){return Err(crate::window_manager::display_area::ordering_failure("actual SeamlessRotator.dump formatter is not paired"));}
        print_str(writer,"null")?;
        if field!(x_offset)!=0||field!(y_offset)!=0{line_prefix_str(writer,prefix,&format!("mXOffset={} mYOffset={}",field!(x_offset),field!(y_offset)))?;}
        if field!(h_scale)!=1.0||field!(v_scale)!=1.0{line_prefix_str(writer,prefix,&format!("mHScale={} mVScale={}",native_float_client::to_string(field!(h_scale)),native_float_client::to_string(field!(v_scale))))?;}
        if field!(wallpaper_x)!=-1.0||field!(wallpaper_y)!=-1.0{line_prefix_str(writer,prefix,&format!("mWallpaperX={} mWallpaperY={}",native_float_client::to_string(field!(wallpaper_x)),native_float_client::to_string(field!(wallpaper_y))))?;}
        if field!(wallpaper_x_step)!=-1.0||field!(wallpaper_y_step)!=-1.0{line_prefix_str(writer,prefix,&format!("mWallpaperXStep={} mWallpaperYStep={}",native_float_client::to_string(field!(wallpaper_x_step)),native_float_client::to_string(field!(wallpaper_y_step))))?;}
        if field!(wallpaper_zoom_out)!=-1.0{line_prefix_str(writer,prefix,&format!("mWallpaperZoomOut={}",native_float_client::to_string(field!(wallpaper_zoom_out))))?;}
        if field!(wallpaper_display_offset_x)!=i32::MIN||field!(wallpaper_display_offset_y)!=i32::MIN{line_prefix_str(writer,prefix,&format!("mWallpaperDisplayOffsetX={} mWallpaperDisplayOffsetY={}",field!(wallpaper_display_offset_x),field!(wallpaper_display_offset_y)))?;}
        if self.draw_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some(){return Err(crate::window_manager::display_area::ordering_failure("actual PowerWakeLock.toString reader is not paired"));}
        if field!(drag_resizing){line_prefix_str(writer,prefix,&format!("isDragResizing={}",field!(drag_resizing)))?;}
        if self.compute_drag_resizing()?{line_prefix_str(writer,prefix,&format!("computeDragResizing={}",self.compute_drag_resizing()?))?;}
        line_prefix_str(writer,prefix,&format!("isOnScreen={}",self.is_on_screen()?))?;
        line_prefix_str(writer,prefix,&format!("isVisible={}",self.is_visible()))?;
        let mut text=prefix.to_vec();text.extend("keepClearAreas: restricted=".encode_utf16());
        text.extend(Self::rect_list_text_for_anr(cloned!(keep_clear_areas).as_slice()));text.extend(", unrestricted=".encode_utf16());
        text.extend(Self::rect_list_text_for_anr(cloned!(unrestricted_keep_clear_areas).as_slice()));line(writer,&text)?;
        if dump_all&&self.requested_visible_types.load(Ordering::Relaxed)!=!8{
            line_prefix_str(writer,prefix,&format!("Requested non-default-visibility types: {}",native_framework::native_window_insets::types_to_string(self.requested_visible_types.load(Ordering::Relaxed)^!8)))?;
        }
        line_prefix_str(writer,prefix,&format!("mPrepareSyncSeqId={}",field!(prepare_sync_seq_id)))
    }
    fn root_task_id_for_anr(&self)->Result<Option<i32>,CallbackFailure>{
        if let Some(activity)=self.activity_record()?{if let Some(task)=activity.task_for_info().map_err(crate::window_manager::display_area::ordering_failure)?{
            return task.root_task_for_launch_ticks().map(|task|Some(task.task_id_for_launch())).map_err(crate::window_manager::display_area::ordering_failure);
        }}
        if self.window_type()>=2000{if let Some(display)=self.display()?{return Ok(display.default_task_display_area().map_err(crate::window_manager::display_area::ordering_failure)?.get_root_home_task().map(|task|task.task_id()));}}
        Ok(None)
    }
    fn rect_list_text_for_anr(rects:&[Option<Arc<Mutex<Rect>>>])->Vec<u16>{
        let mut text=vec![91];for(index,rect)in rects.iter().enumerate(){if index!=0{text.extend([44,32]);}
            match rect{Some(rect)=>{let rect=*rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner);text.extend(rect.to_string_native().encode_utf16());},None=>text.extend("null".encode_utf16()),}
        }text.push(93);text
    }
}

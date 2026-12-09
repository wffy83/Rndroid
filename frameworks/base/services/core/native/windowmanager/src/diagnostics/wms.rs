// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WMS saveANRStateLocked text and H38 lifetime, on the same Global lock.
#[cfg(native_services_image)]
use native_framework::native_system;
#[cfg(not(native_services_image))]
use native_core_oj::native_system_sdk as native_system;

#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use binder::StatusCode;
use native_framework::native_fast_print_writer::{FastPrintWriter, StringWriter};
use crate::native_activity_task_manager::ActivityTaskSyncMember;
use std::{ffi::CStr, fs::File, io::Write};

fn output(completion: native_framework::native_fast_print_writer::CallResult) -> Result<(),CallbackFailure> {
    use native_framework::native_fast_print_writer::CallResult;
    match completion { CallResult::Complete=>Ok(()),
        failure=>Err(native_framework::native_throwable_sdk::callback_failure_from_print_completion(failure)) }
}
pub(in crate::window_manager) fn print(writer:&FastPrintWriter<'_>,units:&[u16])->Result<(),CallbackFailure>{
    output(native_framework::native_fast_print_writer::write_units(writer, units))
}
pub(in crate::window_manager) fn line(writer:&FastPrintWriter<'_>,units:&[u16])->Result<(),CallbackFailure>{
    output(native_framework::native_fast_print_writer::write_line(writer, units))
}
pub(in crate::window_manager) fn print_str(writer:&FastPrintWriter<'_>,value:&str)->Result<(),CallbackFailure>{
    print(writer,&value.to_utf16_vec())
}
pub(in crate::window_manager) fn line_str(writer:&FastPrintWriter<'_>,value:&str)->Result<(),CallbackFailure>{
    line(writer,&value.to_utf16_vec())
}
pub(in crate::window_manager) fn line_prefix(writer:&FastPrintWriter<'_>,prefix:&[u16],value:&[u16])
    ->Result<(),CallbackFailure>{
    let mut text=prefix.to_vec();text.extend_from_slice(value);line(writer,&text)
}
pub(in crate::window_manager) fn line_prefix_str(writer:&FastPrintWriter<'_>,prefix:&[u16],value:&str)
    ->Result<(),CallbackFailure>{line_prefix(writer,prefix,&value.to_utf16_vec())}

enum WindowSelection<'a> { Title(&'a [u16]), Identity(i32), Visible }

impl WindowSelection<'_> {
    fn matches(&self, window: &crate::window_manager::window_state::WindowStateReference) -> bool {
        match self {
            Self::Title(title) => title.is_empty()
                || window.attributes.get_title().windows(title.len()).any(|part| part == *title),
            Self::Identity(identity) => window.sync_identity_hash() == *identity,
            Self::Visible => window.is_visible(),
        }
    }
}

impl WindowManagerService {
    /// The text window-list command on the original IWindowManager dump transaction.
    pub(in crate::window_manager) fn dump_windows_to_binder(
        &self,
        mut file: &File,
        args: &[&CStr],
    ) -> Result<(), StatusCode> {
        let context = self.context_for_display_content().map_err(|_| StatusCode::NO_INIT)?;
        if context.check_calling_or_self_permission("android.permission.DUMP")
            .map_err(|_| StatusCode::FAILED_TRANSACTION)? != 0
        {
            let pid = binder::ThreadState::get_calling_pid();
            let uid = binder::ThreadState::get_calling_uid();
            return writeln!(file, "Permission Denial: can't dump WindowManager from from pid={pid}, uid={uid} due to missing android.permission.DUMP permission")
                .map_err(|_| StatusCode::FAILED_TRANSACTION);
        }

        let mut options_and_command = args.iter().map(|arg| arg.to_bytes());
        let command = options_and_command.find(|arg| *arg != b"-a").ok_or(StatusCode::INVALID_OPERATION)?;
        if command.starts_with(b"-") || options_and_command.any(|arg| matches!(arg, b"--proto" | b"--dump-priority")) {
            return Err(StatusCode::INVALID_OPERATION);
        }

        let buffer = StringWriter::new().ok_or(StatusCode::NO_MEMORY)?;
        let writer = FastPrintWriter::new(&buffer, false, 1024)
            .map_err(|_| StatusCode::NO_MEMORY)?;
        let lock = self.global_lock_for_animator().map_err(|_| StatusCode::NO_INIT)?;
        let dump = lock.with_lock(|| {
            match command {
                b"windows" | b"w" | b"all" => {
                    line_str(&writer, "WINDOW MANAGER WINDOWS (dumpsys window windows)")?;
                    self.dump_windows_no_header_locked(&writer)
                }
                b"lastanr" | b"l" => self.dump_last_anr_locked(&writer),
                b"displays" | b"d" => self.dump_anr_displays(&writer),
                name => self.dump_named_windows(&writer, &String::from_utf8_lossy(name)),
            }
        });
        // The caller's pipe may block. Only the in-memory snapshot is written under the WM lock.
        output(writer.flush()).map_err(|_| StatusCode::FAILED_TRANSACTION)?;
        let text = buffer.snapshot().ok_or(StatusCode::NO_MEMORY)?;
        file.write_all(String::from_utf16_lossy(text.as_ref()).as_bytes())
            .map_err(|_| StatusCode::FAILED_TRANSACTION)?;
        if let Err(failure) = dump {
            writeln!(file, "WindowManager dump failed: {failure}")
                .map_err(|_| StatusCode::FAILED_TRANSACTION)?;
            return Err(StatusCode::FAILED_TRANSACTION);
        }
        Ok(())
    }

    fn dump_named_windows(&self, writer: &FastPrintWriter<'_>, name: &str)
        -> Result<(), CallbackFailure> {
        let units = name.to_utf16_vec();
        let selection = if name == "visible" { WindowSelection::Visible }
        else if let Ok(value) = native_core_oj::native_integer_sdk_owner::parse_int_radix(Some(&units), 16) {
            WindowSelection::Identity(value)
        } else { WindowSelection::Title(&units) };
        let root = self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
        let mut started = false;
        root.dump_selected_window_rows(writer, |window| {
            if !selection.matches(window) { return Ok(false); }
            if !started {
                line_str(writer, "WINDOW MANAGER WINDOWS (dumpsys window windows)")?;
                started = true;
            }
            Ok(true)
        })?;
        if !started {
            line_str(writer, &format!("Bad window command, or no windows match: {name}"))?;
            line_str(writer, "Use -h for help.")?;
        }
        Ok(())
    }

    fn dump_last_anr_locked(&self, writer: &FastPrintWriter<'_>) -> Result<(), CallbackFailure> {
        line_str(writer, "WINDOW MANAGER LAST ANR (dumpsys window lastanr)")?;
        let snapshot = self.last_anr_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        match snapshot {
            Some(snapshot) => line(writer, snapshot.as_ref().as_ref()),
            None => line_str(writer, "  <no ANR has occurred since boot>"),
        }
    }

    /// Original saveANRStateLocked. The actual AnrController caller holds this
    /// same WMS/ATMS Global lock through the entire WMS then ATMS sequence.
    pub(in crate::window_manager) fn save_anr_state_locked(self:&Arc<Self>,activity:Option<&Arc<crate::window_manager::activity_record::ActivityRecord>>,
        window:Option<&crate::window_manager::window_state::WindowStateReference>,reason:Option<&[u16]>)->Result<(),CallbackFailure>{
        let string=StringWriter::new().ok_or_else(native_framework::native_throwable_sdk::out_of_memory_failure)?;
        let writer=FastPrintWriter::new(&string,false,1024).map_err(native_framework::native_throwable_sdk::callback_failure_from_print_completion)?;
        let mut date=native_core_oj::native_simple_date_format_numeric::PatternFormat::default_date_time()?;
        let now=native_system::current_time_millis();
        let date=date.format(now)?;
        line_prefix(&writer,&"  ANR time: ".to_utf16_vec(),&date)?;
        if let Some(activity)=activity{let name=activity.anr_dump_string_name();
            let mut text:Vec<u16>="  Application at fault: ".to_utf16_vec();text.extend(name);line(&writer,&text)?;}
        if let Some(window)=window{let title=window.attributes.get_title();
            let mut text:Vec<u16>="  Window at fault: ".to_utf16_vec();text.extend(title);line(&writer,&text)?;}
        if let Some(reason)=reason{line_prefix(&writer,&"  Reason: ".to_utf16_vec(),reason)?;}
        let dumped = (|| {
            self.dump_null_focus_history(&writer)?;
            line(&writer, &[])?;
            self.dump_windows_no_header_locked(&writer)?;
            line(&writer, &[])?;
            line_str(&writer, "Last ANR continued")?;
            self.dump_anr_displays(&writer)
        })();
        if let Err(failure) = &dumped {
            line_str(&writer, &format!("  WindowManager ANR dump incomplete: {failure}"))?;
        }
        // FastPrintWriter.close's concrete StringWriter branch is flush then
        // StringWriter.close (a true no-op); Native Drop never flushes on failure.
        output(writer.flush())?;
        let snapshot=Arc::new(string.snapshot().ok_or_else(native_framework::native_throwable_sdk::out_of_memory_failure)?);
        let retired=std::mem::replace(&mut *self.last_anr_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner),Some(snapshot));
        drop(retired);
        self.handler.remove_messages(38);
        // Same original H/queue, with its escaping enclosing source retained
        // independently of the event's moved owner through release RETURN.
        let roots:Arc<WindowManagerService>=self.clone();
        let rooted=unsafe{Handler::from_owned_native_handle(
            native_framework::native_handler_runtime_owner::handler_with_source_lease(
                self.handler.clone().into_owned_native_handle(),
                native_framework::native_application_abi::SourceLease::Rust(roots.clone())))};
        let dispatcher=Arc::new(WmsHandlerDispatcher::with_source(Arc::downgrade(self),roots.clone()));
        let reset = match rooted.typed(dispatcher).send_delayed(WmsMessage::ResetAnrState{owner:self.clone()},7_200_000,
            MessageOptions{what:38,..MessageOptions::default()}){
            Ok(())|Err(HandlerError::QueueClosed)=>Ok(()),
            Err(HandlerError::CallbackFailed(failure))=>Err(failure),
            Err(error)=>Err(CallbackFailure::new(error)),
        };
        dumped.and(reset)
    }
    fn dump_null_focus_history(&self,writer:&FastPrintWriter<'_>)->Result<(),CallbackFailure>{
        let root=self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
        root.dump_null_focus_history(writer)
    }
    pub(in crate::window_manager) fn handle_reset_anr_state(&self)->Result<(),CallbackFailure>{
        self.global_lock_for_animator()?.with_lock(||{
            let retired=self.last_anr_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();drop(retired);
            self.activity_task_manager_for_display_window_settings().map_err(native_framework::native_handler_runtime::callback_failure_from_io)?.reset_anr_state_locked();
            Ok(())
        })
    }
}

fn dump_window_list(writer:&FastPrintWriter<'_>,windows:&Mutex<Vec<crate::window_manager::window_state::WindowStateReference>>,
    header:&str,row_prefix:&str)->Result<(),CallbackFailure>{
    if windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty(){return Ok(());}
    line(writer,&[])?;line_str(writer,header)?;
    let count=windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
    for index in (0..count).rev(){let window={windows.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned()};
        let window=window.ok_or_else(native_framework::native_throwable_sdk::index_out_of_bounds_failure)?;
        print_str(writer,row_prefix)?;print_str(writer,&index.to_string())?;print_str(writer," ")?;print(writer,&window.window.diagnostic_string())?;
        line_str(writer,":")?;window.window.dump_anr(writer,&[32,32,32,32],true)?;
    }Ok(())
}
fn freeze_source_text(source:&Arc<dyn std::any::Any+Send+Sync>)->Result<Vec<u16>,CallbackFailure>{
    if let Some(text)=source.downcast_ref::<&'static str>(){return Ok(text.to_utf16_vec());}
    if let Some(text)=source.downcast_ref::<String>(){return Ok(text.to_utf16_vec());}
    if let Some(window)=source.downcast_ref::<crate::window_manager::window_state::WindowStateReference>(){return Ok(window.window.diagnostic_string());}
    if let Some(window)=source.downcast_ref::<crate::window_manager::window_state::WindowState>(){return Ok(window.diagnostic_string());}
    Err(crate::window_manager::display_area::ordering_failure("Actual mLastFinishedFreezeSource object's toString is not paired"))
}
impl WindowManagerService{
    fn dump_windows_no_header_locked(&self,writer:&FastPrintWriter<'_>)->Result<(),CallbackFailure>{
        let root=self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
        root.dump_window_rows_for_anr(writer)?;
        dump_window_list(writer,&self.hiding_non_system_overlay_windows,"  Hiding System Alert Windows:","  #")?;
        dump_window_list(writer,&self.force_removes,"  Windows force removing:","  Removing #")?;
        dump_window_list(writer,&self.destroy_surface_windows,"  Windows waiting to destroy their surface:","  Destroy #")?;
        dump_window_list(writer,&self.resizing_windows,"  Windows waiting to resize:","  Resizing #")?;
        if !self.waiting_for_drawn_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty(){
            line(writer,&[])?;line_str(writer,"  Clients waiting for these windows to be drawn:")?;
            let count=self.waiting_for_drawn_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
            for index in 0..count{
                let container={let callbacks=self.waiting_for_drawn_callbacks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);callbacks.get(index).map(|row|row.container.clone())};
                let container=container.ok_or_else(native_framework::native_throwable_sdk::index_out_of_bounds_failure)?;
                print_str(writer,"  WindowContainer ")?;line(writer,&container.name_for_anr()?)?;
                let count=container.with_state(|state|state.windows.len())?;
                for index in (0..count).rev(){let window=container.with_state(|state|state.windows.get(index).cloned())?
                    .ok_or_else(native_framework::native_throwable_sdk::index_out_of_bounds_failure)?;
                    print_str(writer,"  Waiting #")?;print_str(writer,&index.to_string())?;print_str(writer," ")?;print(writer,&window.diagnostic_string())?;
                }
            }
        }
        line(writer,&[])?;print_str(writer,"  mGlobalConfiguration=")?;line(writer,&root.global_configuration_reference_for_anr()?.diagnostic_text()?)?;
        print_str(writer,"  mHasPermanentDpad=")?;line_str(writer,&self.has_permanent_dpad_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?.to_string())?;
        root.dump_top_focused_display_for_anr(writer)?;
        root.for_all_displays_anr(&mut|display|display.dump_ime_targets_for_anr(writer))?;
        print_str(writer,"  mBlurEnabled=")?;line_str(writer,&self.blur_enabled_for_window()?.to_string())?;
        print_str(writer,"  mLastDisplayFreezeDuration=")?;
        let duration=self.last_display_freeze_duration.load(Ordering::Relaxed);let mut text=Vec::new();
        native_framework::native_time_utils::append_duration(i64::from(duration),&mut text)?;print(writer,&text)?;
        let source={self.last_finished_freeze_source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()};
        if source.is_some(){print_str(writer," due to ")?;
            let source={self.last_finished_freeze_source.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()};
            match source{Some(source)=>print(writer,&freeze_source_text(&source)?)?,None=>print_str(writer,"null")?,}
        }line(writer,&[])?;
        self.input_callback.dump_anr(writer,&[32,32])?;
        let snapshot={self.snapshot_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()};
        snapshot.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?.dump_anr(writer,&[32])?;
        let accessibility={self.accessibility_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()};
        let accessibility=accessibility.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        if accessibility.has_callbacks_for_animator(){
            line_str(writer,"AccessibilityController:")?;
            for (display, initialized) in accessibility.observed_displays() {
                line_str(writer,&format!("  WindowsForAccessibilityObserver{{mDisplayId={display}, mInitialized={initialized}}}"))?;
            }
        }
        if let Some(window)=root.current_input_method_window_for_anr()?{print_str(writer,"  mInputMethodWindow=")?;line(writer,&window.window.diagnostic_string())?;}
        let placer={self.window_placer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()};
        placer.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?.dump_anr(writer,&[32,32])?;
        print_str(writer,"  mSystemBooted=")?;print_str(writer,&self.system_booted.load(Ordering::Relaxed).to_string())?;
        print_str(writer," mDisplayEnabled=")?;line_str(writer,&self.display_enabled.load(Ordering::Relaxed).to_string())?;
        root.dump_layout_needed_displays_for_anr(writer)?;
        print_str(writer,"  mTransactionSequence=")?;line_str(writer,&self.transaction_sequence.load(Ordering::Relaxed).to_string())?;
        print_str(writer,"  mDisplayFrozen=")?;print_str(writer,&self.display_frozen.load(Ordering::Relaxed).to_string())?;
        print_str(writer," windows=")?;print_str(writer,&self.windows_freezing_screen.load(Ordering::Relaxed).to_string())?;
        print_str(writer," client=")?;print_str(writer,&self.client_freezing_screen.load(Ordering::Relaxed).to_string())?;
        print_str(writer," apps=")?;line_str(writer,&self.apps_freezing_screen.load(Ordering::Relaxed).to_string())?;
        let display=root.default_display_content().map_err(crate::window_manager::display_area::ordering_failure)?;
        print_str(writer,"  mRotation=")?;line_str(writer,&display.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?.rotation_for_configuration().to_string())?;
        print_str(writer,"  mLastOrientation=")?;line_str(writer,&display.display_rotation_for_configuration().map_err(crate::window_manager::display_area::ordering_failure)?.last_orientation().to_string())?;
        print_str(writer,"  mWaitingForConfig=")?;line_str(writer,&display.waiting_for_config_for_anr().to_string())?;
        let watcher={self.rotation_watcher_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()};
        watcher.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?.dump_anr(writer)?;
        print_str(writer,"  Animation settings: disabled=")?;print_str(writer,&self.animations_disabled.load(Ordering::Relaxed).to_string())?;
        print_str(writer," window=")?;print_str(writer,&native_float_client::to_string(f32::from_bits(self.window_animation_scale_setting.load(Ordering::Relaxed))))?;
        print_str(writer," transition=")?;print_str(writer,&native_float_client::to_string(f32::from_bits(self.transition_animation_scale_setting.load(Ordering::Relaxed))))?;
        print_str(writer," animator=")?;line_str(writer,&native_float_client::to_string(f32::from_bits(self.animator_duration_scale_setting.load(Ordering::Relaxed))))?;
        let recents={self.recents_animation_controller.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()};
        if recents.is_some(){print_str(writer,"  mRecentsAnimationController=")?;
            return Err(crate::window_manager::display_area::ordering_failure("Actual RecentsAnimationController.toString/dump is not paired"));}
        Ok(())
    }
    fn dump_anr_displays(&self,writer:&FastPrintWriter<'_>)->Result<(),CallbackFailure>{
        let root=self.root_for_animator().map_err(crate::window_manager::display_area::ordering_failure)?;
        root.dump_display_contents_for_anr(writer)
    }
}

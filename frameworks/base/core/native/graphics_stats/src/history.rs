// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original disk rotation/save and stats pull, in the SAME Framework service.
//! Trace early returns, actual File/Calendar/Formatter/Core collections and
//! explicit native-finish finally remain at their original control-flow points.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use super::{GraphicsStatsService,Result,TAG,units,now,
    normalize_date,file_error,display_path,is_io,warn,boundary,buffers,hwui};
use super::buffers::{BufferInfo,HistoricalBuffer};
use native_array_list_client::ResidentArrayList;
use native_core_oj::native_hash_set::file_set::FileSet;
use native_core_oj::native_formatter_string_argument::{format_default_values,Value};
use native_file_path_client::FilePath;
use std::{ffi::c_void,sync::Arc};
const TRACE:u64=1<<19;
impl GraphicsStatsService{
    fn path_for_app(&self,info:&BufferInfo)->Result<FilePath>{
        let day=normalize_date(info.start)?.time_in_millis();
        let subpath=format_default_values(&units("%d/%s/%d/total"),&[
            Value::Long(Some(day)),Value::String(Some(&info.package)),Value::Long(Some(info.version))])?;
        self.directory.child(Some(&subpath)).map_err(file_error)
    }
    pub(super) fn save_buffer(&self,buffer:&HistoricalBuffer)->Result<()>{
        if native_trace_client::is_tag_enabled(TRACE){
            let mut name=units("saving graphicsstats for ");name.extend_from_slice(&buffer.info.package);
            native_trace_client::trace_begin_utf16(TRACE,Some(&name));
        }
        {
            let _guard=self.file_lock.enter();
            let path=self.path_for_app(&buffer.info)?;
            let parent=path.parent_file().map_err(file_error)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let _=parent.mkdirs().map_err(file_error)?;
            if !parent.exists().map_err(file_error)?{
                warn(&format!("Unable to create path: '{}'",display_path(&parent)?),None)?;
                return Ok(()); // Original early return does NOT execute traceEnd.
            }
            let absolute=path.absolute_file().map_err(file_error)?;
            hwui::save(absolute.as_utf16(),&buffer.info,&buffer.data)?;
        }
        native_trace_client::trace_end(TRACE);Ok(())
    }
    fn delete_recursive_locked(file:&FilePath)->Result<()>{
        if file.is_directory().map_err(file_error)?{
            let children=file.list_files().map_err(file_error)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            for child in children{Self::delete_recursive_locked(&child)?;}
        }
        if !file.delete().map_err(file_error)?{
            warn(&format!("Failed to delete '{}'!",display_path(file)?),None)?;
        }Ok(())
    }
    pub(super) fn delete_old_buffers(&self)->Result<()>{
        native_trace_client::trace_begin(TRACE,Some("deleting old graphicsstats buffers"));
        {
            let _guard=self.file_lock.enter();
            let Some(files)=self.directory.list_files().map_err(file_error)? else{return Ok(());};
            if files.len()<=3{return Ok(());}
            let mut dates=Vec::new();dates.try_reserve_exact(files.len())
                .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            dates.resize(files.len(),0i64);
            for(index,file)in files.iter().enumerate(){
                match native_core_oj::native_long_sdk_owner::parse_long(Some(file.name())){
                    Ok(value)=>dates[index]=value,
                    Err(error)if native_throwable_sdk::has_catch_membership(&error,
                        native_throwable_sdk::CatchMembership::NumberFormat)=>{},
                    Err(error)=>return Err(error),
                }
            }
            if dates.len()<=3{return Ok(());}
            native_core_oj::native_arrays::sort_longs(&mut dates)?;
            for date in &dates[..dates.len()-3]{
                // Original Long.toString, unlike String.format, does not read
                // a Locale. This primitive's text is produced in its Core owner.
                let name=native_core_oj::native_long_sdk_owner::decimal_string(*date)?;
                let file=self.directory.child(Some(&name)).map_err(file_error)?;
                Self::delete_recursive_locked(&file)?;
            }
        }
        native_trace_client::trace_end(TRACE);Ok(())
    }
    fn active_history(self:&Arc<Self>,day:Option<i64>)->Result<ResidentArrayList>{
        let _guard=self.lock.enter();
        let buffers=ResidentArrayList::new_with_capacity(self.active.size()?)?;
        let mut index=0;
        while index<self.active.size()?{
            let value=unsafe{self.active.get_resident(index)?}
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let active=unsafe{buffers::active_from_reference(value.as_reference())?};
            if day.map_or(true,|day|active.info.start==day){
                match HistoricalBuffer::new(self,&active){
                    Ok(buffer)=>{let value=buffers::historical_reference(&buffer);
                        unsafe{buffers.add_resident(Some(&value),buffer.object_token().as_raw())?;}},
                    Err(error)if is_io(&error)=>{},Err(error)=>return Err(error),
                }
            }
            index+=1;
        }Ok(buffers)
    }
    fn dump_active_locked(&self,dump:&hwui::Dump,buffers:&ResidentArrayList)->Result<FileSet>{
        let mut skip=FileSet::with_capacity(buffers.size()? as usize);
        let mut index=0;
        while index<buffers.size()?{
            let value=unsafe{buffers.get_resident(index)?}
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let buffer=unsafe{buffers::historical_from_reference(value.as_reference())?};
            let path=self.path_for_app(&buffer.info)?;
            unsafe{skip.add(path.as_reference())?;}
            let absolute=path.absolute_file().map_err(file_error)?;
            dump.buffer(absolute.as_utf16(),&buffer)?;
            index+=1;
        }Ok(skip)
    }
    fn pull_impl(self:&Arc<Self>,last_full_day:bool,data:*mut c_void)->Result<()>{
        let timestamp=if last_full_day{now().wrapping_sub(86_400_000)}else{now()};
        let target=normalize_date(timestamp)?.time_in_millis();
        let buffers=self.active_history(Some(target))?;
        let dump=hwui::Dump::new(-1,true);
        let result=(||{
            let _guard=self.file_lock.enter();
            let skip=self.dump_active_locked(&dump,&buffers)?;
            buffers.clear()?;
            let subpath=format_default_values(&units("%d"),&[Value::Long(Some(target))])?;
            let date=self.directory.child(Some(&subpath)).map_err(file_error)?;
            if date.exists().map_err(file_error)?{
                let packages=date.list_files().map_err(file_error)?
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                for package in packages{
                    let versions=package.list_files().map_err(file_error)?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    for version in versions{
                        let file=version.child(Some(&units("total"))).map_err(file_error)?;
                        if unsafe{skip.contains(file.as_reference())?}{continue;}
                        let absolute=file.absolute_file().map_err(file_error)?;
                        dump.file(absolute.as_utf16())?;
                    }
                }
            }Ok(())
        })();
        // This native finish is the original finally, also on any body error.
        unsafe{dump.finish_memory(data,last_full_day);}
        result
    }
    pub(super) fn pull_graphics_stats(&self,last_full_day:bool,data:*mut c_void)->Result<()>{
        if binder::ThreadState::get_calling_uid()!=1066{
            let text=crate::native_fast_print_writer::StringWriter::new()
                .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
            let writer=crate::native_fast_print_writer::FastPrintWriter::new(&text,false,8192)
                .map_err(|completion|match crate::native_dump_utils::complete(completion){
                    Err(error)=>error,Ok(())=>boundary("failed FastPrintWriter constructor reported success")})?;
            if !unsafe{crate::native_dump_utils::check_dump_and_usage_stats_permission(
                &self.context,TAG,&writer.target())?}{
                crate::native_dump_utils::complete(writer.flush())?;
                let message=text.snapshot().ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
                return Err(native_binder_death::remote_exception::new_exception_utf16(Some(message.as_ref())));
            }
        }
        let _identity=native_binder_process::BinderCallingIdentity::clear();
        self.strong()?.pull_impl(last_full_day,data)
    }
}

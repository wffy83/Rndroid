// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LoaderMemoryLogger's ordered memory-only records. Its actual row
//! caller supplies no stackTrace; logcat is written only by printLogs on a
//! caught Loader Exception, and clear occurs only after the whole traversal.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::sync::Mutex;
pub struct LoaderMemoryLogger{entries:Mutex<Vec<LogEntry>>}
#[derive(Clone)]struct LogEntry{level:i32,tag:Vec<u16>,text:Vec<u16>}
impl Default for LoaderMemoryLogger{
    fn default()->Self{Self::new()}
}
impl LoaderMemoryLogger{
    pub fn new()->Self{Self{entries:Mutex::new(Vec::new())}}
    pub fn add_log(&self,level:i32,tag:&[u16],text:&[u16])->Result<(),CallbackFailure>{
        if !(2..=7).contains(&level){return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Invalid log level provided: {level}").to_utf16_vec())));}
        self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(LogEntry{level,tag:tag.to_vec(),text:text.to_vec()});
        Ok(())
    }
    pub fn clear_logs(&self){
        let retired=std::mem::take(&mut *self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        drop(retired);
    }
    pub fn print_logs(&self)->Result<(),CallbackFailure>{
        let mut index=0;
        loop{
            let entry=self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(index).cloned();
            let Some(entry)=entry else{break;};
            let mut tag="LoaderMemoryLogger: ".to_utf16_vec();
            tag.extend(entry.tag);
            native_log_output::println(entry.level,Some(&tag),Some(&entry.text))?;
            index+=1;
        }
        self.clear_logs();
        Ok(())
    }
}

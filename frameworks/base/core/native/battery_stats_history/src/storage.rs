// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use super::{
    parcel::Parcel, records::RecordState, Clock, Diagnostics, Error, Result, StepDetailsCalculator,
    TraceDelegate,
};
use crate::native_atomic_file::{
    atomic_file_exists, delete_atomic_file, fail_atomic_write, finish_atomic_write,
    open_atomic_read, start_atomic_write,
};
use std::{
    collections::BTreeSet,
    ffi::CString,
    fs,
    io::{Read, Write},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

const VERSION: i32 = 209;
const MIN_FREE_SPACE: i64 = 100 * 1024 * 1024;

/// One original mStats.mHistory instance. No global/default instance, duplicate event list,
/// dedicated writer thread or consumer-local history is introduced.
pub struct BatteryStatsHistory {
    pub(crate) buffer: Parcel,
    pub(crate) records: RecordState,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) diagnostics: Arc<dyn Diagnostics>,
    pub(crate) tracer: Option<Arc<dyn TraceDelegate>>,
    history_dir: Option<PathBuf>,
    active_file: Option<PathBuf>,
    file_numbers: Vec<i32>,
    max_history_files: i32,
    pub(crate) max_buffer_size: i32,
    cleanup_enabled: bool,
    write_lock: Mutex<()>,
}

impl BatteryStatsHistory {
    pub fn new(
        system_dir: &Path,
        max_files: i32,
        max_buffer_size: i32,
        clock: Arc<dyn Clock>,
        diagnostics: Arc<dyn Diagnostics>,
        tracer: Option<Arc<dyn TraceDelegate>>,
        calculator: &mut dyn StepDetailsCalculator,
    ) -> Result<Self> {
        let mut history = Self {
            buffer: Parcel::new()?,
            records: RecordState::default(),
            clock,
            diagnostics,
            tracer,
            // The admitted SystemServer constructor has a real system directory. The separate
            // in-memory/read-only APP constructor is not exposed before its consumer is ported.
            history_dir: Some(system_dir.join("battery-history")),
            active_file: None,
            file_numbers: Vec::new(),
            max_history_files: max_files,
            max_buffer_size,
            cleanup_enabled: true,
            write_lock: Mutex::new(()),
        };
        if let Some(dir) = history.history_dir.as_ref() {
            // Java File.mkdirs/listFiles return failure/null rather than throw for filesystem
            // errors. The original missing-directory WTF remains an observable operation.
            let _ = fs::create_dir_all(dir);
            if !dir.exists() {
                history
                    .diagnostics
                    .wtf(&format!("HistoryDir does not exist:{}", dir.display()))?;
            }
            let mut numbers = BTreeSet::new();
            if let Ok(entries) = fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    let Some(name) = name.to_str() else { continue; };
                    // AOSP uses lastIndexOf, not endsWith: also retain .bin.new/.bin.bak scan
                    // aliases for the same canonical AtomicFile number.
                    let Some(end) = name.rfind(".bin").filter(|end| *end > 0) else { continue; };
                    if let Some(number) = parse_file_number(&name[..end]).filter(|n| *n != -1) {
                        numbers.insert(number);
                    }
                }
            }
            history.file_numbers.extend(numbers);
            if history.file_numbers.is_empty() {
                history.file_numbers.push(0);
            }
            history.set_active_file(*history.file_numbers.last().expect("initial history file"));
        }
        history.init_buffer(calculator)?;
        Ok(history)
    }

    pub(crate) fn init_buffer(&mut self, calculator: &mut dyn StepDetailsCalculator) -> Result<()> {
        self.records.base_time = 0;
        self.records.last_elapsed = 0;
        self.records.reset_running_clocks();
        self.clear_parcel()?;
        // Like initHistoryBuffer, clear writer/tag state only after Parcel capacity succeeds.
        self.records.reset_buffer_state();
        calculator.clear();
        Ok(())
    }

    pub(crate) fn clear_parcel(&mut self) -> Result<()> {
        self.buffer.resize(0)?;
        self.buffer.seek(0);
        // Keep original signed int division and let the mature Parcel reject bad capacity.
        self.buffer.capacity((self.max_buffer_size / 2) as usize)
    }

    pub fn is_read_only(&self) -> bool {
        self.active_file.is_none() || self.history_dir.is_none()
    }
    pub fn history_used_size(&self) -> usize {
        self.buffer.size()
    }
    pub fn set_max_history_files(&mut self, max: i32) {
        self.max_history_files = max;
    }
    pub fn set_max_history_buffer_size(&mut self, max: i32) {
        self.max_buffer_size = max;
    }
    pub fn is_reset_enabled(&self) -> bool {
        self.cleanup_enabled
    }

    fn file(&self, number: i32) -> PathBuf {
        self.history_dir
            .as_ref()
            .expect("writable history directory")
            .join(format!("{number}.bin"))
    }
    fn set_active_file(&mut self, number: i32) {
        self.active_file = Some(self.file(number));
    }

    pub(crate) fn start_next_file(&mut self) -> Result<()> {
        if self.max_history_files == 0 {
            self.diagnostics
                .wtf("mMaxHistoryFiles should not be zero when writing history")?;
            return Ok(());
        }
        let Some(last) = self.file_numbers.last().copied() else {
            self.diagnostics.wtf("mFileNumbers should never be empty")?;
            return Ok(());
        };
        let next = last.wrapping_add(1);
        self.file_numbers.push(next);
        self.set_active_file(next);
        let path = self.active_file.as_ref().expect("active history file");
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
        {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => self.diagnostics.error(&format!(
                "Could not create history file: {}",
                path.display()
            )),
        }
        self.cleanup()
    }

    fn free_disk_space(&self) -> Result<bool> {
        let path = CString::new(
            self.history_dir
                .as_ref()
                .expect("history directory")
                .as_os_str()
                .as_bytes(),
        )
        .map_err(|_| Error::Format("Invalid StatFs path".into()))?;
        let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let stat = unsafe { stat.assume_init() };
        let available = (stat.f_bavail as i64).wrapping_mul(stat.f_frsize as i64);
        Ok(available > MIN_FREE_SPACE)
    }

    fn cleanup(&mut self) -> Result<()> {
        if !self.cleanup_enabled || self.history_dir.is_none() {
            return Ok(());
        }
        if !self.free_disk_space()? {
            if self.file_numbers.is_empty() {
                return Err(Error::Format(
                    "Empty history file list during cleanup".into(),
                ));
            }
            let oldest = self.file_numbers.remove(0);
            delete_atomic_file(&self.file(oldest))?;
        }
        // Negative limits are not normalized. Preserve the original error after consuming the
        // available entries instead of an infinite unsigned comparison or silent default.
        while (self.file_numbers.len() as i64) > self.max_history_files as i64 {
            let Some(oldest) = self.file_numbers.first().copied() else {
                return Err(Error::Format("Empty history file list during cleanup".into()));
            };
            delete_atomic_file(&self.file(oldest))?;
            self.file_numbers.remove(0);
        }
        Ok(())
    }

    pub fn reset(&mut self, calculator: &mut dyn StepDetailsCalculator) -> Result<()> {
        for number in &self.file_numbers {
            delete_atomic_file(&self.file(*number))?;
        }
        self.file_numbers.clear();
        self.file_numbers.push(0);
        self.set_active_file(0);
        self.init_buffer(calculator)
    }

    pub fn write_history(&self) -> Result<()> {
        if self.is_read_only() {
            self.diagnostics
                .warning("writeHistory: this instance instance is read-only");
            return Ok(());
        }
        let mut out = Parcel::new()?;
        out.i32(VERSION)?;
        out.i64(
            self.records
                .base_time
                .wrapping_add(self.records.last_elapsed),
        )?;
        out.i32(self.buffer.size() as i32)?;
        out.append(&self.buffer, 0, self.buffer.size())?;
        let _write = self
            .write_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let start = self.clock.uptime_millis();
        let file = self.active_file.as_ref().expect("writable history file");
        match start_atomic_write(file) {
            Ok((mut stream, _)) => {
                match stream.write_all(out.bytes()).and_then(|_| stream.flush()) {
                    Ok(()) => {
                        finish_atomic_write(file, &stream)?;
                        self.diagnostics.commit_sys_config_file(
                            "batterystats",
                            self.clock.uptime_millis().wrapping_sub(start),
                        );
                    }
                    Err(e) => {
                        if !crate::native_atomic_file::is_io_error(&e) { return Err(e.into()); }
                        self.diagnostics
                            .warning(&format!("Error writing battery statistics: {e}"));
                        fail_atomic_write(file, &stream)?;
                    }
                }
            }
            // AtomicFile.failWrite(null) does nothing, matching a startWrite failure.
            Err(e) if !crate::native_atomic_file::is_io_error(&e) => return Err(e.into()),
            Err(e) => self
                .diagnostics
                .warning(&format!("Error writing battery statistics: {e}")),
        }
        Ok(())
    }

    pub fn read_summary(&mut self, calculator: &mut dyn StepDetailsCalculator) -> Result<bool> {
        let Some(file) = self.active_file.clone() else {
            self.diagnostics.warning("readSummary: no history file associated with this instance");
            return Ok(false);
        };
        let read = (|| -> Result<()> {
            // AtomicFile.exists is inside BatteryStatsHistory.readSummary's catch(Exception),
            // together with readFully and readHistoryBuffer. A failed existence lookup must
            // take the same history reset path as a failed open or corrupt Parcel.
            if !atomic_file_exists(&file)? {
                return Ok(());
            }
            let mut raw = Vec::new();
            open_atomic_read(&file)?.read_to_end(&mut raw)?;
            if !raw.is_empty() {
                self.read_history_buffer(&mut Parcel::from_bytes(&raw)?)?;
            }
            Ok(())
        })();
        if let Err(error) = read {
            self.diagnostics
                .error(&format!("Error reading battery history: {error}"));
            self.reset(calculator)?;
            return Ok(false);
        }
        Ok(true)
    }

    fn read_history_buffer(&mut self, input: &mut Parcel) -> Result<()> {
        let version = input.read_i32();
        if version != VERSION {
            self.diagnostics.warning(&format!(
                "readHistoryBuffer: version got {version}, expected {VERSION}; erasing old stats"
            ));
            // The original version mismatch returns without clearing the existing buffer.
            return Ok(());
        }
        let base = input.read_i64();
        self.buffer.resize(0)?;
        self.buffer.seek(0);
        let size = input.read_i32();
        let position = input.position();
        if size >= self.max_buffer_size.wrapping_mul(100) {
            return Err(Error::Format(format!(
                "File corrupt: history data buffer too large {size}"
            )));
        }
        if (size & !3) != size {
            return Err(Error::Format(format!(
                "File corrupt: history data buffer not aligned {size}"
            )));
        }
        self.buffer.append(input, position, size as usize)?;
        input.seek(position.wrapping_add(size as usize));
        self.records.base_time = base;
        if base > 0 {
            let elapsed = self.clock.elapsed_realtime_millis();
            self.records.last_elapsed = elapsed;
            self.records.base_time = base.wrapping_sub(elapsed).wrapping_add(1);
        }
        Ok(())
    }

    pub(crate) fn has_saved_history(&self) -> bool {
        self.buffer.position() > 0 || self.file_numbers.len() > 1
    }
    #[cfg(test)]
    pub(crate) fn test_file_numbers(&self) -> &[i32] {
        &self.file_numbers
    }
    #[cfg(test)]
    pub(crate) fn test_active_file(&self) -> &Path {
        self.active_file.as_deref().unwrap()
    }
}

fn parse_file_number(value: &str) -> Option<i32> {
    // File names written by this owner are ASCII decimal; preserve the optional sign and
    // checked overflow of ParseUtils.parseInt, without trim/suffix reinterpretation.
    if value.is_empty() {
        return None;
    }
    value.parse().ok()
}

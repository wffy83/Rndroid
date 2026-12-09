// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StartupLatencyLogger default implementation selected by Quickstep.
//! The default log() only returns this object; it does not submit fake stats.
//! This product's original src_build_config IS_STUDIO_BUILD is false and its
//! test-only validation override is not part of the selected product entry.
use std::cell::Cell;

#[derive(Clone,Copy,Debug,Eq,PartialEq)]
#[repr(i32)]
pub enum LatencyType{Cold=1,ColdDeviceRebooting=9,Warm=10}
#[derive(Clone,Copy,Debug,Eq,Ord,PartialEq,PartialOrd)]
#[repr(i32)]
pub enum Event{TotalDuration=1362,ActivityOnCreate=1363,ViewInflation=1364,WorkspaceLoaderSync=1366,WorkspaceLoaderAsync=1367}
impl Event {
    fn slot(self) -> usize {
        match self {
            Self::TotalDuration => 0,
            Self::ActivityOnCreate => 1,
            Self::ViewInflation => 2,
            Self::WorkspaceLoaderSync => 3,
            Self::WorkspaceLoaderAsync => 4,
        }
    }
}
pub struct StartupLatencyLogger{
    pub latency_type:LatencyType,
    start_time_by_event: [Cell<Option<i64>>; 5],
    end_time_by_event: [Cell<Option<i64>>; 5],
    cardinality:Cell<i32>,
    workspace_load_start_time:Cell<i64>,
}
impl StartupLatencyLogger{
    pub fn new(latency_type: LatencyType) -> Self {
        Self {
            latency_type,
            start_time_by_event: std::array::from_fn(|_| Cell::new(None)),
            end_time_by_event: std::array::from_fn(|_| Cell::new(None)),
            cardinality: Cell::new(-1),
            workspace_load_start_time: Cell::new(-1),
        }
    }
    pub fn log_workspace_load_start_time(&self)->&Self{
        self.workspace_load_start_time.set(native_system_clock_client::elapsed_realtime());self
    }
    pub fn log_cardinality(&self,cardinality:i32)->&Self{self.cardinality.set(cardinality);self}
    pub fn log_start(&self, event: Event) -> &Self {
        self.start_time_by_event[event.slot()].set(Some(native_system_clock_client::elapsed_realtime()));
        self
    }

    pub fn log_end(&self, event: Event) -> &Self {
        let end = native_system_clock_client::elapsed_realtime();
        let workspace_start = self.workspace_load_start_time.get();
        if workspace_start != -1 && matches!(event, Event::WorkspaceLoaderSync | Event::WorkspaceLoaderAsync) {
            self.start_time_by_event[event.slot()].set(Some(workspace_start));
            self.workspace_load_start_time.set(-1);
        }
        self.end_time_by_event[event.slot()].set(Some(end));
        self
    }
    /// The original non-overridden default body. Metrics stay available in
    /// this same logger until the original first-draw reset, not an extra sink.
    pub fn log(&self)->&Self{self}
    pub fn reset(&self) {
        for time in self.start_time_by_event.iter().chain(&self.end_time_by_event) {
            time.set(None);
        }
        self.cardinality.set(-1);
        self.workspace_load_start_time.set(-1);
    }
}

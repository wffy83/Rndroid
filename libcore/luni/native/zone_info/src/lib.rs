// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! libcore.util.ZoneInfo: per-instance construction facts over the shared ICU data delegate.

#[cfg(native_framework_libcore)]
use crate::native_system_time;
#[cfg(not(native_framework_libcore))]
use native_system_time_client as native_system_time;

#[cfg(not(native_core_libart_image))]
extern crate self as native_zone_info;

pub use native_zone_info_data_client::{Error, Offsets, InitializationFailure};
use native_zone_info_data_client::{Data, State};

/// Native representation of the ZoneInfo instant-query path. VM compatibility fields omitted.
#[derive(Clone)]
pub struct ZoneInfo { data: Data, state: State }
impl ZoneInfo {
    /// TimeZone factory path: decode first, then capture currentTimeMillis per new instance.
    pub fn acquire(id: &[u16]) -> Result<Option<Self>, Error> {
        let data = match Data::acquire(id)? { Some(data) => data, None => return Ok(None) };
        let millis = native_system_time::current_time_millis();
        let state = data.state(millis);
        Ok(Some(Self { data, state }))
    }
    /// ID of the decoded database entry.
    pub fn id(&self) -> String { self.data.id() }
    /// Historical total, standard and daylight offsets.
    pub fn offsets(&self, millis: i64) -> Offsets { self.data.offsets(millis) }
    /// Latest standard offset, not necessarily the offset at the query instant.
    pub fn raw_offset(&self) -> i32 { self.state.raw_offset }
    /// Daylight saving captured at construction, not recomputed at each query.
    pub fn dst_savings(&self) -> i32 { self.state.dst_savings }
    /// Whether constructor-time data has an active/future daylight transition.
    pub fn use_daylight_time(&self) -> bool { self.state.use_dst != 0 }
}

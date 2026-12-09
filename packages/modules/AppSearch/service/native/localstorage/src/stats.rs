// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original localstorage stats builders used by initialize/schema/put/optimize.
//! Native measurements stay in the actual Icing result; Java-side measurements
//! are assigned at their original commit points, including partial failures.
use native_handler_runtime::CallbackFailure;
use native_icing_proto::{
    logging::{InitializeStatsProto, PutDocumentStatsProto},
    optimize::OptimizeStatsProto,
    schema::SetSchemaResultProto,
};

#[derive(Default)]
/// Original InitializeStats owner/value for the selected AppSearch path.
pub struct InitializeStats {
    /// Original status field.
    pub status: i32,
    /// Original total field.
    pub total: i32,
    /// Original has desync field.
    pub has_desync: bool,
    /// Original prepare cache field.
    pub prepare_cache: i32,
    /// Original prepare visibility field.
    pub prepare_visibility: i32,
    /// Original native field.
    pub native: InitializeStatsProto,
    /// Original has reset field.
    pub has_reset: bool,
    /// Original reset status field.
    pub reset_status: i32,
}
#[derive(Default)]
/// Original SetSchemaStats owner/value for the selected AppSearch path.
pub struct SetSchemaStats {
    /// Original package field.
    pub package: String,
    /// Original database field.
    pub database: Vec<u16>,
    /// Original status field.
    pub status: i32,
    /// Original total field.
    pub total: i32,
    /// Original native field.
    pub native: SetSchemaResultProto,
    /// Original verify field.
    pub verify: i32,
    /// Original executor field.
    pub executor: i32,
    /// Original rebuild field.
    pub rebuild: i32,
    /// Original lock field.
    pub lock: i32,
    /// Original rewrite field.
    pub rewrite: i32,
    /// Original native latency field.
    pub native_latency: i32,
    /// Original visibility field.
    pub visibility: i32,
    /// Original dispatch field.
    pub dispatch: i32,
    /// Original optimize field.
    pub optimize: i32,
    /// Original observed field.
    pub observed: bool,
    /// Original old schema field.
    pub old_schema: i32,
    /// Original observers field.
    pub observers: i32,
    /// Original notifications field.
    pub notifications: i32,
    /// Original migration call type field.
    pub migration_call_type: i32,
    /// Original convert response field.
    pub convert_response: i32,
}
#[derive(Default)]
/// Original PutDocumentStats owner/value for the selected AppSearch path.
pub struct PutDocumentStats {
    /// Original package field.
    pub package: String,
    /// Original database field.
    pub database: Vec<u16>,
    /// Original status field.
    pub status: i32,
    /// Original total field.
    pub total: i32,
    /// Original generate field.
    pub generate: i32,
    /// Original rewrite field.
    pub rewrite: i32,
    /// Original native field.
    pub native: PutDocumentStatsProto,
}
#[derive(Default)]
/// Original OptimizeStats owner/value for the selected AppSearch path.
pub struct OptimizeStats {
    /// Original status field.
    pub status: i32,
    /// Original total field.
    pub total: i32,
    /// Original native field.
    pub native: OptimizeStatsProto,
}

/// Same original optional AppSearchLogger argument. Service's PlatformLogger
/// implements this facet; localstorage does not own platform sampling or UID state.
pub trait AppSearchLogger: Send + Sync {
    /// Original per-document finally callback on the same PlatformLogger object.
    fn log_put(&self, stats: &PutDocumentStats) -> Result<(), CallbackFailure>;
}

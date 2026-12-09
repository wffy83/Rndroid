// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayHashController's reached constructor state. Service binding, hashing
//! and bounds transforms remain non-publishable until their real consumers land.

use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_graphics_matrix_client::{Matrix, RectF};
use native_framework::native_handler_runtime::{Handler, Looper};
use native_monitor_client::Monitor;
use native_framework::native_uuid_random::random_uuid_v4_string_bytes;
use std::error::Error;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64};
use std::sync::{Arc, Mutex};

/// One WMS-owned controller. Nullable service/algorithm slots are still null
/// at constructor return; their non-null consumers must retain real types.
#[allow(dead_code)]
pub(in crate::window_manager) struct DisplayHashController {
    service_connection_lock: Monitor,
    service_connection: Mutex<Option<()>>,
    context: NativeApplicationContext,
    display_hash_algorithms_lock: Monitor,
    display_hash_algorithms: Mutex<Option<()>>,
    handler: Handler,
    salt: [u8; 36],
    tmp_float9: Mutex<[f32; 9]>,
    tmp_matrix: Mutex<Matrix>,
    tmp_rect_f: Mutex<RectF>,
    interval_between_requests_lock: Monitor,
    interval_between_request_millis: AtomicI32,
    last_request_time_ms: AtomicI64,
    last_request_uid: AtomicI32,
    display_hash_throttling_enabled: AtomicBool,
}

impl DisplayHashController {
    /// Field initializers precede the constructor body. The distinct Handler
    /// belongs to the process main Looper, not the WMS DisplayThread Looper.
    pub(in crate::window_manager) fn new(
        context: &NativeApplicationContext,
    ) -> Result<Arc<Self>, Box<dyn Error + Send + Sync>> {
        let service_connection_lock = Monitor::new();
        let service_connection = Mutex::new(None);
        let display_hash_algorithms_lock = Monitor::new();
        let display_hash_algorithms = Mutex::new(None);
        let tmp_float9 = Mutex::new([0.0; 9]);
        let tmp_matrix = Mutex::new(Matrix::new());
        let tmp_rect_f = Mutex::new(RectF::default());
        let interval_between_requests_lock = Monitor::new();
        let interval_between_request_millis = AtomicI32::new(-1);
        let last_request_time_ms = AtomicI64::new(0);
        let last_request_uid = AtomicI32::new(0);
        let display_hash_throttling_enabled = AtomicBool::new(true);

        let context = context.clone();
        let handler = Looper::main_queue()
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::Other,
                    "DisplayHashController: process main Looper is not published",
                )
            })?
            .create_handler(false, false);
        let salt = random_uuid_v4_string_bytes()?;

        Ok(Arc::new(Self {
            service_connection_lock,
            service_connection,
            context,
            display_hash_algorithms_lock,
            display_hash_algorithms,
            handler,
            salt,
            tmp_float9,
            tmp_matrix,
            tmp_rect_f,
            interval_between_requests_lock,
            interval_between_request_millis,
            last_request_time_ms,
            last_request_uid,
            display_hash_throttling_enabled,
        }))
    }
}

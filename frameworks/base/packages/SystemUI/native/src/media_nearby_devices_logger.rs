// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Actual NearbyMediaDevicesLogger and its three original DEBUG printers.
use crate::log::log_buffer::{LogBuffer, NearbyPrinter};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
pub struct NearbyMediaDevicesLogger { buffer: Arc<LogBuffer> }
impl NearbyMediaDevicesLogger {
    pub fn new(buffer: Arc<LogBuffer>) -> Arc<Self> { Arc::new(Self { buffer }) }
    pub fn log_provider_registered(&self, count: i32) -> Result<(), CallbackFailure> {
        self.buffer.log_nearby(NearbyPrinter::Registered, count)
    }
    pub fn log_provider_unregistered(&self, count: i32) -> Result<(), CallbackFailure> {
        self.buffer.log_nearby(NearbyPrinter::Unregistered, count)
    }
    pub fn log_provider_binder_died(&self, count: i32) -> Result<(), CallbackFailure> {
        self.buffer.log_nearby(NearbyPrinter::BinderDied, count)
    }
}

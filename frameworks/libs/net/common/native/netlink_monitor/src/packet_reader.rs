// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PacketReader's byte-array receive buffer specialization.
use crate::fd_events_reader::{FdEventsReader, ReaderHooks};
use native_handler_runtime::Handler;
use std::sync::Arc;

/// Original minimum receive buffer, independent of kernel SO_RCVBUF.
pub const DEFAULT_RECV_BUF_SIZE: usize = 2 * 1024;

/// Original PacketReader, with Os.read inherited through ReaderHooks.
pub struct PacketReader(FdEventsReader);
impl PacketReader {
    /// Allocates max(requested, 2048) bytes once for all receives.
    pub fn new(handler: Handler, size: usize, hooks: Arc<dyn ReaderHooks>) -> Self {
        Self(FdEventsReader::new(handler, size.max(DEFAULT_RECV_BUF_SIZE), hooks))
    }
    /// Original FdEventsReader accessor.
    pub fn reader(&self) -> &FdEventsReader { &self.0 }
}

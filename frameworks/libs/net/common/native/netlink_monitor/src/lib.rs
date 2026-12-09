// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original net-common NetlinkMonitor, PacketReader and FdEventsReader instance path.
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

mod fd_events_reader;
mod packet_reader;
mod shared_log;

pub use fd_events_reader::{FdEventsReader, ReaderError};
pub use shared_log::SharedLog;

use fd_events_reader::ReaderHooks;
use packet_reader::PacketReader;
use native_handler_runtime::Handler;
use native_framework::ErrnoException;
use native_framework::native_socket::{OsError, SocketDescriptor};
use std::{error::Error, sync::Arc};

type BoxError = Box<dyn Error + Send + Sync>;
const INET_DIAG_RECV_BUF_SIZE: usize = 8 * 1024;
const NETLINK_INET_DIAG: i32 = 4;
const SOCK_DIAG_BY_FAMILY: i16 = 20;
const NLMSG_ERROR: i16 = 2;

/// The two message classes observable by SkDestroyListener after original parsing.
pub enum NetlinkMessage {
    /// A complete InetDiagMessage with its original 64-bit socket cookie.
    InetDiag {
        /// Native-endian 64-bit `inet_diag_sockid.idiag_cookie`.
        cookie: u64,
    },
    /// Another successfully parsed reserved-control message.
    Other,
}

/// Original subclass callback on the supplied Handler's Looper.
pub trait NetlinkMessageHandler: Send + Sync + 'static {
    /// Handles a parsed, non-error message; an exception is logged and the next message runs.
    fn process_netlink_message(&self, message: NetlinkMessage, when_ms: i64)
        -> Result<(), BoxError>;
}

struct NetlinkHooks {
    log: SharedLog,
    tag: String,
    family: i32,
    bind_groups: u32,
    socket_rcvbuf_size: i32,
    processor: Arc<dyn NetlinkMessageHandler>,
}

impl NetlinkHooks {
    fn unparsable(&self, packet: &[u8]) -> Result<(), BoxError> {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        let mut hex = String::with_capacity(packet.len() * 2);
        for byte in packet {
            hex.push(char::from(HEX[(byte >> 4) as usize]));
            hex.push(char::from(HEX[(byte & 15) as usize]));
        }
        self.log.error(&format!("unparsable netlink msg: {hex}"), None)
    }

    fn process_packet(&self, packet: &[u8]) -> Result<(), BoxError> {
        // Handler Runtime and SystemClock both delegate to libutils elapsedRealtime().
        let when_ms = native_handler_runtime::elapsed_realtime_millis() as i64;
        let mut cursor = 0;
        while cursor < packet.len() {
            let remaining = &packet[cursor..];
            if remaining.len() < 16 { self.unparsable(remaining)?; break; }
            let length = i32::from_ne_bytes(remaining[0..4].try_into().expect("nlmsghdr len"));
            let message_type = i16::from_ne_bytes(remaining[4..6].try_into()
                .expect("nlmsghdr type"));
            let aligned = length.wrapping_add(3) & !3;
            if length < 16 || aligned < 16 || aligned as usize > remaining.len() {
                self.unparsable(remaining)?;
                break;
            }
            let payload = &remaining[16..aligned as usize];
            cursor += aligned as usize; // NetlinkMessage.parse advances before subclass handling.
            if message_type <= 15 {
                if message_type == NLMSG_ERROR {
                    if payload.len() < 20 { self.unparsable(&packet[cursor - aligned as usize..])?;
                        break; }
                    let error = i32::from_ne_bytes(payload[0..4].try_into()
                        .expect("nlmsgerr code"));
                    self.log.error(&format!("netlink error: NetlinkErrorMessage{{ error{{{error}}} }}"),
                        None)?;
                    continue;
                }
                if let Err(error) = self.processor.process_netlink_message(
                    NetlinkMessage::Other, when_ms) {
                    if !shared_log::is_caught_exception(&*error) { return Err(error); }
                    self.log.error("Error handling netlink message", Some(&*error))?;
                }
                continue;
            }
            if self.family != NETLINK_INET_DIAG || message_type != SOCK_DIAG_BY_FAMILY
                || payload.len() < 72 {
                self.unparsable(&packet[cursor - aligned as usize..])?;
                break;
            }
            let family = i32::from(payload[0]);
            if family != libc::AF_INET && family != libc::AF_INET6 {
                native_log_wtf::wtf_message(native_log_wtf::MAIN,
                    "StructInetDiagSockId", &format!("Invalid address family: {family}"))
                    .map_err(|error| Box::new(error) as BoxError)?;
                self.unparsable(&packet[cursor - aligned as usize..])?;
                break;
            }
            // Four-byte inet_diag_msg prefix, then the 48-byte inet_diag_sockid. The cookie
            // follows the two ports, 32 address bytes, and native-endian interface index.
            let cookie = u64::from_ne_bytes(payload[44..52].try_into().expect("inet diag cookie"));
            if let Err(error) = self.processor.process_netlink_message(
                NetlinkMessage::InetDiag { cookie }, when_ms) {
                if !shared_log::is_caught_exception(&*error) { return Err(error); }
                self.log.error("Error handling netlink message", Some(&*error))?;
            }
        }
        Ok(())
    }
}

impl ReaderHooks for NetlinkHooks {
    fn create_fd(&self) -> Result<Option<SocketDescriptor>, BoxError> {
        let fd = match SocketDescriptor::socket_raw(libc::AF_NETLINK,
            libc::SOCK_DGRAM | libc::SOCK_NONBLOCK, self.family) {
            Ok(fd) => fd,
            Err(error @ OsError::Errno(_)) | Err(error @ OsError::SocketClosed(_)) => {
                self.log.error("Failed to create rtnetlink socket", Some(&error))?;
                return Ok(None);
            },
            Err(error) => return Err(Box::new(error)),
        };
        if self.socket_rcvbuf_size != -1 {
            let value = self.socket_rcvbuf_size;
            if let Err(original) = fd.setsockopt_int(libc::SOL_SOCKET, libc::SO_RCVBUF, value) {
                if !matches!(&original, OsError::Errno(_)) { return Err(Box::new(original)); }
                let Some(result) = original.with_cause(|cause| unsafe {
                    native_log_wtf::wtf_exception(native_log_wtf::MAIN, &self.tag,
                        &format!("Failed to set SO_RCVBUF to {value}"), cause)
                }) else { return Err(Box::new(original)); };
                result.map_err(|error| Box::new(error) as BoxError)?;
            }
        }
        if let Err(error) = fd.bind_netlink(self.bind_groups) {
            if !matches!(&error, OsError::Errno(_) | OsError::SocketClosed(_)) {
                return Err(Box::new(error));
            }
            self.log.error("Failed to create rtnetlink socket", Some(&error))?;
            fd.close_quietly().map_err(|error| Box::new(error) as BoxError)?;
            return Ok(None);
        }
        if let Err(error) = fd.connect_netlink_kernel() {
            if !matches!(&error, OsError::Errno(_) | OsError::SocketClosed(_)) {
                return Err(Box::new(error));
            }
            self.log.error("Failed to create rtnetlink socket", Some(&error))?;
            fd.close_quietly().map_err(|error| Box::new(error) as BoxError)?;
            return Ok(None);
        }
        Ok(Some(fd))
    }
    fn handle_packet(&self, packet: &[u8]) -> Result<(), BoxError> {
        self.process_packet(packet)
    }
    fn handle_read_error(&self, error: &ErrnoException) -> Result<bool, BoxError> {
        self.log.error("readPacket error: ", Some(error))?;
        if error.errno() == libc::ENOBUFS {
            native_log_wtf::wtf_message(native_log_wtf::MAIN, &self.tag, "Errno: ENOBUFS")
                .map_err(|error| Box::new(error) as BoxError)?;
            Ok(false)
        } else { Ok(true) }
    }
    fn log_error(&self, message: &str, error: Option<&(dyn Error + 'static)>)
        -> Result<(), BoxError> {
        self.log.error(message, error)
    }
}

/// A NetlinkMonitor retaining its original Handler and per-instance SharedLog child.
pub struct NetlinkMonitor { reader: PacketReader }
impl NetlinkMonitor {
    /// Constructs but does not open/register the socket; start remains a Handler Runnable.
    pub fn new(handler: Handler, log: SharedLog, tag: &str, family: i32,
        bind_groups: u32, socket_rcvbuf_size: i32,
        processor: Arc<dyn NetlinkMessageHandler>) -> Self {
        let hooks = Arc::new(NetlinkHooks { log: log.for_sub_component(tag), tag: tag.to_owned(),
            family, bind_groups, socket_rcvbuf_size, processor });
        Self { reader: PacketReader::new(handler, INET_DIAG_RECV_BUF_SIZE, hooks) }
    }
    /// Opens and registers on the constructor Handler thread; false means caught socket failure.
    pub fn start(&self) -> Result<bool, ReaderError> { self.reader.reader().start() }
    /// Removes the listener and closes the socket on that same thread.
    pub fn stop(&self) -> Result<(), ReaderError> { self.reader.reader().stop() }
    /// Original number of positive read calls.
    pub fn num_packets_received(&self) -> i64 { self.reader.reader().num_packets_received() }
    /// Original Handler identity, not a newly created Looper.
    pub fn handler(&self) -> Handler { self.reader.reader().handler() }
}

// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original android.system.OsConstants.errnoName order; libc supplies target values.
// Alias order matters (ENOTSUP precedes EOPNOTSUPP); no per-architecture numeric copy.
pub fn errno_name(errno: i32) -> Option<&'static str> {
    if errno == libc::E2BIG {
        return Some("E2BIG");
    }
    if errno == libc::EACCES {
        return Some("EACCES");
    }
    if errno == libc::EADDRINUSE {
        return Some("EADDRINUSE");
    }
    if errno == libc::EADDRNOTAVAIL {
        return Some("EADDRNOTAVAIL");
    }
    if errno == libc::EAFNOSUPPORT {
        return Some("EAFNOSUPPORT");
    }
    if errno == libc::EAGAIN {
        return Some("EAGAIN");
    }
    if errno == libc::EALREADY {
        return Some("EALREADY");
    }
    if errno == libc::EBADF {
        return Some("EBADF");
    }
    if errno == libc::EBADMSG {
        return Some("EBADMSG");
    }
    if errno == libc::EBUSY {
        return Some("EBUSY");
    }
    if errno == libc::ECANCELED {
        return Some("ECANCELED");
    }
    if errno == libc::ECHILD {
        return Some("ECHILD");
    }
    if errno == libc::ECONNABORTED {
        return Some("ECONNABORTED");
    }
    if errno == libc::ECONNREFUSED {
        return Some("ECONNREFUSED");
    }
    if errno == libc::ECONNRESET {
        return Some("ECONNRESET");
    }
    if errno == libc::EDEADLK {
        return Some("EDEADLK");
    }
    if errno == libc::EDESTADDRREQ {
        return Some("EDESTADDRREQ");
    }
    if errno == libc::EDOM {
        return Some("EDOM");
    }
    if errno == libc::EDQUOT {
        return Some("EDQUOT");
    }
    if errno == libc::EEXIST {
        return Some("EEXIST");
    }
    if errno == libc::EFAULT {
        return Some("EFAULT");
    }
    if errno == libc::EFBIG {
        return Some("EFBIG");
    }
    if errno == libc::EHOSTUNREACH {
        return Some("EHOSTUNREACH");
    }
    if errno == libc::EIDRM {
        return Some("EIDRM");
    }
    if errno == libc::EILSEQ {
        return Some("EILSEQ");
    }
    if errno == libc::EINPROGRESS {
        return Some("EINPROGRESS");
    }
    if errno == libc::EINTR {
        return Some("EINTR");
    }
    if errno == libc::EINVAL {
        return Some("EINVAL");
    }
    if errno == libc::EIO {
        return Some("EIO");
    }
    if errno == libc::EISCONN {
        return Some("EISCONN");
    }
    if errno == libc::EISDIR {
        return Some("EISDIR");
    }
    if errno == libc::ELOOP {
        return Some("ELOOP");
    }
    if errno == libc::EMFILE {
        return Some("EMFILE");
    }
    if errno == libc::EMLINK {
        return Some("EMLINK");
    }
    if errno == libc::EMSGSIZE {
        return Some("EMSGSIZE");
    }
    if errno == libc::EMULTIHOP {
        return Some("EMULTIHOP");
    }
    if errno == libc::ENAMETOOLONG {
        return Some("ENAMETOOLONG");
    }
    if errno == libc::ENETDOWN {
        return Some("ENETDOWN");
    }
    if errno == libc::ENETRESET {
        return Some("ENETRESET");
    }
    if errno == libc::ENETUNREACH {
        return Some("ENETUNREACH");
    }
    if errno == libc::ENFILE {
        return Some("ENFILE");
    }
    if errno == libc::ENOBUFS {
        return Some("ENOBUFS");
    }
    if errno == libc::ENODATA {
        return Some("ENODATA");
    }
    if errno == libc::ENODEV {
        return Some("ENODEV");
    }
    if errno == libc::ENOENT {
        return Some("ENOENT");
    }
    if errno == libc::ENOEXEC {
        return Some("ENOEXEC");
    }
    if errno == libc::ENOLCK {
        return Some("ENOLCK");
    }
    if errno == libc::ENOLINK {
        return Some("ENOLINK");
    }
    if errno == libc::ENOMEM {
        return Some("ENOMEM");
    }
    if errno == libc::ENOMSG {
        return Some("ENOMSG");
    }
    if errno == libc::ENONET {
        return Some("ENONET");
    }
    if errno == libc::ENOPROTOOPT {
        return Some("ENOPROTOOPT");
    }
    if errno == libc::ENOSPC {
        return Some("ENOSPC");
    }
    if errno == libc::ENOSR {
        return Some("ENOSR");
    }
    if errno == libc::ENOSTR {
        return Some("ENOSTR");
    }
    if errno == libc::ENOSYS {
        return Some("ENOSYS");
    }
    if errno == libc::ENOTCONN {
        return Some("ENOTCONN");
    }
    if errno == libc::ENOTDIR {
        return Some("ENOTDIR");
    }
    if errno == libc::ENOTEMPTY {
        return Some("ENOTEMPTY");
    }
    if errno == libc::ENOTSOCK {
        return Some("ENOTSOCK");
    }
    if errno == libc::ENOTSUP {
        return Some("ENOTSUP");
    }
    if errno == libc::ENOTTY {
        return Some("ENOTTY");
    }
    if errno == libc::ENXIO {
        return Some("ENXIO");
    }
    if errno == libc::EOPNOTSUPP {
        return Some("EOPNOTSUPP");
    }
    if errno == libc::EOVERFLOW {
        return Some("EOVERFLOW");
    }
    if errno == libc::EPERM {
        return Some("EPERM");
    }
    if errno == libc::EPIPE {
        return Some("EPIPE");
    }
    if errno == libc::EPROTO {
        return Some("EPROTO");
    }
    if errno == libc::EPROTONOSUPPORT {
        return Some("EPROTONOSUPPORT");
    }
    if errno == libc::EPROTOTYPE {
        return Some("EPROTOTYPE");
    }
    if errno == libc::ERANGE {
        return Some("ERANGE");
    }
    if errno == libc::EROFS {
        return Some("EROFS");
    }
    if errno == libc::ESPIPE {
        return Some("ESPIPE");
    }
    if errno == libc::ESRCH {
        return Some("ESRCH");
    }
    if errno == libc::ESTALE {
        return Some("ESTALE");
    }
    if errno == libc::ETIME {
        return Some("ETIME");
    }
    if errno == libc::ETIMEDOUT {
        return Some("ETIMEDOUT");
    }
    if errno == libc::ETXTBSY {
        return Some("ETXTBSY");
    }
    if errno == libc::EXDEV {
        return Some("EXDEV");
    }
    None
}

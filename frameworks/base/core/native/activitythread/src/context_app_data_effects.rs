// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContextImpl.ensurePrivateDirExists: original File, BlockGuardOs and errno behavior.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
#[cfg(native_framework_libcore)]
use crate::native_user_handle;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(not(native_framework_libcore))]
use native_block_guard_os_abi as os;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_block_guard_os as block_guard;
use native_file_path_client::FilePath;
use crate::native_context_impl::{EnsurePrivateDirectoryReceipt, EnsurePrivateDirectoryRequest, NativeContextAppDataEffects};
use super::context_failure;
use native_handler_runtime::CallbackFailure;

pub(super) fn policy_result(failure: native_block_guard_abi::Failure) -> Result<(), CallbackFailure> {
    context_failure::policy(failure)
}

/// Production ContextImpl effect. No local syscall bypass or independently installed policy.
pub struct LocalContextAppDataEffects;

impl NativeContextAppDataEffects for LocalContextAppDataEffects {
    fn ensure_private_directory(&self, request: &EnsurePrivateDirectoryRequest)
        -> Result<EnsurePrivateDirectoryReceipt, CallbackFailure> {
        ensure_private_dir_exists(&request.directory, request.mode)?;
        Ok(EnsurePrivateDirectoryReceipt { directory: request.directory.clone() })
    }
}

// ContextImpl's original static helper. A directory operation needs the path/mode, not a
// fabricated APP package generation, data binding, or storage receipt for the system Context.
pub(super) fn ensure_private_dir_exists(directory: &std::path::Path, mode: u32)
    -> Result<(), CallbackFailure> {
    ensure_private_dir_with_metadata(directory, mode, -1, None)
}

pub(super) fn ensure_private_cache_dir_exists(directory: &std::path::Path, code_cache: bool)
    -> Result<(), CallbackFailure> {
    extern "C" { fn getuid() -> u32; }
    let gid = native_user_handle::get_cache_app_gid(unsafe { getuid() } as i32);
    let xattr = if code_cache { "user.inode_code_cache" } else { "user.inode_cache" };
    ensure_private_dir_with_metadata(directory, 0o2771, gid, Some(xattr))
}

fn ensure_private_dir_with_metadata(directory: &std::path::Path, mode: u32,
    gid: i32, xattr: Option<&str>) -> Result<(), CallbackFailure> {
        let file = FilePath::from_native_path(directory).map_err(context_failure::file_io)?;
        if !file.exists().map_err(context_failure::file)? {
            let absolute = file.absolute_file().map_err(context_failure::file)?;
            let path = absolute.as_utf16();
            // One original try block: failed mkdir (including EEXIST) skips chmod.
            #[cfg(native_framework_libcore)]
            let mkdir = block_guard::mkdir_path(path, mode as i32);
            #[cfg(not(native_framework_libcore))]
            let mkdir = unsafe { os::native_block_guard_os_mkdir(path.as_ptr(), path.len(), mode as i32) };
            let (operation, result) = if mkdir.kind == 0 {
                #[cfg(native_framework_libcore)]
                let chmod = block_guard::chmod_path(path, mode as i32);
                #[cfg(not(native_framework_libcore))]
                let chmod = unsafe { os::native_block_guard_os_chmod(path.as_ptr(), path.len(), mode as i32) };
                ("chmod", chmod)
            } else { ("mkdir", mkdir) };
            let (operation, result) = if result.kind == 0 && gid != -1 {
                #[cfg(native_framework_libcore)]
                let chown = block_guard::chown_path(path, -1, gid);
                #[cfg(not(native_framework_libcore))]
                let chown = unsafe { os::native_block_guard_os_chown(path.as_ptr(), path.len(), -1, gid) };
                ("chown", chown)
            } else { (operation, result) };
            match result.kind {
                0 => {},
                1 => {
                    if result.errno != 17 { // OsConstants.EEXIST, ignored for the entire try block.
                        crate::native_log_output::warning(crate::native_log_output::MAIN, "ContextImpl",
                            &format!("Failed to ensure {}: {}", directory.display(),
                                native_errno_exception_message::message(operation, result.errno)));
                    }
                }
                5 => {
                    policy_result(result.policy)?;
                    return Err(context_failure::boundary("Os returned a policy failure without a payload"));
                }
                kind => return Err(context_failure::boundary(format!("ContextImpl {operation}: non-errno Os failure {kind}"))),
            }
            // Separate original try: even a caught mkdir/chmod/chown errno proceeds here.
            if let Some(name) = xattr {
                let absolute = file.absolute_file().map_err(context_failure::file)?;
                let path = absolute.as_utf16();
                #[cfg(native_framework_libcore)]
                let stat_result = block_guard::stat_snapshot(path);
                #[cfg(not(native_framework_libcore))]
                let stat_result = {
                    let mut stat = std::mem::MaybeUninit::uninit();
                    let error = unsafe { os::native_block_guard_os_stat(path.as_ptr(), path.len(), stat.as_mut_ptr()) };
                    if error.kind == 0 { Ok(unsafe { stat.assume_init() }) } else { Err(error) }
                };
                let (operation, result) = match stat_result {
                    Ok(stat) => {
                        let parent = file.parent_file().map_err(context_failure::file)?
                            .ok_or_else(|| context_failure::boundary("ContextImpl cache parent is null"))?
                            .absolute_file().map_err(context_failure::file)?;
                        let parent = parent.as_utf16();
                        let key: Vec<u16> = name.to_utf16_vec();
                        let value = stat.inode.to_ne_bytes();
                        #[cfg(native_framework_libcore)]
                        let result = block_guard::setxattr_path(parent, &key, &value, 0);
                        #[cfg(not(native_framework_libcore))]
                        let result = unsafe { os::native_block_guard_os_setxattr(
                            parent.as_ptr(), parent.len(), key.as_ptr(), key.len(),
                            value.as_ptr(), value.len(), 0) };
                        ("setxattr", result)
                    }
                    Err(error) => ("stat", error),
                };
                match result.kind {
                    0 => {},
                    1 => { crate::native_log_output::warning(crate::native_log_output::MAIN, "ContextImpl",
                        &format!("Failed to update {name}: {}",
                            native_errno_exception_message::message(operation, result.errno))); },
                    5 => {
                        policy_result(result.policy)?;
                        return Err(context_failure::boundary("Os returned a policy failure without a payload"));
                    }
                    kind => return Err(context_failure::boundary(format!("ContextImpl {operation}: non-errno Os failure {kind}"))),
                }
            }
        }
        Ok(())
}

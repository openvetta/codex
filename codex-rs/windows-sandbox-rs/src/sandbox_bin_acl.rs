//! ACL policy for `CODEX_HOME/.sandbox-bin`, which Vetta shares with an installed Codex.

use super::resolve_sid;
use super::sid_bytes_to_psid;
use anyhow::Result;
use codex_windows_sandbox::path_mask_allows;
use std::ffi::c_void;
use std::path::Path;
use windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows_sys::Win32::Foundation::HLOCAL;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Storage::FileSystem::DELETE;
use windows_sys::Win32::Storage::FileSystem::FILE_APPEND_DATA;
use windows_sys::Win32::Storage::FileSystem::FILE_DELETE_CHILD;
use windows_sys::Win32::Storage::FileSystem::FILE_GENERIC_EXECUTE;
use windows_sys::Win32::Storage::FileSystem::FILE_GENERIC_READ;
use windows_sys::Win32::Storage::FileSystem::FILE_GENERIC_WRITE;
use windows_sys::Win32::Storage::FileSystem::FILE_WRITE_DATA;
use windows_sys::Win32::Storage::FileSystem::WRITE_DAC;
use windows_sys::Win32::Storage::FileSystem::WRITE_OWNER;

/// Sandboxed processes may run the helpers here but never change them.
pub(super) const SANDBOX_GROUP_ACCESS: u32 = FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;

/// `WRITE_DAC` is what lets the next unelevated refresh reapply this ACL. Newer Codex versions stop
/// this directory from inheriting permissions, so without it the first refresh locks out the rest.
pub(super) const REAL_USER_ACCESS: u32 =
    FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE | DELETE | WRITE_DAC;

/// Bits that would let a sandboxed process replace a helper. `FILE_GENERIC_WRITE` is not usable
/// here because it shares `READ_CONTROL` and `SYNCHRONIZE` with read access.
const TAMPER_ACCESS: u32 =
    FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_DELETE_CHILD | DELETE | WRITE_DAC | WRITE_OWNER;

/// Whether a refresh that failed with `err` can go on with the ACL already on `dir`.
///
/// Directories locked by an older helper cannot be repaired without elevation. Their ACL is still
/// the intended one, so accept it as long as the sandbox can run the helpers and not alter them.
pub(super) fn can_keep_existing_acl(
    err: &anyhow::Error,
    dir: &Path,
    sandbox_group_sid: &[u8],
) -> Result<bool> {
    let access_denied = err
        .downcast_ref::<std::io::Error>()
        .is_some_and(|err| err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32));
    if !access_denied {
        return Ok(false);
    }

    // Sandbox accounts belong to these groups as well.
    let mut psids: Vec<*mut c_void> = vec![sid_bytes_to_psid(sandbox_group_sid)?];
    for name in ["Users", "Authenticated Users", "Everyone"] {
        psids.push(sid_bytes_to_psid(&resolve_sid(name)?)?);
    }
    let runnable = path_mask_allows(
        dir,
        &psids[..1],
        SANDBOX_GROUP_ACCESS,
        /*require_all_bits*/ true,
    );
    let tamperable = path_mask_allows(dir, &psids, TAMPER_ACCESS, /*require_all_bits*/ false);
    for psid in psids {
        unsafe {
            LocalFree(psid as HLOCAL);
        }
    }
    Ok(runnable? && !tamperable?)
}

#[cfg(test)]
#[path = "sandbox_bin_acl_tests.rs"]
mod tests;

use super::super::GRANT_ACCESS;
use super::super::lock_sandbox_dir;
use super::*;
use pretty_assertions::assert_eq;
use std::process::Command;

/// BUILTIN\Guests, standing in for the sandbox group that only exists after elevated setup.
const GROUP_SID: [u8; 16] = [1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 34, 2, 0, 0];

fn icacls(dir: &Path, args: &[&str]) {
    let output = Command::new("icacls")
        .arg(dir)
        .args(args)
        .output()
        .expect("run icacls");
    assert!(output.status.success(), "icacls {args:?}: {output:?}");
}

fn allows(dir: &Path, sid: &[u8], mask: u32) -> bool {
    let psid = sid_bytes_to_psid(sid).expect("convert SID");
    let allowed = path_mask_allows(dir, &[psid], mask, /*require_all_bits*/ true)
        .expect("read directory ACL");
    unsafe {
        LocalFree(psid as HLOCAL);
    }
    allowed
}

/// A bin directory without inherited permissions, where nothing else grants `WRITE_DAC`.
fn locked_bin_dir(temp: &Path) -> std::path::PathBuf {
    let dir = temp.join(".sandbox-bin");
    std::fs::create_dir(&dir).expect("create bin dir");
    icacls(&dir, &["/inheritance:d"]);
    let mut log = std::fs::File::create(temp.join("sandbox.log")).expect("create log");
    let real_user = std::env::var("USERNAME").expect("USERNAME");
    lock_sandbox_dir(
        &dir,
        &real_user,
        &GROUP_SID,
        GRANT_ACCESS,
        SANDBOX_GROUP_ACCESS,
        REAL_USER_ACCESS,
        &mut log,
    )
    .expect("lock bin dir");
    dir
}

fn os_error(code: u32) -> anyhow::Error {
    anyhow::Error::new(std::io::Error::from_raw_os_error(code as i32)).context("lock failed")
}

#[test]
fn locking_leaves_the_real_user_able_to_lock_again() {
    let temp = tempfile::tempdir().expect("tempdir");
    let dir = locked_bin_dir(temp.path());
    let real_user = std::env::var("USERNAME").expect("USERNAME");
    let real_sid = resolve_sid(&real_user).expect("resolve real user");

    assert_eq!(
        (
            allows(&dir, &real_sid, WRITE_DAC),
            allows(&dir, &GROUP_SID, SANDBOX_GROUP_ACCESS),
            allows(&dir, &GROUP_SID, WRITE_DAC),
        ),
        (true, true, false)
    );
}

#[test]
fn access_denied_is_tolerated_only_while_the_existing_acl_is_sufficient() {
    let temp = tempfile::tempdir().expect("tempdir");
    let dir = locked_bin_dir(temp.path());
    let denied = os_error(ERROR_ACCESS_DENIED);
    let keeps = |err: &anyhow::Error| can_keep_existing_acl(err, &dir, &GROUP_SID).expect("check");

    assert!(keeps(&denied));
    assert!(!keeps(&os_error(/*code*/ 87)));

    // Everyone includes the sandbox accounts, so they could now replace a helper.
    icacls(&dir, &["/grant", "*S-1-1-0:(OI)(CI)M"]);
    assert!(!keeps(&denied));
    icacls(&dir, &["/remove", "*S-1-1-0"]);
    assert!(keeps(&denied));

    // Without read access the sandbox cannot start the helpers.
    icacls(&dir, &["/remove", "*S-1-5-32-546"]);
    assert!(!keeps(&denied));
}

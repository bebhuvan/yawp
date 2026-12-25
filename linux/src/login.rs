//! Starting yawp at login, through a systemd user service: the same unit
//! `dist/yawp.service` documents, pointed at the running binary.

use std::{
    env, fs, io,
    process::{Command, Stdio},
};

const UNIT: &str = "yawp.service";
const TEMPLATE: &str = include_str!("../../dist/yawp.service");

/// # Errors
/// When `systemctl` cannot be run.
pub fn enabled() -> io::Result<bool> {
    Ok(systemctl(&["is-enabled", "--quiet", UNIT])?.success())
}

/// Installs and enables, or disables, the login service. Enabling does not
/// start it now: this process already is yawp.
///
/// # Errors
/// When the unit cannot be written or `systemctl` fails.
pub fn set(enable: bool) -> io::Result<()> {
    if enable {
        let dir = crate::paths::user_services()?;
        fs::create_dir_all(&dir)?;
        let exe = env::current_exe()?;
        fs::write(dir.join(UNIT), unit(installed_path(&exe.to_string_lossy())))?;
        check(systemctl(&["daemon-reload"])?, "daemon-reload")?;
        check(systemctl(&["enable", UNIT])?, "enable")
    } else {
        check(systemctl(&["disable", UNIT])?, "disable")
    }
}

/// Asks systemd to keep this service's memory out of swap. A speech model left unused
/// for hours is the first thing Linux swaps out, and reading it back made the next
/// dictation wait for seconds (DECISIONS.md D67). Asked at every start and not written
/// to the unit, so installs from before this get it too.
///
/// # Errors
/// When `systemctl` cannot be run or refuses.
pub fn stay_out_of_swap() -> io::Result<()> {
    // Started by hand, yawp shares its group with a terminal or the desktop.
    if !is_own_service(&fs::read_to_string("/proc/self/cgroup")?) {
        return Ok(());
    }
    check(
        systemctl(&["set-property", "--runtime", UNIT, "MemorySwapMax=0"])?,
        "set-property",
    )
}

/// Whether `/proc/self/cgroup` says this process is the login service.
fn is_own_service(cgroup: &str) -> bool {
    cgroup
        .lines()
        .any(|line| line.rsplit('/').next() == Some(UNIT))
}

/// Where the running binary lives on disk. Replaced by an upgrade while it
/// runs, Linux names it `PATH (deleted)`; the new binary is at `PATH`.
fn installed_path(exe: &str) -> &str {
    exe.strip_suffix(" (deleted)").unwrap_or(exe)
}

/// The unit text for a binary at `exe`, quoted for systemd: double quotes
/// around the path, backslashes and quotes escaped, `%` and `$` doubled.
fn unit(exe: &str) -> String {
    let quoted = exe
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%")
        .replace('$', "$$");
    TEMPLATE
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            if line.starts_with("ExecStart=") {
                format!("ExecStart=\"{quoted}\" daemon")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

fn systemctl(args: &[&str]) -> io::Result<std::process::ExitStatus> {
    Command::new("systemctl")
        .arg("--user")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| io::Error::other(format!("cannot run systemctl: {e}")))
}

fn check(status: std::process::ExitStatus, what: &str) -> io::Result<()> {
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "systemctl {what} failed ({status})"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::{installed_path, is_own_service, unit};

    #[test]
    fn a_binary_replaced_while_running_is_found_at_its_path() {
        assert_eq!(
            installed_path("/home/a/.local/bin/yawp (deleted)"),
            "/home/a/.local/bin/yawp"
        );
        assert_eq!(installed_path("/usr/bin/yawp"), "/usr/bin/yawp");
    }

    #[test]
    fn only_the_login_service_manages_its_own_memory() {
        let apps = "0::/user.slice/user-1000.slice/user@1000.service/app.slice";
        assert!(is_own_service(&format!("{apps}/yawp.service\n")));
        assert!(!is_own_service(&format!("{apps}/app-terminal.scope\n")));
        assert!(!is_own_service(&format!("{apps}/not-yawp.service\n")));
    }

    #[test]
    fn paths_with_spaces_and_specials_are_quoted_for_systemd() {
        let text = unit("/home/a b/100%/\"y\"/$HOME/yawp");
        assert!(text.contains("ExecStart=\"/home/a b/100%%/\\\"y\\\"/$$HOME/yawp\" daemon\n"));
        assert!(text.contains("[Install]"));
        assert!(!text.contains("# systemd user service"));
    }
}

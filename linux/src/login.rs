//! Starting yawp at login: uses a systemd user service (`yawp.service`) on
//! sessions managed by `graphical-session.target` (GNOME, KDE, uwsm/Omarchy),
//! and a standard XDG autostart `.desktop` entry on desktops that do not start
//! `graphical-session.target` (Linux Mint Cinnamon, Xfce, MATE, plain i3/Sway).

use std::{
    env, fs, io,
    process::{Command, Stdio},
};

const UNIT: &str = "yawp.service";
const AUTOSTART_FILE: &str = "io.github.bebhuvan.Yawp.desktop";
const TEMPLATE: &str = include_str!("../../dist/yawp.service");

/// Whether login autostart is enabled for the active session's mechanism.
///
/// # Errors
/// When neither systemd nor the XDG autostart directory can be checked.
pub fn enabled() -> io::Result<bool> {
    if has_systemd_graphical_session() {
        return Ok(systemctl(&["is-enabled", "--quiet", UNIT]).is_ok_and(|s| s.success()));
    }
    Ok(crate::paths::autostart()?.join(AUTOSTART_FILE).is_file())
}

/// Installs and enables, or disables, login autostart. Enabling does not
/// start it now: this process already is yawp.
///
/// # Errors
/// When the service/autostart file cannot be written or `systemctl` fails.
pub fn set(enable: bool) -> io::Result<()> {
    let autostart_path = crate::paths::autostart()?.join(AUTOSTART_FILE);
    if enable {
        let exe = env::current_exe()?;
        let exe = installed_path(&exe.to_string_lossy()).to_owned();
        if has_systemd_graphical_session() {
            let dir = crate::paths::user_services()?;
            fs::create_dir_all(&dir)?;
            fs::write(dir.join(UNIT), unit(&exe))?;
            check(systemctl(&["daemon-reload"])?, "daemon-reload")?;
            check(systemctl(&["enable", UNIT])?, "enable")?;
            remove_if_exists(&autostart_path)?;
            Ok(())
        } else {
            let dir = crate::paths::autostart()?;
            fs::create_dir_all(&dir)?;
            fs::write(&autostart_path, autostart_entry(&exe))?;
            // Clean up any stale systemd unit so yawp is not started twice.
            let _ = systemctl(&["disable", UNIT]);
            Ok(())
        }
    } else {
        remove_if_exists(&autostart_path)?;
        if systemctl(&["is-enabled", "--quiet", UNIT]).is_ok_and(|s| s.success()) {
            check(systemctl(&["disable", UNIT])?, "disable")?;
        }
        Ok(())
    }
}

fn has_systemd_graphical_session() -> bool {
    systemctl(&["is-active", "--quiet", "graphical-session.target"]).is_ok_and(|s| s.success())
}

fn remove_if_exists(path: &std::path::Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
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

/// Desktop Entry specification autostart file for non-systemd graphical sessions.
/// Per the spec, `Exec=` argument quoting (`\"`, `\$`, `` \` ``, `\\`) is applied
/// first, then `.desktop` keyfile string escaping (`\` → `\\`) so `GKeyFile` parses
/// paths containing spaces, `$`, or backslashes without rejecting unknown escapes.
fn autostart_entry(exe: &str) -> String {
    let exec_quoted = exe
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
        .replace('`', "\\`")
        .replace('%', "%%");
    let keyfile_escaped = exec_quoted.replace('\\', "\\\\");
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=yawp\n\
         Comment=Fast local voice typing\n\
         Exec=\"{keyfile_escaped}\" daemon\n\
         Icon=io.github.bebhuvan.Yawp\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n"
    )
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
    use super::{autostart_entry, installed_path, is_own_service, unit};

    #[test]
    fn autostart_entry_quotes_paths_and_runs_daemon() {
        let text = autostart_entry("/home/a b/100%/\"y\"/$HOME/yawp");
        assert!(text.contains("Exec=\"/home/a b/100%%/\\\\\"y\\\\\"/\\\\$HOME/yawp\" daemon\n"));
        assert!(text.contains("[Desktop Entry]\n"));
        assert!(text.contains("X-GNOME-Autostart-enabled=true\n"));
    }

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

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
        fs::write(dir.join(UNIT), unit(&exe.to_string_lossy()))?;
        check(systemctl(&["daemon-reload"])?, "daemon-reload")?;
        check(systemctl(&["enable", UNIT])?, "enable")
    } else {
        check(systemctl(&["disable", UNIT])?, "disable")
    }
}

/// The unit text for a binary at `exe`, quoted for systemd: double quotes
/// around the path, backslashes and quotes escaped, `%` doubled.
fn unit(exe: &str) -> String {
    let quoted = exe
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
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
    use super::unit;

    #[test]
    fn paths_with_spaces_and_specials_are_quoted_for_systemd() {
        let text = unit("/home/a b/100%/\"y\"/yawp");
        assert!(text.contains("ExecStart=\"/home/a b/100%%/\\\"y\\\"/yawp\" daemon\n"));
        assert!(text.contains("[Install]"));
        assert!(!text.contains("# systemd user service"));
    }
}

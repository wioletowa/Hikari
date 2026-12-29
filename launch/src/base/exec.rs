//! Starting programs from the daemon so they outlive it and behave like normal processes.

use std::{
    io,
    os::unix::process::CommandExt,
    process::{Command, Stdio},
};

use super::Spawn;

/// Starts `spawn` detached: own session, no stdio, default signal mask, reaped on a thread.
/// `terminal` is the emulator command line for `Spawn::terminal`, e.g. `["foot", "-e"]`.
pub fn spawn(spawn: &Spawn, terminal: &[String]) -> io::Result<()> {
    let mut argv: Vec<&str> = Vec::new();
    if spawn.terminal {
        argv.extend(terminal.iter().map(String::as_str));
    }
    argv.extend(spawn.argv.iter().map(String::as_str));
    let Some((prog, args)) = argv.split_first() else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "empty command"));
    };
    let mut cmd = Command::new(prog);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = &spawn.cwd {
        cmd.current_dir(dir);
    }
    // SAFETY: only async-signal-safe libc calls between fork and exec.
    unsafe {
        cmd.pre_exec(|| {
            // The event loop blocks SIGINT/SIGTERM and children inherit the mask; an app
            // started with them blocked could not be closed normally.
            let mut set: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigprocmask(libc::SIG_SETMASK, &set, std::ptr::null_mut());
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    log::info!("started {argv:?} (pid {})", child.id());
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Commands that end the session or stop the machine. Wherever the launcher would run
/// one (a typed command, a desktop file, a configured action), it asks for a second Enter.
pub const POWER_COMMANDS: &[&str] = &[
    "reboot", "poweroff", "shutdown", "halt", "kexec", "init", "telinit",
];

/// Whether `argv` would stop the machine or end the session: a power command itself, or
/// `systemctl`/`loginctl` with a power verb, or a shell line containing any of them.
pub fn is_power_action(argv: &[String]) -> bool {
    const VERBS: &[&str] = &[
        "reboot",
        "poweroff",
        "halt",
        "kexec",
        "suspend",
        "hibernate",
        "hybrid-sleep",
        "suspend-then-hibernate",
        "soft-reboot",
        "terminate-session",
        "terminate-user",
        "kill-session",
        "kill-user",
        "emergency",
        "rescue",
        "isolate",
        "default",
    ];
    let words: Vec<&str> = argv
        .iter()
        .flat_map(|a| a.split(|c: char| c.is_whitespace() || ";&|()`$".contains(c)))
        .filter(|w| !w.is_empty())
        .collect();
    let name = |w: &str| w.rsplit('/').next().unwrap_or(w).to_owned();
    words.iter().enumerate().any(|(i, w)| {
        let n = name(w);
        POWER_COMMANDS.contains(&n.as_str())
            || ((n == "systemctl" || n == "loginctl")
                && words[i + 1..].iter().any(|v| VERBS.contains(v)))
            || (n == "niri" && words[i + 1..].contains(&"quit"))
    })
}

/// Terminal command line: `$TERMINAL -e`, else the first known emulator on PATH.
pub fn default_terminal() -> Vec<String> {
    if let Ok(t) = std::env::var("TERMINAL")
        && !t.is_empty()
    {
        return vec![t, "-e".into()];
    }
    const KNOWN: &[(&str, &str)] = &[
        ("foot", "-e"),
        ("kitty", "-e"),
        ("alacritty", "-e"),
        ("wezterm", "start"),
        ("ghostty", "-e"),
        ("xterm", "-e"),
    ];
    for (name, flag) in KNOWN {
        if which(name) {
            return vec![(*name).into(), (*flag).into()];
        }
    }
    vec!["xterm".into(), "-e".into()]
}

pub(crate) fn which(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn power_actions() {
        for yes in [
            &["reboot"][..],
            &["/usr/bin/poweroff"],
            &["shutdown", "-h", "now"],
            &["systemctl", "suspend"],
            &["systemctl", "--no-wall", "reboot"],
            &["loginctl", "terminate-session", "2"],
            &["sh", "-c", "sleep 1; reboot"],
            &["sh", "-c", "echo x && systemctl poweroff"],
            &["niri", "msg", "action", "quit"],
        ] {
            assert!(is_power_action(&argv(yes)), "{yes:?}");
        }
        for no in [
            &["systemctl", "status"][..],
            &["sh", "-c", "touch rebooted"],
            &["rebootctl"],
            &["loginctl"],
            &["echo", "hi"],
        ] {
            assert!(!is_power_action(&argv(no)), "{no:?}");
        }
    }
}

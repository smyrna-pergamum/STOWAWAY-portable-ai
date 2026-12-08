//! Small helpers shared by the builder modules.

#[cfg(windows)]
use std::process::{Command, Output};

/// Error type sent to the UI: always a readable English sentence.
pub type Res<T> = Result<T, String>;

pub fn err<E: std::fmt::Display>(ctx: &str) -> impl Fn(E) -> String + '_ {
    move |e| format!("{ctx}: {e}")
}

/// HTTP agent with a fixed user agent and sane timeouts.
pub fn http() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .user_agent(concat!("stowaway-builder/", env!("CARGO_PKG_VERSION")))
        .timeout_connect(std::time::Duration::from_secs(20))
        .timeout_read(std::time::Duration::from_secs(60))
        .build()
}

pub fn get_json(url: &str) -> Res<serde_json::Value> {
    let resp = http().get(url).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("{url} answered HTTP {code}"),
        other => format!("Could not reach {url}: {other}"),
    })?;
    resp.into_json().map_err(err("Unexpected answer"))
}

/// Runs PowerShell without a console window and returns stdout.
#[cfg(windows)]
pub fn powershell(script: &str) -> Res<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out: Output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(err("Could not start PowerShell"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

#[cfg(not(windows))]
pub fn powershell(_script: &str) -> Res<String> {
    Err("Stowaway Builder v0.1 runs on Windows only.".into())
}

pub fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1_073_741_824.0)
}

//! Child processes that die with Stowaway: a Windows Job Object (kill on close) and explicit kills.

use std::net::TcpListener;
use std::process::{Child, Command};
use std::sync::Mutex;

pub struct Procs {
    children: Mutex<Vec<(String, Child)>>,
    #[cfg(windows)]
    job: isize,
}

impl Procs {
    pub fn new() -> Self {
        Procs {
            children: Mutex::new(vec![]),
            #[cfg(windows)]
            job: win::create_job(),
        }
    }

    pub fn spawn(&self, name: &str, mut cmd: Command) -> Result<u32, String> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let child = cmd.spawn().map_err(|e| format!("Could not start {name}: {e}"))?;
        let pid = child.id();
        #[cfg(windows)]
        win::assign(self.job, &child);
        self.children.lock().unwrap().push((name.to_string(), child));
        Ok(pid)
    }

    /// Exit code if the named process has stopped.
    pub fn exited(&self, name: &str) -> Option<i32> {
        let mut list = self.children.lock().unwrap();
        for (n, c) in list.iter_mut() {
            if n == name {
                if let Ok(Some(status)) = c.try_wait() {
                    return Some(status.code().unwrap_or(-1));
                }
                return None;
            }
        }
        Some(-1)
    }

    pub fn kill(&self, name: &str) {
        let mut list = self.children.lock().unwrap();
        list.retain_mut(|(n, c)| {
            if n == name {
                let _ = c.kill();
                let _ = c.wait();
                false
            } else {
                true
            }
        });
    }

    pub fn kill_all(&self) {
        let mut list = self.children.lock().unwrap();
        for (_, c) in list.iter_mut() {
            let _ = c.kill();
            let _ = c.wait();
        }
        list.clear();
    }
}

impl Drop for Procs {
    fn drop(&mut self) {
        self.kill_all();
    }
}

#[cfg(windows)]
mod win {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::*;

    pub fn create_job() -> isize {
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return 0;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            job as isize
        }
    }

    pub fn assign(job: isize, child: &std::process::Child) {
        if job != 0 {
            unsafe {
                AssignProcessToJobObject(job as _, child.as_raw_handle() as _);
            }
        }
    }
}

/// The preferred port if free, otherwise the next free one.
pub fn free_port(preferred: u16) -> u16 {
    for p in preferred..preferred.saturating_add(200) {
        if TcpListener::bind(("127.0.0.1", p)).is_ok() {
            return p;
        }
    }
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(preferred)
}

pub fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    getrandom::getrandom(&mut b).expect("system random source");
    hex::encode(b)
}

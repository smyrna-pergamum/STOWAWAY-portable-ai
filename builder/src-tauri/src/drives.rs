//! Removable drive listing and the elevated exFAT format step.
//!
//! Only USB / SD bus disks that are neither the boot nor the system disk are ever listed.
//! Formatting runs in a separate elevated PowerShell (UAC) which checks the disk number,
//! serial number and size again right before it erases anything.

use crate::util::{err, powershell, Res};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Drive {
    pub letter: String,
    pub label: String,
    pub fs: String,
    pub size: u64,
    pub free: u64,
    pub disk_number: u32,
    pub disk_size: u64,
    pub disk_name: String,
    pub serial: String,
    pub partitions: u32,
}

const LIST_PS: &str = r#"
$ErrorActionPreference = 'Stop'
$out = @()
foreach ($d in Get-Disk | Where-Object { @('USB','SD','MMC') -contains [string]$_.BusType -and -not $_.IsBoot -and -not $_.IsSystem }) {
  $parts = @(Get-Partition -DiskNumber $d.Number -ErrorAction SilentlyContinue)
  foreach ($p in $parts | Where-Object { $_.DriveLetter -and $_.DriveLetter -ne [char]0 }) {
    $v = Get-Volume -DriveLetter $p.DriveLetter -ErrorAction SilentlyContinue
    if (-not $v) { continue }
    $out += [pscustomobject]@{
      letter = [string]$p.DriveLetter; label = [string]$v.FileSystemLabel; fs = [string]$v.FileSystem
      size = [int64]$v.Size; free = [int64]$v.SizeRemaining
      diskNumber = [int]$d.Number; diskSize = [int64]$d.Size; diskName = [string]$d.FriendlyName
      serial = ([string]$d.SerialNumber).Trim(); partitions = $parts.Count
    }
  }
}
ConvertTo-Json -InputObject @($out) -Compress -Depth 3
"#;

/// Programs running from the drive (Stowaway, llama-server, the agent). Their files are locked, so
/// writing to the drive would stop halfway. Empty if none, or if Windows can't tell us.
pub fn running_from(letter: &str) -> Vec<String> {
    let letter: String = letter
        .chars()
        .filter(|c| c.is_ascii_alphabetic())
        .take(1)
        .collect();
    if letter.is_empty() {
        return vec![];
    }
    let script = format!(
        "Get-CimInstance Win32_Process | Where-Object {{ $_.ExecutablePath -like '{letter}:\\*' }} | ForEach-Object {{ $_.Name }}"
    );
    let mut names: Vec<String> = powershell(&script)
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Stops with a clear message when something still runs from the drive.
pub fn ensure_idle(letter: &str) -> Res<()> {
    let names = running_from(letter);
    if names.is_empty() {
        return Ok(());
    }
    Err(format!(
        "Stowaway is still running from {letter}: ({}). Click \"Stop and exit\" in Stowaway (or close it), then try again. Nothing was changed.",
        names.join(", ")
    ))
}

pub fn list() -> Res<Vec<Drive>> {
    let raw = powershell(LIST_PS).map_err(err("Could not list USB drives"))?;
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(vec![]);
    }
    serde_json::from_str(raw).map_err(err("Could not read the drive list"))
}

/// Elevated format script. Arguments: disk number, expected serial, expected disk size, letter, label, log file.
const FORMAT_PS: &str = r#"
param([int]$Disk, [string]$Serial, [int64]$Size, [string]$Letter, [string]$Label, [string]$Log)
$ErrorActionPreference = 'Stop'
try {
  $d = Get-Disk -Number $Disk
  if (@('USB','SD','MMC') -notcontains [string]$d.BusType -or $d.IsBoot -or $d.IsSystem) { throw "Disk $Disk is not a removable disk." }
  if ([int64]$d.Size -ne $Size -or ([string]$d.SerialNumber).Trim() -ne $Serial) { throw "The USB drive changed. Nothing was erased." }
  $parts = @(Get-Partition -DiskNumber $Disk -ErrorAction SilentlyContinue)
  $own = $parts | Where-Object { [string]$_.DriveLetter -eq $Letter }
  if ($parts.Count -eq 1 -and $own) {
    Format-Volume -DriveLetter $Letter -FileSystem exFAT -NewFileSystemLabel $Label -AllocationUnitSize 1048576 -Force -Confirm:$false | Out-Null
  } else {
    Clear-Disk -Number $Disk -RemoveData -RemoveOEM -Confirm:$false
    $style = if ($Size -gt 2TB) { 'GPT' } else { 'MBR' }
    Initialize-Disk -Number $Disk -PartitionStyle $style -ErrorAction SilentlyContinue
    New-Partition -DiskNumber $Disk -UseMaximumSize -DriveLetter $Letter |
      Format-Volume -FileSystem exFAT -NewFileSystemLabel $Label -AllocationUnitSize 1048576 -Force -Confirm:$false | Out-Null
  }
  "OK" | Out-File $Log -Encoding utf8
} catch {
  "ERROR: $($_.Exception.Message)" | Out-File $Log -Encoding utf8
  exit 1
}
"#;

pub fn format_exfat(drive: &Drive, label: &str) -> Res<()> {
    let dir = std::env::temp_dir().join("stowaway-builder");
    std::fs::create_dir_all(&dir).map_err(err("Could not create a temp folder"))?;
    let script = dir.join("format.ps1");
    let log = dir.join("format.log");
    let _ = std::fs::remove_file(&log);
    // UTF-8 with BOM so Windows PowerShell 5.1 reads non-ASCII paths correctly.
    let mut body = vec![0xEF, 0xBB, 0xBF];
    body.extend_from_slice(FORMAT_PS.as_bytes());
    std::fs::write(&script, body).map_err(err("Could not write the format helper"))?;

    let label: String = label
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(11)
        .collect();
    let label = if label.is_empty() {
        "STOWAWAY".to_string()
    } else {
        label
    };
    let q = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let args = format!(
        "'-NoProfile','-ExecutionPolicy','Bypass','-File',{},'-Disk','{}','-Serial',{},'-Size','{}','-Letter',{},'-Label',{},'-Log',{}",
        q(&format!("\"{}\"", script.display())),
        drive.disk_number,
        q(&format!("\"{}\"", drive.serial)),
        drive.disk_size,
        q(&drive.letter),
        q(&label),
        q(&format!("\"{}\"", log.display())),
    );
    let launch = format!(
        "$p = Start-Process powershell.exe -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList @({args}); exit $p.ExitCode"
    );
    let run = powershell(&launch);
    let result = std::fs::read_to_string(&log).unwrap_or_default();
    let result = result.trim_start_matches('\u{feff}').trim();
    if result == "OK" {
        return Ok(());
    }
    if let Some(msg) = result.strip_prefix("ERROR: ") {
        return Err(format!("Format failed: {msg}"));
    }
    match run {
        Err(e) if e.contains("canceled") || e.contains("cancelled") => {
            Err("Format was cancelled at the Windows permission prompt. Nothing was erased.".into())
        }
        Err(e) => Err(format!("Format failed: {e}")),
        Ok(_) => Err("Format did not finish. Nothing was written.".into()),
    }
}

/// Windows reads a drive's icon and label from `autorun.inf` only when the drive is mounted, so a
/// freshly prepared stick keeps the plain drive icon until it is plugged in again. Dismounting the
/// volume (no admin rights needed for a removable drive) makes Windows mount it again at once and
/// read the new icon. Best effort: nothing happens while a program holds files open on the drive.
pub fn refresh_icon(letter: &str) {
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn CreateFileW(
                name: *const u16,
                access: u32,
                share: u32,
                sa: *mut c_void,
                disp: u32,
                flags: u32,
                tmpl: *mut c_void,
            ) -> *mut c_void;
            fn DeviceIoControl(
                h: *mut c_void,
                code: u32,
                i: *mut c_void,
                il: u32,
                o: *mut c_void,
                ol: u32,
                ret: *mut u32,
                ov: *mut c_void,
            ) -> i32;
            fn CloseHandle(h: *mut c_void) -> i32;
        }
        const LOCK: u32 = 0x0009_0018;
        const UNLOCK: u32 = 0x0009_001C;
        const DISMOUNT: u32 = 0x0009_0020;
        let Some(l) = letter.chars().next().filter(char::is_ascii_alphabetic) else {
            return;
        };
        let name: Vec<u16> = std::ffi::OsStr::new(&format!(r"\.\{l}:"))
            .encode_wide()
            .chain([0])
            .collect();
        unsafe {
            // GENERIC_READ | GENERIC_WRITE, share read+write, OPEN_EXISTING
            let h = CreateFileW(
                name.as_ptr(),
                0xC000_0000,
                3,
                std::ptr::null_mut(),
                3,
                0,
                std::ptr::null_mut(),
            );
            if h.is_null() || h as isize == -1 {
                return;
            }
            let mut n = 0u32;
            let mut io = |code: u32| {
                DeviceIoControl(
                    h,
                    code,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    0,
                    &mut n as *mut u32,
                    std::ptr::null_mut(),
                ) != 0
            };
            let mut locked = false;
            for _ in 0..10 {
                locked = io(LOCK);
                if locked {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            if locked {
                io(DISMOUNT);
                io(UNLOCK);
            }
            CloseHandle(h);
        }
        std::thread::sleep(std::time::Duration::from_millis(800));
    }
    #[cfg(not(windows))]
    let _ = letter;
}

//! USB drives: listing, the exFAT format step, eject.
//!
//! Only external USB / SD disks that are not the system disk are ever listed.
//! - Windows: PowerShell storage cmdlets; formatting runs in a separate elevated PowerShell (UAC)
//!   which checks the disk number, serial number and size again right before it erases anything.
//! - macOS: `diskutil` (an administrator password is asked only if macOS wants one).
//! - Linux: `lsblk`, and `pkexec` for a root script that checks the disk again before erasing.
//!
//! A drive is keyed by `letter`: the drive letter on Windows ("D"), the mount point elsewhere.
// The macOS/Linux helpers are tested on every system but only used there.
#![cfg_attr(windows, allow(dead_code))]

#[allow(unused_imports)]
use crate::util::{err, powershell, Res};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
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
    /// Folder the drive is mounted at ("D:\\", "/Volumes/STOWAWAY", "/media/me/STOWAWAY").
    #[serde(default)]
    pub mount: String,
    /// How the drive is named in the builder ("D:", "STOWAWAY (/Volumes/STOWAWAY)").
    #[serde(default)]
    pub display: String,
    /// The whole disk on macOS and Linux (/dev/disk4, /dev/sdb); empty on Windows.
    #[serde(default)]
    pub device: String,
    /// What the user types to confirm erasing: the letter, or the disk's name (disk4, sdb).
    #[serde(default)]
    pub confirm: String,
}

impl Drive {
    /// The drive's top folder.
    pub fn root(&self) -> PathBuf {
        root_of(&self.letter)
    }
    /// Same disk as `other`, as far as the system can tell.
    pub fn same_as(&self, other: &Drive) -> bool {
        self.letter == other.letter && self.serial == other.serial && self.disk_size == other.disk_size
    }
}

/// The top folder for a drive key: "D" → D:\, a mount point stays itself.
pub fn root_of(key: &str) -> PathBuf {
    if cfg!(windows) {
        let l: String = key.chars().filter(|c| c.is_ascii_alphabetic()).take(1).collect();
        PathBuf::from(format!("{l}:\\"))
    } else {
        PathBuf::from(key)
    }
}

pub fn list() -> Res<Vec<Drive>> {
    list_os()
}

/// Programs running from the drive (Stowaway, llama-server, the agent). Their files are locked, so
/// writing to the drive would stop halfway. Empty if none, or if the system can't tell us.
pub fn running_from(key: &str) -> Vec<String> {
    let mut names = running_os(key);
    names.sort();
    names.dedup();
    names
}

/// Stops with a clear message when something still runs from the drive.
pub fn ensure_idle(key: &str) -> Res<()> {
    let names = running_from(key);
    if names.is_empty() {
        return Ok(());
    }
    let shown = if cfg!(windows) { format!("{key}:") } else { key.to_string() };
    Err(format!(
        "Stowaway is still running from {shown} ({}). Click \"Stop and exit\" in Stowaway (or close it), then try again. Nothing was changed.",
        names.join(", ")
    ))
}

/// Erases the drive and makes one exFAT volume. Returns the drive as it is mounted afterwards
/// (on macOS and Linux the mount point follows the new label).
pub fn format_exfat(drive: &Drive, label: &str) -> Res<Drive> {
    format_os(drive, label)?;
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(750));
        if let Ok(now) = list() {
            let found = now.into_iter().find(|d| {
                if cfg!(windows) {
                    d.letter == drive.letter && d.disk_size == drive.disk_size
                } else {
                    d.device == drive.device && d.disk_size == drive.disk_size
                }
            });
            if let Some(d) = found {
                return Ok(d);
            }
        }
    }
    Err("The drive was formatted but did not come back. Unplug it, plug it in again and repair it from the builder.".into())
}

/// Ejects the drive with this key.
pub fn eject(key: &str) -> Res<()> {
    // The key may also be the drive's top folder (what the prepare step reports).
    let want = PathBuf::from(key);
    let drive = list()?
        .into_iter()
        .find(|d| d.letter == key || d.root() == want || PathBuf::from(&d.mount) == want)
        .ok_or("The drive is no longer connected.")?;
    eject_os(&drive)
}

// ---------------------------------------------------------------------------------------------
// Windows
// ---------------------------------------------------------------------------------------------

#[cfg(windows)]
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

#[cfg(windows)]
fn list_os() -> Res<Vec<Drive>> {
    let raw = powershell(LIST_PS).map_err(err("Could not list USB drives"))?;
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(vec![]);
    }
    let mut v: Vec<Drive> = serde_json::from_str(raw).map_err(err("Could not read the drive list"))?;
    for d in &mut v {
        d.mount = format!("{}:\\", d.letter);
        d.display = format!("{}:", d.letter);
        d.confirm = d.letter.clone();
    }
    Ok(v)
}

#[cfg(windows)]
fn running_os(letter: &str) -> Vec<String> {
    let letter: String = letter.chars().filter(|c| c.is_ascii_alphabetic()).take(1).collect();
    if letter.is_empty() {
        return vec![];
    }
    let script = format!(
        "Get-CimInstance Win32_Process | Where-Object {{ $_.ExecutablePath -like '{letter}:\\*' }} | ForEach-Object {{ $_.Name }}"
    );
    powershell(&script)
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

#[cfg(windows)]
fn eject_os(drive: &Drive) -> Res<()> {
    let l = &drive.letter;
    powershell(&format!(
        "(New-Object -ComObject Shell.Application).Namespace(17).ParseName('{l}:').InvokeVerb('Eject'); Start-Sleep 2; if (Test-Path '{l}:\') {{ exit 1 }}"
    ))
    .map(|_| ())
    .map_err(|_| "Windows could not eject the drive. Close any window that uses it and try again.".to_string())
}

#[cfg(windows)]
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

#[cfg(windows)]
fn format_os(drive: &Drive, label: &str) -> Res<()> {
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
        let name: Vec<u16> = std::ffi::OsStr::new(&format!(r"\\.\{l}:"))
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


// ---------------------------------------------------------------------------------------------
// macOS and Linux. A drive is keyed by its mount point (`letter` holds it), `device` is the whole
// disk (/dev/disk4, /dev/sdb). Only external USB / SD disks are listed, never the system disk.
// ---------------------------------------------------------------------------------------------

/// Filesystem names as the rest of the builder spells them (Windows style).
pub fn fs_name(raw: &str) -> String {
    match raw.to_lowercase().as_str() {
        "exfat" => "exFAT".into(),
        "vfat" | "fat32" | "msdos" | "fat" => "FAT32".into(),
        "ntfs" => "NTFS".into(),
        "" => String::new(),
        other => other.to_string(),
    }
}

fn base_name(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string())
}

fn unix_drive(
    mount: &str,
    label: &str,
    fs: &str,
    size: u64,
    free: u64,
    device: &str,
    disk_size: u64,
    disk_name: &str,
    serial: &str,
    partitions: u32,
) -> Drive {
    let shown = if label.is_empty() { base_name(mount) } else { label.to_string() };
    Drive {
        letter: mount.to_string(),
        label: label.to_string(),
        fs: fs_name(fs),
        size,
        free,
        disk_number: 0,
        disk_size,
        disk_name: if disk_name.trim().is_empty() { "USB drive".into() } else { disk_name.trim().to_string() },
        serial: serial.trim().to_string(),
        partitions,
        mount: mount.to_string(),
        display: format!("{shown} ({mount})"),
        device: device.to_string(),
        confirm: base_name(device),
    }
}

/// Linux: drives from `lsblk -J -b -o NAME,PATH,TYPE,SIZE,MODEL,SERIAL,TRAN,RM,HOTPLUG,MOUNTPOINT,FSTYPE,LABEL`.
/// `space(mount)` gives (size, free) of a mounted filesystem.
pub fn parse_lsblk(json: &str, space: &dyn Fn(&str) -> Option<(u64, u64)>) -> Vec<Drive> {
    let v: serde_json::Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(_) => return vec![],
    };
    let num = |x: &serde_json::Value| -> u64 {
        x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse().ok())).unwrap_or(0)
    };
    let flag = |x: &serde_json::Value| -> bool {
        x.as_bool().unwrap_or_else(|| matches!(x.as_str(), Some("1") | Some("true")) || x.as_u64() == Some(1))
    };
    let s = |x: &serde_json::Value| x.as_str().unwrap_or("").to_string();
    let mut out = vec![];
    for d in v["blockdevices"].as_array().into_iter().flatten() {
        if s(&d["type"]) != "disk" {
            continue;
        }
        let tran = s(&d["tran"]).to_lowercase();
        let name = s(&d["name"]);
        let external = tran == "usb" || tran == "mmc" || name.starts_with("mmcblk") || (flag(&d["rm"]) && flag(&d["hotplug"]));
        if !external {
            continue;
        }
        let parts: Vec<&serde_json::Value> = d["children"].as_array().map(|c| c.iter().collect()).unwrap_or_default();
        let vols: Vec<&serde_json::Value> = if parts.is_empty() { vec![d] } else { parts.clone() };
        // Never the disk the computer runs from.
        let system = vols.iter().any(|p| {
            let m = s(&p["mountpoint"]);
            m == "/" || m.starts_with("/boot") || m == "/home" || m == "/usr" || m == "[SWAP]"
        });
        if system {
            continue;
        }
        let path = if s(&d["path"]).is_empty() { format!("/dev/{name}") } else { s(&d["path"]) };
        for p in vols {
            let mount = s(&p["mountpoint"]);
            if mount.is_empty() {
                continue;
            }
            let (size, free) = space(&mount).unwrap_or((num(&p["size"]), 0));
            out.push(unix_drive(
                &mount,
                &s(&p["label"]),
                &s(&p["fstype"]),
                size,
                free,
                &path,
                num(&d["size"]),
                &s(&d["model"]),
                &s(&d["serial"]),
                parts.len().max(1) as u32,
            ));
        }
    }
    out
}

/// macOS: one whole disk from `diskutil list -plist external physical` (its AllDisksAndPartitions
/// entry) plus `diskutil info -plist` of the disk. `vol_info(id)` gives a volume's (filesystem, label).
#[cfg(target_os = "macos")]
fn mac_disk(
    entry: &plist::Dictionary,
    disk: &plist::Dictionary,
    vol_info: &dyn Fn(&str) -> (String, String),
    space: &dyn Fn(&str) -> Option<(u64, u64)>,
) -> Vec<Drive> {
    let s = |d: &plist::Dictionary, k: &str| d.get(k).and_then(|v| v.as_string()).unwrap_or("").to_string();
    let n = |d: &plist::Dictionary, k: &str| d.get(k).and_then(|v| v.as_unsigned_integer()).unwrap_or(0);
    let b = |d: &plist::Dictionary, k: &str| d.get(k).and_then(|v| v.as_boolean()).unwrap_or(false);
    if b(disk, "Internal") {
        return vec![];
    }
    let bus = s(disk, "BusProtocol").to_lowercase();
    if !(bus.contains("usb") || bus.contains("secure digital") || bus.contains("sd") || b(disk, "Ejectable")) {
        return vec![];
    }
    let id = s(entry, "DeviceIdentifier");
    let parts: Vec<plist::Dictionary> = entry
        .get("Partitions")
        .and_then(|p| p.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_dictionary().cloned()).collect())
        .unwrap_or_default();
    let vols = if parts.is_empty() { vec![entry.clone()] } else { parts.clone() };
    let mut out = vec![];
    for p in &vols {
        let mount = s(p, "MountPoint");
        if mount.is_empty() || mount == "/" {
            continue;
        }
        let (fs, label) = vol_info(&s(p, "DeviceIdentifier"));
        let label = if label.is_empty() { s(p, "VolumeName") } else { label };
        let (size, free) = space(&mount).unwrap_or((n(p, "Size"), 0));
        out.push(unix_drive(
            &mount,
            &label,
            &fs,
            size,
            free,
            &format!("/dev/{id}"),
            n(entry, "Size"),
            &s(disk, "MediaName"),
            &s(disk, "DiskUUID"),
            parts.len().max(1) as u32,
        ));
    }
    out
}

/// Size and free space of a mounted filesystem.
#[cfg(unix)]
fn space(mount: &str) -> Option<(u64, u64)> {
    let c = std::ffi::CString::new(mount).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let unit = st.f_frsize as u64;
    Some((st.f_blocks as u64 * unit, st.f_bavail as u64 * unit))
}

#[cfg(unix)]
fn run(cmd: &str, args: &[&str]) -> Res<String> {
    let out = std::process::Command::new(cmd)
        .args(args)
        .output()
        .map_err(|e| format!("Could not run {cmd}: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let msg = if msg.is_empty() { String::from_utf8_lossy(&out.stdout).trim().to_string() } else { msg };
        return Err(msg);
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

#[cfg(target_os = "linux")]
fn list_os() -> Res<Vec<Drive>> {
    let raw = run(
        "lsblk",
        &["-J", "-b", "-o", "NAME,PATH,TYPE,SIZE,MODEL,SERIAL,TRAN,RM,HOTPLUG,MOUNTPOINT,FSTYPE,LABEL"],
    )
    .map_err(|e| format!("Could not list USB drives: {e}"))?;
    Ok(parse_lsblk(&raw, &space))
}

#[cfg(target_os = "macos")]
fn plist_of(args: &[&str]) -> Option<plist::Dictionary> {
    let out = run("diskutil", args).ok()?;
    plist::Value::from_reader_xml(out.as_bytes()).ok()?.into_dictionary()
}

#[cfg(target_os = "macos")]
fn list_os() -> Res<Vec<Drive>> {
    let all = plist_of(&["list", "-plist", "external", "physical"]).ok_or("Could not list USB drives.")?;
    let mut out = vec![];
    for e in all.get("AllDisksAndPartitions").and_then(|v| v.as_array()).into_iter().flatten() {
        let Some(entry) = e.as_dictionary() else { continue };
        let Some(id) = entry.get("DeviceIdentifier").and_then(|v| v.as_string()) else { continue };
        let Some(disk) = plist_of(&["info", "-plist", id]) else { continue };
        let vol_info = |vid: &str| -> (String, String) {
            plist_of(&["info", "-plist", vid])
                .map(|d| {
                    let g = |k: &str| d.get(k).and_then(|v| v.as_string()).unwrap_or("").to_string();
                    let fs = if g("FilesystemType").is_empty() { g("FilesystemName") } else { g("FilesystemType") };
                    (fs, g("VolumeName"))
                })
                .unwrap_or_default()
        };
        out.extend(mac_disk(entry, &disk, &vol_info, &space));
    }
    Ok(out)
}

/// The names of programs with files open on the drive (`lsof` on its mount point).
#[cfg(unix)]
fn running_os(mount: &str) -> Vec<String> {
    if mount.is_empty() || mount == "/" {
        return vec![];
    }
    // lsof exits 1 when nothing is open; its output is still what we want.
    let out = std::process::Command::new("lsof").args(["-Fc", "--", mount]).output();
    let Ok(out) = out else { return vec![] };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.strip_prefix('c'))
        .map(str::to_string)
        .collect()
}

/// A safe disk label: letters, digits, _ and -, at most 11 characters, upper case.
pub fn clean_label(label: &str) -> String {
    let l: String = label
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(11)
        .collect::<String>()
        .to_uppercase();
    if l.is_empty() { "STOWAWAY".into() } else { l }
}

#[cfg(target_os = "macos")]
fn format_os(drive: &Drive, label: &str) -> Res<()> {
    // Check again right before erasing: still an external disk of the same size.
    let id = base_name(&drive.device);
    let disk = plist_of(&["info", "-plist", &id]).ok_or("The USB drive is no longer connected. Nothing was erased.")?;
    let internal = disk.get("Internal").and_then(|v| v.as_boolean()).unwrap_or(true);
    let size = disk.get("Size").or_else(|| disk.get("TotalSize")).and_then(|v| v.as_unsigned_integer()).unwrap_or(0);
    if internal || size != drive.disk_size {
        return Err("The USB drive changed. Nothing was erased.".into());
    }
    let label = clean_label(label);
    let args = ["eraseDisk", "ExFAT", &label, "MBR", &drive.device];
    match run("diskutil", &args) {
        Ok(_) => Ok(()),
        Err(first) => {
            // Some Macs want an administrator for this: ask with the system's own password prompt.
            let script = format!(
                "do shell script \"/usr/sbin/diskutil eraseDisk ExFAT {label} MBR {}\" with administrator privileges",
                drive.device
            );
            run("osascript", &["-e", &script]).map(|_| ()).map_err(|e| {
                if e.contains("-128") || e.to_lowercase().contains("cancel") {
                    "Format was cancelled at the password prompt. Nothing was erased.".to_string()
                } else {
                    format!("Format failed: {first}")
                }
            })
        }
    }
}

/// Root script for Linux: checks the disk again, then one exFAT partition over the whole disk.
#[cfg(target_os = "linux")]
const FORMAT_SH: &str = r#"set -e
DISK="$1"; SIZE="$2"; LABEL="$3"
[ -b "$DISK" ] || { echo "The USB drive is no longer connected. Nothing was erased." >&2; exit 3; }
[ "$(lsblk -bdno SIZE "$DISK" | tr -d ' ')" = "$SIZE" ] || { echo "The USB drive changed. Nothing was erased." >&2; exit 3; }
if lsblk -lno MOUNTPOINT "$DISK" | grep -qE '^(/|/boot.*|/home|/usr|\[SWAP\])$'; then echo "This is a system disk. Nothing was erased." >&2; exit 3; fi
for p in $(lsblk -lnpo NAME "$DISK" | tail -n +2); do umount "$p" 2>/dev/null || true; done
wipefs -a -q "$DISK"
echo 'type=7' | sfdisk --quiet --label dos "$DISK"
udevadm settle 2>/dev/null || sleep 2
PART=$(lsblk -lnpo NAME "$DISK" | sed -n 2p)
[ -n "$PART" ] || { echo "The new partition did not appear." >&2; exit 4; }
mkfs.exfat -n "$LABEL" "$PART" >/dev/null
echo "$PART"
"#;

#[cfg(target_os = "linux")]
fn format_os(drive: &Drive, label: &str) -> Res<()> {
    let have = |c: &str| std::process::Command::new("sh").args(["-c", &format!("command -v {c}")]).output().map(|o| o.status.success()).unwrap_or(false);
    if !have("mkfs.exfat") {
        return Err("Formatting needs mkfs.exfat. Install the exfatprogs package (for example: sudo apt install exfatprogs), then try again. Nothing was erased.".into());
    }
    if !have("pkexec") {
        return Err("Formatting needs pkexec (polkit) to ask for your password. Nothing was erased.".into());
    }
    let label = clean_label(label);
    let size = drive.disk_size.to_string();
    let part = run("pkexec", &["sh", "-c", FORMAT_SH, "stowaway-format", &drive.device, &size, &label]).map_err(|e| {
        if e.contains("dismissed") || e.contains("Not authorized") || e.contains("126") {
            "Format was cancelled at the password prompt. Nothing was erased.".to_string()
        } else {
            format!("Format failed: {e}")
        }
    })?;
    let part = part.trim().lines().last().unwrap_or("").to_string();
    // Mount it again as the desktop would (under /media/<user>/<label>).
    let _ = run("udisksctl", &["mount", "-b", &part, "--no-user-interaction"]);
    Ok(())
}

#[cfg(target_os = "macos")]
fn eject_os(drive: &Drive) -> Res<()> {
    run("diskutil", &["eject", &drive.device])
        .map(|_| ())
        .map_err(|_| "macOS could not eject the drive. Close any window that uses it and try again.".to_string())
}

#[cfg(target_os = "linux")]
fn eject_os(drive: &Drive) -> Res<()> {
    let parts = run("lsblk", &["-lnpo", "NAME", &drive.device]).unwrap_or_default();
    for p in parts.lines().skip(1) {
        let _ = run("udisksctl", &["unmount", "-b", p.trim(), "--no-user-interaction"]);
    }
    let _ = run("udisksctl", &["power-off", "-b", &drive.device, "--no-user-interaction"]);
    if std::path::Path::new(&drive.mount).join("Stowaway").exists() {
        return Err("Linux could not eject the drive. Close any window that uses it and try again.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lsblk_usb_only() {
        let json = r#"{"blockdevices":[
          {"name":"nvme0n1","path":"/dev/nvme0n1","type":"disk","size":512110190592,"model":"Samsung SSD","serial":"S1","tran":"nvme","rm":false,"hotplug":false,"mountpoint":null,"fstype":null,"label":null,
           "children":[{"name":"nvme0n1p2","path":"/dev/nvme0n1p2","type":"part","size":511000000000,"mountpoint":"/","fstype":"ext4","label":null}]},
          {"name":"sdb","path":"/dev/sdb","type":"disk","size":31004295168,"model":"Intenso Speed Line","serial":"ABC123 ","tran":"usb","rm":true,"hotplug":true,"mountpoint":null,"fstype":null,"label":null,
           "children":[{"name":"sdb1","path":"/dev/sdb1","type":"part","size":31003246592,"mountpoint":"/media/me/STOWAWAY","fstype":"exfat","label":"STOWAWAY"}]},
          {"name":"sdc","path":"/dev/sdc","type":"disk","size":8000000000,"model":"Card","serial":"","tran":"usb","rm":"1","hotplug":"1","mountpoint":null,"fstype":"vfat","label":"CAM",
           "children":[]},
          {"name":"sdd","path":"/dev/sdd","type":"disk","size":64000000000,"model":"Ext SSD","serial":"X","tran":"usb","rm":false,"hotplug":true,"mountpoint":null,"fstype":null,"label":null,
           "children":[{"name":"sdd1","path":"/dev/sdd1","type":"part","size":64000000000,"mountpoint":"/","fstype":"ext4","label":null}]}
        ]}"#;
        let d = parse_lsblk(json, &|m| (m == "/media/me/STOWAWAY").then_some((31_000_000_000, 25_000_000_000)));
        assert_eq!(d.len(), 1, "{d:#?}");
        let s = &d[0];
        assert_eq!(s.letter, "/media/me/STOWAWAY");
        assert_eq!(s.mount, "/media/me/STOWAWAY");
        assert_eq!(s.fs, "exFAT");
        assert_eq!(s.free, 25_000_000_000);
        assert_eq!(s.device, "/dev/sdb");
        assert_eq!(s.confirm, "sdb");
        assert_eq!(s.serial, "ABC123");
        assert_eq!(s.disk_name, "Intenso Speed Line");
        assert_eq!(s.display, "STOWAWAY (/media/me/STOWAWAY)");
        assert!(parse_lsblk("not json", &|_| None).is_empty());
    }

    #[test]
    fn labels_and_fs() {
        assert_eq!(clean_label("my stick!"), "MYSTICK");
        assert_eq!(clean_label("a-very-long-label-name"), "A-VERY-LONG");
        assert_eq!(clean_label("???"), "STOWAWAY");
        assert_eq!(fs_name("vfat"), "FAT32");
        assert_eq!(fs_name("msdos"), "FAT32");
        assert_eq!(fs_name("exfat"), "exFAT");
    }
}

//! Only offer unmount for actual user-facing mounts. Recheck identity after
//! confirmation because removable media can be replaced at the same path.
use anyhow::{Context, Result, ensure};
use std::{
    path::PathBuf,
    process::{Command, Stdio},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Drive {
    pub path: PathBuf,
    identity: Option<String>,
    network: bool,
}

impl Drive {
    fn fixed(path: PathBuf) -> Self {
        Self {
            path,
            identity: None,
            network: false,
        }
    }
    pub fn removable(&self) -> bool {
        self.identity.is_some() && (cfg!(windows) || self.path.parent().is_some())
    }
    pub fn unmount(&self) -> Result<()> {
        ensure!(self.removable(), "This drive cannot be unmounted");
        ensure!(
            platform::list()?.contains(self),
            "The selected mount has changed or is no longer available"
        );
        platform::remove(self)
    }
}

pub(crate) fn mounted_roots() -> Vec<Drive> {
    let mut drives = platform::list().unwrap_or_default();
    #[cfg(unix)]
    drives.push(Drive::fixed("/".into()));
    // Keep ordinary shortcuts navigable even if mount discovery is unavailable.
    #[cfg(windows)]
    if drives.is_empty() {
        drives.extend(
            ('A'..='Z')
                .map(|letter| PathBuf::from(format!("{letter}:\\")))
                .filter(|p| p.is_dir())
                .map(Drive::fixed),
        );
    }
    #[cfg(target_os = "macos")]
    let shortcuts = ["/Volumes"];
    #[cfg(target_os = "linux")]
    let shortcuts = ["/mnt", "/media", "/run/media"];
    #[cfg(unix)]
    for folder in shortcuts {
        drives.extend(
            std::fs::read_dir(folder)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .map(Drive::fixed),
        );
    }
    // Stable sorting keeps the verified mount ahead of its shortcut.
    drives.sort_by(|a, b| a.path.cmp(&b.path));
    drives.dedup_by(|a, b| a.path == b.path);
    drives
}

fn run(cmd: &mut Command) -> Result<String> {
    let output = cmd.stdin(Stdio::null()).output().with_context(|| {
        crate::tr!(
            "mounts-run-starting",
            name = format!("{:?}", cmd.get_program())
        )
    })?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    ensure!(
        output.status.success(),
        "{} {} ({})",
        stderr.trim(),
        stdout.trim(),
        output.status
    );
    Ok(stdout.trim().to_owned())
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    fn field(bytes: &[libc::c_char]) -> OsString {
        OsString::from_vec(
            bytes
                .iter()
                .take_while(|&&b| b != 0)
                .map(|&b| b as u8)
                .collect(),
        )
    }
    pub fn list() -> Result<Vec<Drive>> {
        // getfsstat writes into caller-owned memory. NOWAIT avoids contacting
        // disconnected shares while opening the menu.
        let flags = libc::MNT_NOWAIT;
        let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, flags) };
        if count < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut mounts = Vec::<libc::statfs>::with_capacity(count as usize + 16);
        let bytes = (mounts.capacity() * std::mem::size_of::<libc::statfs>()).try_into()?;
        let n = unsafe { libc::getfsstat(mounts.as_mut_ptr(), bytes, flags) };
        if n < 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        ensure!(n as usize <= mounts.capacity(), "Mount list changed");
        // The successful call initialized exactly n records.
        unsafe { mounts.set_len(n as usize) };
        Ok(mounts
            .iter()
            .filter_map(|m| {
                let path = PathBuf::from(field(&m.f_mntonname));
                let network = m.f_flags & libc::MNT_LOCAL as u32 == 0;
                if path.parent().is_none()
                    || m.f_flags & libc::MNT_DONTBROWSE as u32 != 0
                    || field(&m.f_fstypename) == "autofs"
                    || (!network && !path.starts_with("/Volumes"))
                {
                    return None;
                }
                Some(Drive {
                    path,
                    network,
                    identity: Some(format!("{:?}:{:?}", m.f_fsid, field(&m.f_mntfromname))),
                })
            })
            .collect())
    }
    pub fn remove(d: &Drive) -> Result<()> {
        if d.network {
            run(Command::new("/sbin/umount").arg(&d.path))?;
        } else {
            run(Command::new("/usr/sbin/diskutil")
                .arg("unmount")
                .arg(&d.path))?;
        }
        Ok(())
    }
}

#[cfg(any(target_os = "linux", all(test, unix)))]
mod linux {
    use super::*;
    use std::path::Path;
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    fn decode(bytes: &[u8]) -> PathBuf {
        let mut out = Vec::new();
        let mut rest = bytes;
        while let Some((&first, tail)) = rest.split_first() {
            if first == b'\\'
                && let Some([a @ b'0'..=b'3', b @ b'0'..=b'7', c @ b'0'..=b'7']) = tail.get(..3)
            {
                out.push((a - b'0') * 64 + (b - b'0') * 8 + (c - b'0'));
                rest = &tail[3..];
            } else {
                out.push(first);
                rest = tail;
            }
        }
        OsString::from_vec(out).into()
    }
    fn parse(line: &[u8]) -> Option<Drive> {
        let fields: Vec<_> = line.split(|&b| b == b' ').collect();
        let path = decode(fields.get(4)?);
        let kind = *fields.get(fields.iter().position(|s| *s == b"-")? + 1)?;
        let network = matches!(
            kind,
            b"cifs" | b"smb3" | b"nfs" | b"nfs4" | b"fuse.sshfs" | b"davfs" | b"fuse.davfs"
        );
        if path.parent().is_none()
            || !path.is_absolute()
            || !(network
                || ["/media", "/mnt", "/run/media"]
                    .iter()
                    .any(|root| path.starts_with(root) && path != Path::new(root)))
        {
            return None;
        }
        Some(Drive {
            path,
            network,
            identity: Some(String::from_utf8_lossy(fields[0]).into_owned()),
        })
    }
    #[cfg(target_os = "linux")]
    pub fn list() -> Result<Vec<Drive>> {
        Ok(std::fs::read("/proc/self/mountinfo")?
            .split(|&b| b == b'\n')
            .filter_map(parse)
            .collect())
    }
    #[cfg(target_os = "linux")]
    pub fn remove(d: &Drive) -> Result<()> {
        let gio = Path::new("/usr/bin/gio");
        if gio.exists() && run(Command::new(gio).args(["mount", "-u"]).arg(&d.path)).is_ok() {
            return Ok(());
        }
        ensure!(list()?.contains(d), "The selected mount changed");
        run(Command::new("/bin/umount").arg("--").arg(&d.path))?;
        Ok(())
    }
    #[test]
    fn mount_points_are_decoded_and_system_mounts_excluded() {
        let d = parse(br"42 1 8:1 / /media/me/USB\040Drive rw - vfat /dev/sda rw").unwrap();
        assert_eq!(d.path, Path::new("/media/me/USB Drive"));
        assert!(d.removable());
        assert!(
            parse(b"43 1 0:1 / /home/me/share rw - cifs //host/share rw")
                .unwrap()
                .network
        );
        assert!(parse(b"1 0 8:1 / / rw - ext4 /dev/root rw").is_none());
        assert!(parse(b"2 1 0:2 / /proc rw - proc proc rw").is_none());
    }
}
#[cfg(target_os = "linux")]
use linux as platform;

#[cfg(windows)]
mod platform {
    use super::*;
    fn shell() -> Command {
        let exe =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
                .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        let mut cmd = dotdir_vcs_api::native_command(&exe);
        cmd.args(["-NoProfile", "-NonInteractive", "-Command"]);
        cmd
    }
    pub fn list() -> Result<Vec<Drive>> {
        let output=run(shell().arg(r#"
            [Console]::OutputEncoding = [Text.UTF8Encoding]::new()
            Get-CimInstance Win32_LogicalDisk | ForEach-Object {
                $d = $_
                $kind = 'fixed'
                if ($d.DeviceID -ne $env:SystemDrive) {
                    if ($d.DriveType -eq 4) { $kind = 'network' }
                    elseif ($d.DriveType -in 2,5) { $kind = 'eject' }
                    elseif ($d.DriveType -eq 3) {
                        $disk = Get-Partition -DriveLetter $d.DeviceID[0] -ErrorAction SilentlyContinue | Get-Disk -ErrorAction SilentlyContinue
                        if ($disk.BusType -eq 'USB' -and !$disk.IsBoot -and !$disk.IsSystem) { $kind = 'eject' }
                    }
                }
                "$($d.DeviceID)|$kind|$($d.VolumeSerialNumber)|$($d.ProviderName)"
            }
        "#))?;
        Ok(output
            .lines()
            .filter_map(|line| {
                let mut fields = line.splitn(3, '|');
                let letter = fields.next()?;
                if letter.len() != 2
                    || !letter.as_bytes()[0].is_ascii_alphabetic()
                    || !letter.ends_with(':')
                {
                    return None;
                }
                let path = PathBuf::from(format!("{letter}\\"));
                let kind = fields.next()?;
                Some(if matches!(kind, "network" | "eject") {
                    Drive {
                        path,
                        network: kind == "network",
                        identity: Some(fields.next()?.into()),
                    }
                } else {
                    Drive::fixed(path)
                })
            })
            .collect())
    }
    pub fn remove(d: &Drive) -> Result<()> {
        let letter = d.path.to_string_lossy();
        let script = if d.network {
            r#"$ErrorActionPreference='Stop'; (New-Object -ComObject WScript.Network).RemoveNetworkDrive($env:DOTDIR_DRIVE,$false,$false)"#
        } else {
            r#"
            $ErrorActionPreference='Stop'
            $item=(New-Object -ComObject Shell.Application).Namespace(17).ParseName($env:DOTDIR_DRIVE)
            $item.InvokeVerb('Eject')
            for ($i=0; $i -lt 50; $i++) {
                if (!(Test-Path ($env:DOTDIR_DRIVE + '\'))) { exit 0 }
                Start-Sleep -Milliseconds 200
            }
            throw 'Windows did not eject the drive. Close files in use and try again.'
        "#
        };
        run(shell()
            .env("DOTDIR_DRIVE", letter.trim_end_matches('\\'))
            .arg(script))?;
        Ok(())
    }
}

#[test]
fn refuses_fixed_and_stale_targets() {
    assert!(Drive::fixed("/".into()).unmount().is_err());
    assert!(
        Drive {
            path: "/Volumes/nonexistent-dotdir-test".into(),
            identity: Some("obsolete".into()),
            network: false
        }
        .unmount()
        .is_err()
    );
}

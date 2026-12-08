//! Read UDIF through 7-Zip without mounting, executing image content or
//! allowing the extractor to choose filesystem destinations.
use anyhow::{Context, Result, ensure};
use dotdir_archive_api::*;
use std::{
    collections::BTreeMap,
    io::{Read, Seek},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tempfile::TempPath;

#[derive(Debug)]
pub struct Format;
pub static DMG: Format = Format;

impl ArchiveFormat for Format {
    fn info(&self) -> &'static FormatInfo {
        static INFO: std::sync::LazyLock<FormatInfo> = std::sync::LazyLock::new(|| {
            FormatInfo::from_manifest(include_str!("../extension.json"))
                .expect("valid archive declaration")
        });
        &INFO
    }

    fn open(&self, source: VirtualFile, _: &dyn PasswordAccess) -> Result<Box<dyn ArchiveReader>> {
        open(source)
    }
}

#[derive(Debug)]
struct Image {
    file: TempPath,
    tool: PathBuf,
    entries: BTreeMap<String, (bool, u64)>,
}

fn tool() -> Result<PathBuf> {
    // Never search the current workspace for executables.
    let mut dirs = Vec::new();
    #[cfg(windows)]
    for key in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(p) = std::env::var_os(key) {
            dirs.push(PathBuf::from(p).join("7-Zip"))
        }
    }
    #[cfg(unix)]
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    dirs.extend(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute()),
    );
    ["7zz","7z"].into_iter().flat_map(|name|dirs.iter().map(move|p|p.join(name).with_extension(std::env::consts::EXE_EXTENSION))).find(|p|p.is_file()).context("Opening DMG images requires 7-Zip. Install 7-Zip (brew install sevenzip on macOS) and retry.")
}

// Always reap the child, including when a copy is cancelled or a size limit trips.
fn stream(mut cmd: Command, read: impl FnOnce(&mut dyn Read) -> Result<()>) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Starting 7-Zip")?;
    let result = read(&mut child.stdout.take().unwrap());
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    ensure!(
        status.success(),
        "7-Zip could not read this disk image ({status}). Check the image format and your 7-Zip version."
    );
    Ok(())
}

impl Image {
    fn command(&self, operation: &str, options: &[&str]) -> Command {
        let mut cmd = Command::new(&self.tool);
        cmd.arg(operation)
            .args(["-sccUTF-8", "-sns-", "-spd", "-ssc", "-p-"])
            .args(options)
            .arg("--")
            .arg(&self.file);
        cmd
    }
}

pub fn matches(source: &mut VirtualFile) -> Result<bool> {
    if source.len() < 512 {
        return Ok(false);
    }
    source.seek(std::io::SeekFrom::End(-512))?;
    let mut magic = [0; 4];
    source.read_exact(&mut magic)?;
    source.rewind()?;
    Ok(&magic == b"koly")
}

fn open(mut source: VirtualFile) -> Result<Box<dyn ArchiveReader>> {
    ensure!(matches(&mut source)?, "Missing UDIF disk image trailer");
    let tool = tool()?;
    ensure!(
        !source.is_protected(),
        "Cannot stage a protected disk image on disk"
    );
    // A private snapshot keeps nested images and local files stable across reads.
    let mut tmp = tempfile::Builder::new().suffix(".dmg").tempfile()?;
    source.rewind()?;
    std::io::copy(&mut source, &mut tmp)?;
    let mut image = Image {
        file: tmp.into_temp_path(),
        tool,
        entries: BTreeMap::new(),
    };
    let mut listing = String::new();
    stream(image.command("l", &["-slt", "-ba"]), |r| {
        const LIMIT: u64 = 64 << 20;
        r.take(LIMIT + 1).read_to_string(&mut listing)?;
        ensure!(
            listing.len() as u64 <= LIMIT,
            "Disk image index exceeds 64 MiB"
        );
        Ok(())
    })?;
    image.entries = parse(&listing)?;
    Ok(Box::new(image))
}

fn parse(text: &str) -> Result<BTreeMap<String, (bool, u64)>> {
    let mut entries = BTreeMap::new();
    let normalized = text.replace("\r\n", "\n");
    for block in normalized.split("\n\n").filter(|b| !b.trim().is_empty()) {
        let field = |key: &str| block.lines().find_map(|l| l.strip_prefix(key));
        let raw = field("Path = ").context("Missing disk image entry name")?;
        let path = if cfg!(windows) {
            raw.replace('\\', "/")
        } else {
            raw.to_owned()
        };
        if field("Alternate Stream = ") == Some("+")
            || field("Symbolic Link = ").is_some_and(|s| !s.is_empty())
            || field("Mode = ").is_some_and(|m| m.starts_with('l'))
            || path.split('/').any(|s| {
                s.starts_with(".HFS+ Private Directory Data") || s == "[HFS+ Private Data]"
            })
        {
            continue;
        }
        ensure!(
            !path.starts_with('@')
                && !path.contains(['\\', '\0', '\r'])
                && path.split('/').all(|s| !matches!(s, "" | "." | "..")),
            "Unsafe disk image entry"
        );
        let directory = field("Mode = ").is_some_and(|m| m.starts_with('d'))
            || field("Folder = ") == Some("+")
            || field("Attributes = ").is_some_and(|v| v.starts_with('D'));
        let size = if directory {
            0
        } else {
            field("Size = ")
                .context("Missing disk image entry size")?
                .parse()?
        };
        ensure!(
            entries.len() < 500000 && entries.insert(path, (directory, size)).is_none(),
            "Duplicate or excessive disk image entries"
        );
    }
    Ok(entries)
}

impl ArchiveReader for Image {
    fn visit_entries(&self, visit: &mut dyn FnMut(Entry) -> Result<()>) -> Result<()> {
        for (path, &(directory, size)) in &self.entries {
            visit(Entry {
                path: path.clone(),
                directory,
                size,
                modified: 0.,
                encrypted: false,
                symlink: false,
            })?;
        }
        Ok(())
    }
    fn with_member(
        &self,
        path: &Path,
        _: &dyn PasswordAccess,
        read: &mut dyn FnMut(&mut dyn Read) -> Result<()>,
    ) -> Result<()> {
        let name = member_name(path)?;
        let &(dir, size) = self
            .entries
            .get(name.as_ref())
            .context("Missing disk image member")?;
        ensure!(!dir, "Expected a file");
        let mut cmd = self.command("x", &["-so"]);
        cmd.arg(name.as_ref());
        stream(cmd, |r| {
            let mut limited = r.take(size);
            read(&mut limited)?;
            // Consumers may only need a prefix. Drain before waiting on the child.
            std::io::copy(&mut limited, &mut std::io::sink())?;
            ensure!(
                limited.limit() == 0 && r.read(&mut [0])? == 0,
                "Unexpected disk image member size"
            );
            Ok(())
        })
    }
}

#[test]
fn index_filters_links_and_rejects_traversal() {
    let rows=parse("Path = Volume\r\nFolder = +\r\n\r\nPath = Volume/a b\r\nSize = 7\r\n\r\nPath = Volume/link\r\nMode = lrwxrwxrwx\r\n") .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows["Volume/a b"], (false, 7));
    assert!(parse("Path = ../bad\nSize = 0").is_err());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires hdiutil and modern 7-Zip"]
fn reads_compressed_hfs_and_apfs_without_mounting() -> Result<()> {
    struct NoPassword;
    impl PasswordAccess for NoPassword {
        fn unlock(&self, _: &Path, _: &mut dyn FnMut(&[u8]) -> Result<bool>) -> Result<Password> {
            unreachable!()
        }
    }
    let tmp = tempfile::tempdir()?;
    let src = tmp.path().join("src");
    std::fs::create_dir_all(src.join("nested"))?;
    std::fs::write(src.join("nested/a [1].txt"), b"disk image contents")?;
    std::os::unix::fs::symlink("/Applications", src.join("Applications"))?;
    for fs in ["HFS+", "APFS"] {
        let file = tmp.path().join(format!("{fs}.dmg"));
        ensure!(
            Command::new("/usr/bin/hdiutil")
                .args([
                    "create",
                    "-quiet",
                    "-format",
                    "UDZO",
                    "-fs",
                    fs,
                    "-volname",
                    "Example",
                    "-srcfolder"
                ])
                .arg(&src)
                .arg(&file)
                .status()?
                .success(),
            "Creating fixture"
        );
        let image = crate::DMG.open(VirtualFile::memory(std::fs::read(file)?), &NoPassword)?;
        let mut entries = vec![];
        image.visit_entries(&mut |e| {
            entries.push(e);
            Ok(())
        })?;
        assert!(
            entries
                .iter()
                .any(|e| e.directory && e.path.ends_with("nested"))
        );
        assert!(!entries.iter().any(|e| e.path.ends_with("Applications")));
        let entry = entries
            .iter()
            .find(|e| e.path.ends_with("nested/a [1].txt"))
            .context("Missing test file")?;
        let mut bytes = vec![];
        image.with_member(Path::new(&entry.path), &NoPassword, &mut |r| {
            r.read_to_end(&mut bytes)?;
            Ok(())
        })?;
        assert_eq!(bytes, b"disk image contents");
    }
    Ok(())
}

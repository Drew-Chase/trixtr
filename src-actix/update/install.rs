//! Puts a downloaded version in this one's place, and starts it.

use std::ffi::OsString;
use std::io::{Cursor, Error, Read, Result};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// A release is some 30 MB; unpacked, a good deal more.
pub const MAX_SIZE: u64 = 500 * 1024 * 1024;
/// What a replaced file is called until the next start, when it can go.
const OLD: &str = ".trixtr-old-";
const PROGRAM: &str = if cfg!(windows) {
    "trixtr.exe"
} else {
    "trixtr"
};

pub type Files = Vec<(String, Vec<u8>)>;

/// The program and the libraries beside it in a release archive. Folders in it
/// are ignored, so nothing it says can lead elsewhere.
pub fn unpack(bytes: &[u8], zip: bool) -> Result<Files> {
    let wanted = |name: &str| {
        let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
        (name == PROGRAM || (cfg!(windows) && name.to_lowercase().ends_with(".dll")))
            .then(|| name.to_string())
    };
    let mut files = Files::new();
    let mut left = MAX_SIZE;
    let mut add = |name: String, from: &mut dyn Read| -> Result<()> {
        let mut content = Vec::new();
        from.take(left + 1).read_to_end(&mut content)?;
        left = left
            .checked_sub(content.len() as u64)
            .ok_or_else(|| Error::other("it is far larger than a release"))?;
        files.push((name, content));
        Ok(())
    };
    if zip {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).map_err(Error::other)?;
        for i in 0..archive.len() {
            let mut file = archive.by_index(i).map_err(Error::other)?;
            let name = wanted(&file.name().map_err(Error::other)?);
            if let Some(name) = name.filter(|_| file.is_file()) {
                add(name, &mut file)?;
            }
        }
    } else {
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(bytes));
        for entry in archive.entries()? {
            let mut entry = entry?;
            let name = wanted(&entry.path()?.to_string_lossy());
            if let Some(name) = name.filter(|_| entry.header().entry_type().is_file()) {
                add(name, &mut entry)?;
            }
        }
    }
    if files.iter().filter(|(name, _)| name == PROGRAM).count() != 1 {
        return Err(Error::other("Trixtr isn't in it"));
    }
    Ok(files)
}

/// Write the new files beside the program, try them, and swap them in. When
/// anything fails, the old ones are back in their places.
pub fn put_in_place(program: &Path, files: &Files, version: &str) -> Result<()> {
    let dir = program
        .parent()
        .ok_or_else(|| Error::other("the program's folder is not known"))?;
    let staging = dir.join(format!(".trixtr-update-{}", uuid::Uuid::new_v4().simple()));
    let result = stage(&staging, files)
        .and_then(|()| try_out(&staging.join(PROGRAM), version))
        .and_then(|()| swap(program, dir, &staging, files));
    let _ = std::fs::remove_dir_all(&staging);
    result
}

fn stage(staging: &Path, files: &Files) -> Result<()> {
    std::fs::create_dir(staging)?;
    for (name, content) in files {
        let path = staging.join(name);
        std::fs::write(&path, content)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(())
}

/// A version this computer can't run never replaces one it can.
fn try_out(program: &Path, version: &str) -> Result<()> {
    let out = Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| Error::other(format!("it doesn't run here: {e}")))?;
    let said = String::from_utf8_lossy(&out.stdout);
    if said.trim() == format!("trixtr {version}") {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&out.stderr);
    Err(Error::other(format!(
        "it doesn't run here: {}",
        why.lines()
            .next()
            .filter(|l| !l.trim().is_empty())
            .unwrap_or("it gave no answer")
    )))
}

fn swap(program: &Path, dir: &Path, staging: &Path, files: &Files) -> Result<()> {
    // Renaming works while a program runs, replacing its file doesn't on Windows
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for (name, _) in files {
        let place = if name == PROGRAM {
            program.to_path_buf()
        } else {
            dir.join(name)
        };
        let mut old = None;
        let result = (|| {
            if place.exists() {
                let mut aside = place.clone().into_os_string();
                aside.push(format!("{OLD}{}", uuid::Uuid::new_v4().simple()));
                let aside = PathBuf::from(aside);
                rename(&place, &aside)?;
                old = Some(aside);
            }
            rename(&staging.join(name), &place)
        })();
        let failed = result.is_err();
        done.push((place, old));
        if failed {
            for (place, old) in done.into_iter().rev() {
                if let Some(old) = old {
                    let _ = std::fs::remove_file(&place);
                    rename(&old, &place)?;
                }
            }
            return result;
        }
    }
    Ok(())
}

/// Virus scanners hold on to a new program for a moment.
fn rename(from: &Path, to: &Path) -> Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::rename(from, to) {
            Err(_) if cfg!(windows) && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(250));
            }
            result => return result,
        }
    }
}

/// Remove what earlier updates left beside the program.
pub fn clean_up(program: &Path) {
    let Some(Ok(entries)) = program.parent().map(std::fs::read_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.contains(OLD) {
            let _ = std::fs::remove_file(entry.path());
        } else if name.starts_with(".trixtr-update-") {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Start the program again with the same arguments. Only returns when that
/// fails.
pub fn start_again(program: &Path) -> Error {
    let mut command = Command::new(program);
    command.args(arguments());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Same process id, so whatever supervises Trixtr keeps doing so
        command.exec()
    }
    #[cfg(not(unix))]
    match command.spawn() {
        Ok(_) => std::process::exit(0),
        Err(e) => e,
    }
}

/// What Trixtr was started with, except for opening the browser once more.
fn arguments() -> Vec<OsString> {
    std::env::args_os()
        .skip(1)
        .filter(|a| a != "--open")
        .collect()
}

/// Waits for Trixtr to end, runs the installer, and starts what is then there:
/// the new version, or after a failure the old one.
#[cfg(windows)]
pub fn run_msi(installer: &Path, program: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const SCRIPT: &str = "\
        Wait-Process -Id $env:TRIXTR_UPDATE_PROCESS -Timeout 60 -ErrorAction SilentlyContinue; \
        $options = '/i \"' + $env:TRIXTR_UPDATE_MSI + '\" /qn /norestart'; \
        Start-Process -FilePath msiexec.exe -ArgumentList $options -Wait; \
        Start-Process -FilePath $env:TRIXTR_UPDATE_PROGRAM -WindowStyle Minimized";
    Command::new("powershell.exe")
        .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
        .arg(SCRIPT)
        .env("TRIXTR_UPDATE_PROCESS", std::process::id().to_string())
        .env("TRIXTR_UPDATE_MSI", installer)
        .env("TRIXTR_UPDATE_PROGRAM", program)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
}

#[cfg(not(windows))]
pub fn run_msi(_: &Path, _: &Path) -> Result<()> {
    Err(Error::other("only Windows has these"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comics::archive::tests::Temp;
    use std::io::Write;

    fn tar_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        for (name, content) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(content.len() as u64);
            header.set_mode(0o755);
            tar.append_data(&mut header, name, *content).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn only_the_program_is_taken_from_an_archive() {
        let bytes = tar_gz(&[
            ("trixtr-v1.0.0/LICENSE", b"words"),
            (&format!("trixtr-v1.0.0/{PROGRAM}"), b"program"),
        ]);
        let files = unpack(&bytes, false).unwrap();
        assert_eq!(files, [(PROGRAM.to_string(), b"program".to_vec())]);
        assert!(unpack(&tar_gz(&[("LICENSE", b"words")]), false).is_err());

        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in ["../../evil/", "LICENSE", PROGRAM] {
            let options = zip::write::SimpleFileOptions::default();
            if name.ends_with('/') {
                zip.add_directory(name, options).unwrap();
            } else {
                zip.start_file(name, options).unwrap();
                zip.write_all(b"program").unwrap();
            }
        }
        let bytes = zip.finish().unwrap().into_inner();
        let files = unpack(&bytes, true).unwrap();
        assert_eq!(files, [(PROGRAM.to_string(), b"program".to_vec())]);
    }

    #[test]
    fn a_version_that_does_not_run_changes_nothing() {
        let t = Temp::new();
        let program = t.0.join("renamed-trixtr");
        std::fs::write(&program, b"old").unwrap();
        let files = vec![(PROGRAM.to_string(), b"not a program".to_vec())];
        assert!(put_in_place(&program, &files, "1.0.0").is_err());
        assert_eq!(std::fs::read(&program).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(&t.0).unwrap().count(), 1, "nothing left");
    }

    #[test]
    fn files_are_swapped_together_or_not_at_all() {
        let t = Temp::new();
        let (program, staging) = (t.0.join("renamed-trixtr"), t.0.join("staging"));
        let read = |name: &str| std::fs::read(t.0.join(name)).unwrap();
        std::fs::write(&program, b"old").unwrap();
        std::fs::write(t.0.join("a.dll"), b"old a").unwrap();
        let files = vec![
            ("a.dll".to_string(), b"new a".to_vec()),
            (PROGRAM.to_string(), b"new".to_vec()),
        ];
        stage(&staging, &files).unwrap();
        // The second one goes missing on the way
        std::fs::remove_file(staging.join(PROGRAM)).unwrap();
        assert!(swap(&program, &t.0, &staging, &files).is_err());
        assert_eq!(
            (read("renamed-trixtr"), read("a.dll")),
            (b"old".to_vec(), b"old a".to_vec())
        );

        std::fs::remove_dir_all(&staging).unwrap();
        stage(&staging, &files).unwrap();
        swap(&program, &t.0, &staging, &files).unwrap();
        assert_eq!(
            (read("renamed-trixtr"), read("a.dll")),
            (b"new".to_vec(), b"new a".to_vec())
        );
        std::fs::remove_dir_all(&staging).unwrap();
        clean_up(&program);
        assert_eq!(std::fs::read_dir(&t.0).unwrap().count(), 2);
    }
}

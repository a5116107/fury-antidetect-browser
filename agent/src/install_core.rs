// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2026 Bogdan Shapovalov and the Fury authors

//! Putting a downloaded core where the agent will find it.
//!
//! The browser is not in the application bundle. It is 134 MB compressed
//! against the shell's 12 MB, it is versioned on its own schedule, and writing
//! it into a signed bundle would invalidate that bundle's signature — after
//! which macOS refuses to launch it and says the application is damaged, which
//! sends the user to look for a corrupt download rather than for us.
//!
//! So it arrives as a separate file and this puts it in `paths::core_dir()`,
//! which [`crate::core_binary`] looks in.
//!
//! Deliberately takes a path, not a URL. Downloading and then executing is the
//! shape of every supply-chain compromise there is, and the person running this
//! should have got the file the way they get any other download, where their
//! browser told them where it came from. What this does instead is the part
//! that is genuinely awkward by hand: unpack, strip the quarantine flag, and —
//! the step everyone forgets — actually run the thing once and check it starts,
//! because an unpacked bundle that will not launch looks exactly like an
//! installed one until the first profile fails.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

/// Moves a core installed by an earlier version into the current directory.
///
/// Cheap enough to call on every lookup — two `exists()` calls when there is
/// nothing to do — and it has to be, because the alternative is a user whose
/// browser quietly stops being found the day they update the application.
///
/// A rename, not a copy: the core is 544 MB and both are on the same volume.
pub fn migrate_legacy_dir() {
    let new = crate::paths::core_dir();
    if new.exists() {
        return;
    }
    let Some(old) = crate::paths::legacy_core_dirs()
        .into_iter()
        .rev()
        .find(|d| d.is_dir())
    else {
        return;
    };
    // LaunchServices keys its records by path, so the old one is forgotten
    // while that path still exists; after the rename it would stay forever.
    #[cfg(target_os = "macos")]
    crate::dock::unregister_core(&old);
    match std::fs::rename(&old, &new) {
        Ok(()) => tracing::info!(
            from = %old.display(), to = %new.display(),
            "moved the installed core out of Spotlight so search shows one Fury"
        ),
        // Not fatal. The next install-core writes the new location anyway, and
        // failing to start over a directory name would be a poor trade.
        Err(e) => tracing::warn!(error = %e, "could not move {}", old.display()),
    }
}

/// Installs a core from `src`, which may be a `.tar.xz`/`.tar.gz` archive, a
/// `.app` bundle, or the directory one was unpacked into.
pub fn install(src: &Path) -> Result<PathBuf> {
    install_inner(src, None)
}

/// The same staging/validation/commit path, with an immutable version target.
pub fn install_managed(src: &Path, release: &crate::cores::Release) -> Result<PathBuf> {
    crate::cores::verify_archive(src, release)?;
    install_inner(src, Some(release))
}

fn install_inner(src: &Path, managed: Option<&crate::cores::Release>) -> Result<PathBuf> {
    if !src.exists() {
        bail!("{} does not exist", src.display());
    }

    let dest = match managed {
        Some(release) => crate::cores::directory(&release.version)?,
        None => crate::paths::core_dir(),
    };
    let staging = if managed.is_some() {
        dest.with_file_name(format!(
            "{}.incoming",
            dest.file_name().unwrap().to_string_lossy()
        ))
    } else {
        dest.with_extension("incoming")
    };
    std::fs::create_dir_all(dest.parent().context("the core needs a data directory")?)?;
    // A second CLI/daemon must not clear the first install's staging tree.
    let _lease = crate::cores::lease(managed.map(|r| r.version.as_str()), true)
        .context("Another browser installation is in progress; wait for it to finish")?;
    if let Some(release) = managed {
        if let Ok(exe) = crate::cores::managed(&release.version) {
            return Ok(exe);
        }
    }
    recover_interrupted(&dest)?;
    if src.is_file() {
        let required = src
            .metadata()?
            .len()
            .saturating_mul(8)
            .saturating_add(256 * 1024 * 1024);
        ensure_space(
            fury_platform::tree::available_bytes(dest.parent().unwrap())?,
            required,
        )?;
    }

    // A failed install must not eat the working core. Everything lands beside
    // the real directory and only replaces it once it has been checked.
    //
    // The failure to remove is reported rather than swallowed, and that is not
    // tidiness. It used to be `let _ = remove_dir_all(&staging)`, which on Unix
    // is harmless -- a file can be unlinked while something reads it -- and on
    // Windows is not: an executable held open by a running process cannot be
    // deleted at all. Measured 16.08.2026, with eight chrome.exe left over from
    // earlier runs:
    //
    //     Fury/dxcompiler.dll: Can't unlink already-existing object: Permission denied
    //     Error: tar could not unpack C:\...\fury-core-...tar.xz
    //
    // The cleanup had failed silently, tar met the leftovers, and the message
    // blamed the archive. Somebody reading that goes and re-downloads a file
    // that was never the problem.
    if staging.exists() {
        std::fs::remove_dir_all(&staging).with_context(|| {
            format!(
                "clearing {}. On Windows this usually means a browser from an \
                 earlier install is still running and holding its own files -- \
                 close every Fury window and try again",
                staging.display()
            )
        })?;
    }
    let _scratch = crate::tmp::TempDir::create(staging.clone())
        .with_context(|| format!("creating {}", staging.display()))?;

    if src.is_dir() {
        // `cp -R` on macOS, a recursive walk on Windows — and the reason
        // they differ is symlinks. See fury_platform::tree.
        fury_platform::copy_tree(src, &staging)?;
    } else {
        unpack(src, &staging)?;
    }

    // An archive may or may not have a top-level directory, and a copied .app
    // lands as a child. Find the executable rather than assuming the shape.
    let gecko=managed.is_some_and(|r|r.is_gecko());
    let leaf = find_core(&staging,gecko).ok_or_else(|| {
        anyhow::anyhow!(
            "no core found in {} — expected {} somewhere inside it",
            src.display(),
            super::core_leaves().join(" or "),
        )
    })?;

    // The quarantine flag is set by the browser that downloaded the file and is
    // inherited by everything unpacked from it. Left on, macOS blocks the
    // launch with a dialog naming the *helper* process, which is the least
    // actionable message in the operating system.
    #[cfg(target_os = "macos")]
    unquarantine(&staging);

    ensure_executable(&leaf)?;
    let version = probe_version(&leaf)?;
    let major = version
        .split_whitespace()
        .last()
        .and_then(|v| v.split('.').next())
        .and_then(|v| v.parse::<u32>().ok());
    if managed.is_some_and(|r| version.split_whitespace().last() != Some(if r.is_gecko(){crate::gecko::VERSION}else{r.version.as_str()})) {
        bail!("core.versionMismatch");
    }
    if managed.is_none() && major != Some(crate::CHROME_MAJOR) {
        bail!("This browser reports {version}; this Fury build requires Chromium {}. The existing browser has not been changed.", crate::CHROME_MAJOR);
    }
    if gecko {crate::gecko::validate_bundle(&leaf)?;}
    #[cfg(windows)]
    let required = [
        "chrome.dll",
        "icudtl.dat",
        "resources.pak",
        "locales/en-US.pak",
    ];
    #[cfg(target_os = "linux")]
    let required = [
        "chrome_crashpad_handler",
        "chrome_100_percent.pak",
        "chrome_200_percent.pak",
        "icudtl.dat",
        "resources.pak",
        "v8_context_snapshot.bin",
        "snapshot_blob.bin",
        "locales/en-US.pak",
    ];
    #[cfg(any(windows, target_os = "linux"))]
    for required in required.into_iter().filter(|_|!gecko) {
        let path = leaf
            .parent()
            .context("the browser needs a directory")?
            .join(required);
        if !std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() > 0) {
            bail!("The browser archive is incomplete: {required} is missing or empty. The existing browser has not been changed.");
        }
    }
    if let Some(release) = managed {
        crate::cores::write_manifest(&staging, &leaf, release)?;
    }
    replace_validated(&staging, &dest)?;

    // Which release this is, for core_stale. Read from the archive's own name,
    // fury-core-<release>-<platform>.tar.xz, which is what the download and
    // the releases page both use. Anything else -- an unpacked directory, a
    // renamed file -- was put here by hand, and is recorded as such rather
    // than guessed at.
    let release = src
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix("fury-core-"))
        .and_then(|n| n.split('-').next())
        .filter(|r| crate::parse_release(r).is_some())
        .unwrap_or("manual")
        .to_string();
    if managed.is_none() {
        if let Err(e) = std::fs::write(crate::paths::core_release_file(), &release) {
            tracing::warn!(error = %e, "could not record which release the core came from");
        }
    }

    // Where core_binary() will look, which is not necessarily where it landed:
    // the staging tree keeps its own shape and the rename moves the whole thing.
    let installed = dest.join(super::core_leaf());
    let installed = if installed.exists() {
        installed
    } else {
        find_core(&dest,gecko).unwrap_or(installed)
    };

    eprintln!("installed {version}");
    eprintln!("  {}", installed.display());
    Ok(installed)
}

fn ensure_space(available: u64, required: u64) -> Result<()> {
    anyhow::ensure!(available >= required, "core.diskFull");
    Ok(())
}

/// Commit only validated staging; keep one working predecessor for recovery.
fn replace_validated(staging: &Path, dest: &Path) -> Result<()> {
    let previous = previous_path(dest);
    recover_interrupted(dest)?;
    if previous.exists() {
        std::fs::remove_dir_all(&previous).context(
            "The preceding browser is still in use; close its windows before installing",
        )?;
    }
    #[cfg(target_os = "macos")]
    {
        crate::dock::unregister_core(dest);
        crate::dock::unregister_core(staging);
    }
    let had_core = dest.exists();
    if had_core {
        std::fs::rename(dest, &previous)
            .context("The installed browser is in use; close its windows before installing")?;
    }
    if let Err(error) = std::fs::rename(staging, dest) {
        if had_core {
            if let Err(restore) = std::fs::rename(&previous, dest) {
                bail!("The new browser was not installed ({error}); restoring its original location also failed ({restore}). The previous browser remains at {}.", previous.display());
            }
            bail!("The new browser was not installed ({error}). The previous browser was restored and remains available.");
        }
        return Err(error).context("placing the new browser in its installation directory");
    }
    Ok(())
}

fn recover_interrupted(dest: &Path) -> Result<()> {
    let previous = previous_path(dest);
    if !dest.exists() && previous.exists() {
        std::fs::rename(previous, dest)
            .context("restoring the interrupted browser installation")?;
    }
    Ok(())
}

fn previous_path(dest: &Path) -> PathBuf {
    if dest.parent().is_some_and(|p| p == crate::cores::root()) {
        dest.with_file_name(format!(
            "{}.previous",
            dest.file_name().unwrap().to_string_lossy()
        ))
    } else {
        dest.with_extension("previous")
    }
}

/// Reports what is installed, without changing anything.
pub fn status() -> Result<()> {
    match crate::core_binary() {
        Some(path) => {
            let version = probe_version(&path).unwrap_or_else(|e| format!("(will not run: {e})"));
            println!("{version}");
            println!("  {}", path.display());
            // Only when the path actually came from the variable. Saying
            // "(from FURY_CORE)" whenever it is merely SET was wrong the moment
            // a stale one started being ignored: it credited the variable for a
            // core found in spite of it.
            if std::env::var("FURY_CORE").is_ok_and(|v| std::path::Path::new(&v) == path) {
                println!("  (from FURY_CORE)");
            }
            // A core was found and something is still wrong — a leftover
            // variable naming a deleted build. Worth saying while somebody is
            // looking, rather than the next time it costs them an hour.
            if let Some(why) = crate::core_lookup_problem() {
                println!();
                println!("note: {why}");
            }
            Ok(())
        }
        None => {
            println!("no core installed");
            match crate::core_lookup_problem() {
                Some(why) => println!("  {why}"),
                None => {
                    println!(
                        "  looked beside the agent, and in {}",
                        crate::paths::core_dir().display()
                    );
                    println!("  install one with: fury-agent install-core <file>");
                }
            }
            Ok(())
        }
    }
}

/// Runs the binary with `--version` and returns what it said.
///
/// The check that separates "unpacked" from "installed". A bundle with a
/// missing framework, a wrong architecture or a signature macOS rejects all
/// unpack perfectly and all fail here, in two seconds, next to the command that
/// caused them — rather than an hour later when a profile will not start.
fn probe_version(exe: &Path) -> Result<String> {
    if crate::gecko::is_binary(exe){
        crate::gecko::validate_bundle(exe)?;
        #[cfg(windows)] anyhow::ensure!(fury_platform::version::file_version(exe)?.starts_with("159."),"core.versionMismatch");
        return Ok(format!("Camoufox {}",crate::gecko::VERSION));
    }
    // Windows does not get to be asked this way. `chrome.exe --version` there
    // is not a fast path: it starts a browser, takes the process singleton, and
    // never exits, so `output()` below would wait forever and the install would
    // hang on its last step. fury_platform::version explains what reading the
    // resource proves and what it does not.
    #[cfg(windows)]
    {
        return fury_platform::version::file_version(exe)
            .with_context(|| format!("reading the version of {}", exe.display()));
    }

    #[cfg(not(windows))]
    {
        let out = bounded_version_output(exe)?;

        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            // Deliberately not "run codesign --deep --sign -". That is the usual
            // advice and it is wrong for this bundle: --deep gives every nested
            // helper the outer app's entitlements, and the renderer, GPU and
            // plugin helpers each need different ones. It produces something that
            // launches and then fails in ways that look like anything but signing.
            let hint = if err.contains("different Team IDs") {
                "\nThis build was signed ad-hoc with library validation on, which \
             requires a Team ID that an ad-hoc signature does not have. It needs \
             signing with a Developer ID — see tools/release/sign-core.sh."
            } else if err.contains("code signature") || err.contains("Killed") {
                "\nmacOS rejected the signature. Do not reach for `codesign --deep` \
             — Chrome's helpers each need their own entitlements. \
             tools/release/sign-core.sh drives Chromium's own pipeline."
            } else {
                ""
            };
            bail!("the core does not start: {}{hint}", err.trim());
        }

        let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if said.is_empty() {
            bail!("the core started but reported no version");
        }
        Ok(said)
    }
}

#[cfg(unix)]
fn bounded_version_output(exe: &Path) -> Result<std::process::Output> {
    use std::{
        io::Read,
        os::unix::process::CommandExt,
        process::Stdio,
        time::{Duration, Instant},
    };
    struct Probe(std::process::Child);
    impl Drop for Probe {
        fn drop(&mut self) {
            // SAFETY: spawn created this probe's own process group. Its
            // descendants must also release inherited stdout/stderr handles.
            unsafe {
                libc::kill(-(self.0.id() as libc::pid_t), libc::SIGKILL);
            }
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    fn read(pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<std::io::Result<Vec<u8>>> {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            pipe.take(16385).read_to_end(&mut bytes)?;
            Ok(bytes)
        })
    }
    let mut probe = Probe(
        std::process::Command::new(exe)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .context("starting the browser version probe")?,
    );
    let stdout = read(probe.0.stdout.take().context("version stdout")?);
    let stderr = read(probe.0.stderr.take().context("version stderr")?);
    let started = Instant::now();
    let status = loop {
        match probe.0.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Err(error) => break Err(anyhow::Error::from(error)),
            Ok(None) if started.elapsed() >= Duration::from_secs(2) => {
                break Err(anyhow::anyhow!("the browser version probe timed out"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    drop(probe);
    let stdout = stdout
        .join()
        .map_err(|_| anyhow::anyhow!("version stdout reader failed"))??;
    let stderr = stderr
        .join()
        .map_err(|_| anyhow::anyhow!("version stderr reader failed"))??;
    anyhow::ensure!(
        stdout.len() <= 16384 && stderr.len() <= 16384,
        "browser version output exceeds its limit"
    );
    Ok(std::process::Output {
        status: status?,
        stdout,
        stderr,
    })
}

/// Status polling must not spawn a new browser probe on every refresh. The
/// bounded cache follows the executable's actual inode, size and modification.
#[cfg(target_os = "linux")]
pub(crate) fn cached_linux_version(exe: &Path) -> Option<String> {
    use std::{
        collections::HashMap,
        os::unix::fs::MetadataExt,
        sync::{Mutex, OnceLock},
        time::SystemTime,
    };
    type Entry = (u64, u64, SystemTime, Option<String>);
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Entry>>> = OnceLock::new();
    let exe = exe.canonicalize().ok()?;
    let metadata = exe.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    let stamp = (metadata.ino(), metadata.len(), metadata.modified().ok()?);
    let mut cache = CACHE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    if let Some((inode, size, modified, value)) = cache.get(&exe) {
        if (*inode, *size, *modified) == stamp {
            return value.clone();
        }
    }
    let value = probe_version(&exe).ok().and_then(|value| {
        let version = value.split_whitespace().last()?;
        fury_shared::overrides::browser_version(version).map(|_| version.to_owned())
    });
    if cache.len() >= 64 {
        cache.clear();
    }
    cache.insert(exe, (stamp.0, stamp.1, stamp.2, value.clone()));
    value
}

fn unpack(archive: &Path, into: &Path) -> Result<()> {
    let name = archive.to_string_lossy().to_lowercase();
    if !(name.ends_with(".tar.xz")
        || name.ends_with(".tar.gz")
        || name.ends_with(".tgz")
        || name.ends_with(".tar")
        || name.ends_with(".zip"))
    {
        bail!(
            "{} is not an archive this understands (.tar.xz, .tar.gz, .tar, .zip), \
             a .app bundle, or a directory",
            archive.display()
        );
    }

    if archive.extension().is_some_and(|ext|ext=="zip") {return unpack_zip(archive,into);}
    // .xz is decoded HERE, not by tar, and the temporary .tar is what tar gets.
    //
    // Windows ships bsdtar, and whether that bsdtar can read xz depends on the
    // build: one with liblzma compiled in does it itself, one without shells
    // out to an `xz` program that a normal Windows machine does not have. The
    // second kind says
    //
    //     Can't initialize filter; unable to run program "xz -d -qq"
    //
    // and the install fails on an archive that is perfectly good. Measured
    // 22.09.2026 on two machines: the build box answers `bsdtar 3.8.1 ...
    // liblzma/5.4.3` and unpacks the 0.1.6 core; a user's Windows 11 refused
    // the same file with the line above. Which one a person has is not
    // something a support thread can see, and it is not something to ask
    // about -- so the decompression stops being their machine's problem.
    //
    // gzip and zip stay tar's job: zlib is in every bsdtar build there is.
    //
    // Shelling out to tar for the tar itself, rather than linking a reader:
    // tar preserves the symlinks a macOS framework is built from and the
    // executable bits, and getting either wrong produces a bundle that unpacks
    // and will not run.
    //
    // The same command covers .zip, which is how Chromium is packaged for
    // Windows. `tar` on both platforms is bsdtar/libarchive — Windows has
    // shipped it since 10 build 17063 — and it reads zip as readily as tar.
    // Measured rather than assumed: a zip made here, extracted with `tar -xf`,
    // came out with its subdirectories and its executable bit intact.
    //
    // Named by full path on Windows rather than looked up on PATH. Git for
    // Windows and MSYS both put a GNU tar on PATH, and GNU tar reads
    // `C:\Users\...` as `host:file` -- it tries to rsh to a machine called C.
    // Which tar answers depends on how the user's PATH is ordered, which is
    // not something a support thread can see.
    // An owned scope reclaims the large decoded tar after every exit,
    // including corrupt xz, a full disk and a failed tar process.
    let decoded = if name.ends_with(".tar.xz") {
        let scope = crate::tmp::TempDir::create(into.join(".decode"))?;
        let file = scope.join("core.tar");
        decompress_xz(archive, &file)?;
        Some((scope, file))
    } else {
        None
    };
    let feed = decoded
        .as_ref()
        .map(|(_, path)| path.as_path())
        .unwrap_or(archive);

    let out = std::process::Command::new(tar_binary())
        .arg("-xf")
        .arg(feed)
        .arg("-C")
        .arg(into)
        .output()
        .context("running tar")?;
    drop(decoded);
    if !out.status.success() {
        // tar's own words, not ours. "could not unpack" on its own sent people
        // to re-download a file that was fine (21.09.2026: the v0.1.3 archive
        // unpacked cleanly on the build box while a user's machine refused it,
        // and the message gave nothing to compare). Truncated xz, a full disk,
        // a leftover file held open -- tar names each one differently.
        let said = String::from_utf8_lossy(&out.stderr);
        let said = said.trim();
        let said = if said.is_empty() {
            "tar said nothing".to_string()
        } else {
            said.to_string()
        };
        bail!(
            "tar could not unpack {} ({}, {} bytes): {said}",
            archive.display(),
            out.status,
            std::fs::metadata(archive).map(|m| m.len()).unwrap_or(0),
        );
    }
    Ok(())
}

/// Native bounded extraction. A provider archive never writes through a link,
/// escapes staging or overwrites an earlier entry, even with a valid outer hash.
fn unpack_zip(archive:&Path,into:&Path)->Result<()> {
    use std::io::{Read,Write};
    let file=std::fs::File::open(archive)?;
    let mut zip=zip::ZipArchive::new(file)?;
    anyhow::ensure!(zip.len()<=100_000,"core.damaged");
    let mut total=0u64;
    let mut names=std::collections::HashSet::new();
    for index in 0..zip.len(){
        let mut entry=zip.by_index(index)?;
        anyhow::ensure!(!entry.name()?.chars().any(|c|c.is_control()||c=='\\'||c==':'),"core.damaged");
        let relative=entry.enclosed_name().context("core.damaged")?.to_path_buf();
        anyhow::ensure!(!entry.is_symlink()&&relative.components().all(|p|matches!(p,std::path::Component::Normal(_))),"core.damaged");
        anyhow::ensure!(!relative.as_os_str().is_empty()&&names.insert(relative.to_string_lossy().to_ascii_lowercase()),"core.damaged");
        total=total.checked_add(entry.size()).context("core.diskFull")?;
        anyhow::ensure!(total<=12*1024*1024*1024,"core.diskFull");
        let target=into.join(&relative);
        if entry.is_dir(){std::fs::create_dir_all(&target)?;continue;}
        std::fs::create_dir_all(target.parent().context("core.damaged")?)?;
        let mut output=std::fs::OpenOptions::new().write(true).create_new(true).open(&target)?;
        let limit=entry.size();let copied=std::io::copy(&mut (&mut entry).take(limit.saturating_add(1)),&mut output)?;
        anyhow::ensure!(copied==limit,"core.damaged");output.flush()?;
        #[cfg(unix)]{
            use std::os::unix::fs::PermissionsExt;
            let mode=entry.unix_mode().unwrap_or(0o644)&0o777;
            std::fs::set_permissions(target,std::fs::Permissions::from_mode(mode))?;
        }
    }
    Ok(())
}

/// Decodes an .xz file to `to`, in this process.
///
/// Streamed through buffers rather than read into memory: the core is 139 MB
/// compressed and 508 MB out, and an install that needs half a gigabyte of RAM
/// to start would fail on exactly the small machines this runs on.
fn decompress_xz(archive: &Path, to: &Path) -> Result<()> {
    use std::io::{BufReader, BufWriter};

    let from =
        std::fs::File::open(archive).with_context(|| format!("opening {}", archive.display()))?;
    let out = std::fs::File::create(to).with_context(|| format!("creating {}", to.display()))?;
    let mut from = BufReader::with_capacity(1 << 20, from);
    let mut out = BufWriter::with_capacity(1 << 20, out);

    // A truncated download ends up here, and it is the likeliest failure of the
    // two: the file is named, so the next question -- is it the whole thing? --
    // has the size in front of it.
    lzma_rs::xz_decompress(&mut from, &mut out).map_err(|e| {
        anyhow::anyhow!(
            "{} is not readable as xz ({} bytes): {e}. A download that stopped \
             short looks exactly like this -- check it against SHA256SUMS on \
             the release page",
            archive.display(),
            std::fs::metadata(archive).map(|m| m.len()).unwrap_or(0),
        )
    })?;
    use std::io::Write;
    out.flush()
        .with_context(|| format!("writing {}", to.display()))?;
    Ok(())
}

/// The tar to run: Windows' own bsdtar on Windows, whatever PATH says elsewhere.
fn tar_binary() -> PathBuf {
    #[cfg(windows)]
    {
        let system32 = std::env::var_os("SystemRoot")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
            .join("System32")
            .join("tar.exe");
        if system32.exists() {
            return system32;
        }
    }
    PathBuf::from("tar")
}

/// Finds the core executable anywhere in a freshly unpacked tree.
///
/// Bounded rather than a full walk: an archive is either flat or has one
/// wrapping directory, and descending further would find helper executables
/// with the same name inside the framework.
fn find_core(root: &Path,gecko:bool) -> Option<PathBuf> {
    let leaves=if gecko{crate::gecko::leaves()}else{super::core_leaves()};
    // Every accepted name, at the top level and one directory down. An archive
    // may or may not have a top-level directory, and the core may or may not be
    // branded -- see core_leaves() for why the unbranded name is accepted.
    for leaf in leaves {
        let direct = root.join(leaf);
        if direct.exists() {
            return Some(direct);
        }
    }
    for entry in std::fs::read_dir(root).ok()?.flatten() {
        for leaf in leaves {
            let candidate = entry.path().join(leaf);
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    None
}

fn ensure_executable(exe: &Path) -> Result<()> {
    // A no-op on Windows, where the extension decides. See
    // fury_platform::perms::make_executable.
    fury_platform::perms::make_executable(exe)?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn unquarantine(tree: &Path) {
    // Best effort. If xattr is missing or the flag was never set, the failure
    // is not one the user needs to hear about — and if it mattered, the version
    // probe two lines later fails with the real message.
    let _ = std::process::Command::new("xattr")
        .arg("-dr")
        .arg("com.apple.quarantine")
        .arg(tree)
        .output();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn version_probe_bounds_hung_processes_and_output_without_leaving_children() {
        use std::{
            os::unix::fs::PermissionsExt,
            time::{Duration, Instant},
        };
        let root = crate::tmp::TempDir::new("version-probe-bounds");
        let exe = root.join("chrome");
        std::fs::write(&exe, b"#!/bin/sh\nsleep 30 &\necho $!\nwait\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o700)).unwrap();
        let start = Instant::now();
        assert!(probe_version(&exe)
            .unwrap_err()
            .to_string()
            .contains("timed out"));
        assert!(start.elapsed() < Duration::from_secs(4));
        std::fs::write(&exe, b"#!/bin/sh\nhead -c 65536 /dev/zero\n").unwrap();
        assert!(probe_version(&exe)
            .unwrap_err()
            .to_string()
            .contains("limit"));
        std::fs::write(&exe, b"#!/bin/sh\nprintf 'Chromium 158.0.8127.89\\n'\n").unwrap();
        assert_eq!(probe_version(&exe).unwrap(), "Chromium 158.0.8127.89");
    }

    #[test]
    fn disk_preflight_and_full_version_rollback_paths_do_not_alias_patch_versions() {
        assert!(ensure_space(1023, 1024).is_err());
        assert!(ensure_space(1024, 1024).is_ok());
        let a = crate::cores::directory("158.0.8127.89").unwrap();
        let b = crate::cores::directory("158.0.8127.90").unwrap();
        assert_ne!(previous_path(&a), previous_path(&b));
        assert_eq!(
            previous_path(&a).file_name().unwrap(),
            "158.0.8127.89.previous"
        );
    }

    #[test]
    fn replacement_retains_one_predecessor_and_recovers_a_failed_second_rename() {
        let root = crate::tmp::TempDir::new("core-install-commit");
        let dest = root.join("core.bundle");
        let staging = root.join("core.incoming");
        let previous = root.join("core.previous");
        std::fs::create_dir(&dest).unwrap();
        std::fs::create_dir(&staging).unwrap();
        std::fs::write(dest.join("browser"), b"OLD").unwrap();
        std::fs::write(staging.join("browser"), b"NEW").unwrap();
        replace_validated(&staging, &dest).unwrap();
        assert_eq!(std::fs::read(dest.join("browser")).unwrap(), b"NEW");
        assert_eq!(std::fs::read(previous.join("browser")).unwrap(), b"OLD");
        assert!(!staging.exists());
        // Antivirus can remove validated staging before its commit. The
        // second rename really fails, after the first one has moved the core.
        let error = replace_validated(&staging, &dest).unwrap_err().to_string();
        assert!(error.contains("was restored"), "{error}");
        assert_eq!(std::fs::read(dest.join("browser")).unwrap(), b"NEW");
        assert!(!previous.exists());
        std::fs::create_dir(&staging).unwrap();
        std::fs::write(staging.join("browser"), b"RETRY").unwrap();
        replace_validated(&staging, &dest).unwrap();
        assert_eq!(std::fs::read(dest.join("browser")).unwrap(), b"RETRY");
        assert_eq!(std::fs::read(previous.join("browser")).unwrap(), b"NEW");
    }

    #[test]
    fn a_crash_gap_recovers_the_previous_browser_before_attempting_an_install() {
        let root = crate::tmp::TempDir::new("core-install-recovery");
        let dest = root.join("core.bundle");
        let previous = root.join("core.previous");
        std::fs::create_dir(&previous).unwrap();
        std::fs::write(previous.join("browser"), b"WORKING").unwrap();
        assert!(replace_validated(&root.join("missing-stage"), &dest).is_err());
        assert_eq!(std::fs::read(dest.join("browser")).unwrap(), b"WORKING");
    }

    #[cfg(windows)]
    #[test]
    fn a_real_windows_staging_lock_restores_the_original_browser() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = crate::tmp::TempDir::new("core-install-native-lock");
        let dest = root.join("core.bundle");
        let staging = root.join("core.incoming");
        std::fs::create_dir(&dest).unwrap();
        std::fs::create_dir(&staging).unwrap();
        std::fs::write(dest.join("browser"), b"WORKING").unwrap();
        let handle = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(staging.join("browser"))
            .unwrap();
        let result = replace_validated(&staging, &dest);
        drop(handle);
        let error = result.unwrap_err().to_string();
        assert!(error.contains("was restored"), "{error}");
        assert_eq!(std::fs::read(dest.join("browser")).unwrap(), b"WORKING");
        assert!(staging.exists());
    }

    #[test]
    fn corrupt_xz_and_valid_xz_with_bad_tar_reclaim_decoded_work_on_every_run() {
        let root = crate::tmp::TempDir::new("core-install-corrupt");
        let staging = root.join("staging");
        std::fs::create_dir(&staging).unwrap();
        let archive = root.join("bad.tar.xz");
        let mut encoded = Vec::new();
        lzma_rs::xz_compress(&mut &b"not a tar archive"[..], &mut encoded).unwrap();
        for bytes in [b"not xz".to_vec(), encoded] {
            for _ in 0..2 {
                std::fs::write(&archive, &bytes).unwrap();
                assert!(unpack(&archive, &staging).is_err());
                assert!(!staging.join(".decode").exists());
            }
        }
    }

    #[test]
    fn another_installer_holds_the_os_lease_without_touching_working_data() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let root = crate::tmp::TempDir::new("core-install-lease");
        let source = root.join("candidate.tar");
        std::fs::write(&source, b"not used").unwrap();
        let lease = std::fs::OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(root.join("core.install.lock"))
            .unwrap();
        lease.try_lock().unwrap();
        let before = std::env::var_os("FURY_HOME");
        std::env::set_var("FURY_HOME", &*root);
        let result = install(&source);
        match before {
            Some(value) => std::env::set_var("FURY_HOME", value),
            None => std::env::remove_var("FURY_HOME"),
        }
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("installation is in progress"));
        assert!(!root.join("core.incoming").exists());
        drop(lease);
        let available = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(root.join("core.install.lock"))
            .unwrap();
        available.try_lock().unwrap();
    }

    #[test]
    fn a_bad_candidate_still_restores_an_earlier_interrupted_commit() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let root = crate::tmp::TempDir::new("core-install-invalid-recovery");
        let previous = root.join("core.previous");
        std::fs::create_dir(&previous).unwrap();
        std::fs::write(previous.join("browser"), b"PREVIOUS_WORKING").unwrap();
        let candidate = root.join("bad.tar.xz");
        std::fs::write(&candidate, b"bad download").unwrap();
        let before = std::env::var_os("FURY_HOME");
        std::env::set_var("FURY_HOME", &*root);
        let result = install(&candidate);
        match before {
            Some(value) => std::env::set_var("FURY_HOME", value),
            None => std::env::remove_var("FURY_HOME"),
        }
        assert!(result.is_err());
        assert_eq!(
            std::fs::read(root.join("core.bundle/browser")).unwrap(),
            b"PREVIOUS_WORKING"
        );
        assert!(!root.join("core.incoming").exists());
        assert!(!previous.exists());
    }

    #[cfg(windows)]
    #[test]
    fn a_wrong_browser_version_never_replaces_the_working_core() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let temp = crate::tmp::TempDir::new("core-install-version");
        let home = temp.join("home");
        let source = temp.join("candidate");
        let dest = home.join("core.bundle");
        let old = dest.join(crate::core_leaf());
        let candidate = source.join(crate::core_leaf());
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::create_dir_all(candidate.parent().unwrap()).unwrap();
        std::fs::write(&old, b"WORKING_CORE_PRESERVED").unwrap();
        std::fs::write(home.join("core.release"), b"0.7.2").unwrap();
        // A real versioned Windows PE, never executed. Merely reading a PE
        // resource used to accept it as the new browser and delete the old one.
        let versioned_pe = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
            .join("System32")
            .join("notepad.exe");
        std::fs::copy(versioned_pe, &candidate).unwrap();
        let candidate_version = probe_version(&candidate).unwrap();
        assert_ne!(
            candidate_version.split('.').next().unwrap(),
            crate::CHROME_MAJOR.to_string()
        );
        let previous = std::env::var_os("FURY_HOME");
        std::env::set_var("FURY_HOME", &home);
        let result = install(&source);
        match previous {
            Some(value) => std::env::set_var("FURY_HOME", value),
            None => std::env::remove_var("FURY_HOME"),
        }
        assert!(
            result.is_err(),
            "A PE from a different major must not replace the browser"
        );
        assert_eq!(std::fs::read(&old).unwrap(), b"WORKING_CORE_PRESERVED");
        assert_eq!(std::fs::read(home.join("core.release")).unwrap(), b"0.7.2");
        assert!(
            !home.join("core.incoming").exists(),
            "Rejected staging is reclaimed"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_matching_linux_version_without_runtime_files_keeps_the_working_core() {
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let root = crate::tmp::TempDir::new("core-install-linux-incomplete");
        let home = root.join("home");
        let source = root.join("candidate");
        let old = home.join("core.bundle/chrome");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(&old, b"WORKING_CORE_PRESERVED").unwrap();
        std::fs::write(home.join("core.release"), b"0.7.2").unwrap();
        let fixture = root.join("probe.c");
        std::fs::write(
            &fixture,
            format!(
                "#include <stdio.h>\nint main(void){{puts(\"Fury {}.0.0.1\");return 0;}}\n",
                crate::CHROME_MAJOR
            ),
        )
        .unwrap();
        assert!(std::process::Command::new("cc")
            .arg(&fixture)
            .arg("-o")
            .arg(source.join("chrome"))
            .status()
            .unwrap()
            .success());
        let previous = std::env::var_os("FURY_HOME");
        std::env::set_var("FURY_HOME", &home);
        let result = install(&source);
        match previous {
            Some(value) => std::env::set_var("FURY_HOME", value),
            None => std::env::remove_var("FURY_HOME"),
        }
        assert!(
            result.is_err(),
            "A version probe alone does not prove a complete Linux browser"
        );
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("archive is incomplete"));
        assert_eq!(std::fs::read(&old).unwrap(), b"WORKING_CORE_PRESERVED");
        assert_eq!(std::fs::read(home.join("core.release")).unwrap(), b"0.7.2");
        assert!(!home.join("core.incoming").exists());
        assert!(!home.join("core.previous").exists());
    }

    #[test]
    fn an_archive_shape_it_cannot_read_is_named_rather_than_attempted() {
        let dir = crate::tmp::TempDir::new("install-core-test");
        let dmg = dir.join("core.dmg");
        std::fs::write(&dmg, b"not really a dmg").unwrap();

        let err = unpack(&dmg, &dir).unwrap_err().to_string();
        assert!(err.contains(".tar.xz"), "{err}");
        // The point of the check: tar never ran, so there is no half-unpacked
        // directory to explain afterwards.
    }

    #[test]
    fn a_tar_xz_unpacks_without_an_xz_program_on_the_machine() {
        // The 0.1.6 Windows report: bsdtar without liblzma answers "unable to
        // run program \"xz -d -qq\"" and the install fails on a good archive.
        // This test would pass on the build box either way -- its tar reads xz
        // -- so what it actually pins is that we hand tar a PLAIN .tar: PATH is
        // emptied below, so nothing on this machine could decode xz for us.
        let _guard = crate::ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = crate::tmp::TempDir::new("xz-test");
        let staging = dir.join("staging");
        std::fs::create_dir_all(&staging).unwrap();

        let mut builder = tar::Builder::new(Vec::new());
        let body = b"#!/bin/sh\n";
        let mut header = tar::Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_data(&mut header, "fury-core/hello", &body[..])
            .unwrap();
        let plain = builder.into_inner().unwrap();

        let mut xz = Vec::new();
        lzma_rs::xz_compress(&mut plain.as_slice(), &mut xz).unwrap();
        let archive = dir.join("fury-core-test.tar.xz");
        std::fs::write(&archive, &xz).unwrap();

        // tar itself is still needed, by full path on Windows and from the
        // usual places elsewhere; what must NOT be needed is an xz beside it.
        let path = std::env::var_os("PATH");
        #[cfg(not(windows))]
        unsafe {
            std::env::set_var("PATH", "/usr/bin:/bin")
        };

        let result = unpack(&archive, &staging);

        #[cfg(not(windows))]
        unsafe {
            match &path {
                Some(p) => std::env::set_var("PATH", p),
                None => std::env::remove_var("PATH"),
            }
        }
        let _ = &path;

        result.unwrap();
        assert!(staging.join("fury-core").join("hello").exists());
        // And the half-gigabyte intermediate is not left behind, nor inside
        // the tree find_core() is about to walk.
        assert!(!dir.join("staging.tar").exists());
        assert!(!staging.join(".decode").exists());
    }

    #[test]
    fn a_missing_source_is_refused_before_anything_is_moved() {
        let err = install(Path::new("/nonexistent/fury-core.tar.xz"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("does not exist"), "{err}");
    }

    #[test]
    fn the_core_is_found_flat_or_one_level_down() {
        let root = crate::tmp::TempDir::new("find-core-test");

        // An archive with a wrapping directory, which is the commoner shape.
        let nested = root.join("fury-core-155.0.8059.12");
        let leaf = nested.join(super::super::core_leaf());
        std::fs::create_dir_all(leaf.parent().unwrap()).unwrap();
        std::fs::write(&leaf, b"#!/bin/sh\n").unwrap();
        assert_eq!(find_core(&root,false), Some(leaf));

        // And one without.
        let flat = root.join("flat");
        let flat_leaf = flat.join(super::super::core_leaf());
        std::fs::create_dir_all(flat_leaf.parent().unwrap()).unwrap();
        std::fs::write(&flat_leaf, b"#!/bin/sh\n").unwrap();
        assert_eq!(find_core(&flat,false), Some(flat_leaf));
    }

    #[test]
    fn zip_extraction_rejects_traversal_and_links_and_preserves_native_bytes(){
        use std::io::Write;
        let root=crate::tmp::TempDir::new("native-zip");
        let archive=root.join("test.zip");
        for name in ["../outside","C:/outside","nested\\outside"]{
            let mut writer=zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
            writer.start_file(name,zip::write::SimpleFileOptions::default()).unwrap();writer.write_all(b"private").unwrap();writer.finish().unwrap();
            let into=crate::tmp::TempDir::new("zip-rejected");assert!(unpack_zip(&archive,&into).is_err(),"{name}");
        }
        let mut writer=zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        writer.add_symlink("link","../outside",zip::write::SimpleFileOptions::default()).unwrap();writer.finish().unwrap();
        let into=crate::tmp::TempDir::new("zip-link");assert!(unpack_zip(&archive,&into).is_err());
        let mut writer=zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        writer.start_file("nested/browser",zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();writer.write_all(b"Native bytes").unwrap();writer.finish().unwrap();
        let into=crate::tmp::TempDir::new("zip-native");unpack_zip(&archive,&into).unwrap();
        assert_eq!(std::fs::read(into.join("nested/browser")).unwrap(),b"Native bytes");
        assert!(!root.join("outside").exists());
    }

    #[test]
    fn a_binary_that_will_not_run_is_not_an_installed_core() {
        // The whole reason the version probe exists. This file unpacks
        // perfectly and is not a browser.
        let dir = crate::tmp::TempDir::new("probe-test");
        let fake = dir.join("not-a-browser");
        std::fs::write(&fake, b"#!/bin/sh\nexit 1\n").unwrap();
        ensure_executable(&fake).unwrap();

        let err = probe_version(&fake).unwrap_err().to_string();
        let expected = if cfg!(windows) {
            "reading the version"
        } else {
            "does not start"
        };
        assert!(err.contains(expected), "{err}");
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
//! A task-owned Windows archive chooser, closed before its desktop exits.
use std::sync::atomic::{AtomicBool, Ordering};
static CLOSING: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);

pub fn close() {
    CLOSING.store(true, Ordering::SeqCst);
    for _ in 0..30 {
        if !OPEN.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

#[cfg(windows)]
fn collect(
    mut child: std::process::Child,
    closing: &AtomicBool,
) -> std::io::Result<Option<String>> {
    use std::io::Read;
    loop {
        if closing.load(Ordering::SeqCst) {
            fury_platform::process::ask_to_close(&child);
            for _ in 0..10 {
                if child.try_wait()?.is_some() {
                    return Ok(None);
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            child.kill()?;
            child.wait()?;
            return Ok(None);
        }
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                return Err(std::io::Error::other("archive chooser failed"));
            }
            let mut data = Vec::new();
            if let Some(out) = child.stdout.take() {
                out.take(131072).read_to_end(&mut data)?;
            }
            let path = String::from_utf8_lossy(&data).trim().to_owned();
            return Ok((!path.is_empty()).then_some(path));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

pub async fn choose() -> Result<Option<String>, crate::commands::ApiErr> {
    use crate::commands::ApiErr;
    #[cfg(windows)]
    return tokio::task::spawn_blocking(||{
        use std::os::windows::process::CommandExt;
        if CLOSING.load(Ordering::SeqCst)||OPEN.swap(true,Ordering::SeqCst){return Err(ApiErr::coded("core.busy","core.busy"));}
        struct Active;impl Drop for Active{fn drop(&mut self){OPEN.store(false,Ordering::SeqCst);}}
        let _active=Active;
        let shell=std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(||std::path::PathBuf::from(r"C:\Windows"))
            .join("System32/WindowsPowerShell/v1.0/powershell.exe");
        let child=std::process::Command::new(shell).args(["-NoProfile","-NonInteractive","-STA","-Command",
            "[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); Add-Type -AssemblyName System.Windows.Forms; $d=[Windows.Forms.OpenFileDialog]::new(); $d.Filter='Chromium archive (*.tar.xz)|*.tar.xz'; $d.CheckFileExists=$true; try { if($d.ShowDialog() -eq 'OK'){[Console]::Write($d.FileName)} } finally {$d.Dispose()}"])
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null())
            .creation_flags(0x08000000).spawn().map_err(|_|ApiErr::coded("core.pickerFailed","core.pickerFailed"))?;
        collect(child,&CLOSING).map_err(|_|ApiErr::coded("core.pickerFailed","core.pickerFailed"))
    }).await.map_err(|_|ApiErr::coded("core.pickerFailed","core.pickerFailed"))?;
    #[cfg(not(windows))]
    Err(ApiErr::coded("core.unsupported", "core.unsupported"))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn closing_the_application_reaps_the_owned_picker_child_within_a_bound() {
        use std::os::windows::process::CommandExt;
        let mut command = std::process::Command::new("ping.exe");
        command
            .args(["-n", "30", "127.0.0.1"])
            .creation_flags(0x08000000)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        let child = command.spawn().unwrap();
        let start = std::time::Instant::now();
        assert!(collect(child, &AtomicBool::new(true)).unwrap().is_none());
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
//! One native chooser for imports, backups and explicitly saved Cookie files.
use std::sync::atomic::{AtomicBool, Ordering};
use crate::commands::ApiErr;
static CLOSING: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
pub enum Kind { CoreArchive, BackupArchive, AndroidApk, Directory, CookieJson, CookieText, WorkflowImport, WorkflowJson, WorkflowJavascript, WorkflowPython, WebsiteUpload }

impl Kind {
    fn save_name(self)->Option<&'static str> {match self {
        Self::CookieJson=>Some("fury-cookies.json"),Self::CookieText=>Some("fury-cookies.txt"),
        Self::WorkflowJson=>Some("fury-workflow.json"),Self::WorkflowJavascript=>Some("fury-script.js"),Self::WorkflowPython=>Some("fury-script.py"),_=>None,
    }}
    #[cfg(target_os = "linux")]
    fn title(self) -> &'static str { match self {
        Self::CoreArchive => "Choose a browser archive", Self::BackupArchive => "Choose a Fury backup", Self::Directory => "Choose a folder",
        Self::AndroidApk => "Choose an Android APK",
        Self::WebsiteUpload => "Authorize a website upload",
        Self::CookieJson|Self::CookieText => "Save cookies",
        Self::WorkflowImport=>"Import workflow or script",Self::WorkflowJson|Self::WorkflowJavascript|Self::WorkflowPython=>"Export workflow or script",
    } }
    #[cfg(any(windows, target_os = "linux"))]
    fn patterns(self) -> &'static [&'static str] { match self {
        Self::CoreArchive => &["*.tar.xz", "*.zip"], Self::BackupArchive => &["*.furybackup"], Self::Directory => &[],
        Self::AndroidApk => &["*.apk"],
        Self::WebsiteUpload => &["*"],
        Self::CookieJson|Self::WorkflowJson=> &["*.json"],Self::CookieText=> &["*.txt"],
        Self::WorkflowImport=> &["*.json","*.js","*.py"],Self::WorkflowJavascript=> &["*.js"],Self::WorkflowPython=> &["*.py"],
    } }
    fn failed(self) -> ApiErr { let code = match self {
        Self::CoreArchive=>"core.pickerFailed",Self::AndroidApk=>"device.pickerFailed",Self::BackupArchive|Self::Directory=>"backup.pickerFailed",
        Self::CookieJson|Self::CookieText=>"ce.pickerFailed",
        Self::WorkflowImport|Self::WorkflowJson|Self::WorkflowJavascript|Self::WorkflowPython=>"wf.filePicker",
        Self::WebsiteUpload=>"page.uploadFile",
    }; ApiErr::coded(code, code) }
}

struct Active;
impl Drop for Active { fn drop(&mut self) { OPEN.store(false, Ordering::SeqCst); } }

pub fn close() {
    CLOSING.store(true, Ordering::SeqCst);
    for _ in 0..30 {
        if !OPEN.load(Ordering::SeqCst) { break; }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

#[cfg(not(target_os = "linux"))]
fn collect(mut child: std::process::Child, closing: &AtomicBool) -> std::io::Result<Option<String>> {
    use std::io::Read;
    loop {
        if closing.load(Ordering::SeqCst) {
            fury_platform::process::ask_to_close(&child);
            for _ in 0..10 {
                if child.try_wait()?.is_some() { return Ok(None); }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            child.kill()?; child.wait()?; return Ok(None);
        }
        if let Some(status) = child.try_wait()? {
            if !status.success() { return Err(std::io::Error::other("native chooser failed")); }
            let mut data = Vec::new();
            if let Some(out) = child.stdout.take() { out.take(131072).read_to_end(&mut data)?; }
            let path = String::from_utf8_lossy(&data).trim().to_owned();
            return Ok((!path.is_empty()).then_some(path));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

pub async fn choose(_app: tauri::AppHandle, kind: Kind, initial: Option<String>) -> Result<Option<String>, ApiErr> {
    if CLOSING.load(Ordering::SeqCst) || OPEN.swap(true, Ordering::SeqCst) { return Err(kind.failed()); }
    let active = Active;
    #[cfg(target_os = "linux")]
    {
        let (send, receive) = tokio::sync::oneshot::channel();
        _app.clone().run_on_main_thread(move || {
            use gtk::prelude::*;
            use tauri::Manager;
            let _active = active;
            let parent = _app.get_webview_window("main").and_then(|w| w.gtk_window().ok());
            let saving=kind.save_name().is_some();
            let action = if saving{gtk::FileChooserAction::Save}else if matches!(kind, Kind::Directory) { gtk::FileChooserAction::SelectFolder } else { gtk::FileChooserAction::Open };
            let dialog = gtk::FileChooserDialog::with_buttons(Some(kind.title()), parent.as_ref(), action,
                &[("_Cancel", gtk::ResponseType::Cancel), (if saving{"_Save"}else{"_Open"}, gtk::ResponseType::Accept)]);
            dialog.set_modal(true);
            if saving{dialog.set_do_overwrite_confirmation(true);dialog.set_current_name(kind.save_name().unwrap());}
            if let Some(initial) = initial { dialog.set_current_folder(initial); }
            if !matches!(kind, Kind::Directory) {
                let filter = gtk::FileFilter::new(); filter.set_name(Some(kind.title()));
                for pattern in kind.patterns() { filter.add_pattern(pattern); }
                dialog.add_filter(filter);
            }
            let closing = dialog.clone();
            let timer = gtk::glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
                if CLOSING.load(Ordering::SeqCst) { closing.response(gtk::ResponseType::Cancel); }
                gtk::glib::ControlFlow::Continue
            });
            let path = if dialog.run() == gtk::ResponseType::Accept { dialog.filename().map(|p| p.to_string_lossy().into_owned()) } else { None };
            timer.remove(); dialog.close();
            let _ = send.send(path);
        }).map_err(|_| kind.failed())?;
        receive.await.map_err(|_| kind.failed())
    }
    #[cfg(not(target_os = "linux"))]
    tokio::task::spawn_blocking(move || {
        let _active = active;
        #[cfg(windows)]
        let mut command = {
            use std::os::windows::process::CommandExt;
            let shell = std::env::var_os("SystemRoot").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
                .join("System32/WindowsPowerShell/v1.0/powershell.exe");
            let setup = match kind {
                Kind::CoreArchive => { let filter=kind.patterns().join(";"); format!("$d=[Windows.Forms.OpenFileDialog]::new();$d.Filter='Browser archives ({filter})|{filter}';$d.CheckFileExists=$true;") },
                Kind::BackupArchive => "$d=[Windows.Forms.OpenFileDialog]::new();$d.Filter='Fury backup (*.furybackup)|*.furybackup';$d.CheckFileExists=$true;".into(),
                Kind::AndroidApk => "$d=[Windows.Forms.OpenFileDialog]::new();$d.Filter='Android APK (*.apk)|*.apk';$d.CheckFileExists=$true;".into(),
                Kind::CookieJson=>"$d=[Windows.Forms.SaveFileDialog]::new();$d.Title='Save cookies';$d.Filter='JSON (*.json)|*.json';$d.FileName='fury-cookies.json';$d.DefaultExt='json';$d.AddExtension=$true;$d.OverwritePrompt=$true;".into(),
                Kind::CookieText=>"$d=[Windows.Forms.SaveFileDialog]::new();$d.Title='Save cookies';$d.Filter='Text (*.txt)|*.txt';$d.FileName='fury-cookies.txt';$d.DefaultExt='txt';$d.AddExtension=$true;$d.OverwritePrompt=$true;".into(),
                Kind::WorkflowImport=>"$d=[Windows.Forms.OpenFileDialog]::new();$d.Title='Import workflow or script';$d.Filter='Fury workflows and scripts (*.json;*.js;*.py)|*.json;*.js;*.py';$d.CheckFileExists=$true;".into(),
                Kind::WebsiteUpload=>"$d=[Windows.Forms.OpenFileDialog]::new();$d.Title='Authorize a website upload';$d.Filter='One website upload file (*.*)|*.*';$d.CheckFileExists=$true;$d.Multiselect=$false;".into(),
                Kind::WorkflowJson|Kind::WorkflowJavascript|Kind::WorkflowPython=>{
                    let extension=match kind{Kind::WorkflowJavascript=>"js",Kind::WorkflowPython=>"py",_=>"json"};
                    let name=kind.save_name().unwrap();format!("$d=[Windows.Forms.SaveFileDialog]::new();$d.Title='Export workflow or script';$d.Filter='Workflow (*.{extension})|*.{extension}';$d.FileName='{name}';$d.DefaultExt='{extension}';$d.AddExtension=$true;$d.OverwritePrompt=$true;")
                },
                Kind::Directory => "$d=[Windows.Forms.FolderBrowserDialog]::new();$d.Description='Choose a Fury backup or recovery folder';$d.ShowNewFolderButton=$true;if($env:FURY_PICKER_INITIAL){$d.SelectedPath=$env:FURY_PICKER_INITIAL;}".into(),
            };
            let selected = if matches!(kind, Kind::Directory) { "$d.SelectedPath" } else { "$d.FileName" };
            let script = format!("[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false);Add-Type -AssemblyName System.Windows.Forms;{setup}try{{if($d.ShowDialog() -eq 'OK'){{[Console]::Write({selected})}}}}finally{{$d.Dispose()}}");
            let mut command = std::process::Command::new(shell);
            command.args(["-NoProfile", "-NonInteractive", "-STA", "-Command", &script]).creation_flags(0x08000000); command
        };
        #[cfg(target_os = "macos")]
        let mut command = {
            let script = if let Some(name)=kind.save_name(){format!("try\nPOSIX path of (choose file name default name \"{name}\")\non error number -128\nreturn \"\"\nend try")}
                else if matches!(kind,Kind::Directory){"try\nPOSIX path of (choose folder)\non error number -128\nreturn \"\"\nend try".into()}
                else{"try\nPOSIX path of (choose file)\non error number -128\nreturn \"\"\nend try".into()};
            let mut command = std::process::Command::new("/usr/bin/osascript"); command.args(["-e", &script]); command
        };
        if let Some(initial) = initial { command.env("FURY_PICKER_INITIAL", initial); }
        command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
        collect(command.spawn().map_err(|_| kind.failed())?, &CLOSING).map_err(|_| kind.failed())
    }).await.map_err(|_| kind.failed())?
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod archive_tests {
    use super::*;
    #[test]
    fn native_filters_offer_both_browser_archive_formats() {
        assert_eq!(Kind::CoreArchive.patterns(), &["*.tar.xz", "*.zip"]);
        assert_eq!(Kind::BackupArchive.patterns(), &["*.furybackup"]);
        assert!(Kind::Directory.patterns().is_empty());
        assert_eq!(Kind::WorkflowImport.patterns(),&["*.json","*.js","*.py"]);
        assert!(Kind::WorkflowImport.save_name().is_none());
        assert_eq!(Kind::WorkflowPython.save_name(),Some("fury-script.py"));
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn closing_the_application_reaps_the_owned_picker_child_within_a_bound() {
        use std::os::windows::process::CommandExt;
        let child = std::process::Command::new("ping.exe").args(["-n", "30", "127.0.0.1"]).creation_flags(0x08000000)
            .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
        let start = std::time::Instant::now();
        assert!(collect(child, &AtomicBool::new(true)).unwrap().is_none());
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
    }
}

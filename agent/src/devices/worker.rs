// SPDX-License-Identifier: AGPL-3.0-or-later
//! PID-namespace init for one device. EOF owns teardown, never a detached daemon.
use super::{
    model::{Action, Key, Launch, Mode},
    wire::{self, Message},
};
use anyhow::{ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::{
    fs::OpenOptions,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::fs::PermissionsExt,
    },
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
    sync::mpsc,
};

const MAX_APK: u64 = 512 * 1024 * 1024;

struct Ethernet(tokio::io::unix::AsyncFd<OwnedFd>);
impl Ethernet {
    fn open() -> Result<Self> {
        let fd = unsafe {
            libc::socket(
                libc::AF_PACKET,
                libc::SOCK_RAW | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
                (libc::ETH_P_ALL as u16).to_be() as i32,
            )
        };
        ensure!(fd >= 0, "device.networkFailed");
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let mut addr: libc::sockaddr_ll = unsafe { std::mem::zeroed() };
        addr.sll_family = libc::AF_PACKET as u16;
        addr.sll_protocol = (libc::ETH_P_ALL as u16).to_be();
        addr.sll_ifindex = unsafe { libc::if_nametoindex(c"furywifi".as_ptr()) } as i32;
        ensure!(
            addr.sll_ifindex > 0
                && unsafe {
                    libc::bind(
                        fd.as_raw_fd(),
                        (&addr as *const libc::sockaddr_ll).cast(),
                        std::mem::size_of_val(&addr) as u32,
                    )
                } == 0,
            "device.networkFailed"
        );
        // SAFETY: this fresh OwnedFd is moved into AsyncFd. No other owner
        // closes or replaces its descriptor before registration is dropped.
        Ok(Self(unsafe { tokio::io::unix::AsyncFd::register(fd)? }))
    }
    async fn receive(&self) -> Result<Vec<u8>> {
        loop {
            let mut ready = self.0.readable().await?;
            let result = ready.try_io(|fd| {
                let mut bytes = vec![0; 1515];
                let mut addr: libc::sockaddr_ll = unsafe { std::mem::zeroed() };
                let mut len = std::mem::size_of_val(&addr) as u32;
                let n = unsafe {
                    libc::recvfrom(
                        fd.as_raw_fd(),
                        bytes.as_mut_ptr().cast(),
                        bytes.len(),
                        0,
                        (&mut addr as *mut libc::sockaddr_ll).cast(),
                        &mut len,
                    )
                };
                if n < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                bytes.truncate(n as usize);
                Ok((bytes, addr.sll_pkttype))
            });
            if let Ok(result) = result {
                let (frame, kind) = result?;
                if kind != libc::PACKET_OUTGOING && (14..=1514).contains(&frame.len()) {
                    return Ok(frame);
                }
            }
        }
    }
    async fn send(&self, frame: &[u8]) -> Result<()> {
        ensure!((14..=1514).contains(&frame.len()), "device.protocol");
        loop {
            let mut ready = self.0.writable().await?;
            if let Ok(result) = ready.try_io(|fd| {
                let n =
                    unsafe { libc::send(fd.as_raw_fd(), frame.as_ptr().cast(), frame.len(), 0) };
                if n < 0 {
                    Err(std::io::Error::last_os_error())
                } else {
                    Ok(n as usize)
                }
            }) {
                ensure!(result? == frame.len(), "device.networkFailed");
                return Ok(());
            }
        }
    }
}

async fn fixed(program: &str, args: &[&str]) -> Result<()> {
    let result = tokio::time::timeout(
        Duration::from_secs(8),
        Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .status(),
    )
    .await??;
    ensure!(result.success(), "device.nodeFailed");
    Ok(())
}
fn private_dir(path: &Path) -> Result<()> {
    if path.exists() {
        ensure!(
            !path.symlink_metadata()?.file_type().is_symlink() && path.is_dir(),
            "device.dataInvalid"
        );
    } else {
        std::fs::create_dir_all(path)?;
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}
fn prepare(root: &Path, launch: &Launch) -> Result<()> {
    private_dir(root)?;
    let avds = root.join("avds");
    private_dir(&avds)?;
    let avd = avds.join("FuryDevice.avd");
    private_dir(&avd)?;
    let image = Path::new(&launch.sdk_root).join("system-images/android-35/default/x86_64");
    ensure!(image.join("system.img").is_file(), "device.nodeUpdate");
    std::fs::write(
        avds.join("FuryDevice.ini"),
        format!(
            "avd.ini.encoding=UTF-8\npath={}\ntarget=android-35\n",
            avd.display()
        ),
    )?;
    // Only the immutable configuration is rewritten. Userdata is never wiped.
    std::fs::write(avd.join("config.ini"),format!("avd.ini.encoding=UTF-8\nAvdId=FuryDevice\nabi.type=x86_64\nhw.cpu.arch=x86_64\nhw.cpu.ncore={}\nhw.ramSize={}\nhw.gpu.enabled=yes\nhw.gpu.mode=swiftshader\nhw.lcd.width={}\nhw.lcd.height={}\nhw.lcd.density={}\nhw.keyboard=yes\nhw.keyboard.lid=no\nhw.mainKeys=no\nhw.sdCard=no\nhw.camera.back=none\nhw.camera.front=none\ndisk.dataPartition.size=2048M\nimage.sysdir.1={}/\ntag.id=default\ntarget=android-35\nshowDeviceFrame=no\n",launch.cores,launch.ram_mib,launch.width,launch.height,launch.density,image.display()))?;
    Ok(())
}

fn reclaim_interrupted_runs(root: &Path) -> Result<()> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Ok(());
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Some(generation) = name.strip_prefix("run-") else {
            continue;
        };
        if uuid::Uuid::parse_str(generation).is_err() {
            continue;
        }
        let path = entry.path();
        let kind = entry.file_type()?;
        ensure!(
            !kind.is_symlink() && kind.is_dir() && path.parent() == Some(root),
            "device.dataInvalid"
        );
        std::fs::remove_dir_all(path)?;
    }
    // The caller owns the device's lifetime OS lease; its previous PID namespace
    // has exited. Emulator's small PID file can otherwise match a reused PID in
    // the next namespace and falsely report a running copy of this same AVD.
    let avds = root.join("avds");
    let avd = avds.join("FuryDevice.avd");
    for dir in [&avds, &avd] {
        match std::fs::symlink_metadata(dir) {
            Ok(meta) => ensure!(
                meta.is_dir() && !meta.file_type().is_symlink(),
                "device.dataInvalid"
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        }
    }
    let pid_lock = avd.join("hardware-qemu.ini.lock");
    match std::fs::symlink_metadata(&pid_lock) {
        Ok(meta) => {
            ensure!(
                meta.is_file() && !meta.file_type().is_symlink() && meta.len() <= 64,
                "device.dataInvalid"
            );
            std::fs::remove_file(pid_lock)?;
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

#[derive(Clone)]
struct Adb {
    sdk: PathBuf,
    root: PathBuf,
}
impl Adb {
    fn command(&self) -> Command {
        let mut cmd = Command::new(self.sdk.join("platform-tools/adb"));
        cmd.args(["-P", "5037", "-s", "emulator-5554"])
            .kill_on_drop(true);
        cmd.env("ADB_SERVER_SOCKET", "tcp:127.0.0.1:5037")
            .env("ANDROID_ADB_SERVER_PORT", "5037")
            .env("ANDROID_USER_HOME", self.root.join("android-user"));
        cmd
    }
    async fn run(&self, args: &[&str], seconds: u64, max: usize) -> Result<Vec<u8>> {
        let mut child = self
            .command()
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("device.nodeFailed"))?;
        let result = tokio::time::timeout(Duration::from_secs(seconds), async {
            let mut bytes = Vec::new();
            (&mut stdout)
                .take(max as u64 + 1)
                .read_to_end(&mut bytes)
                .await?;
            ensure!(bytes.len() <= max, "device.responseTooLarge");
            ensure!(child.wait().await?.success(), "device.commandFailed");
            Ok(bytes)
        })
        .await;
        match result {
            Ok(value) => value,
            Err(_) => {
                let _ = child.kill().await;
                anyhow::bail!("device.commandTimeout")
            }
        }
    }
}

async fn input_bridge(adb: &Adb, staging: &Path) -> Result<u16> {
    const APK: &[u8] = include_bytes!("../../../assets/android-input.apk");
    const IME: &str = "org.furybrowser.input/.CloudInputService";
    let expected = format!("{:x}", Sha256::digest(APK));
    let packages = adb
        .run(
            &["shell", "pm", "list", "packages", "org.furybrowser.input"],
            6,
            4096,
        )
        .await
        .map_err(|_| anyhow::anyhow!("device.inputPackageFailed"))?;
    let present = String::from_utf8_lossy(&packages)
        .lines()
        .any(|s| s.trim() == "package:org.furybrowser.input");
    let current = if present {
        adb.run(&["shell", "pm", "path", "org.furybrowser.input"], 6, 4096)
            .await?
    } else {
        Vec::new()
    };
    let current = String::from_utf8_lossy(&current);
    let installed = if let Some(path) = current.trim().strip_prefix("package:") {
        ensure!(
            path.starts_with("/data/app/")
                && path.ends_with("/base.apk")
                && !path.split('/').any(|p| p == "..")
                && path
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"/=_-.+~".contains(&c)),
            "device.inputUnavailable"
        );
        let checksum = adb.run(&["shell", "sha256sum", path], 6, 4096).await?;
        String::from_utf8_lossy(&checksum).split_whitespace().next() == Some(expected.as_str())
    } else {
        false
    };
    if !installed {
        let path = staging.join("input.apk");
        tokio::fs::write(&path, APK).await?;
        let result = adb
            .run(
                &[
                    "install",
                    "-r",
                    path.to_str()
                        .ok_or_else(|| anyhow::anyhow!("device.inputUnavailable"))?,
                ],
                45,
                8192,
            )
            .await;
        tokio::fs::remove_file(path).await?;
        let result = result.map_err(|_| anyhow::anyhow!("device.inputInstallFailed"))?;
        ensure!(
            String::from_utf8_lossy(&result)
                .lines()
                .any(|s| s.trim() == "Success"),
            "device.inputInstallFailed"
        );
    }
    // PackageManager's successful install precedes InputMethodManager's
    // asynchronous package registration. Poll read-only visibility, never
    // replay installation or enabling as an implicit retry.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let methods = adb
            .run(&["shell", "ime", "list", "-a", "-s"], 3, 16384)
            .await
            .map_err(|_| anyhow::anyhow!("device.inputEnableFailed"))?;
        if String::from_utf8_lossy(&methods)
            .lines()
            .any(|s| s.trim() == IME)
        {
            break;
        }
        ensure!(
            tokio::time::Instant::now() < deadline,
            "device.inputEnableFailed"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    adb.run(&["shell", "ime", "enable", IME], 6, 4096)
        .await
        .map_err(|_| anyhow::anyhow!("device.inputEnableFailed"))?;
    adb.run(&["shell", "ime", "set", IME], 6, 4096)
        .await
        .map_err(|_| anyhow::anyhow!("device.inputEnableFailed"))?;
    let selected = adb
        .run(
            &["shell", "settings", "get", "secure", "default_input_method"],
            6,
            4096,
        )
        .await?;
    ensure!(
        selected.trim_ascii() == IME.as_bytes(),
        "device.inputUnavailable"
    );
    let port = adb
        .run(
            &["forward", "tcp:0", "localabstract:org.furybrowser.input"],
            6,
            128,
        )
        .await
        .map_err(|_| anyhow::anyhow!("device.inputForwardFailed"))?;
    Ok(std::str::from_utf8(&port)?
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|p| *p != 0)
        .ok_or_else(|| anyhow::anyhow!("device.inputUnavailable"))?)
}

struct Upload {
    path: PathBuf,
    file: tokio::fs::File,
    size: u64,
    received: u64,
    expected: String,
    hash: Sha256,
}
impl Upload {
    async fn begin(root: &Path, size: u64, expected: String) -> Result<Self> {
        ensure!(
            (1..=MAX_APK).contains(&size)
                && expected.len() == 64
                && expected.bytes().all(|b| b.is_ascii_hexdigit()),
            "device.apkInvalid"
        );
        let path = root.join("install.apk");
        let file = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .await?;
        Ok(Self {
            path,
            file,
            size,
            received: 0,
            expected: expected.to_ascii_lowercase(),
            hash: Sha256::new(),
        })
    }
    async fn chunk(&mut self, data: &str) -> Result<()> {
        ensure!(data.len() <= 1400000, "device.apkInvalid");
        let bytes = STANDARD
            .decode(data)
            .map_err(|_| anyhow::anyhow!("device.apkInvalid"))?;
        ensure!(
            !bytes.is_empty() && self.received + bytes.len() as u64 <= self.size,
            "device.apkInvalid"
        );
        self.file.write_all(&bytes).await?;
        self.hash.update(&bytes);
        self.received += bytes.len() as u64;
        Ok(())
    }
    async fn finish(mut self, adb: &Adb) -> Result<serde_json::Value> {
        ensure!(
            self.received == self.size
                && format!("{:x}", self.hash.clone().finalize()) == self.expected,
            "device.apkIntegrity"
        );
        self.file.flush().await?;
        self.file.sync_all().await?;
        drop(self.file);
        let output = adb
            .run(
                &[
                    "install",
                    "-r",
                    self.path
                        .to_str()
                        .ok_or_else(|| anyhow::anyhow!("device.apkInvalid"))?,
                ],
                90,
                8192,
            )
            .await?;
        ensure!(
            String::from_utf8_lossy(&output)
                .lines()
                .any(|s| s.trim() == "Success"),
            "device.apkInstallFailed"
        );
        Ok(serde_json::json!({"installed":true}))
    }
}

async fn action(
    adb: &Adb,
    screen: &mut (u16, u16),
    upload: &mut Option<Upload>,
    staging: &Path,
    input_port: u16,
    action: Action,
) -> Result<serde_json::Value> {
    use serde_json::json;
    match action {
        Action::Status => {
            let value = adb
                .run(&["shell", "getprop", "sys.boot_completed"], 4, 128)
                .await?;
            Ok(json!({"booted":value.trim_ascii()==b"1"}))
        }
        Action::Screenshot => {
            let bytes = adb
                .run(&["exec-out", "screencap", "-p"], 12, 8 * 1024 * 1024)
                .await?;
            ensure!(
                bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "device.screenshotFailed"
            );
            let width = u32::from_be_bytes(bytes[16..20].try_into()?);
            let height = u32::from_be_bytes(bytes[20..24].try_into()?);
            ensure!(
                (1..=4096).contains(&width) && (1..=4096).contains(&height),
                "device.screenshotFailed"
            );
            *screen = (width as u16, height as u16);
            Ok(json!({"png":STANDARD.encode(bytes)}))
        }
        Action::Tap { x, y } => {
            ensure!(x < screen.0 && y < screen.1, "device.inputInvalid");
            adb.run(
                &["shell", "input", "tap", &x.to_string(), &y.to_string()],
                6,
                128,
            )
            .await?;
            Ok(json!({"applied":true}))
        }
        Action::Swipe {
            x1,
            y1,
            x2,
            y2,
            duration,
        } => {
            ensure!(
                x1 < screen.0
                    && x2 < screen.0
                    && y1 < screen.1
                    && y2 < screen.1
                    && (50..=2000).contains(&duration),
                "device.inputInvalid"
            );
            adb.run(
                &[
                    "shell",
                    "input",
                    "swipe",
                    &x1.to_string(),
                    &y1.to_string(),
                    &x2.to_string(),
                    &y2.to_string(),
                    &duration.to_string(),
                ],
                6,
                128,
            )
            .await?;
            Ok(json!({"applied":true}))
        }
        Action::Key { key } => {
            let code = match key {
                Key::Back => "4",
                Key::Home => "3",
                Key::Recent => "187",
                Key::Enter => "66",
                Key::Delete => "67",
                Key::Power => "26",
            };
            adb.run(&["shell", "input", "keyevent", code], 6, 128)
                .await?;
            Ok(json!({"applied":true}))
        }
        Action::Rotate { landscape } => {
            adb.run(
                &[
                    "shell",
                    "settings",
                    "put",
                    "system",
                    "accelerometer_rotation",
                    "0",
                ],
                6,
                128,
            )
            .await?;
            adb.run(
                &[
                    "shell",
                    "settings",
                    "put",
                    "system",
                    "user_rotation",
                    if landscape { "1" } else { "0" },
                ],
                6,
                128,
            )
            .await?;
            Ok(json!({"applied":true}))
        }
        Action::Text { text } => {
            super::input::send(input_port, &text).await?;
            Ok(json!({"applied":true}))
        }
        Action::InstallBegin { size, sha256 } => {
            ensure!(upload.is_none(), "device.apkBusy");
            *upload = Some(Upload::begin(staging, size, sha256).await?);
            Ok(json!({"accepted":true}))
        }
        Action::InstallChunk { data } => {
            upload
                .as_mut()
                .ok_or_else(|| anyhow::anyhow!("device.apkInvalid"))?
                .chunk(&data)
                .await?;
            Ok(json!({"received":upload.as_ref().unwrap().received}))
        }
        Action::InstallFinish => {
            let value = upload
                .take()
                .ok_or_else(|| anyhow::anyhow!("device.apkInvalid"))?
                .finish(adb)
                .await;
            let cleanup = tokio::fs::remove_file(staging.join("install.apk")).await;
            ensure!(cleanup.is_ok(), "device.cleanupFailed");
            value
        }
        Action::InstallCancel => {
            if let Some(file) = upload.take() {
                drop(file.file);
                tokio::fs::remove_file(file.path).await?;
            }
            Ok(json!({"cancelled":true}))
        }
        Action::Stop => Ok(json!({"stopping":true})),
    }
}

async fn commands(
    adb: Adb,
    launch: Launch,
    mut calls: mpsc::Receiver<(u64, Action)>,
    out: mpsc::Sender<Message>,
    staging: PathBuf,
) -> Result<()> {
    let boot = tokio::time::timeout(Duration::from_secs(180), async {
        loop {
            if adb
                .run(&["shell", "getprop", "sys.boot_completed"], 3, 128)
                .await
                .is_ok_and(|v| v.trim_ascii() == b"1")
            {
                break;
            }
            tokio::select!{
                request=calls.recv()=>match request {
                    Some((id,Action::Stop))=>{out.send(Message::Reply{id,result:Some(serde_json::json!({"stopping":true})),error:None}).await?;return Ok::<_,anyhow::Error>(false);},
                    Some((id,_))=>{out.send(Message::Reply{id,result:None,error:Some("device.notRunning".into())}).await?;},
                    None=>return Ok(false),
                },
                _=tokio::time::sleep(Duration::from_millis(500))=>{},
            }
        }
        Ok(true)
    })
    .await;
    ensure!(boot.is_ok(), "device.bootTimeout");
    if !boot?? {
        return Ok(());
    }
    // A headless Emulator can finish booting with its display asleep and its
    // user locked. Make the owned cloud device usable before reporting ready;
    // dismiss-keyguard does not unlock a user-configured secure PIN/password.
    adb.run(&["shell", "input", "keyevent", "224"], 6, 128)
        .await?;
    adb.run(&["shell", "wm", "dismiss-keyguard"], 6, 1024)
        .await?;
    adb.run(&["shell", "svc", "wifi", "enable"], 6, 1024)
        .await?;
    let input_port = input_bridge(&adb, &staging).await?;
    out.send(Message::Event {
        state: "running".into(),
    })
    .await?;
    let mut upload = None;
    let mut screen = (launch.width, launch.height);
    while let Some((id, call)) = calls.recv().await {
        let stop = matches!(call, Action::Stop);
        let value = action(&adb, &mut screen, &mut upload, &staging, input_port, call).await;
        let (result, error) = match value {
            Ok(v) => (Some(v), None),
            Err(e) => {
                if let Some(file) = upload.take() {
                    drop(file.file);
                    let _ = tokio::fs::remove_file(file.path).await;
                }
                let code = e.to_string();
                (
                    None,
                    Some(if code.starts_with("device.") {
                        code
                    } else {
                        "device.commandFailed".into()
                    }),
                )
            }
        };
        out.send(Message::Reply { id, result, error }).await?;
        if stop {
            return Ok(());
        }
    }
    Ok(())
}

async fn stop(child: &mut Child) -> Result<()> {
    if child.try_wait()?.is_none() {
        child.kill().await?;
    }
    let _ = child.wait().await?;
    Ok(())
}

pub async fn run() -> Result<()> {
    // Every daemon/port is inside a private PID+network namespace. This command
    // rejects direct invocation so forgetting `unshare` never leaks host NAT.
    ensure!(std::process::id() == 1, "device.isolationRequired");
    // Tokio's generic stdin owns an uninterruptible blocking read. After a
    // stop, that read would keep the runtime alive while the host waited for
    // EOF. These are supervised pipes, registered directly with epoll instead.
    let mut input = tokio::net::unix::pipe::Receiver::from_owned_fd(unsafe {
        OwnedFd::from_raw_fd(libc::STDIN_FILENO)
    })?;
    let mut output = tokio::net::unix::pipe::Sender::from_owned_fd(unsafe {
        OwnedFd::from_raw_fd(libc::STDOUT_FILENO)
    })?;
    let Some(Message::Hello { launch }) =
        tokio::time::timeout(Duration::from_secs(15), wire::read(&mut input)).await??
    else {
        anyhow::bail!("device.protocol");
    };
    launch.validate()?;
    let base = PathBuf::from(&launch.data_root);
    private_dir(&base)?;
    let root = base.join(&launch.id);
    ensure!(
        !root
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_symlink()),
        "device.dataInvalid"
    );
    let lock_path = base.join(format!("{}.lock", launch.id));
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)?;
    lock.try_lock()
        .map_err(|_| anyhow::anyhow!("device.leaseBusy"))?;
    match launch.mode {
        Mode::Prepare => {
            prepare(&root, &launch)?;
            wire::write(
                &mut output,
                &Message::Event {
                    state: "stopped".into(),
                },
            )
            .await?;
            return Ok(());
        }
        Mode::Recover => {
            reclaim_interrupted_runs(&root)?;
            wire::write(
                &mut output,
                &Message::Event {
                    state: "stopped".into(),
                },
            )
            .await?;
            return Ok(());
        }
        Mode::Delete => {
            if root.exists() {
                ensure!(
                    root.canonicalize()?.parent() == Some(base.canonicalize()?.as_path()),
                    "device.dataInvalid"
                );
                std::fs::remove_dir_all(&root)?;
            }
            wire::write(
                &mut output,
                &Message::Event {
                    state: "deleted".into(),
                },
            )
            .await?;
            return Ok(());
        }
        Mode::Run => {
            ensure!(
                root.join("avds/FuryDevice.avd/config.ini").is_file(),
                "device.recoveryRequired"
            );
            prepare(&root, &launch)?;
        }
    }
    fixed("ip", &["link", "set", "lo", "up"]).await?;
    fixed("ip", &["tuntap", "add", "dev", "furywifi", "mode", "tap"]).await?;
    fixed("ip", &["link", "set", "furywifi", "up", "promisc", "on"]).await?;
    let ethernet = Arc::new(Ethernet::open()?);
    let scratch = crate::tmp::TempDir::create(root.join(format!("run-{}", launch.generation)))?;
    let adb = Adb {
        sdk: launch.sdk_root.clone().into(),
        root: root.clone(),
    };
    let mut server = Command::new(adb.sdk.join("platform-tools/adb"));
    server
        .args(["-L", "tcp:5037", "nodaemon", "server"])
        .env("ANDROID_USER_HOME", root.join("android-user"));
    server
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let mut server = server.spawn()?;
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            ensure!(server.try_wait()?.is_none(), "device.nodeFailed");
            if tokio::net::TcpStream::connect("127.0.0.1:5037")
                .await
                .is_ok()
            {
                return Ok::<_, anyhow::Error>(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await??;
    let log = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(root.join("last-run.log"))?;
    let sink = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let wired_address = format!("connect={}", sink.local_addr()?);
    let mut emulator = Command::new(adb.sdk.join("emulator/emulator"));
    emulator
        .args([
            "-avd",
            "FuryDevice",
            "-port",
            "5554",
            "-no-window",
            "-no-audio",
            "-no-boot-anim",
            "-no-snapshot",
            "-gpu",
            "swiftshader",
            "-accel",
            "on",
            "-no-metrics",
            "-no-snapshot-save",
            "-feature",
            "-WiFiPacketStream",
            "-wifi-tap",
            "furywifi",
            "-net-socket",
            &wired_address,
        ])
        .env("ANDROID_AVD_HOME", root.join("avds"))
        .env("ANDROID_SDK_ROOT", &adb.sdk)
        .env("ANDROID_HOME", &adb.sdk)
        .env("ANDROID_USER_HOME", root.join("android-user"))
        .env("ANDROID_EMULATOR_HOME", root.join("emulator-home"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("ADB_SERVER_SOCKET", "tcp:127.0.0.1:5037")
        .env("ANDROID_ADB_SERVER_PORT", "5037")
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy")
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .kill_on_drop(true);
    let mut emulator = emulator.spawn()?;
    let wired = tokio::spawn(async move {
        let (mut socket, _) = sink.accept().await?;
        let mut buffer = [0; 8192];
        while socket.read(&mut buffer).await? != 0 {}
        Ok::<_, std::io::Error>(())
    });
    let (out, mut messages) = mpsc::channel(64);
    let (calls, requests) = mpsc::channel(8);
    let job = tokio::spawn(commands(
        adb.clone(),
        launch.clone(),
        requests,
        out.clone(),
        scratch.to_path_buf(),
    ));
    let send = out.clone();
    let device = ethernet.clone();
    let frames = tokio::spawn(async move {
        loop {
            let frame = device.receive().await?;
            send.send(Message::Frame {
                data: STANDARD.encode(frame),
            })
            .await?;
        }
        #[allow(unreachable_code)]
        Ok::<_, anyhow::Error>(())
    });
    let mut monitor = tokio::time::interval(Duration::from_millis(250));
    let mut commands_done = false;
    let (received, mut incoming) = mpsc::channel(64);
    let reader = tokio::spawn(wire::receive(input, received));
    tokio::pin!(job);
    let result:Result<()>=async{
        loop {tokio::select!{
            message=incoming.recv()=>match message.ok_or_else(||anyhow::anyhow!("device.connectionLost"))??{
                None=>break,
                Some(Message::Frame{data})=>{ensure!(data.len()<=2020,"device.protocol");ethernet.send(&STANDARD.decode(data)?).await?;},
                Some(Message::Call{id,action})=>{calls.try_send((id,action)).map_err(|_|anyhow::anyhow!("device.busy"))?;},
                _=>anyhow::bail!("device.protocol"),
            },
            Some(message)=messages.recv()=>wire::write(&mut output,&message).await?,
            value=&mut job=>{commands_done=true;let result=value.map_err(anyhow::Error::from).and_then(|v|v);
                if let Err(error)=&result{wire::write(&mut output,&Message::Failed{code:super::coded(anyhow::anyhow!(error.to_string())).to_string()}).await?;}
                result?;break;},
            _=monitor.tick()=>{ensure!(emulator.try_wait()?.is_none() && server.try_wait()?.is_none(),"device.processExited");ensure!(!frames.is_finished(),"device.networkFailed");},
        }}Ok(())
    }.await;
    // Stop acknowledgement means the worker and its PID namespace have exited,
    // not merely that ADB accepted a command. Host keeps the lease until then.
    job.abort();
    if !commands_done {
        let _ = job.await;
    }
    frames.abort();
    let _ = frames.await;
    wired.abort();
    let _ = wired.await;
    reader.abort();
    let _ = reader.await;
    // PackageManager and app writes may still be queued when the emulator's
    // console accepts `kill`. Flush the guest filesystem before ending QEMU.
    let synced = adb.run(&["shell", "sync"], 8, 4096).await;
    let _ = adb.run(&["emu", "kill"], 4, 4096).await;
    let graceful = tokio::time::timeout(Duration::from_secs(15), emulator.wait()).await;
    if graceful.is_err() {
        stop(&mut emulator).await?;
    }
    stop(&mut server).await?;
    drop(scratch);
    drop(lock);
    if matches!(launch.mode, Mode::Run) && result.is_ok() {
        synced?;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn input_bridge_installs_a_missing_package_and_reuses_exact_embedded_bytes() {
        let root = crate::tmp::TempDir::new("device-input-package");
        let tools = root.join("sdk/platform-tools");
        std::fs::create_dir_all(&tools).unwrap();
        let expected = format!(
            "{:x}",
            Sha256::digest(include_bytes!("../../../assets/android-input.apk"))
        );
        let source = format!(
            r#"#!/bin/sh
set -eu
base=$(dirname "$0")
shift 4
case "$*" in
  'shell pm list packages org.furybrowser.input') if test -f "$base/installed"; then echo package:org.furybrowser.input; fi ;;
  'shell pm path org.furybrowser.input') echo package:/data/app/~~random-id==/fury/base.apk ;;
  'shell sha256sum /data/app/~~random-id==/fury/base.apk') echo '{expected}  /data/app/~~random-id==/fury/base.apk' ;;
  'shell ime list -a -s') if test -f "$base/registered"; then echo org.furybrowser.input/.CloudInputService; else touch "$base/registered"; fi ;;
  install*) test -s "$3"; echo installed >> "$base/installs"; touch "$base/installed"; echo Success ;;
  'shell ime enable org.furybrowser.input/.CloudInputService') : ;;
  'shell ime set org.furybrowser.input/.CloudInputService') : ;;
  'shell settings get secure default_input_method') echo org.furybrowser.input/.CloudInputService ;;
  'forward tcp:0 localabstract:org.furybrowser.input') echo 12345 ;;
  *) exit 9 ;;
esac
"#
        );
        let tool = tools.join("adb");
        std::fs::write(&tool, source).unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o700)).unwrap();
        let adb = Adb {
            sdk: root.join("sdk"),
            root: root.to_path_buf(),
        };
        assert_eq!(input_bridge(&adb, &root).await.unwrap(), 12345);
        assert_eq!(input_bridge(&adb, &root).await.unwrap(), 12345);
        assert_eq!(
            std::fs::read_to_string(tools.join("installs"))
                .unwrap()
                .lines()
                .count(),
            1
        );
        assert!(
            !root.join("input.apk").exists(),
            "The staged helper is reclaimed after installing"
        );
    }

    #[tokio::test]
    async fn upload_checks_size_hash_and_reclaims_on_failure() {
        let root = crate::tmp::TempDir::new("device-upload");
        assert!(Upload::begin(&root, MAX_APK + 1, "a".repeat(64))
            .await
            .is_err());
        let mut upload = Upload::begin(&root, 3, "0".repeat(64)).await.unwrap();
        assert!(upload.chunk(&STANDARD.encode(b"four")).await.is_err());
        upload.chunk(&STANDARD.encode(b"abc")).await.unwrap();
        let adb = Adb {
            sdk: "/missing".into(),
            root: root.to_path_buf(),
        };
        assert!(upload
            .finish(&adb)
            .await
            .unwrap_err()
            .to_string()
            .contains("device.apkIntegrity"));
    }
    #[test]
    fn prepare_is_idempotent_without_overwriting_userdata() {
        let root = crate::tmp::TempDir::new("device-data");
        let sdk = root.join("sdk");
        std::fs::create_dir_all(sdk.join("system-images/android-35/default/x86_64")).unwrap();
        std::fs::write(
            sdk.join("system-images/android-35/default/x86_64/system.img"),
            b"image",
        )
        .unwrap();
        let launch = Launch {
            id: uuid::Uuid::now_v7().to_string(),
            generation: uuid::Uuid::now_v7().to_string(),
            sdk_root: sdk.to_string_lossy().into(),
            data_root: root.to_string_lossy().into(),
            ram_mib: 2048,
            cores: 2,
            width: 720,
            height: 1280,
            density: 320,
            mode: Mode::Prepare,
        };
        let device = root.join("device");
        prepare(&device, &launch).unwrap();
        let disk = device.join("avds/FuryDevice.avd/userdata-qemu.img");
        std::fs::write(&disk, b"personal data").unwrap();
        prepare(&device, &launch).unwrap();
        assert_eq!(std::fs::read(disk).unwrap(), b"personal data");
    }
    #[test]
    fn recovery_preserves_unexpected_pid_lock_shapes_and_link_targets() {
        let root = crate::tmp::TempDir::new("device-recovery-lock-boundary");
        let outside = crate::tmp::TempDir::new("device-recovery-lock-protected");
        let avds = root.join("avds");
        let avd = avds.join("FuryDevice.avd");
        std::fs::create_dir(&avds).unwrap();
        let protected = outside.join("hardware-qemu.ini.lock");
        std::fs::write(&protected, b"outside data").unwrap();
        std::os::unix::fs::symlink(&*outside, &avd).unwrap();
        assert!(reclaim_interrupted_runs(&root).is_err());
        std::fs::remove_file(&avd).unwrap();
        std::fs::create_dir(&avd).unwrap();
        let lock = avd.join("hardware-qemu.ini.lock");
        std::os::unix::fs::symlink(&protected, &lock).unwrap();
        assert!(reclaim_interrupted_runs(&root).is_err());
        assert_eq!(std::fs::read(&protected).unwrap(), b"outside data");
        std::fs::remove_file(&lock).unwrap();
        std::fs::write(&lock, [b'x'; 65]).unwrap();
        assert!(reclaim_interrupted_runs(&root).is_err());
        assert_eq!(std::fs::metadata(&lock).unwrap().len(), 65);
        std::fs::remove_file(&lock).unwrap();
        std::fs::create_dir(&lock).unwrap();
        assert!(reclaim_interrupted_runs(&root).is_err());
        assert!(lock.is_dir());
    }

    #[test]
    fn recovery_reclaims_only_generation_scratch() {
        let root = crate::tmp::TempDir::new("device-recovery-scratch");
        let run = root.join(format!("run-{}", uuid::Uuid::now_v7()));
        let settings = root.join("run-keep-my-settings");
        std::fs::create_dir(&run).unwrap();
        std::fs::write(run.join("install.apk"), b"partial").unwrap();
        std::fs::create_dir(&settings).unwrap();
        let avd = root.join("avds/FuryDevice.avd");
        std::fs::create_dir_all(&avd).unwrap();
        let pid_lock = avd.join("hardware-qemu.ini.lock");
        std::fs::write(&pid_lock, b"33\0").unwrap();
        std::fs::write(avd.join("multiinstance.lock"), b"").unwrap();
        std::fs::write(avd.join("userdata-qemu.img"), b"personal data").unwrap();
        std::fs::write(avd.join("operator.lock"), b"keep").unwrap();
        reclaim_interrupted_runs(&root).unwrap();
        assert!(!run.exists());
        assert!(settings.is_dir());
        assert!(!pid_lock.exists(), "An exited PID namespace can reuse the emulator PID; its abandoned PID lock is not a live owner");
        assert!(
            avd.join("multiinstance.lock").is_file(),
            "Do not unlink another lock inode"
        );
        assert!(avd.join("operator.lock").is_file());
        assert_eq!(
            std::fs::read(avd.join("userdata-qemu.img")).unwrap(),
            b"personal data"
        );
        reclaim_interrupted_runs(&root).unwrap();
    }
}

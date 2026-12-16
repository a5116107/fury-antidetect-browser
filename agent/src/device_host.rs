// SPDX-License-Identifier: AGPL-3.0-or-later
//! Local device-node readiness. No downloads, guest launch, or network changes.
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
#[cfg(any(target_os="linux",test))]
use sha2::{Digest, Sha256};
#[cfg(any(target_os="linux",test))]
use std::{collections::BTreeMap, io::Read, path::Path};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)] pub distribution: String,
    #[serde(default)] pub sdk_root: String,
}
impl Config {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.distribution.len() <= 128 && self.distribution.chars().all(|c|c.is_ascii_alphanumeric() || " ._-".contains(c))
            && !self.distribution.starts_with('-'), "deviceHost.invalid");
        ensure!(self.sdk_root.len() <= 4096 && !self.sdk_root.chars().any(char::is_control)
            && (self.sdk_root.is_empty() || (self.sdk_root.starts_with('/') && !self.sdk_root.split('/').any(|s|s == ".."))), "deviceHost.invalid");
        #[cfg(not(windows))]
        ensure!(self.distribution.is_empty(), "deviceHost.invalid");
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Check { pub id: String, pub state: String, pub detail: String }
#[cfg(any(target_os="linux",test))]
impl Check {
    fn new(id: &str, ok: bool, detail: impl Into<String>) -> Self {
        Self {id:id.into(),state:if ok {"verified"} else {"action_required"}.into(),detail:detail.into()}
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Report {
    pub protocol: u32,
    pub sdk_root: String,
    #[serde(default)] pub data_root: String,
    pub checks: Vec<Check>,
    pub verified: bool,
    pub memory_available: u64,
    pub disk_available: u64,
}

#[derive(Deserialize)]
#[cfg(any(target_os="linux",test))]
struct Package { destination: String, version: String, required_sha256: BTreeMap<String,String> }

#[cfg(any(target_os="linux",test))]
fn package_check(root: &Path, id: &str, package: &Package) -> Check {
    let dir = root.join(&package.destination);
    let Ok(boundary) = dir.canonicalize() else { return Check::new(id,false,"missing"); };
    if !root.canonicalize().is_ok_and(|p|boundary.starts_with(p)) {return Check::new(id,false,"damaged");}
    let valid = package.required_sha256.iter().all(|(relative, expected)| {
        let path=dir.join(relative);
        if !path.canonicalize().is_ok_and(|p|p.starts_with(&boundary)) {return false;}
        let Ok(mut file)=std::fs::File::open(path) else {return false;};
        let mut hash=Sha256::new(); let mut buf=[0;128*1024];
        loop {match file.read(&mut buf) {Ok(0)=>break,Ok(n)=>hash.update(&buf[..n]),Err(_)=>return false}}
        format!("{:x}",hash.finalize()) == *expected
    });
    Check::new(id,valid,if valid {package.version.as_str()} else {"damaged"})
}

#[cfg(target_os="linux")]
pub async fn native_probe(sdk: &str) -> Result<Report> {
    use std::os::{fd::AsRawFd,unix::ffi::OsStrExt};
    let root = if sdk.is_empty() {
        std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache/fury/android-sdk")
    } else {sdk.into()};
    Config {distribution:String::new(),sdk_root:root.to_string_lossy().into()}.validate()?;
    let kvm = std::fs::OpenOptions::new().read(true).write(true).open("/dev/kvm")
        .is_ok_and(|file| unsafe {libc::ioctl(file.as_raw_fd(),0xae00)} == 12);
    let isolation = tokio::time::timeout(std::time::Duration::from_secs(5),
        tokio::process::Command::new("unshare").args(["--user","--map-root-user","--net","--","/bin/true"])
            .kill_on_drop(true).output()).await.is_ok_and(|r|r.is_ok_and(|o|o.status.success()));
    let memory = std::fs::read_to_string("/proc/meminfo").unwrap_or_default().lines()
        .find_map(|line|line.strip_prefix("MemAvailable:").and_then(|v|v.split_whitespace().next()?.parse::<u64>().ok())).unwrap_or(0)*1024;
    let mut disk = 0;
    if let Ok(path)=std::ffi::CString::new(root.as_os_str().as_bytes()) {
        let mut stat=std::mem::MaybeUninit::<libc::statvfs>::uninit();
        if unsafe {libc::statvfs(path.as_ptr(),stat.as_mut_ptr())} == 0 {
            let stat=unsafe {stat.assume_init()};disk=stat.f_bavail.saturating_mul(stat.f_frsize);
        }
    }
    let mut checks=vec![Check::new("host",cfg!(target_arch="x86_64"),std::env::consts::ARCH),
        Check::new("kvm",kvm,if kvm {"api12"}else{"unavailable"}),
        Check::new("isolation",isolation,if isolation {"available"}else{"unavailable"})];
    let probe_root=root.clone();
    checks.extend(tokio::task::spawn_blocking(move || {
        let packages:BTreeMap<String,Package>=serde_json::from_str(include_str!("../../assets/android-runtime.json")).expect("pinned manifest");
        packages.iter().map(|(id,p)|package_check(&probe_root,id,p)).collect::<Vec<_>>()
    }).await?);
    checks.push(Check::new("resources",memory>=4*1024*1024*1024 && disk>=8*1024*1024*1024,"minimum"));
    Ok(Report {protocol:2,sdk_root:root.to_string_lossy().into(),data_root:crate::paths::data_dir().join("devices").to_string_lossy().into(),verified:checks.iter().all(|c|c.state=="verified"),checks,memory_available:memory,disk_available:disk})
}

#[cfg(not(target_os="linux"))]
pub async fn native_probe(_: &str) -> Result<Report> {anyhow::bail!("deviceHost.unsupported")}

#[cfg(windows)]
async fn wsl_args(args: &[&str]) -> Result<Vec<u8>> {
    let result=tokio::time::timeout(std::time::Duration::from_secs(90),
        tokio::process::Command::new("wsl.exe").args(args).creation_flags(0x08000000).kill_on_drop(true).output()).await
        .map_err(|_|anyhow::anyhow!("deviceHost.timeout"))?.map_err(|_|anyhow::anyhow!("deviceHost.wslMissing"))?;
    ensure!(result.status.success() && result.stdout.len()<=65536,"deviceHost.nodeUnavailable");
    Ok(result.stdout)
}

#[cfg(windows)]
pub async fn nodes() -> Result<Vec<String>> {
    let data=wsl_args(&["--list","--running","--quiet"]).await?;
    let text=String::from_utf16_lossy(&data.as_chunks::<2>().0.iter().map(|c|u16::from_le_bytes([c[0],c[1]])).collect::<Vec<_>>());
    Ok(text.lines().map(|s|s.trim().trim_start_matches('\u{feff}').to_owned())
        .filter(|s|!s.is_empty() && !s.starts_with("docker-") && Config{distribution:s.clone(),sdk_root:String::new()}.validate().is_ok()).collect())
}
#[cfg(not(windows))]
pub async fn nodes() -> Result<Vec<String>> {Ok(Vec::new())}

pub async fn probe(config: &Config) -> Result<Report> {
    config.validate()?;
    #[cfg(windows)] {
        ensure!(nodes().await?.contains(&config.distribution),"deviceHost.nodeUnavailable");
        let bytes=wsl_args(&["--distribution",&config.distribution,"--exec","timeout","75",
            "/usr/lib/fury/fury-agent","android-host-probe",&config.sdk_root]).await?;
        let report:Report=serde_json::from_slice(&bytes).map_err(|_|anyhow::anyhow!("deviceHost.nodeUpdate"))?;
        ensure!(report.protocol==2,"deviceHost.nodeUpdate");
        Ok(report)
    }
    #[cfg(not(windows))] {native_probe(&config.sdk_root).await}
}

pub async fn dispatch(store:&crate::store::Store, action:&str, params:Value) -> Result<Value> {
    static CHECK:tokio::sync::Mutex<()>=tokio::sync::Mutex::const_new(());
    match action {
        "get" => Ok(json!({"platform":std::env::consts::OS,"config":store.local_value("device_host").await?.unwrap_or(json!(Config::default()))})),
        "nodes" => Ok(json!({"items":nodes().await?})),
        "check" | "save" => {
            let _check=CHECK.try_lock().map_err(|_|anyhow::anyhow!("deviceHost.busy"))?;
            let mut config:Config=serde_json::from_value(params).map_err(|_|anyhow::anyhow!("deviceHost.invalid"))?;
            let report=probe(&config).await?;
            if action=="save" {
                ensure!(report.verified,"deviceHost.needsAction");
                config.sdk_root=report.sdk_root.clone();
                store.save_local_value("device_host",Some(&json!(config))).await?;
            }
            Ok(json!({"config":config,"report":report}))
        },
        _=>anyhow::bail!("deviceHost.invalid"),
    }
}

pub fn coded(error:anyhow::Error) -> anyhow::Error {
    let code=match error.to_string().as_str() {
        "deviceHost.invalid"=>"deviceHost.invalid", "deviceHost.timeout"=>"deviceHost.timeout",
        "deviceHost.wslMissing"=>"deviceHost.wslMissing", "deviceHost.nodeUnavailable"=>"deviceHost.nodeUnavailable",
        "deviceHost.nodeUpdate"=>"deviceHost.nodeUpdate", "deviceHost.needsAction"=>"deviceHost.needsAction",
        "deviceHost.busy"=>"deviceHost.busy",
        "deviceHost.unsupported"=>"deviceHost.unsupported", _=>"deviceHost.failed",
    };
    crate::ipc::Coded{code,message:code.into()}.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn rejects_shell_options_and_relative_or_control_paths() {
        for value in [json!({"distribution":"--exec","sdk_root":"/sdk"}),json!({"sdk_root":"sdk"}),
            json!({"sdk_root":"/sdk/../other"}),json!({"sdk_root":"/sdk\n"}),json!({"distribution":"Ubuntu;id"})] {
            assert!(serde_json::from_value::<Config>(value).unwrap().validate().is_err());
        }
        assert!(Config::default().validate().is_ok());
        assert!(serde_json::from_value::<Config>(json!({"execute":"id"})).is_err());
    }
    #[test] fn immutable_pin_not_local_receipt_proves_file_integrity() {
        let root=crate::tmp::TempDir::new("device-host");
        std::fs::create_dir(root.join("emulator")).unwrap();
        std::fs::write(root.join("emulator/tool"),b"official bytes").unwrap();
        let package=Package{destination:"emulator".into(),version:"1".into(),
            required_sha256:BTreeMap::from([("tool".into(),format!("{:x}",Sha256::digest(b"official bytes")))])};
        assert_eq!(package_check(&root,"test",&package).state,"verified");
        std::fs::write(root.join("emulator/tool"),b"damaged").unwrap();
        std::fs::write(root.join("emulator/fury-package.json"),b"arbitrary local hashes").unwrap();
        assert_eq!(package_check(&root,"test",&package).state,"action_required");
        assert_eq!(package_check(&root,"test",&Package{destination:"missing".into(),..package}).detail,"missing");
    }
    #[tokio::test]
    async fn failed_validation_never_changes_saved_config() {
        let root=crate::tmp::TempDir::new("device-host-store");
        let store=crate::store::Store::open_for_tests(&root.join("fury.db")).await.unwrap();
        let saved=json!({"distribution":"","sdk_root":"/original"});
        store.save_local_value("device_host",Some(&saved)).await.unwrap();
        assert!(dispatch(&store,"save",json!({"sdk_root":"relative"})).await.is_err());
        assert_eq!(store.local_value("device_host").await.unwrap(),Some(saved));
        assert!(dispatch(&store,"execute",json!({"command":"id"})).await.is_err());
        store.close_for_tests().await;
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
//! Camoufox is a separate Gecko engine, not a Chromium UA preset.
use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    path::Path,
    process::{Child, Command, Stdio},
};

pub const ID: &str = "camoufox-159.0-beta.43";
pub const VERSION: &str = "159.0-beta.43";
pub fn release() -> Option<crate::cores::Release> {
    #[cfg(all(target_arch = "x86_64", windows))]
    let (platform, size, sha) = (
        "win",
        1_327_924_520,
        "e9bba4a1057dec1ecb84c40d860529b67ecd18a70a3ad47ad4055522f3b092b4",
    );
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    let (platform, size, sha) = (
        "lin",
        1_313_063_487,
        "9315ff337b730b697a17298b37575945036a2607b888759e900bc31f7f910cb2",
    );
    #[cfg(not(all(target_arch = "x86_64", any(windows, target_os = "linux"))))]
    return None;
    #[cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
    Some(crate::cores::Release {
        version: ID.into(),
        release: format!("v{VERSION}"),
        archive: format!("camoufox-{VERSION}-{platform}.x86_64.zip"),
        size,
        sha256: sha.into(),
        recommended: false,
    })
}
pub fn is_pin(pin: Option<&str>) -> bool {
    pin.is_some_and(|p| fury_shared::overrides::camoufox_version(p).is_some())
}
pub fn is_binary(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|n| n.to_str()),
        Some("camoufox.exe" | "camoufox-bin" | "camoufox")
    )
}
pub fn leaves() -> &'static [&'static str] {
    #[cfg(windows)]
    {
        &["camoufox.exe"]
    }
    #[cfg(not(windows))]
    {
        &["camoufox-bin", "camoufox"]
    }
}
pub fn validate_bundle(exe: &Path) -> Result<()> {
    let root = exe.parent().context("core.damaged")?;
    for name in [
        "application.ini",
        "platform.ini",
        "omni.ja",
        "properties.json",
        "camoufox.cfg",
    ] {
        ensure!(
            root.join(name)
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() > 0),
            "core.damaged"
        );
    }
    let text = std::fs::read_to_string(root.join("application.ini"))?;
    ensure!(
        text.lines().any(|l| l.trim() == "Name=Camoufox")
            && text
                .lines()
                .any(|l| l.trim() == format!("Version={VERSION}")),
        "core.versionMismatch"
    );
    Ok(())
}

/// Used on write and launch, including imported profiles. No cross-engine reuse.
pub fn check_profile(dir: &Path, gecko: bool) -> Result<()> {
    let marker = dir.join(".fury-engine");
    if marker.exists() {
        ensure!(
            std::fs::read_to_string(&marker)?.trim() == if gecko { "gecko" } else { "chromium" },
            "core.engineMismatch"
        );
    }
    if gecko {
        ensure!(
            !dir.join("Default").exists() && !dir.join("Last Version").exists(),
            "core.engineMismatch"
        );
    } else {
        ensure!(
            !dir.join("compatibility.ini").exists() && !dir.join("cookies.sqlite").exists(),
            "core.engineMismatch"
        );
    }
    Ok(())
}

/// Only native Gecko keys reach the engine. The manager keeps its existing
/// persona/context model; Chrome-specific client hints and ANGLE are not copied.
pub fn configuration(source: &Value) -> Result<(Value, Value)> {
    let policy = fury_shared::resource_policy::ResourcePolicy::from_config(source)
        .map_err(anyhow::Error::msg)?;
    let ua = source
        .pointer("/navigator/userAgent")
        .and_then(Value::as_str)
        .context("core.invalid")?;
    let (os, platform, oscpu) = if ua.contains("Windows") {
        (
            "Windows NT 10.0; Win64; x64",
            "Win32",
            "Windows NT 10.0; Win64; x64",
        )
    } else if ua.contains("Macintosh") {
        (
            "Macintosh; Intel Mac OS X 10.15",
            "MacIntel",
            "Intel Mac OS X 10.15",
        )
    } else if ua.contains("X11") || ua.contains("Linux") {
        ensure!(!ua.contains("Android"), "core.deviceUnsupported");
        ("X11; Linux x86_64", "Linux x86_64", "Linux x86_64")
    } else {
        anyhow::bail!("core.deviceUnsupported")
    };
    let firefox = format!("Mozilla/5.0 ({os}; rv:159.0) Gecko/20100101 Firefox/159.0");
    let languages = source
        .pointer("/navigator/languages")
        .and_then(Value::as_array)
        .context("core.invalid")?;
    let language = languages.first().and_then(Value::as_str).unwrap_or("en-US");
    let mut config = json!({"navigator.userAgent":firefox,"navigator.appVersion":format!("5.0 ({os})"),
        "navigator.platform":platform,"navigator.oscpu":oscpu,"navigator.language":language,"navigator.languages":languages,
        "navigator.hardwareConcurrency":source.pointer("/navigator/hardwareConcurrency").unwrap_or(&json!(8)),
        "navigator.maxTouchPoints":source.pointer("/navigator/maxTouchPoints").unwrap_or(&json!(0)),
        "timezone":source.pointer("/locale/timezone").unwrap_or(&json!("UTC")),
        "locale:all":languages.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(","),"voices:blockIfNotDefined":true});
    config["fury:blockImages"] = json!(policy.block_images);
    config["fury:blockVideo"] = json!(policy.block_video);
    config["fury:mediaAllowedOrigins"] = json!(policy.allowed_origins);
    for name in [
        "width",
        "height",
        "availWidth",
        "availHeight",
        "availTop",
        "availLeft",
        "colorDepth",
    ] {
        if let Some(value) = source.pointer(&format!("/screen/{name}")) {
            config[format!("screen.{name}")] = value.clone();
        }
    }
    if let Some(value) = config.get("screen.colorDepth").cloned() {
        config["screen.pixelDepth"] = value;
    }
    if let Some(fonts) = source["fonts"].as_array() {
        let hidden = source["fontsHidden"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        config["fonts"] = Value::Array(
            fonts
                .iter()
                .filter(|font| {
                    !hidden.iter().any(|name| {
                        name.as_str()
                            .zip(font.as_str())
                            .is_some_and(|(hidden, font)| hidden.eq_ignore_ascii_case(font))
                    })
                })
                .cloned()
                .collect(),
        );
    }
    for key in ["latitude", "longitude", "accuracy"] {
        if let Some(value) = source.pointer(&format!("/geolocation/{key}")) {
            config[format!("geolocation:{key}")] = value.clone();
        }
    }
    let accept = languages
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let mut prefs = json!({"intl.accept_languages":accept,"intl.locale.requested":language,
        "network.proxy.type":1,"network.proxy.http":"127.0.0.1","network.proxy.ssl":"127.0.0.1",
        "network.proxy.no_proxies_on":"","network.proxy.allow_hijacking_localhost":true,
        "network.proxy.failover_direct":false,"network.proxy.share_proxy_settings":true,
        "network.trr.mode":5,"network.dns.disablePrefetch":true,"network.prefetch-next":false,
        "network.http.speculative-parallel-limit":0,"media.peerconnection.ice.proxy_only":true,
        "media.peerconnection.ice.no_host":true,"media.peerconnection.ice.default_address_only":true,
        "media.peerconnection.enabled":false,"app.update.auto":false,"app.update.enabled":false,
        "extensions.update.enabled":false,"browser.shell.checkDefaultBrowser":false,
        // Camoufox defaults to privacy_level=2, which drops all session Cookies.
        // Keep native session lifetimes, including secure Cookies, across normal Quit.
        "browser.startup.page":3,"browser.sessionstore.privacy_level":0,
        "browser.sessionstore.resume_from_crash":false,
        "privacy.clearOnShutdown.openWindows":false,
        "browser.sessionstore.restore_on_demand":true,"browser.aboutwelcome.enabled":false,
        "browser.startup.homepage_override.mstone":"ignore","browser.newtabpage.enabled":false,
        "datareporting.healthreport.uploadEnabled":false,"toolkit.telemetry.enabled":false,
        "datareporting.policy.dataSubmissionEnabled":false});
    if source.pointer("/noise/canvasSeed").is_some() {
        // Native, per-profile canvas protection; the removed canvas:seed config
        // key is intentionally not used by this Camoufox generation.
        prefs["privacy.fingerprintingProtection"] = json!(true);
        prefs["privacy.fingerprintingProtection.overrides"] = json!("+CanvasRandomization");
        prefs["privacy.fingerprintingProtection.randomization.daily_reset.enabled"] = json!(false);
        prefs["privacy.fingerprintingProtection.randomization.enabled"] = json!(true);
    }
    if let Some(ratio) = source
        .pointer("/screen/devicePixelRatio")
        .and_then(Value::as_f64)
    {
        prefs["layout.css.devPixelsPerPx"] = json!(ratio.to_string());
    }
    Ok((config, prefs))
}

fn env_json(cmd: &mut Command, prefix: &str, value: &Value) -> Result<()> {
    // ensure_ascii avoids Windows autoconfig's ANSI getenv boundary.
    let text = serde_json::to_string(value)?;
    let mut ascii = String::new();
    for ch in text.chars() {
        if ch.is_ascii() {
            ascii.push(ch)
        } else {
            for unit in ch.encode_utf16(&mut [0; 2]).iter() {
                ascii.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    for (i, part) in ascii.as_bytes().chunks(2047).enumerate() {
        cmd.env(format!("{prefix}_{}", i + 1), std::str::from_utf8(part)?);
    }
    Ok(())
}

/// Camoufox applies CAMOU_PREFS to defaults; retained user prefs take precedence.
/// Refresh the same settings on the user branch without discarding custom prefs.
fn prepare_preferences(dir: &Path, prefs: &Value) -> Result<()> {
    use std::io::Write;
    const BEGIN: &str = "// Fury managed launch preferences: begin";
    const END: &str = "// Fury managed launch preferences: end";
    let target = dir.join("user.js");
    let (original, permissions) = match std::fs::symlink_metadata(&target) {
        Ok(metadata) => {
            ensure!(
                metadata.is_file() && !metadata.file_type().is_symlink(),
                "core.browserOperationFailed"
            );
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                ensure!(
                    metadata.file_attributes() & 0x400 == 0 && !metadata.permissions().readonly(),
                    "core.browserOperationFailed"
                );
            }
            (
                std::fs::read_to_string(&target)?,
                Some(metadata.permissions()),
            )
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (String::new(), None),
        Err(error) => return Err(error.into()),
    };
    let markers = |marker: &str| {
        let mut offset = 0;
        original
            .split_inclusive('\n')
            .filter_map(|line| {
                let start = offset;
                offset += line.len();
                (line.trim_end_matches(['\r', '\n']) == marker).then_some((start, line.len()))
            })
            .collect::<Vec<_>>()
    };
    let mut output = match (markers(BEGIN).as_slice(), markers(END).as_slice()) {
        ([], []) => original.clone(),
        ([(begin, _)], [(end, length)]) if begin < end => {
            format!("{}{}", &original[..*begin], &original[end + length..])
        }
        _ => anyhow::bail!("core.browserOperationFailed"),
    };
    if !output.is_empty() && !output.ends_with('\n') {
        output.push('\n');
    }
    output.push_str(BEGIN);
    output.push('\n');
    for (key, value) in prefs.as_object().context("core.invalid")? {
        output.push_str(&format!(
            "user_pref({}, {});\n",
            serde_json::to_string(key)?,
            serde_json::to_string(value)?
        ));
    }
    output.push_str(END);
    output.push('\n');
    // Commit beside the profile so a failed write/replace leaves the old file.
    let staging =
        crate::tmp::TempDir::create(dir.join(format!(".fury-prefs-{}", uuid::Uuid::now_v7())))?;
    let incoming = staging.join("user.js");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&incoming)?;
    if let Some(permissions) = permissions {
        file.set_permissions(permissions)?;
    }
    file.write_all(output.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&incoming, target)?;
    Ok(())
}
/// Unsupported native restrictions fail before a team profile is unpacked.
pub fn validate_restrictions(restrictions: fury_shared::rbac::LaunchRestrictions) -> Result<()> {
    ensure!(
        !restrictions.lock_devtools
            && !restrictions.lock_data_export
            && !restrictions.autofill_only
            && !restrictions.wipe_on_exit,
        "core.teamUnsupported"
    );
    Ok(())
}

pub fn spawn(spec: &crate::launcher::LaunchSpec<'_>) -> Result<Child> {
    fury_shared::profile_startup::validate(spec.start_urls).map_err(anyhow::Error::msg)?;
    validate_restrictions(spec.restrictions)?;
    ensure!(spec.extensions.is_empty(), "core.extensionsUnsupported");
    check_profile(spec.user_data_dir, true)?;
    let (config, mut prefs) = configuration(spec.config)?;
    prefs["network.proxy.http_port"] = json!(spec.relay_port);
    prefs["network.proxy.ssl_port"] = json!(spec.relay_port);
    let debug_port = spec.debug_port.filter(|_| !spec.restrictions.deny_cdp);
    if debug_port.is_some() {
        // A retained marker can name another live browser. Never publish it
        // as this run's endpoint when the old file could not be invalidated.
        for name in ["WebDriverBiDiServer.json", "MarionetteActivePort"] {
            match std::fs::remove_file(spec.user_data_dir.join(name)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error).context("core.browserOperationFailed"),
            }
        }
    }
    prepare_preferences(spec.user_data_dir, &prefs).context("core.browserOperationFailed")?;
    let mut cmd = Command::new(spec.core_binary);
    #[cfg(windows)]
    cmd.arg("-wait-for-browser");
    cmd.args(["-no-remote", "-new-instance", "-profile"])
        .arg(spec.user_data_dir)
        .stdin(Stdio::null())
        // A host's development opt-in must not grant browser-system execution.
        .env_remove("MOZ_REMOTE_ALLOW_SYSTEM_ACCESS")
        .env_remove("MOZ_MARIONETTE")
        .env_remove("MOZ_MARIONETTE_PREF_STATE_ACROSS_RESTARTS");
    // Match the host's environment-name rules, including Windows' case folding,
    // so an old mixed-case chunk cannot be appended to this profile's config.
    for (key, _) in std::env::vars_os() {
        if key.to_str().is_some_and(|k| {
            let name = if cfg!(windows) {
                k.to_ascii_uppercase()
            } else {
                k.to_owned()
            };
            name.starts_with("CAMOU_CONFIG_") || name.starts_with("CAMOU_PREFS_")
        }) {
            cmd.env_remove(key);
        }
    }
    env_json(&mut cmd, "CAMOU_CONFIG", &config)?;
    env_json(&mut cmd, "CAMOU_PREFS", &prefs)?;
    if spec.headless {
        cmd.arg("-headless");
    }
    if let Some(port) = debug_port {
        cmd.arg("--remote-debugging-port").arg(port.to_string())
            .arg("--marionette")
            .env("MOZ_MARIONETTE_PREF_STATE_ACROSS_RESTARTS", r#"{"marionette.port":0,"marionette.prefs.recommended":false}"#);
    }
    // With no requested URL, Gecko restores its own session without creating
    // an extra blank tab. First-launch URLs are supplied by the lifecycle.
    cmd.args(spec.start_urls);
    let child = cmd.spawn()?;
    Ok(child)
}

/// Marker contents are untrusted. Inspect the opened handle too, and cap the
/// actual read so a growing file never turns a post-read length check into OOM.
fn read_marker(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    use std::io::{Error, ErrorKind, Read};
    let check = |metadata: std::fs::Metadata| {
        let regular = metadata.is_file() && !metadata.file_type().is_symlink();
        #[cfg(windows)]
        let regular = {
            use std::os::windows::fs::MetadataExt;
            regular && metadata.file_attributes() & 0x400 == 0
        };
        if regular && metadata.len() <= limit {
            Ok(())
        } else {
            Err(Error::from(ErrorKind::InvalidData))
        }
    };
    check(std::fs::symlink_metadata(path)?)?;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = options.open(path)?;
    check(file.metadata()?)?;
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(Error::from(ErrorKind::InvalidData));
    }
    Ok(bytes)
}

/// Firefox's own profile marker, loopback-only and bounded; no guessed CDP URL.
pub async fn endpoint(dir: &Path) -> Option<(u16, String)> {
    for _ in 0..200 {
        if let Ok(bytes) = read_marker(&dir.join("WebDriverBiDiServer.json"), 1024) {
            if let Ok(value) = serde_json::from_slice::<Value>(&bytes) {
                if value["ws_host"] == "127.0.0.1" {
                    if let Some(port) = value["ws_port"].as_u64().filter(|p| *p > 0 && *p <= 65535)
                    {
                        return Some((port as u16, format!("ws://127.0.0.1:{port}/session")));
                    }
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    None
}

/// A fresh native control port is captured once, never accepted again at Stop.
pub async fn quit_port(dir: &Path) -> Option<u16> {
    for _ in 0..50 {
        if let Ok(bytes) = read_marker(&dir.join("MarionetteActivePort"), 5) {
            if bytes.iter().all(u8::is_ascii_digit) {
                if let Ok(port) = std::str::from_utf8(&bytes).ok()?.parse::<u16>() {
                    if port != 0 {
                        return Some(port);
                    }
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    None
}
async fn native_reply(stream: &mut tokio::net::TcpStream) -> Result<Value> {
    use tokio::io::AsyncReadExt;
    let mut size = String::new();
    loop {
        let byte = stream.read_u8().await?;
        if byte == b':' { break; }
        ensure!(byte.is_ascii_digit() && size.len() < 6, "core.browserOperationFailed");
        size.push(byte as char);
    }
    let size = size.parse::<usize>().context("core.browserOperationFailed")?;
    ensure!(size > 0 && size <= 65536, "core.browserOperationFailed");
    let mut body = vec![0; size];
    stream.read_exact(&mut body).await?;
    serde_json::from_slice(&body).context("core.browserOperationFailed")
}

async fn native_command(stream: &mut tokio::net::TcpStream, id: u64, method: &str, params: Value) -> Result<Value> {
    use tokio::io::AsyncWriteExt;
    let body = serde_json::to_vec(&json!([0,id,method,params]))?;
    stream.write_all(format!("{}:", body.len()).as_bytes()).await?;
    stream.write_all(&body).await?;
    let response = native_reply(stream).await?;
    ensure!(response.as_array().is_some_and(|row| row.len() == 4)
        && response[0] == 1 && response[1] == id && response[2].is_null(), "core.browserOperationFailed");
    Ok(response[3].clone())
}

/// BiDi browser.close removes every tab. Native Quit preserves the session.
/// This private client sends only NewSession and normal Quit to this run.
pub async fn close(port: u16, profile: &Path) -> Result<()> {
    let work = async {
        let mut stream = tokio::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST,port)).await?;
        let greeting = native_reply(&mut stream).await?;
        ensure!(greeting["applicationType"] == "gecko" && greeting["marionetteProtocol"] == 3, "core.browserOperationFailed");
        let session = native_command(&mut stream, 1, "WebDriver:NewSession", json!({"capabilities":{"alwaysMatch":{"acceptInsecureCerts":false}}})).await?;
        let actual = session.pointer("/capabilities/moz:profile").and_then(Value::as_str).context("core.browserOperationFailed")?;
        ensure!(std::path::Path::new(actual).canonicalize()? == profile.canonicalize()?, "core.browserOperationFailed");
        let quit = native_command(&mut stream, 2, "Marionette:Quit", json!({"flags":["eAttemptQuit"]})).await?;
        ensure!(quit["cause"] == "shutdown" && quit["forced"] == false && quit["in_app"] == true, "core.browserOperationFailed");
        Ok(())
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), work).await.context("core.browserTimeout")?
}

pub fn expected(source: &Value) -> Result<Value> {
    let (native, _) = configuration(source)?;
    let mut expected = source.clone();
    expected["navigator"]["userAgent"] = native["navigator.userAgent"].clone();
    expected["navigator"]["platform"] = native["navigator.platform"].clone();
    expected["navigator"]
        .as_object_mut()
        .context("core.invalid")?
        .remove("deviceMemory");
    expected["clientHints"] = Value::Null;
    for key in [
        "gpu",
        "audio",
        "speech",
        "engine",
        "netinfo",
        "mediaDevices",
        "engineFlags",
    ] {
        expected[key] = Value::Null;
    }
    expected["webrtc"] = json!({"ipHandlingPolicy":"disabled"});
    if let Some(noise) = expected["noise"].as_object_mut() {
        noise.remove("audioSeed");
        noise.remove("clientRectsSeed");
    }
    expected["engine"] = json!("gecko");
    expected["engine_major"] = json!(159);
    Ok(expected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_preferences_replace_one_managed_block_and_keep_custom_content() {
        let dir = crate::tmp::TempDir::new("gecko-current-prefs");
        let path = dir.join("user.js");
        let custom = "// Saved custom setting: 中文\nuser_pref(\"custom.fixture\", \"retained\");\nuser_pref(\"network.proxy.http_port\", 9);";
        std::fs::write(&path, custom).unwrap();
        prepare_preferences(
            &dir,
            &json!({"network.proxy.http_port":1234,"old.managed.pref":true}),
        )
        .unwrap();
        let first = std::fs::read_to_string(&path).unwrap();
        assert!(first.starts_with(custom));
        assert!(first.contains("user_pref(\"network.proxy.http_port\", 1234);"));
        let following = "// Another custom addition\nuser_pref(\"custom.after\", true);\n";
        std::fs::write(&path, first + following).unwrap();
        let prefs = json!({"network.proxy.http_port":5678,"quoted.fixture":"line\n\"value"});
        prepare_preferences(&dir, &prefs).unwrap();
        let second = std::fs::read_to_string(&path).unwrap();
        assert!(second.starts_with(&format!("{custom}\n{following}")));
        assert_eq!(
            second
                .matches("// Fury managed launch preferences: begin\n")
                .count(),
            1
        );
        assert!(second.contains("user_pref(\"network.proxy.http_port\", 5678);"));
        assert!(second.contains("user_pref(\"quoted.fixture\", \"line\\n\\\"value\");"));
        assert!(!second.contains("1234") && !second.contains("old.managed.pref"));
        prepare_preferences(&dir, &prefs).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), second);
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 1);
        let path = dir.join("user.js");
        std::fs::write(&path, second.replace('\n', "\r\n")).unwrap();
        prepare_preferences(&dir, &prefs).unwrap();
        let converted = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            converted
                .matches("// Fury managed launch preferences: begin")
                .count(),
            1
        );
        assert!(converted.starts_with(&format!("{custom}\n{following}").replace('\n', "\r\n")));
        assert!(!converted.contains("1234") && !converted.contains("old.managed.pref"));
        prepare_preferences(&dir, &prefs).unwrap();
        assert_eq!(std::fs::read_to_string(path).unwrap(), converted);
    }

    #[test]
    fn invalid_saved_preference_files_are_retained_without_staging() {
        let dir = crate::tmp::TempDir::new("gecko-invalid-prefs");
        let path = dir.join("user.js");
        for previous in [
            "// Fury managed launch preferences: begin\nretained\n",
            "// Fury managed launch preferences: end\nretained\n",
            "// Fury managed launch preferences: end\n// Fury managed launch preferences: begin\n",
            "// Fury managed launch preferences: begin\n// Fury managed launch preferences: begin\n// Fury managed launch preferences: end\n",
        ] {
            std::fs::write(&path, previous).unwrap();
            assert!(prepare_preferences(&dir, &json!({"fixture":true})).is_err());
            assert_eq!(std::fs::read_to_string(&path).unwrap(), previous);
            assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 1);
        }
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("retain"), b"original").unwrap();
        assert!(prepare_preferences(&dir, &json!({"fixture":true})).is_err());
        assert_eq!(std::fs::read(path.join("retain")).unwrap(), b"original");
    }

    #[cfg(unix)]
    #[test]
    fn managed_preferences_keep_private_permissions_and_reject_links() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = crate::tmp::TempDir::new("gecko-private-prefs");
        let path = dir.join("user.js");
        prepare_preferences(&dir, &json!({"fixture":true})).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        prepare_preferences(&dir, &json!({"fixture":false})).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o640
        );
        let outside = crate::tmp::TempDir::new("gecko-outside-prefs");
        let retained = outside.join("retained");
        std::fs::write(&retained, b"retained").unwrap();
        std::fs::remove_file(&path).unwrap();
        symlink(&retained, &path).unwrap();
        assert!(prepare_preferences(&dir, &json!({"fixture":true})).is_err());
        assert_eq!(std::fs::read(retained).unwrap(), b"retained");
    }

    #[cfg(windows)]
    #[test]
    fn failed_preference_replace_retains_original_and_reclaims_staging() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = crate::tmp::TempDir::new("gecko-locked-prefs");
        let path = dir.join("user.js");
        std::fs::write(&path, b"// retained preferences\n").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        assert!(prepare_preferences(&dir, &json!({"fixture":true})).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"// retained preferences\n");
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 1);
        drop(held);
        prepare_preferences(&dir, &json!({"fixture":true})).unwrap();
        let original = std::fs::read(&path).unwrap();
        let permissions = std::fs::metadata(&path).unwrap().permissions();
        let mut read_only = permissions.clone();
        read_only.set_readonly(true);
        std::fs::set_permissions(&path, read_only).unwrap();
        let refused = prepare_preferences(&dir, &json!({"fixture":false}));
        std::fs::set_permissions(&path, permissions).unwrap();
        assert!(refused.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 1);
    }
    #[test]
    fn native_launch_restrictions_require_implemented_capabilities() {
        let full = fury_shared::rbac::LaunchRestrictions::for_perms(fury_shared::rbac::PermSet::full_profile_work());
        assert!(validate_restrictions(full).is_ok());
        assert!(validate_restrictions(fury_shared::rbac::LaunchRestrictions { deny_cdp: true, ..full }).is_ok());
        for unsupported in [
            fury_shared::rbac::LaunchRestrictions { lock_devtools: true, ..full },
            fury_shared::rbac::LaunchRestrictions { lock_data_export: true, ..full },
            fury_shared::rbac::LaunchRestrictions { autofill_only: true, ..full },
            fury_shared::rbac::LaunchRestrictions { wipe_on_exit: true, ..full },
            fury_shared::rbac::LaunchRestrictions::for_perms(fury_shared::rbac::PermSet::operator()),
        ] {
            assert_eq!(validate_restrictions(unsupported).unwrap_err().to_string(), "core.teamUnsupported");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn endpoint_markers_keep_exact_size_shape_and_loopback_limits() {
        let root = crate::tmp::TempDir::new("gecko-marker-boundary");
        let bidi = root.join("WebDriverBiDiServer.json");
        let quit = root.join("MarionetteActivePort");
        assert_eq!(endpoint(&root).await, None);
        assert_eq!(quit_port(&root).await, None);
        for (bytes, port) in [
            (b"1".as_slice(), Some(1)),
            (b"65535", Some(65535)),
            (b"0", None),
            (b"65536", None),
            (b"123456", None),
            (b"123\n", None),
            (b"+123", None),
            (b"", None),
            (b"\xff", None),
        ] {
            std::fs::write(&quit, bytes).unwrap();
            assert_eq!(quit_port(&root).await, port, "{bytes:?}");
        }
        for (bytes, port) in [
            (br#"{"ws_host":"127.0.0.1","ws_port":1}"#.to_vec(), Some(1)),
            (
                br#"{"ws_host":"127.0.0.1","ws_port":65535}"#.to_vec(),
                Some(65535),
            ),
            (br#"{"ws_host":"0.0.0.0","ws_port":12345}"#.to_vec(), None),
            (br#"{"ws_host":"127.0.0.1","ws_port":65536}"#.to_vec(), None),
            (br#"{"ws_host":"127.0.0.1","ws_port":0}"#.to_vec(), None),
            (
                br#"{"ws_host":"127.0.0.1","ws_port":"12345"}"#.to_vec(),
                None,
            ),
            (br#"{"ws_host":"127.0.0.1","ws_port":true}"#.to_vec(), None),
            (b"{".to_vec(), None),
            (b"\xff".to_vec(), None),
        ] {
            std::fs::write(&bidi, bytes).unwrap();
            assert_eq!(
                endpoint(&root).await,
                port.map(|p| (p, format!("ws://127.0.0.1:{p}/session")))
            );
        }
        let mut bytes = br#"{"ws_host":"127.0.0.1","ws_port":12345}"#.to_vec();
        bytes.resize(1024, b' ');
        std::fs::write(&bidi, &bytes).unwrap();
        assert_eq!(
            endpoint(&root).await,
            Some((12345, "ws://127.0.0.1:12345/session".into()))
        );
        bytes.push(b' ');
        std::fs::write(&bidi, bytes).unwrap();
        assert_eq!(endpoint(&root).await, None);
        std::fs::remove_file(&bidi).unwrap();
        std::fs::remove_file(&quit).unwrap();
        std::fs::create_dir(&bidi).unwrap();
        std::fs::create_dir(&quit).unwrap();
        assert_eq!(endpoint(&root).await, None);
        assert_eq!(quit_port(&root).await, None);
    }

    #[test]
    fn endpoint_marker_reader_rejects_large_regular_files_before_reading() {
        let root = crate::tmp::TempDir::new("gecko-marker-size");
        let path = root.join("marker");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(8 * 1024 * 1024).unwrap();
        drop(file);
        for limit in [5, 1024] {
            assert_eq!(
                read_marker(&path, limit).unwrap_err().kind(),
                std::io::ErrorKind::InvalidData
            );
        }
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 8 * 1024 * 1024);
    }

    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn special_endpoint_markers_are_rejected_without_opening_a_fifo() {
        use std::os::unix::ffi::OsStrExt;
        let root = crate::tmp::TempDir::new("gecko-marker-fifo");
        for name in ["WebDriverBiDiServer.json", "MarionetteActivePort"] {
            let path = root.join(name);
            let path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
            // mkfifo creates only this new task-owned fixture node, no writer.
            assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        }
        assert_eq!(endpoint(&root).await, None);
        assert_eq!(quit_port(&root).await, None);
    }

    #[cfg(unix)]
    fn link_marker(source: &Path, target: &Path) {
        std::os::unix::fs::symlink(source, target).unwrap();
    }

    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn linked_bidi_marker_never_publishes_a_peer_endpoint() {
        let root = crate::tmp::TempDir::new("gecko-marker-link");
        let peer = crate::tmp::TempDir::new("gecko-marker-peer");
        let bytes = br#"{"ws_host":"127.0.0.1","ws_port":12345}"#;
        let source = peer.join("WebDriverBiDiServer.json");
        std::fs::write(&source, bytes).unwrap();
        link_marker(&source, &root.join("WebDriverBiDiServer.json"));
        assert_eq!(endpoint(&root).await, None);
        assert_eq!(std::fs::read(source).unwrap(), bytes);
    }

    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn linked_quit_marker_never_captures_a_peer_control_port() {
        let root = crate::tmp::TempDir::new("gecko-marker-link");
        let peer = crate::tmp::TempDir::new("gecko-marker-peer");
        let source = peer.join("MarionetteActivePort");
        std::fs::write(&source, b"12345").unwrap();
        link_marker(&source, &root.join("MarionetteActivePort"));
        assert_eq!(quit_port(&root).await, None);
        assert_eq!(std::fs::read(source).unwrap(), b"12345");
    }

    #[tokio::test]
    async fn native_quit_is_bounded_validated_and_scoped_to_its_profile() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for variant in ["valid", "other-profile", "bad-greeting", "oversized", "bad-session", "forced"] {
            let root = crate::tmp::TempDir::new("gecko-native-quit");
            let other = crate::tmp::TempDir::new("gecko-native-quit-peer");
            let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let profile = if variant == "other-profile" { other.to_path_buf() } else { root.to_path_buf() };
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                if variant == "oversized" {
                    socket.write_all(b"65537:").await.unwrap();
                    let mut byte = [0];
                    assert_eq!(socket.read(&mut byte).await.unwrap(), 0);
                    return;
                }
                async fn send(socket: &mut tokio::net::TcpStream, value: Value) {
                    let body = serde_json::to_vec(&value).unwrap();
                    socket.write_all(format!("{}:", body.len()).as_bytes()).await.unwrap();
                    socket.write_all(&body).await.unwrap();
                }
                send(&mut socket, json!({"applicationType":"gecko","marionetteProtocol":if variant=="bad-greeting" {2}else{3}})).await;
                if variant == "bad-greeting" {
                    let mut byte = [0];
                    assert_eq!(socket.read(&mut byte).await.unwrap(), 0);
                    return;
                }
                assert_eq!(native_reply(&mut socket).await.unwrap(), json!([0,1,"WebDriver:NewSession",{"capabilities":{"alwaysMatch":{"acceptInsecureCerts":false}}}]));
                send(&mut socket, json!([1,if variant=="bad-session"{9}else{1},null,{"capabilities":{"moz:profile":profile}}])).await;
                if matches!(variant, "other-profile" | "bad-session") {
                    let mut byte = [0];
                    assert_eq!(socket.read(&mut byte).await.unwrap(), 0, "No Quit may reach an unverified session/profile");
                    return;
                }
                assert_eq!(native_reply(&mut socket).await.unwrap(), json!([0,2,"Marionette:Quit",{"flags":["eAttemptQuit"]}]));
                send(&mut socket, json!([1,2,null,{"cause":"shutdown","forced":variant=="forced","in_app":true}])).await;
            });
            assert_eq!(close(port, &root).await.is_ok(), variant == "valid", "{variant}");
            server.await.unwrap();
        }
    }

    fn endpoint_spec<'a>(dir: &'a Path, core: &'a Path, config: &'a Value) -> crate::launcher::LaunchSpec<'a> {
        crate::launcher::LaunchSpec {
            core_binary: core,
            user_data_dir: dir,
            config,
            relay_port: 1,
            restrictions: fury_shared::rbac::LaunchRestrictions::for_perms(
                fury_shared::rbac::PermSet::full_profile_work(),
            ),
            start_urls: &[],
            extensions: &[],
            debug_port: Some(0),
            background: false,
            headless: true,
            os_crypt_key: None,
            ui_locale: "en-US",
            dock_name: None,
        }
    }

    #[test]
    fn debug_launch_invalidates_old_endpoints_before_spawning() {
        let dir = crate::tmp::TempDir::new("gecko-endpoint");
        let marker = dir.join("WebDriverBiDiServer.json");
        let core = dir.join("camoufox.exe");
        let config = json!({"navigator":{"userAgent":"Windows NT 10.0","languages":["en-US"]}});
        let mut spec = endpoint_spec(&dir, &core, &config);
        for (debug, denied) in [(false, false), (true, true), (true, false)] {
            std::fs::write(&marker, b"old endpoint").unwrap();
            spec.debug_port = debug.then_some(0);
            spec.restrictions.deny_cdp = denied;
            // There is deliberately no executable: only marker preparation
            // may happen, and no test-runner or browser process can start.
            let error = spawn(&spec).unwrap_err();
            assert_ne!(error.to_string(), "core.browserOperationFailed");
            assert_eq!(marker.exists(), !debug || denied);
        }
        assert!(spawn(&spec).is_err());
        assert!(!marker.exists());
    }

    #[test]
    fn invalid_endpoint_path_stops_launch_and_retains_the_coded_cause() {
        let dir = crate::tmp::TempDir::new("gecko-endpoint-path");
        let marker = dir.join("WebDriverBiDiServer.json");
        std::fs::create_dir(&marker).unwrap();
        std::fs::write(marker.join("keep"), b"original data").unwrap();
        let core = dir.join("camoufox.exe");
        let config = json!({"navigator":{"userAgent":"Windows NT 10.0","languages":["en-US"]}});
        let spec = endpoint_spec(&dir, &core, &config);
        let error: anyhow::Error = crate::launcher::spawn(&spec).unwrap_err().into();
        assert!(error.chain().any(|cause| cause.to_string() == "core.browserOperationFailed"));
        assert_eq!(std::fs::read(marker.join("keep")).unwrap(), b"original data");
    }

    #[test]
    fn stale_native_quit_marker_is_invalidated_and_failure_blocks_spawn() {
        let dir = crate::tmp::TempDir::new("gecko-quit-marker");
        let marker = dir.join("MarionetteActivePort");
        let core = dir.join("camoufox.exe");
        let config = json!({"navigator":{"userAgent":"Windows NT 10.0","languages":["en-US"]}});
        let spec = endpoint_spec(&dir, &core, &config);
        std::fs::write(&marker, b"12345").unwrap();
        assert!(spawn(&spec).is_err());
        assert!(!marker.exists());
        std::fs::create_dir(&marker).unwrap();
        std::fs::write(marker.join("retain"), b"original").unwrap();
        assert_eq!(spawn(&spec).unwrap_err().to_string(), "core.browserOperationFailed");
        assert_eq!(std::fs::read(marker.join("retain")).unwrap(), b"original");
    }

    #[cfg(windows)]
    #[test]
    fn locked_endpoint_blocks_debug_launch_and_recovers_after_release() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = crate::tmp::TempDir::new("gecko-endpoint-locked");
        let marker = dir.join("WebDriverBiDiServer.json");
        std::fs::write(&marker, b"another browser's endpoint").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&marker).unwrap();
        let core = dir.join("camoufox.exe");
        let config = json!({"navigator":{"userAgent":"Windows NT 10.0","languages":["en-US"]}});
        let mut spec = endpoint_spec(&dir, &core, &config);
        assert_eq!(spawn(&spec).unwrap_err().to_string(), "core.browserOperationFailed");
        assert_eq!(std::fs::read(&marker).unwrap(), b"another browser's endpoint");
        spec.debug_port = None;
        assert_ne!(spawn(&spec).unwrap_err().to_string(), "core.browserOperationFailed");
        assert!(marker.exists());
        drop(held);
        spec.debug_port = Some(0);
        assert_ne!(spawn(&spec).unwrap_err().to_string(), "core.browserOperationFailed");
        assert!(!marker.exists());
    }

    #[test]
    fn kernel_ids_remain_distinct_and_bounded() {
        assert_eq!(fury_shared::overrides::camoufox_version(ID), Some(159));
        for bad in [
            "camoufox-../159",
            "camoufox-0159.0-beta.43",
            "camoufox-159.0-beta.043",
            "camoufox-159.0-beta.43/..",
        ] {
            assert!(!fury_shared::overrides::valid_core_version(bad), "{bad}");
        }
        assert!(fury_shared::overrides::valid_core_version("158.0.8127.89"));
        let native_release = release();
        assert_eq!(
            native_release.is_some(),
            cfg!(all(
                target_arch = "x86_64",
                any(windows, target_os = "linux")
            ))
        );
        if let Some(release) = native_release {
            assert!(release.download_url().contains("/daijro/camoufox/"));
            assert!(!release.recommended);
        }
    }
    #[test]
    fn real_profile_formats_are_never_interchangeable() {
        let dir = crate::tmp::TempDir::new("engine-boundary");
        std::fs::create_dir(dir.join("Default")).unwrap();
        assert!(check_profile(&dir, true).is_err());
        assert!(check_profile(&dir, false).is_ok());
        let other = crate::tmp::TempDir::new("gecko-boundary");
        std::fs::write(other.join("compatibility.ini"), b"Gecko").unwrap();
        assert!(check_profile(&other, false).is_err());
        assert!(check_profile(&other, true).is_ok());
    }
    #[test]
    fn configured_languages_and_timezone_use_native_gecko_fields() {
        let source = json!({"navigator":{"userAgent":"Mozilla/5.0 (Windows NT 10.0; Win64; x64)","languages":["en-US","en"]},"locale":{"timezone":"America/New_York"}});
        let (native, prefs) = configuration(&source).unwrap();
        assert_eq!(
            native["navigator.languages"],
            source["navigator"]["languages"]
        );
        assert_eq!(native["navigator.language"], "en-US");
        assert_eq!(native["timezone"], "America/New_York");
        assert_eq!(prefs["intl.accept_languages"], "en-US, en");
        assert!(native["navigator.userAgent"]
            .as_str()
            .unwrap()
            .contains("Firefox/159.0"));
        assert!(native.get("clientHints").is_none());
    }
    #[test]
    fn resource_policy_reaches_immutable_config_without_preference_or_netinfo_shortcuts() {
        let mut source = json!({"navigator":{"userAgent":"Windows NT 10.0","languages":["en-US"]},
            "netinfo":{"saveData":true}});
        let (default, _) = configuration(&source).unwrap();
        assert_eq!(default["fury:blockImages"], false);
        assert_eq!(default["fury:blockVideo"], false);
        for (images, video) in [(true, false), (false, true), (true, true), (false, false)] {
            source["resourcePolicy"] = json!({"block_images": images, "block_video": video,
                "allowed_origins":["https://example.test:8443"]});
            let (native, prefs) = configuration(&source).unwrap();
            assert_eq!(native["fury:blockImages"], images);
            assert_eq!(native["fury:blockVideo"], video);
            assert_eq!(native["fury:mediaAllowedOrigins"], source["resourcePolicy"]["allowed_origins"]);
            assert!(prefs.as_object().unwrap().keys().all(|key| !key.starts_with("fury:")));
        }
        source["resourcePolicy"] = json!([]);
        assert_eq!(configuration(&source).unwrap_err().to_string(), fury_shared::resource_policy::INVALID);
    }
    #[test]
    fn normal_exit_retains_tabs_and_session_cookies_without_restoring_crashes() {
        let source = json!({"navigator":{"userAgent":"Windows NT 10.0","languages":["en-US"]}});
        let (_, prefs) = configuration(&source).unwrap();
        assert_eq!(prefs["browser.startup.page"], 3);
        assert_eq!(prefs["browser.sessionstore.privacy_level"], 0);
        assert_eq!(prefs["privacy.clearOnShutdown.openWindows"], false);
        assert_eq!(prefs["browser.sessionstore.resume_from_crash"], false);
    }

    #[test]
    fn native_coordinates_and_hidden_fonts_follow_the_existing_profile_settings() {
        let source = json!({"navigator":{"userAgent":"Windows NT 10.0","languages":["en-US"]},"fonts":["Arial","Cambria"],"fontsHidden":["ARIAL"],"geolocation":{"latitude":1.25,"longitude":2.5,"accuracy":1000}});
        let (native, _) = configuration(&source).unwrap();
        assert_eq!(native["geolocation:latitude"], 1.25);
        assert_eq!(native["geolocation:longitude"], 2.5);
        assert_eq!(native["geolocation:accuracy"], 1000);
        assert_eq!(native["fonts"], json!(["Cambria"]));
    }
}

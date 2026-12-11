use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use tokio::process::Command;

const ODT_PAGE_URL: &str = "https://www.microsoft.com/en-us/download/details.aspx?id=49117";

pub const DEFAULT_PRODUCT_ID: &str = "O365HomePremRetail";
pub const DEFAULT_CHANNEL: &str = "Current";
pub const DEFAULT_LANGUAGE: &str = "en-US";
pub const DEFAULT_EXCLUDED_APPS: &[&str] = &["Access", "Publisher", "Teams", "OneDrive", "Groove"];

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct InstallConfig {
    pub prefix_path: String,
    pub wine_arch: String,
    pub product_id: String,
    pub channel: String,
    pub language: String,
    pub excluded_apps: Vec<String>,
    pub winetricks_verbs: Vec<String>,
    pub apply_registry_fixes: bool,
    pub custom_odt_path: Option<String>,
}

impl InstallConfig {
    pub fn default_for_prefix(prefix_path: String) -> Self {
        Self {
            prefix_path,
            wine_arch: "win64".to_string(),
            product_id: DEFAULT_PRODUCT_ID.to_string(),
            channel: DEFAULT_CHANNEL.to_string(),
            language: DEFAULT_LANGUAGE.to_string(),
            excluded_apps: DEFAULT_EXCLUDED_APPS.iter().map(|s| (*s).to_string()).collect(),
            winetricks_verbs: vec!["msxml6".to_string()],
            apply_registry_fixes: true,
            custom_odt_path: None,
        }
    }
}

pub fn build_configuration_xml(cfg: &InstallConfig) -> String {
    let edition = if cfg.wine_arch == "win32" { "32" } else { "64" };
    let excludes: String = cfg
        .excluded_apps
        .iter()
        .map(|app| format!("      <ExcludeApp ID=\"{}\" />\n", app))
        .collect();

    format!(
        "<Configuration>\n  <Add OfficeClientEdition=\"{}\" Channel=\"{}\">\n    <Product ID=\"{}\">\n      <Language ID=\"{}\" />\n{}    </Product>\n  </Add>\n  <Display Level=\"None\" AcceptEULA=\"TRUE\" />\n  <Property Name=\"AUTOACTIVATE\" Value=\"1\" />\n</Configuration>\n",
        edition, cfg.channel, cfg.product_id, cfg.language, excludes
    )
}

fn extract_tag_attr(tag_slice: &str, attr_name: &str) -> Option<String> {
    let needle = format!("{}=\"", attr_name);
    let start = tag_slice.find(&needle)? + needle.len();
    let rest = &tag_slice[start..];
    let end = rest.find('"')?;
    let val = rest[..end].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

/// Parses an existing Office363 `configuration.xml` so updates keep the user's
/// installed edition, language, update channel, and app exclusions.
pub fn parse_configuration_xml(xml: &str, prefix_path: String) -> Option<InstallConfig> {
    let mut cfg = InstallConfig::default_for_prefix(prefix_path);
    let mut found_product = false;
    let mut parsed_excludes = Vec::new();
    let mut saw_product_block = false;

    for raw_line in xml.lines() {
        let line = raw_line.trim();
        if line.starts_with("<Add ") {
            if let Some(ch) = extract_tag_attr(line, "Channel") {
                cfg.channel = ch;
            }
        } else if line.starts_with("<Product ") {
            if let Some(id) = extract_tag_attr(line, "ID") {
                cfg.product_id = id;
                found_product = true;
                saw_product_block = true;
            }
        } else if line.starts_with("<Language ") {
            if let Some(lang) = extract_tag_attr(line, "ID") {
                cfg.language = lang;
            }
        } else if line.starts_with("<ExcludeApp ") {
            if let Some(app_id) = extract_tag_attr(line, "ID") {
                parsed_excludes.push(app_id);
            }
        }
    }

    if !found_product {
        return None;
    }
    if saw_product_block {
        cfg.excluded_apps = parsed_excludes;
    }
    Some(cfg)
}

/// Loads the saved installation configuration for an existing prefix, or falls back
/// to safe defaults while guaranteeing no currently installed Office app is excluded.
pub fn load_existing_install_config(prefix_path: &str) -> InstallConfig {
    let compat_dir = PathBuf::from(prefix_path);
    let xml_path = compat_dir.join("odt_work/configuration.xml");
    let mut cfg = fs::read_to_string(&xml_path)
        .ok()
        .and_then(|xml| parse_configuration_xml(&xml, prefix_path.to_string()))
        .unwrap_or_else(|| InstallConfig::default_for_prefix(prefix_path.to_string()));

    // Never exclude any app currently present in the prefix during an update.
    for installed in crate::desktop::scan_installed_apps(prefix_path.to_string()) {
        cfg.excluded_apps
            .retain(|ex| !ex.eq_ignore_ascii_case(&installed.id));
    }
    for (app_id, exe) in [("Access", "MSACCESS.EXE"), ("Publisher", "MSPUB.EXE")] {
        let present = [
            compat_dir.join("pfx/drive_c/Program Files/Microsoft Office/root/Office16"),
            compat_dir.join("drive_c/Program Files/Microsoft Office/root/Office16"),
        ]
        .iter()
        .any(|dir| dir.join(exe).exists());
        if present {
            cfg.excluded_apps
                .retain(|ex| !ex.eq_ignore_ascii_case(app_id));
        }
    }

    cfg
}

async fn resolve_odt_download_url(client: &reqwest::Client) -> Result<String, String> {
    let html = client
        .get(ODT_PAGE_URL)
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64)")
        .send()
        .await
        .map_err(|e| format!("Cannot reach the ODT download page: {}", e))?
        .text()
        .await
        .map_err(|e| format!("Cannot read the ODT page: {}", e))?;

    for marker in [
        "https://download.microsoft.com/download/",
        "https://officecdn.microsoft.com/",
    ] {
        if let Some(start) = html.find(marker) {
            let rest = &html[start..];
            if let Some(end) = rest.find(".exe") {
                return Ok(rest[..end + 4].to_string());
            }
        }
    }

    Err("Could not resolve the ODT download URL. Download the Office Deployment Tool manually and provide its path.".to_string())
}

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub async fn prepare_odt_setup(
    work_dir: &Path,
    custom_odt_path: Option<&str>,
    cancelled: &Arc<AtomicBool>,
) -> Result<PathBuf, String> {
    if cancelled.load(Ordering::Relaxed) {
        return Err("Installation canceled by the user.".to_string());
    }
    fs::create_dir_all(work_dir)
        .map_err(|e| format!("Cannot create the working directory: {}", e))?;

    if let Some(custom) = custom_odt_path.filter(|s| !s.trim().is_empty()) {
        let p = PathBuf::from(custom.trim());
        if !p.exists() {
            return Err(format!(
                "The specified ODT file does not exist: {}",
                p.display()
            ));
        }
        if p.file_name().and_then(|n| n.to_str()) == Some("setup.exe") {
            return Ok(p);
        }
        return extract_odt(&p, work_dir).await;
    }

    let setup_exe = work_dir.join("setup.exe");
    if setup_exe.exists() {
        return Ok(setup_exe);
    }

    let client = reqwest::Client::new();
    let url = resolve_odt_download_url(&client).await?;
    if cancelled.load(Ordering::Relaxed) {
        return Err("Installation canceled by the user.".to_string());
    }
    let installer_path = work_dir.join("officedeploymenttool.exe");

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("ODT download failed: {}", e))?;

    if !resp.status().is_success() {
        return Err(format!("ODT download HTTP {}", resp.status()));
    }

    let mut file = File::create(&installer_path)
        .map_err(|e| format!("Cannot save the ODT file: {}", e))?;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        if cancelled.load(Ordering::Relaxed) {
            drop(file);
            let _ = fs::remove_file(&installer_path);
            return Err("Installation canceled by the user.".to_string());
        }
        let data = chunk.map_err(|e| format!("Stream error: {}", e))?;
        file.write_all(&data)
            .map_err(|e| format!("Write error: {}", e))?;
    }

    extract_odt(&installer_path, work_dir).await
}

async fn extract_odt(archive_exe: &Path, work_dir: &Path) -> Result<PathBuf, String> {
    let mut cmd = Command::new("cabextract");
    crate::runner::sanitize_child_env_tokio(&mut cmd);
    let status = cmd
        .arg("-d")
        .arg(work_dir)
        .arg(archive_exe)
        .status()
        .await;

    if let Ok(s) = status {
        if s.success() && work_dir.join("setup.exe").exists() {
            return Ok(work_dir.join("setup.exe"));
        }
    }

    let mut cmd_7z = Command::new("7z");
    crate::runner::sanitize_child_env_tokio(&mut cmd_7z);
    let status_7z = cmd_7z
        .arg("x")
        .arg("-y")
        .arg(format!("-o{}", work_dir.display()))
        .arg(archive_exe)
        .status()
        .await;

    if let Ok(s) = status_7z {
        if s.success() && work_dir.join("setup.exe").exists() {
            return Ok(work_dir.join("setup.exe"));
        }
    }

    Err("Could not extract setup.exe from the ODT archive (cabextract / 7z).".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_uses_personal_edition() {
        let cfg = InstallConfig::default_for_prefix("/tmp/pfx".to_string());
        assert_eq!(cfg.product_id, "O365HomePremRetail");
        assert_eq!(cfg.wine_arch, "win64");
        assert_eq!(cfg.channel, "Current");
        let xml = build_configuration_xml(&cfg);
        assert!(xml.contains("Product ID=\"O365HomePremRetail\""));
        assert!(xml.contains("OfficeClientEdition=\"64\""));
    }

    #[test]
    fn parse_configuration_xml_preserves_edition_language_channel_and_excludes() {
        let original = InstallConfig {
            prefix_path: "/tmp/pfx".to_string(),
            wine_arch: "win64".to_string(),
            product_id: "O365BusinessRetail".to_string(),
            channel: "MonthlyEnterprise".to_string(),
            language: "de-DE".to_string(),
            excluded_apps: vec!["Teams".to_string(), "OneDrive".to_string()],
            winetricks_verbs: vec!["msxml6".to_string()],
            apply_registry_fixes: true,
            custom_odt_path: None,
        };
        let xml = build_configuration_xml(&original);
        let parsed = parse_configuration_xml(&xml, "/tmp/pfx".to_string()).expect("parsed xml");
        assert_eq!(parsed.product_id, "O365BusinessRetail");
        assert_eq!(parsed.channel, "MonthlyEnterprise");
        assert_eq!(parsed.language, "de-DE");
        assert_eq!(parsed.excluded_apps, vec!["Teams", "OneDrive"]);
    }

    #[test]
    fn load_existing_install_config_never_excludes_installed_apps() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "office363-odt-test-{}-{}",
            std::process::id(),
            nonce
        ));
        let office16 = dir.join("pfx/drive_c/Program Files/Microsoft Office/root/Office16");
        fs::create_dir_all(&office16).unwrap();
        fs::write(office16.join("WINWORD.EXE"), b"").unwrap();
        fs::write(office16.join("MSACCESS.EXE"), b"").unwrap();

        let cfg = load_existing_install_config(&dir.to_string_lossy());
        assert!(!cfg.excluded_apps.iter().any(|x| x.eq_ignore_ascii_case("Word")));
        assert!(!cfg.excluded_apps.iter().any(|x| x.eq_ignore_ascii_case("Access")));
        let _ = fs::remove_dir_all(&dir);
    }
}

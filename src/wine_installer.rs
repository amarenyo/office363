use crate::events::{EventSink, InstallerEvent};
use crate::odt::{build_configuration_xml, prepare_odt_setup, InstallConfig};
use crate::runner::ensure_runner;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

const SPPC_SHIM_BYTES: &[u8] = include_bytes!("../resources/sppc.dll");
const OLE32_SHIM_BYTES: &[u8] = include_bytes!("../resources/ole32.dll");
const INK_SHIM_BYTES: &[u8] = include_bytes!("../resources/ms365ink.dll");
/// Registers Click-to-Run's products with Wine's Windows Installer (spell checking etc.).
const MSI_REGISTER_PY: &str = include_str!("../resources/msi-register.py");

pub fn request_cancel(cancelled: &Arc<AtomicBool>, active_prefix: Option<&str>) {
    cancelled.store(true, Ordering::Relaxed);
    if let Some(prefix) = active_prefix {
        let runner = crate::runner::default_runner_paths();
        let pfx = PathBuf::from(prefix).join("pfx");
        let mut cmd = std::process::Command::new(runner.proton_dir.join("files/bin/wineserver"));
        crate::runner::sanitize_child_env_std(&mut cmd);
        let _ = cmd.arg("-k").env("WINEPREFIX", pfx).spawn();
    }
}

fn append_install_log(line: &str) {
    let log_path = dirs::data_local_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".local/share"))
        .join("office363/install.log");
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log_path) {
        let _ = writeln!(f, "{}", line);
    }
}

fn emit_log(sink: Option<&EventSink>, msg: impl Into<String>) {
    let line = msg.into();
    append_install_log(&line);
    if let Some(tx) = sink {
        let _ = tx.send(InstallerEvent::Log(line));
    } else {
        println!("{}", line);
    }
}

fn emit_progress(sink: Option<&EventSink>, step: impl Into<String>, percent: u8) {
    let step = step.into();
    append_install_log(&format!("[{:>3}%] {}", percent, step));
    if let Some(tx) = sink {
        let _ = tx.send(InstallerEvent::Progress { step, percent });
    } else {
        println!("[{:>3}%] {}", percent, step);
    }
}

fn is_odt_setup_running() -> bool {
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            if let Ok(cmd) = fs::read(entry.path().join("cmdline")) {
                let s = String::from_utf8_lossy(&cmd).to_ascii_lowercase();
                if s.contains("setup.exe")
                    && (s.contains("/configure") || s.contains("relaunched"))
                    && !s.contains("umu-run")
                    && !s.contains("waitforexitandrun")
                    && !s.contains("umu.exe")
                {
                    return true;
                }
            }
        }
    }
    false
}

fn dir_size_bytes(path: &Path) -> u64 {
    let mut total = 0;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(meta) = fs::symlink_metadata(&p) {
                if meta.is_dir() {
                    total += dir_size_bytes(&p);
                } else if meta.is_file() {
                    total += meta.len();
                }
            }
        }
    }
    total
}

fn symlink_tree_no_overwrite(src: &Path, dst: &Path) {
    if !src.exists() {
        return;
    }
    let _ = fs::create_dir_all(dst);
    if let Ok(entries) = fs::read_dir(src) {
        for entry in entries.flatten() {
            let src_path = entry.path();
            let dst_path = dst.join(entry.file_name());
            if let Ok(meta) = fs::symlink_metadata(&src_path) {
                if meta.is_dir() {
                    symlink_tree_no_overwrite(&src_path, &dst_path);
                } else if !dst_path.exists() {
                    let _ = symlink(&src_path, &dst_path);
                }
            }
        }
    }
}

fn copy_dlls_overwrite(src: &Path, dst: &Path) -> usize {
    let mut count = 0;
    if !src.exists() {
        return 0;
    }
    let _ = fs::create_dir_all(dst);
    if let Ok(entries) = fs::read_dir(src) {
        for entry in entries.flatten() {
            let p = entry.path();
            let is_dll = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("dll"))
                .unwrap_or(false);
            if is_dll && p.is_file() {
                let target = dst.join(entry.file_name());
                let _ = fs::remove_file(&target);
                if fs::copy(&p, &target).is_ok() {
                    count += 1;
                }
            }
        }
    }
    count
}

fn write_replacing_symlink(dst: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let _ = fs::remove_file(dst);
    fs::write(dst, bytes)
}

fn copy_replacing_symlink(src: &Path, dst: &Path) -> std::io::Result<u64> {
    let _ = fs::remove_file(dst);
    fs::copy(src, dst)
}

fn install_shims(sink: Option<&EventSink>, pfx: &Path, proton_ole32: &Path) -> Result<(), String> {
    let sys32 = pfx.join("drive_c/windows/system32");
    fs::create_dir_all(&sys32).map_err(|e| format!("system32 directory error: {}", e))?;

    write_replacing_symlink(&sys32.join("sppc.dll"), SPPC_SHIM_BYTES)
        .map_err(|e| format!("sppc.dll write error: {}", e))?;
    copy_replacing_symlink(proton_ole32, &sys32.join("ole32_wine.dll"))
        .map_err(|e| format!("ole32_wine.dll copy error: {}", e))?;
    write_replacing_symlink(&sys32.join("ole32.dll"), OLE32_SHIM_BYTES)
        .map_err(|e| format!("ole32.dll write error: {}", e))?;
    write_replacing_symlink(&sys32.join("ms365shim.dll"), OLE32_SHIM_BYTES)
        .map_err(|e| format!("ms365shim.dll write error: {}", e))?;
    write_replacing_symlink(&sys32.join("ms365ink.dll"), INK_SHIM_BYTES)
        .map_err(|e| format!("ms365ink.dll write error: {}", e))?;

    emit_log(
        sink,
        ">>> 64-bit shims installed (sppc.dll, ole32.dll, ms365shim.dll, ms365ink.dll).",
    );
    Ok(())
}

fn install_d2d1_fix(sink: Option<&EventSink>, pfx: &Path) -> bool {
    let candidates = [
        "/usr/lib64/wine-wow64/wine/x86_64-windows/d2d1.dll",
        "/usr/lib64/wine/x86_64-windows/d2d1.dll",
        "/usr/lib/x86_64-linux-gnu/wine/x86_64-windows/d2d1.dll",
        "/usr/lib/wine/x86_64-windows/d2d1.dll",
    ];
    let Some(src) = candidates.iter().map(Path::new).find(|p| p.exists()) else {
        return false;
    };
    let Ok(mut data) = fs::read(src) else {
        return false;
    };
    let sig = b"Wine builtin DLL";
    if let Some(pos) = data.windows(sig.len()).position(|w| w == sig) {
        data[pos..pos + sig.len()].fill(0);
    }
    let dst = pfx.join("drive_c/windows/system32/d2d1.dll");
    if write_replacing_symlink(&dst, &data).is_ok() {
        emit_log(
            sink,
            format!(">>> d2d1.dll UI fix installed (from {}).", src.display()),
        );
        true
    } else {
        false
    }
}

async fn install_selawik_fonts(sink: Option<&EventSink>, pfx: &Path, work_dir: &Path) {
    let fonts_dir = pfx.join("drive_c/windows/Fonts");
    if fonts_dir.join("selawk.ttf").exists() {
        return;
    }
    let _ = fs::create_dir_all(&fonts_dir);
    let zip_path = work_dir.join("selawik.zip");
    let extract_dir = work_dir.join("selawik");
    let url = "https://github.com/microsoft/Selawik/releases/download/1.01/Selawik_Release.zip";

    let client = reqwest::Client::new();
    let Ok(resp) = client
        .get(url)
        .header("User-Agent", concat!("Office363/", env!("CARGO_PKG_VERSION")))
        .send()
        .await
    else {
        return;
    };
    if !resp.status().is_success() {
        return;
    }
    let Ok(bytes) = resp.bytes().await else {
        return;
    };
    if fs::write(&zip_path, &bytes).is_err() {
        return;
    }
    let _ = fs::create_dir_all(&extract_dir);
    let mut py_cmd = Command::new("python3");
    crate::runner::sanitize_child_env_tokio(&mut py_cmd);
    let ok = py_cmd
        .args([
            "-m",
            "zipfile",
            "-e",
            &zip_path.to_string_lossy(),
            &extract_dir.to_string_lossy(),
        ])
        .status()
        .await
        .map(|s| s.success())
        .unwrap_or(false);

    if ok {
        let mut copied = 0;
        if let Ok(entries) = fs::read_dir(&extract_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("ttf"))
                    .unwrap_or(false)
                    && fs::copy(&p, fonts_dir.join(entry.file_name())).is_ok()
                {
                    copied += 1;
                }
            }
        }
        if copied > 0 {
            emit_log(
                sink,
                format!(
                    ">>> Microsoft Selawik fonts ({} TTFs) installed as a Segoe UI replacement.",
                    copied
                ),
            );
        }
    }
    let _ = fs::remove_file(&zip_path);
    let _ = fs::remove_dir_all(&extract_dir);
}

fn apply_post_install_fixes(sink: Option<&EventSink>, pfx: &Path) {
    let drive_c = pfx.join("drive_c");
    let office16 = drive_c.join("Program Files/Microsoft Office/root/Office16");
    let c2r_dir = drive_c.join("Program Files/Common Files/Microsoft Shared/ClickToRun");

    for dll in ["AppvIsvSubsystems64.dll", "C2R64.dll"] {
        let src = c2r_dir.join(dll);
        let dst = office16.join(dll);
        if src.exists() && office16.exists() {
            let _ = copy_replacing_symlink(&src, &dst);
        }
    }
    emit_log(
        sink,
        ">>> AppvIsvSubsystems64.dll and C2R64.dll copied to Office16.",
    );

    let vfs = drive_c.join("Program Files/Microsoft Office/root/vfs");
    if !vfs.exists() {
        emit_log(
            sink,
            ">>> Note: Office VFS directory not found; skipping VFS mirroring.",
        );
        return;
    }

    emit_log(
        sink,
        ">>> Copying native VC++ runtime DLLs to system32 / syswow64...",
    );
    let sys64 = copy_dlls_overwrite(&vfs.join("System"), &drive_c.join("windows/system32"));
    let sys32 = copy_dlls_overwrite(&vfs.join("SystemX86"), &drive_c.join("windows/syswow64"));
    emit_log(
        sink,
        format!(">>> Copied {} x64 DLLs and {} x86 DLLs.", sys64, sys32),
    );

    emit_log(
        sink,
        ">>> Mirroring the Office App-V VFS layout with symbolic links...",
    );
    let mappings = [
        ("Common AppData", "ProgramData"),
        ("Fonts", "windows/Fonts"),
        ("ProgramFilesCommonX64", "Program Files/Common Files"),
        ("ProgramFilesCommonX86", "Program Files (x86)/Common Files"),
        ("ProgramFilesX64", "Program Files"),
        ("ProgramFilesX86", "Program Files (x86)"),
        ("System", "windows/system32"),
        ("SystemX86", "windows/syswow64"),
    ];
    for (src_rel, dst_rel) in mappings {
        symlink_tree_no_overwrite(&vfs.join(src_rel), &drive_c.join(dst_rel));
    }

    let vfs_shared_office = vfs.join("ProgramFilesCommonX64/Microsoft Shared/Office16");
    if vfs_shared_office.exists() && office16.exists() {
        if let Ok(entries) = fs::read_dir(&vfs_shared_office) {
            for entry in entries.flatten() {
                let p = entry.path();
                let is_dll = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("dll"))
                    .unwrap_or(false);
                if is_dll {
                    let target = office16.join(entry.file_name());
                    if !target.exists() {
                        let _ = symlink(&p, &target);
                    }
                }
            }
        }
    }
    // OneNote's React Native UI activates Microsoft.UI.Dispatching.DispatcherQueue, which lives in
    // CoreMessagingXP.dll inside Office's WinAppSDK folder. Office restricts its DLL search to
    // system32 and its own folder (SetDefaultDllDirectories), so link it into system32.
    let cmxp = office16.join("WinAppSDK/CoreMessagingXP.dll");
    let cmxp_link = drive_c.join("windows/system32/CoreMessagingXP.dll");
    if cmxp.exists() && fs::symlink_metadata(&cmxp_link).is_err() {
        let _ = symlink(&cmxp, &cmxp_link);
    }
    emit_log(sink, ">>> VFS mirroring and DLL linking complete.");
}

/// Office looks up its proofing tools (spell checker, thesaurus, hyphenation) and other optional
/// parts through Windows Installer queries (MsiProvideQualifiedComponent, MsiQueryFeatureState).
/// On Windows Click-to-Run answers them virtually; under Wine nothing is registered, so Word shows
/// "MISSING PROOFING TOOLS" and never underlines a typo. Generate the registration from
/// Click-to-Run's manifests (root\\Integration\\C2RManifest.*.xml) and import it.
async fn register_click_to_run_msi(
    sink: Option<&EventSink>,
    cancelled: &Arc<AtomicBool>,
    umu_str: &str,
    envs: &[(&str, &str)],
    compat_dir: &Path,
    work_dir: &Path,
) {
    let script = work_dir.join("msi-register.py");
    if let Err(e) = fs::write(&script, MSI_REGISTER_PY) {
        emit_log(
            sink,
            format!(">>> Note: Windows Installer registration skipped ({})", e),
        );
        return;
    }
    let mut cmd = tokio::process::Command::new("python3");
    crate::runner::sanitize_child_env_tokio(&mut cmd); // AppImage Python variables break host python3
    let output = cmd.arg("-I").arg(&script).arg(compat_dir).output().await;
    let reg = match output {
        Ok(o) if o.status.success() => {
            let summary = String::from_utf8_lossy(&o.stderr).trim().to_string();
            emit_log(
                sink,
                format!(">>> Windows Installer registration: {}", summary),
            );
            if summary.contains("products=0") {
                return;
            }
            o.stdout
        }
        Ok(o) => {
            emit_log(
                sink,
                format!(
                    ">>> Note: Windows Installer registration skipped: {}",
                    String::from_utf8_lossy(&o.stderr).trim()
                ),
            );
            return;
        }
        Err(e) => {
            emit_log(
                sink,
                format!(
                    ">>> Note: Windows Installer registration skipped (python3: {})",
                    e
                ),
            );
            return;
        }
    };
    let reg_path = work_dir.join("c2r_msi.reg");
    if fs::write(&reg_path, reg).is_err() {
        return;
    }
    let reg_str = reg_path.to_string_lossy().to_string();
    let _ = run_streamed(
        sink,
        cancelled,
        umu_str,
        &["regedit", "/S", &reg_str],
        envs,
        None,
    )
    .await;
}

async fn kill_proton_wineserver(proton_dir: &Path, pfx: &Path) {
    let wineserver = proton_dir.join("files/bin/wineserver");
    let mut cmd = Command::new(&wineserver);
    crate::runner::sanitize_child_env_tokio(&mut cmd);
    let _ = cmd.arg("-k").env("WINEPREFIX", pfx).status().await;
}

async fn run_streamed(
    sink: Option<&EventSink>,
    cancelled: &Arc<AtomicBool>,
    program: &str,
    args: &[&str],
    envs: &[(&str, &str)],
    work_dir: Option<&Path>,
) -> Result<(), String> {
    if cancelled.load(Ordering::Relaxed) {
        return Err("Installation canceled.".to_string());
    }

    let mut cmd = Command::new(program);
    crate::runner::sanitize_child_env_tokio(&mut cmd);
    cmd.args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    if let Some(dir) = work_dir {
        cmd.current_dir(dir);
    }

    for (k, v) in envs {
        cmd.env(k, v);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Cannot start {}: {}", program, e))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let sink_out = sink.cloned();
    let out_task = tokio::spawn(async move {
        if let Some(s) = stdout {
            let mut lines = BufReader::new(s).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                emit_log(sink_out.as_ref(), line);
            }
        }
    });

    let sink_err = sink.cloned();
    let err_task = tokio::spawn(async move {
        if let Some(s) = stderr {
            let mut lines = BufReader::new(s).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                emit_log(sink_err.as_ref(), line);
            }
        }
    });

    loop {
        if cancelled.load(Ordering::Relaxed) {
            let _ = child.kill().await;
            out_task.abort();
            err_task.abort();
            return Err("Installation canceled by the user.".to_string());
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let _ = tokio::time::timeout(std::time::Duration::from_secs(2), out_task).await;
                let _ = tokio::time::timeout(std::time::Duration::from_secs(2), err_task).await;
                if status.success() {
                    return Ok(());
                }
                return Err(format!("{} exited with code: {:?}", program, status.code()));
            }
            Ok(None) => tokio::time::sleep(std::time::Duration::from_millis(200)).await,
            Err(e) => {
                out_task.abort();
                err_task.abort();
                return Err(format!("Process error: {}", e));
            }
        }
    }
}

fn detect_windows_klid() -> &'static str {
    let mut layout = String::new();
    if let Some(home) = dirs::home_dir() {
        if let Ok(content) = fs::read_to_string(home.join(".config/kxkbrc")) {
            for line in content.lines() {
                if let Some(val) = line.strip_prefix("LayoutList=") {
                    if let Some(first) = val.split(',').next() {
                        layout = first.trim().to_ascii_lowercase();
                        break;
                    }
                }
            }
        }
    }
    if layout.is_empty() {
        if let Ok(content) = fs::read_to_string("/etc/vconsole.conf") {
            for line in content.lines() {
                if let Some(val) = line
                    .strip_prefix("XKBLAYOUT=")
                    .or_else(|| line.strip_prefix("KEYMAP="))
                {
                    layout = val.trim().trim_matches('"').to_ascii_lowercase();
                    break;
                }
            }
        }
    }
    match layout.as_str() {
        "ch" | "sg" | "de_ch" | "ch(de)" => "00000807",
        "ch(fr)" | "fr_ch" => "0000100c",
        "de" | "de_de" | "de-latin1" | "de-latin1-nodeadkeys" => "00000407",
        "at" | "de_at" => "00000c07",
        "fr" | "fr_fr" => "0000040c",
        "it" | "it_it" => "00000410",
        "es" | "es_es" => "0000040a",
        "gb" | "uk" => "00000809",
        _ => "00000407",
    }
}

fn build_office_fixes_reg(product_id: &str, has_d2d1_fix: bool) -> String {
    let klid = detect_windows_klid();
    let d2d1_override = if has_d2d1_fix {
        "\"d2d1\"=\"native\"\r\n"
    } else {
        ""
    };
    format!(
        "Windows Registry Editor Version 5.00\r\n\r\n\
[HKEY_CURRENT_USER\\Keyboard Layout\\Preload]\r\n\
\"1\"=\"{}\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Microsoft\\Office\\16.0\\Common\\Graphics]\r\n\
\"DisableHardwareAcceleration\"=dword:00000000\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Microsoft\\Office\\16.0\\Common\\General]\r\n\
\"DisableBootToOfficeStart\"=dword:00000001\r\n\r\n\
[HKEY_LOCAL_MACHINE\\Software\\Microsoft\\Windows NT\\CurrentVersion\\Fonts]\r\n\
\"Selawik (TrueType)\"=\"selawk.ttf\"\r\n\
\"Selawik Bold (TrueType)\"=\"selawkb.ttf\"\r\n\
\"Selawik Light (TrueType)\"=\"selawkl.ttf\"\r\n\
\"Selawik Semibold (TrueType)\"=\"selawksb.ttf\"\r\n\
\"Selawik Semilight (TrueType)\"=\"selawksl.ttf\"\r\n\r\n\
[HKEY_LOCAL_MACHINE\\Software\\Microsoft\\Windows NT\\CurrentVersion\\FontSubstitutes]\r\n\
\"Segoe UI\"=\"Selawik\"\r\n\
\"Segoe UI Bold\"=\"Selawik Bold\"\r\n\
\"Segoe UI Light\"=\"Selawik Light\"\r\n\
\"Segoe UI Semibold\"=\"Selawik Semibold\"\r\n\
\"Segoe UI Semilight\"=\"Selawik Semilight\"\r\n\
\"Segoe UI Symbol\"=\"DejaVu Sans\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Microsoft\\Office\\16.0\\Common\\Identity]\r\n\
\"EnableADAL\"=dword:00000001\r\n\
\"DisableADALatopWAMOverride\"=dword:00000001\r\n\
\"DisableAADWAM\"=dword:00000001\r\n\
\"DisableMSAWAM\"=dword:00000001\r\n\
\"DisableOneAuth\"=dword:00000000\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Policies\\Microsoft\\Office\\16.0\\Common\\Identity]\r\n\
\"EnableADAL\"=dword:00000001\r\n\
\"DisableADALatopWAMOverride\"=dword:00000001\r\n\
\"DisableAADWAM\"=dword:00000001\r\n\
\"DisableMSAWAM\"=dword:00000001\r\n\r\n\
[HKEY_LOCAL_MACHINE\\Software\\Policies\\Microsoft\\Office\\16.0\\Common\\Identity]\r\n\
\"EnableADAL\"=dword:00000001\r\n\
\"DisableADALatopWAMOverride\"=dword:00000001\r\n\
\"DisableAADWAM\"=dword:00000001\r\n\
\"DisableMSAWAM\"=dword:00000001\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Microsoft\\Office\\16.0\\Common\\ExperimentConfigs\\ExternalFeatureOverrides\\word]\r\n\
\"Microsoft.Office.Identity.TestGate.DisableBrokerForOneAuth\"=\"true\"\r\n\
\"Microsoft.Office.Identity.FG.IsWebView2ForOneAuthEnabled\"=\"true\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Microsoft\\Office\\16.0\\Common\\ExperimentConfigs\\ExternalFeatureOverrides\\excel]\r\n\
\"Microsoft.Office.Identity.TestGate.DisableBrokerForOneAuth\"=\"true\"\r\n\
\"Microsoft.Office.Identity.FG.IsWebView2ForOneAuthEnabled\"=\"true\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Microsoft\\Office\\16.0\\Common\\ExperimentConfigs\\ExternalFeatureOverrides\\powerpoint]\r\n\
\"Microsoft.Office.Identity.TestGate.DisableBrokerForOneAuth\"=\"true\"\r\n\
\"Microsoft.Office.Identity.FG.IsWebView2ForOneAuthEnabled\"=\"true\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Microsoft\\Office\\16.0\\Common\\ExperimentConfigs\\ExternalFeatureOverrides\\onenote]\r\n\
\"Microsoft.Office.Identity.TestGate.DisableBrokerForOneAuth\"=\"true\"\r\n\
\"Microsoft.Office.Identity.FG.IsWebView2ForOneAuthEnabled\"=\"true\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Microsoft\\Office\\16.0\\Common\\ExperimentConfigs\\ExternalFeatureOverrides\\outlook]\r\n\
\"Microsoft.Office.Identity.TestGate.DisableBrokerForOneAuth\"=\"true\"\r\n\
\"Microsoft.Office.Identity.FG.IsWebView2ForOneAuthEnabled\"=\"true\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Microsoft\\Office\\16.0\\Common\\Licensing\\LicensingNext]\r\n\
\"{}\"=dword:00000002\r\n\
\"O365HomePremRetail\"=dword:00000002\r\n\
\"O365ProPlusRetail\"=dword:00000002\r\n\
\"O365BusinessRetail\"=dword:00000002\r\n\r\n\
[HKEY_LOCAL_MACHINE\\Software\\Microsoft\\Office\\ClickToRun\\Updates]\r\n\
\"UpdatesSkuToSkuBlocked\"=\"1\"\r\n\r\n\
[HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\\Windows]\r\n\
\"AppInit_DLLs\"=\"ms365shim.dll\"\r\n\
\"LoadAppInit_DLLs\"=dword:00000001\r\n\r\n\
[HKEY_LOCAL_MACHINE\\SOFTWARE\\Classes\\CLSID\\{{937C1A34-151D-4610-9CA6-A8CC9BDB5D83}}]\r\n\
@=\"InkDisp Class\"\r\n\
[HKEY_LOCAL_MACHINE\\SOFTWARE\\Classes\\CLSID\\{{937C1A34-151D-4610-9CA6-A8CC9BDB5D83}}\\InprocServer32]\r\n\
@=\"C:\\\\windows\\\\system32\\\\ms365ink.dll\"\r\n\
\"ThreadingModel\"=\"Both\"\r\n\r\n\
[HKEY_LOCAL_MACHINE\\SOFTWARE\\Classes\\CLSID\\{{43FB1553-AD74-4EE8-88E4-3E6DAAC915DB}}]\r\n\
@=\"InkCollector Class\"\r\n\
[HKEY_LOCAL_MACHINE\\SOFTWARE\\Classes\\CLSID\\{{43FB1553-AD74-4EE8-88E4-3E6DAAC915DB}}\\InprocServer32]\r\n\
@=\"C:\\\\windows\\\\system32\\\\ms365ink.dll\"\r\n\
\"ThreadingModel\"=\"Both\"\r\n\r\n\
[HKEY_LOCAL_MACHINE\\SOFTWARE\\Classes\\CLSID\\{{65D00646-CDE3-4A88-9163-6769F0F1A97D}}]\r\n\
@=\"InkOverlay Class\"\r\n\
[HKEY_LOCAL_MACHINE\\SOFTWARE\\Classes\\CLSID\\{{65D00646-CDE3-4A88-9163-6769F0F1A97D}}\\InprocServer32]\r\n\
@=\"C:\\\\windows\\\\system32\\\\ms365ink.dll\"\r\n\
\"ThreadingModel\"=\"Both\"\r\n\r\n\
[HKEY_LOCAL_MACHINE\\SOFTWARE\\Classes\\CLSID\\{{9C1CC6E4-D7EB-4EEB-9091-15A7C3791601}}]\r\n\
@=\"InkRenderer Class\"\r\n\
[HKEY_LOCAL_MACHINE\\SOFTWARE\\Classes\\CLSID\\{{9C1CC6E4-D7EB-4EEB-9091-15A7C3791601}}\\InprocServer32]\r\n\
@=\"C:\\\\windows\\\\system32\\\\ms365ink.dll\"\r\n\
\"ThreadingModel\"=\"Both\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Wine\\DllOverrides]\r\n\
\"sppc\"=\"native\"\r\n\
\"ole32\"=\"native,builtin\"\r\n\
{}\
\"riched20\"=\"native,builtin\"\r\n\
\"msxml6\"=\"native,builtin\"\r\n\
\"vcruntime140\"=\"native,builtin\"\r\n\
\"vcruntime140_1\"=\"native,builtin\"\r\n\
\"msvcp140\"=\"native,builtin\"\r\n\
\"msvcp140_1\"=\"native,builtin\"\r\n\
\"msvcp140_2\"=\"native,builtin\"\r\n\
\"msvcp140_atomic_wait\"=\"native,builtin\"\r\n\
\"msvcp140_codecvt_ids\"=\"native,builtin\"\r\n\
\"concrt140\"=\"native,builtin\"\r\n\
\"tabtip.exe\"=\"\"\r\n\
\r\n\
[HKEY_CURRENT_USER\\Software\\Wine\\AppDefaults\\ONENOTE.EXE\\DllOverrides]\r\n\
\"webservices\"=\"native,builtin\"\r\n\
\"xmllite\"=\"native,builtin\"\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Wine\\Fonts\\Replacements]\r\n\
\"Segoe UI\"=-\r\n\
\"Segoe UI Semibold\"=-\r\n\r\n\
[HKEY_CURRENT_USER\\Software\\Microsoft\\Office\\16.0\\Common\\Toolbars\\OneNote]\r\n\
\"IsOneNoteSingleLineRibbonEnabled\"=dword:00000000\r\n\r\n\
[HKEY_LOCAL_MACHINE\\Software\\Microsoft\\WindowsRuntime\\ActivatableClassId\\Windows.Web.Http.Filters.HttpBaseProtocolFilter]\r\n\
\"DllPath\"=\"C:\\\\windows\\\\system32\\\\ms365shim.dll\"\r\n\
\"ActivationType\"=dword:00000000\r\n\
\"Threading\"=dword:00000000\r\n\
\"TrustLevel\"=dword:00000000\r\n\r\n\
[HKEY_LOCAL_MACHINE\\Software\\Microsoft\\WindowsRuntime\\ActivatableClassId\\Windows.Web.Http.HttpClient]\r\n\
\"DllPath\"=\"C:\\\\windows\\\\system32\\\\ms365shim.dll\"\r\n\
\"ActivationType\"=dword:00000000\r\n\
\"Threading\"=dword:00000000\r\n\
\"TrustLevel\"=dword:00000000\r\n\r\n\
[HKEY_LOCAL_MACHINE\\Software\\Microsoft\\WindowsRuntime\\ActivatableClassId\\Windows.Web.Http.HttpMethod]\r\n\
\"DllPath\"=\"C:\\\\windows\\\\system32\\\\ms365shim.dll\"\r\n\
\"ActivationType\"=dword:00000000\r\n\
\"Threading\"=dword:00000000\r\n\
\"TrustLevel\"=dword:00000000\r\n\r\n\
[HKEY_LOCAL_MACHINE\\Software\\Microsoft\\WindowsRuntime\\ActivatableClassId\\Windows.Web.Http.HttpRequestMessage]\r\n\
\"DllPath\"=\"C:\\\\windows\\\\system32\\\\ms365shim.dll\"\r\n\
\"ActivationType\"=dword:00000000\r\n\
\"Threading\"=dword:00000000\r\n\
\"TrustLevel\"=dword:00000000\r\n",
        klid, product_id, d2d1_override
    )
}

fn check_cancelled(cancelled: &Arc<AtomicBool>) -> Result<(), String> {
    if cancelled.load(Ordering::Relaxed) {
        Err("Installation canceled by the user.".to_string())
    } else {
        Ok(())
    }
}

pub async fn run_repair(
    sink: Option<EventSink>,
    cancelled: Arc<AtomicBool>,
    prefix_path: String,
    product_id: String,
) -> Result<String, String> {
    let sink_ref = sink.as_ref();
    check_cancelled(&cancelled)?;
    let runner = ensure_runner(sink_ref, &cancelled).await?;
    check_cancelled(&cancelled)?;
    let umu_str = runner.umu_run.to_string_lossy().to_string();
    let proton_str = runner.proton_dir.to_string_lossy().to_string();
    let compat_dir = PathBuf::from(&prefix_path);
    let pfx_dir = compat_dir.join("pfx");
    if !pfx_dir.exists() {
        return Err(format!(
            "No existing installation found at {}",
            compat_dir.display()
        ));
    }
    let work_dir = compat_dir.join("odt_work");
    let _ = fs::create_dir_all(&work_dir);
    let compat_str = compat_dir.to_string_lossy().to_string();
    let envs = [
        ("WINEPREFIX", compat_str.as_str()),
        ("PROTONPATH", proton_str.as_str()),
        ("PROTON_USE_XALIA", "0"),
        ("PROTON_VERB", "run"),
    ];

    emit_progress(sink_ref, "Repairing installation...", 25);
    kill_proton_wineserver(&runner.proton_dir, &pfx_dir).await;
    check_cancelled(&cancelled)?;
    install_shims(sink_ref, &pfx_dir, &runner.proton_ole32)?;
    let has_d2d1_fix = install_d2d1_fix(sink_ref, &pfx_dir);
    install_selawik_fonts(sink_ref, &pfx_dir, &work_dir).await;
    check_cancelled(&cancelled)?;
    apply_post_install_fixes(sink_ref, &pfx_dir);
    emit_log(
        sink_ref,
        ">>> Installing verified 64-bit WWSAPI and XmlLite for OneNote/SharePoint...",
    );
    crate::webservices::install_with_cancel(&pfx_dir, &work_dir, &cancelled).await?;
    check_cancelled(&cancelled)?;

    let reg_content = build_office_fixes_reg(&product_id, has_d2d1_fix);
    let reg_path = work_dir.join("office_fixes.reg");
    fs::write(&reg_path, reg_content).map_err(|e| format!("Registry file error: {}", e))?;
    let reg_str = reg_path.to_string_lossy().to_string();
    run_streamed(
        sink_ref,
        &cancelled,
        &umu_str,
        &["regedit", "/S", &reg_str],
        &envs,
        None,
    )
    .await?;
    check_cancelled(&cancelled)?;
    register_click_to_run_msi(sink_ref, &cancelled, &umu_str, &envs, &compat_dir, &work_dir).await;
    check_cancelled(&cancelled)?;

    let webview2_dir = pfx_dir.join("drive_c/Program Files (x86)/Microsoft/EdgeWebView");
    if !webview2_dir.exists() {
        emit_progress(sink_ref, "Setting up account sign-in...", 75);
        emit_log(
            sink_ref,
            ">>> Installing webview2 through umu-run winetricks (for Microsoft 365 sign-in)...",
        );
        let _ = run_streamed(
            sink_ref,
            &cancelled,
            &umu_str,
            &["winetricks", "-q", "webview2"],
            &envs,
            None,
        )
        .await;
        check_cancelled(&cancelled)?;
    }

    check_cancelled(&cancelled)?;
    if sink.is_none() {
        emit_progress(sink_ref, "Repair complete", 100);
    }
    Ok("Repair complete.".to_string())
}

/// Updates an existing Microsoft 365 installation in-place using the preserved
/// edition, language, update channel, and installed apps, then refreshes all
/// Office363 shims, fonts, registry keys, and proofing registrations.
pub async fn run_update(
    sink: Option<EventSink>,
    cancelled: Arc<AtomicBool>,
    prefix_path: String,
    custom_odt_path: Option<String>,
) -> Result<String, String> {
    let sink_ref = sink.as_ref();
    check_cancelled(&cancelled)?;

    let compat_dir = PathBuf::from(&prefix_path);
    let pfx_dir = compat_dir.join("pfx");
    if !pfx_dir.exists() || crate::desktop::scan_installed_apps(prefix_path.clone()).is_empty() {
        return Err("No Microsoft 365 installation found to update.".to_string());
    }

    let mut config = crate::odt::load_existing_install_config(&prefix_path);
    config.custom_odt_path = custom_odt_path;

    emit_progress(sink_ref, "Preparing update...", 8);
    let runner = ensure_runner(sink_ref, &cancelled).await?;
    check_cancelled(&cancelled)?;
    let umu_str = runner.umu_run.to_string_lossy().to_string();
    let proton_str = runner.proton_dir.to_string_lossy().to_string();

    let work_dir = compat_dir.join("odt_work");
    fs::create_dir_all(&work_dir).map_err(|e| format!("Work directory error: {}", e))?;
    let compat_str = compat_dir.to_string_lossy().to_string();
    let run_envs = [
        ("WINEPREFIX", compat_str.as_str()),
        ("PROTONPATH", proton_str.as_str()),
        ("PROTON_USE_XALIA", "0"),
        ("PROTON_VERB", "run"),
    ];
    let odt_envs = [
        ("WINEPREFIX", compat_str.as_str()),
        ("PROTONPATH", proton_str.as_str()),
        ("PROTON_USE_XALIA", "0"),
    ];

    emit_progress(sink_ref, "Checking for updates...", 18);
    let setup_exe =
        prepare_odt_setup(&work_dir, config.custom_odt_path.as_deref(), &cancelled).await?;
    check_cancelled(&cancelled)?;
    emit_log(sink_ref, format!(">>> ODT ready for update: {}", setup_exe.display()));

    let xml_path = work_dir.join("configuration.xml");
    let xml_content = build_configuration_xml(&config);
    fs::write(&xml_path, &xml_content).map_err(|e| format!("XML write error: {}", e))?;
    emit_log(
        sink_ref,
        format!(
            ">>> Preserved update configuration: product={}, channel={}, lang={}",
            config.product_id, config.channel, config.language
        ),
    );

    emit_progress(sink_ref, "Updating system components...", 28);
    kill_proton_wineserver(&runner.proton_dir, &pfx_dir).await;
    check_cancelled(&cancelled)?;
    install_shims(sink_ref, &pfx_dir, &runner.proton_ole32)?;
    let has_d2d1_fix = install_d2d1_fix(sink_ref, &pfx_dir);
    install_selawik_fonts(sink_ref, &pfx_dir, &work_dir).await;
    check_cancelled(&cancelled)?;

    emit_log(
        sink_ref,
        ">>> Updating verified 64-bit WWSAPI and XmlLite for OneNote/SharePoint...",
    );
    crate::webservices::install_with_cancel(&pfx_dir, &work_dir, &cancelled).await?;
    check_cancelled(&cancelled)?;

    emit_progress(sink_ref, "Applying compatibility settings...", 42);
    let reg_content = build_office_fixes_reg(&config.product_id, has_d2d1_fix);
    let reg_path = work_dir.join("office_fixes.reg");
    fs::write(&reg_path, reg_content).map_err(|e| format!("Registry file error: {}", e))?;
    let reg_str = reg_path.to_string_lossy().to_string();
    run_streamed(
        sink_ref,
        &cancelled,
        &umu_str,
        &["regedit", "/S", &reg_str],
        &run_envs,
        None,
    )
    .await?;
    check_cancelled(&cancelled)?;

    emit_progress(sink_ref, "Updating Microsoft 365...", 50);
    emit_log(
        sink_ref,
        ">>> Running Office Deployment Tool update through umu-run and GE-Proton11-12...",
    );

    let setup_dir = setup_exe.parent().unwrap_or(&work_dir);
    if setup_dir != work_dir {
        let _ = fs::copy(&xml_path, setup_dir.join("configuration.xml"));
    }

    let monitor_stop = Arc::new(AtomicBool::new(false));
    let monitor_stop_bg = monitor_stop.clone();
    let monitor_sink = sink.clone();
    let office_dir = pfx_dir.join("drive_c/Program Files/Microsoft Office");
    let c2r_dir = pfx_dir.join("drive_c/Program Files/Common Files/Microsoft Shared/ClickToRun");
    let monitor_proton = runner.proton_dir.clone();
    let monitor_pfx = pfx_dir.clone();
    let monitor_task = tokio::spawn(async move {
        let initial_mb = (dir_size_bytes(&office_dir) + dir_size_bytes(&c2r_dir)) / (1024 * 1024);
        let mut last_mb = initial_mb;
        let mut saw_setup = false;
        let mut gone_ticks: u8 = 0;
        let mut ticks: u8 = 0;
        while !monitor_stop_bg.load(Ordering::Relaxed) {
            tokio::time::sleep(std::time::Duration::from_secs(4)).await;
            if monitor_stop_bg.load(Ordering::Relaxed) {
                break;
            }
            ticks = ticks.saturating_add(1);
            let mb = (dir_size_bytes(&office_dir) + dir_size_bytes(&c2r_dir)) / (1024 * 1024);
            if mb != last_mb {
                last_mb = mb;
                let pct = (55 + (ticks.min(33))).min(88);
                emit_progress(monitor_sink.as_ref(), "Updating Microsoft 365...", pct);
                emit_log(
                    monitor_sink.as_ref(),
                    format!(">>> Click-to-Run update activity: {} MB on disk", mb),
                );
            } else if ticks <= 35 && ticks.is_multiple_of(3) {
                let pct = (50 + ticks).min(85);
                emit_progress(monitor_sink.as_ref(), "Updating Microsoft 365...", pct);
            }
            if is_odt_setup_running() {
                saw_setup = true;
                gone_ticks = 0;
            } else if saw_setup {
                gone_ticks += 1;
                if gone_ticks >= 3 {
                    emit_log(
                        monitor_sink.as_ref(),
                        ">>> ODT update finished; stopping the Click-to-Run background service...",
                    );
                    kill_proton_wineserver(&monitor_proton, &monitor_pfx).await;
                    break;
                }
            }
        }
    });

    let setup_str = setup_exe.to_string_lossy().to_string();
    let setup_res = run_streamed(
        sink_ref,
        &cancelled,
        &umu_str,
        &[&setup_str, "/configure", "configuration.xml"],
        &odt_envs,
        Some(setup_dir),
    )
    .await;

    monitor_stop.store(true, Ordering::Relaxed);
    let _ = monitor_task.await;
    setup_res?;
    check_cancelled(&cancelled)?;

    emit_progress(sink_ref, "Finishing update...", 92);
    kill_proton_wineserver(&runner.proton_dir, &pfx_dir).await;
    check_cancelled(&cancelled)?;
    apply_post_install_fixes(sink_ref, &pfx_dir);
    install_shims(sink_ref, &pfx_dir, &runner.proton_ole32)?;
    register_click_to_run_msi(sink_ref, &cancelled, &umu_str, &run_envs, &compat_dir, &work_dir)
        .await;
    check_cancelled(&cancelled)?;

    let webview2_dir = pfx_dir.join("drive_c/Program Files (x86)/Microsoft/EdgeWebView");
    if !webview2_dir.exists() {
        emit_progress(sink_ref, "Setting up account sign-in...", 95);
        let _ = run_streamed(
            sink_ref,
            &cancelled,
            &umu_str,
            &["winetricks", "-q", "webview2"],
            &run_envs,
            None,
        )
        .await;
        check_cancelled(&cancelled)?;
    }

    if sink.is_none() {
        emit_progress(sink_ref, "Update complete", 100);
    }
    emit_log(sink_ref, ">>> Update complete.");
    Ok("Update complete.".to_string())
}

pub async fn run_installation(
    sink: Option<EventSink>,
    cancelled: Arc<AtomicBool>,
    config: InstallConfig,
) -> Result<String, String> {
    let sink_ref = sink.as_ref();
    check_cancelled(&cancelled)?;

    emit_progress(sink_ref, "Preparing environment...", 8);
    let runner = ensure_runner(sink_ref, &cancelled).await?;
    check_cancelled(&cancelled)?;
    let umu_str = runner.umu_run.to_string_lossy().to_string();
    let proton_str = runner.proton_dir.to_string_lossy().to_string();

    let compat_dir = PathBuf::from(&config.prefix_path);
    let pfx_dir = compat_dir.join("pfx");
    fs::create_dir_all(&compat_dir).map_err(|e| format!("Prefix directory error: {}", e))?;

    let work_dir = compat_dir.join("odt_work");
    let compat_str = compat_dir.to_string_lossy().to_string();
    let envs = [
        ("WINEPREFIX", compat_str.as_str()),
        ("PROTONPATH", proton_str.as_str()),
        ("PROTON_USE_XALIA", "0"),
    ];

    emit_progress(sink_ref, "Downloading Microsoft installer...", 18);
    emit_log(
        sink_ref,
        ">>> Downloading/extracting the Office Deployment Tool (ODT)...",
    );
    let setup_exe =
        prepare_odt_setup(&work_dir, config.custom_odt_path.as_deref(), &cancelled).await?;
    check_cancelled(&cancelled)?;
    emit_log(sink_ref, format!(">>> ODT ready: {}", setup_exe.display()));

    let xml_path = work_dir.join("configuration.xml");
    let xml_content = build_configuration_xml(&config);
    fs::write(&xml_path, &xml_content).map_err(|e| format!("XML write error: {}", e))?;
    emit_log(
        sink_ref,
        format!(">>> configuration.xml written: {}", xml_path.display()),
    );

    emit_progress(sink_ref, "Setting up workspace...", 28);
    emit_log(
        sink_ref,
        format!(">>> Initializing the GE-Proton prefix at {}", compat_str),
    );
    run_streamed(
        sink_ref,
        &cancelled,
        &umu_str,
        &["cmd", "/c", "echo", "READY"],
        &envs,
        None,
    )
    .await?;
    check_cancelled(&cancelled)?;

    emit_progress(sink_ref, "Configuring system components...", 35);
    install_shims(sink_ref, &pfx_dir, &runner.proton_ole32)?;
    let has_d2d1_fix = install_d2d1_fix(sink_ref, &pfx_dir);
    install_selawik_fonts(sink_ref, &pfx_dir, &work_dir).await;
    check_cancelled(&cancelled)?;

    emit_log(
        sink_ref,
        ">>> Installing verified 64-bit WWSAPI and XmlLite for OneNote/SharePoint...",
    );
    crate::webservices::install_with_cancel(&pfx_dir, &work_dir, &cancelled).await?;
    check_cancelled(&cancelled)?;

    let mut verbs = config.winetricks_verbs.clone();
    if !verbs.iter().any(|v| v.eq_ignore_ascii_case("msxml6")) {
        verbs.insert(0, "msxml6".to_string());
    }
    if !verbs.iter().any(|v| v.eq_ignore_ascii_case("webview2")) {
        verbs.push("webview2".to_string());
    }
    emit_progress(sink_ref, "Setting up sign-in components...", 45);
    emit_log(
        sink_ref,
        format!(">>> Installing through umu-run winetricks: {}", verbs.join(" ")),
    );
    let mut wt_args = vec!["winetricks", "-q"];
    let verb_refs: Vec<&str> = verbs.iter().map(|s| s.as_str()).collect();
    wt_args.extend(verb_refs);
    let _ = run_streamed(sink_ref, &cancelled, &umu_str, &wt_args, &envs, None).await;
    check_cancelled(&cancelled)?;

    if config.apply_registry_fixes {
        emit_progress(sink_ref, "Applying compatibility settings...", 60);
        emit_log(
            sink_ref,
            ">>> Applying Microsoft 365 identity, LicensingNext and shim registry keys...",
        );
        let reg_content = build_office_fixes_reg(&config.product_id, has_d2d1_fix);
        let reg_path = work_dir.join("office_fixes.reg");
        fs::write(&reg_path, reg_content).map_err(|e| format!("Registry file error: {}", e))?;
        let reg_str = reg_path.to_string_lossy().to_string();
        run_streamed(
            sink_ref,
            &cancelled,
            &umu_str,
            &["regedit", "/S", &reg_str],
            &envs,
            None,
        )
        .await?;
        check_cancelled(&cancelled)?;
    }

    emit_progress(sink_ref, "Installing Microsoft 365...", 70);
    emit_log(
        sink_ref,
        ">>> Starting the Office Deployment Tool through umu-run and GE-Proton11-12...",
    );
    emit_log(
        sink_ref,
        ">>> Note: The download (~4.3 GB) runs through OfficeClickToRun in the background.",
    );

    let setup_dir = setup_exe.parent().unwrap_or(&work_dir);
    if setup_dir != work_dir {
        let _ = fs::copy(&xml_path, setup_dir.join("configuration.xml"));
    }

    let monitor_stop = Arc::new(AtomicBool::new(false));
    let monitor_stop_bg = monitor_stop.clone();
    let monitor_sink = sink.clone();
    let office_dir = pfx_dir.join("drive_c/Program Files/Microsoft Office");
    let c2r_dir = pfx_dir.join("drive_c/Program Files/Common Files/Microsoft Shared/ClickToRun");
    let monitor_proton = runner.proton_dir.clone();
    let monitor_pfx = pfx_dir.clone();
    let monitor_task = tokio::spawn(async move {
        let mut last_mb: u64 = 0;
        let mut saw_setup = false;
        let mut gone_ticks: u8 = 0;
        while !monitor_stop_bg.load(Ordering::Relaxed) {
            tokio::time::sleep(std::time::Duration::from_secs(4)).await;
            if monitor_stop_bg.load(Ordering::Relaxed) {
                break;
            }
            let mb = (dir_size_bytes(&office_dir) + dir_size_bytes(&c2r_dir)) / (1024 * 1024);
            if mb != last_mb && mb > 0 {
                last_mb = mb;
                let pct = (70 + ((mb.min(4500) * 22) / 4500)) as u8;
                let size_label = if mb >= 1024 {
                    format!("{:.1} GB", mb as f64 / 1024.0)
                } else {
                    format!("{} MB", mb)
                };
                emit_progress(
                    monitor_sink.as_ref(),
                    format!("Installing Microsoft 365 ({})...", size_label),
                    pct,
                );
                emit_log(
                    monitor_sink.as_ref(),
                    format!(">>> Click-to-Run progress: {} MB installed", mb),
                );
            }
            if is_odt_setup_running() {
                saw_setup = true;
                gone_ticks = 0;
            } else if saw_setup {
                gone_ticks += 1;
                if gone_ticks >= 3 {
                    emit_log(
                        monitor_sink.as_ref(),
                        ">>> ODT setup.exe finished; stopping the Click-to-Run background service...",
                    );
                    kill_proton_wineserver(&monitor_proton, &monitor_pfx).await;
                    break;
                }
            }
        }
    });

    let setup_str = setup_exe.to_string_lossy().to_string();
    let setup_res = run_streamed(
        sink_ref,
        &cancelled,
        &umu_str,
        &[&setup_str, "/configure", "configuration.xml"],
        &envs,
        Some(setup_dir),
    )
    .await;

    monitor_stop.store(true, Ordering::Relaxed);
    let _ = monitor_task.await;
    setup_res?;
    check_cancelled(&cancelled)?;

    emit_progress(sink_ref, "Finishing setup...", 95);
    kill_proton_wineserver(&runner.proton_dir, &pfx_dir).await;
    check_cancelled(&cancelled)?;
    apply_post_install_fixes(sink_ref, &pfx_dir);
    install_shims(sink_ref, &pfx_dir, &runner.proton_ole32)?;
    register_click_to_run_msi(sink_ref, &cancelled, &umu_str, &envs, &compat_dir, &work_dir).await;
    check_cancelled(&cancelled)?;

    if sink.is_none() {
        emit_progress(sink_ref, "Installation complete", 100);
    }
    emit_log(sink_ref, ">>> Installation complete.");
    Ok("Installation complete".to_string())
}

#[cfg(test)]
mod tests {
    use super::{build_office_fixes_reg, run_update};
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    #[tokio::test]
    async fn run_update_errors_cleanly_when_no_installation_exists() {
        let missing = std::env::temp_dir().join(format!(
            "office363-missing-update-{}",
            std::process::id()
        ));
        let err = run_update(
            None,
            Arc::new(AtomicBool::new(false)),
            missing.to_string_lossy().to_string(),
            None,
        )
        .await
        .expect_err("expected missing installation error");
        assert!(err.contains("No Microsoft 365 installation found"));
    }

    #[test]
    fn office_fixes_reg_contains_compatibility_fixes() {
        let reg = build_office_fixes_reg("O365HomePremRetail", true);
        // Proton's Times New Roman replacements for Segoe UI are deleted, not overwritten.
        assert!(reg.contains(
            "[HKEY_CURRENT_USER\\Software\\Wine\\Fonts\\Replacements]\r\n\"Segoe UI\"=-\r\n"
        ));
        assert!(reg.contains("\"Segoe UI Symbol\"=\"DejaVu Sans\"\r\n"));
        assert!(reg.contains("\"tabtip.exe\"=\"\"\r\n"));
        assert!(reg.contains("\"IsOneNoteSingleLineRibbonEnabled\"=dword:00000000"));
        // Every Windows.Web.Http stand-in resolves to ms365shim.dll with a valid .reg path.
        for class in [
            "Windows.Web.Http.Filters.HttpBaseProtocolFilter",
            "Windows.Web.Http.HttpClient",
            "Windows.Web.Http.HttpMethod",
            "Windows.Web.Http.HttpRequestMessage",
        ] {
            let key = format!(
                "[HKEY_LOCAL_MACHINE\\Software\\Microsoft\\WindowsRuntime\\ActivatableClassId\\{}]\r\n\"DllPath\"=\"C:\\\\windows\\\\system32\\\\ms365shim.dll\"\r\n\"ActivationType\"=dword:00000000\r\n",
                class
            );
            assert!(
                reg.contains(&key),
                "missing activation registration for {}",
                class
            );
        }
    }
}

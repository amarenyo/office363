use crate::desktop::{self, DetectedApp};
use crate::events::InstallerEvent;
use crate::odt::{load_existing_install_config, InstallConfig, DEFAULT_EXCLUDED_APPS};
use crate::system_check::{check_system, SystemCheckResult};
use crate::wine_installer::{request_cancel, run_installation, run_repair, run_update};
use futures_util::SinkExt;
use iced::widget::{
    button, checkbox, column, container, pick_list, progress_bar, row, rule, scrollable, space,
    text, text_input,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Shadow, Task, Theme, Vector};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const ICON_PNG_BYTES: &[u8] = include_bytes!("../assets/icons/128x128.png");

const BG_DARK: Color = Color::from_rgb(0.086, 0.094, 0.114); // #16181D
const SURFACE: Color = Color::from_rgb(0.122, 0.137, 0.169); // #1F232B
const SURFACE_ALT: Color = Color::from_rgb(0.153, 0.173, 0.212); // #272C36
const BORDER_SUBTLE: Color = Color::from_rgb(0.200, 0.227, 0.278); // #333A47
const TEXT_PRIMARY: Color = Color::from_rgb(0.949, 0.961, 0.976); // #F2F5F9
const TEXT_MUTED: Color = Color::from_rgb(0.608, 0.643, 0.706); // #9BA4B4
const ACCENT: Color = Color::from_rgb(0.184, 0.502, 0.929); // #2F80ED
const ACCENT_HOVER: Color = Color::from_rgb(0.251, 0.561, 0.961); // #408FF5
const DANGER: Color = Color::from_rgb(0.835, 0.243, 0.286); // #D53E49
const DANGER_HOVER: Color = Color::from_rgb(0.902, 0.314, 0.353);
const WARN_BG: Color = Color::from_rgb(0.220, 0.165, 0.094);
const WARN_BORDER: Color = Color::from_rgb(0.769, 0.525, 0.169);
const ERR_BG: Color = Color::from_rgb(0.235, 0.114, 0.129);
const SUCCESS: Color = Color::from_rgb(0.227, 0.725, 0.416);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Edition {
    Personal,
    Business,
    Enterprise,
}

impl Edition {
    const ALL: &'static [Edition] = &[Edition::Personal, Edition::Business, Edition::Enterprise];

    fn from_product_id(id: &str) -> Self {
        match id {
            "O365BusinessRetail" => Edition::Business,
            "O365ProPlusRetail" => Edition::Enterprise,
            _ => Edition::Personal,
        }
    }

    fn product_id(self) -> &'static str {
        match self {
            Edition::Personal => "O365HomePremRetail",
            Edition::Business => "O365BusinessRetail",
            Edition::Enterprise => "O365ProPlusRetail",
        }
    }

    fn short_label(self) -> &'static str {
        match self {
            Edition::Personal => "Microsoft 365 Personal / Family",
            Edition::Business => "Microsoft 365 Business",
            Edition::Enterprise => "Microsoft 365 Enterprise",
        }
    }
}

impl fmt::Display for Edition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short_label())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OfficeLanguage {
    EnUs,
    DeDe,
    FrFr,
    ItIt,
    EsEs,
}

impl OfficeLanguage {
    const ALL: &'static [OfficeLanguage] = &[
        OfficeLanguage::EnUs,
        OfficeLanguage::DeDe,
        OfficeLanguage::FrFr,
        OfficeLanguage::ItIt,
        OfficeLanguage::EsEs,
    ];

    fn from_code(code: &str) -> Self {
        match code {
            "de-DE" => OfficeLanguage::DeDe,
            "fr-FR" => OfficeLanguage::FrFr,
            "it-IT" => OfficeLanguage::ItIt,
            "es-ES" => OfficeLanguage::EsEs,
            _ => OfficeLanguage::EnUs,
        }
    }

    fn code(self) -> &'static str {
        match self {
            OfficeLanguage::EnUs => "en-US",
            OfficeLanguage::DeDe => "de-DE",
            OfficeLanguage::FrFr => "fr-FR",
            OfficeLanguage::ItIt => "it-IT",
            OfficeLanguage::EsEs => "es-ES",
        }
    }
}

impl fmt::Display for OfficeLanguage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OfficeLanguage::EnUs => f.write_str("English (en-US)"),
            OfficeLanguage::DeDe => f.write_str("German (de-DE)"),
            OfficeLanguage::FrFr => f.write_str("French (fr-FR)"),
            OfficeLanguage::ItIt => f.write_str("Italian (it-IT)"),
            OfficeLanguage::EsEs => f.write_str("Spanish (es-ES)"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpdateChannel {
    Current,
    MonthlyEnterprise,
    SemiAnnual,
}

impl UpdateChannel {
    const ALL: &'static [UpdateChannel] = &[
        UpdateChannel::Current,
        UpdateChannel::MonthlyEnterprise,
        UpdateChannel::SemiAnnual,
    ];

    fn from_id(id: &str) -> Self {
        match id {
            "MonthlyEnterprise" => UpdateChannel::MonthlyEnterprise,
            "SemiAnnual" => UpdateChannel::SemiAnnual,
            _ => UpdateChannel::Current,
        }
    }

    fn id(self) -> &'static str {
        match self {
            UpdateChannel::Current => "Current",
            UpdateChannel::MonthlyEnterprise => "MonthlyEnterprise",
            UpdateChannel::SemiAnnual => "SemiAnnual",
        }
    }
}

impl fmt::Display for UpdateChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UpdateChannel::Current => f.write_str("Current"),
            UpdateChannel::MonthlyEnterprise => f.write_str("Monthly Enterprise"),
            UpdateChannel::SemiAnnual => f.write_str("Semi-Annual"),
        }
    }
}

const APP_CHOICES: &[(&str, &str)] = &[
    ("Word", "Word"),
    ("Excel", "Excel"),
    ("PowerPoint", "PowerPoint"),
    ("Outlook", "Outlook"),
    ("OneNote", "OneNote"),
    ("Access", "Access"),
    ("Publisher", "Publisher"),
    ("Teams", "Teams"),
    ("OneDrive", "OneDrive"),
    ("Groove", "OneDrive for Business"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Home,
    Advanced,
    Installing,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobKind {
    Install,
    Update,
    Repair,
}

#[derive(Debug, Clone)]
enum WorkerUpdate {
    Progress { step: String, percent: u8 },
    Log(String),
    Finished(Result<String, String>),
}

#[derive(Debug, Clone)]
enum Message {
    RecheckSystem,
    OpenAdvanced,
    OpenApps,
    BackHome,
    StartQuickInstall,
    StartAdvancedInstall,
    StartUpdate,
    ConfirmUninstallAndInstall,
    DismissUninstallWarning,
    StartRepair,
    CancelJob,
    Worker(WorkerUpdate),
    ToggleErrorDetails,
    RetryLastJob,
    EditionSelected(Edition),
    LanguageSelected(OfficeLanguage),
    ChannelSelected(UpdateChannel),
    AppToggled(&'static str, bool),
    PrefixChanged(String),
    CustomOdtChanged(String),
    CreateShortcuts,
    LaunchApp(String),
    LaunchWineCfg,
    StopServices,
    CloseApp,
}

struct App {
    page: Page,
    system: SystemCheckResult,
    detected_apps: Vec<DetectedApp>,

    // Advanced configuration state (Personal Edition selected by default)
    edition: Edition,
    language: OfficeLanguage,
    channel: UpdateChannel,
    excluded_apps: Vec<String>,
    prefix_path: String,
    custom_odt_path: String,

    // Active / recent job state
    job_kind: JobKind,
    active_config: Option<InstallConfig>,
    active_prefix: Option<String>,
    running: bool,
    cancelling: bool,
    cancelled: Arc<AtomicBool>,
    progress_percent: u8,
    progress_text: String,
    error_message: Option<String>,
    show_details: bool,
    logs: Vec<String>,

    // Inline confirmation when unticking an already-installed app
    pending_uninstall_apps: Vec<String>,
    pending_install_config: Option<InstallConfig>,

    // Short user feedback banner on Done / Advanced pages
    notice: Option<(String, bool)>,
    done_from_job: bool,
}

impl App {
    fn boot() -> (Self, Task<Message>) {
        let system = check_system();
        let default_prefix = system.default_prefix.clone();
        let detected_apps = desktop::scan_installed_apps(default_prefix.clone());
        let (edition, language, channel, excluded_apps) = if !detected_apps.is_empty() {
            let existing = load_existing_install_config(&default_prefix);
            (
                Edition::from_product_id(&existing.product_id),
                OfficeLanguage::from_code(&existing.language),
                UpdateChannel::from_id(&existing.channel),
                existing.excluded_apps,
            )
        } else {
            (
                Edition::Personal,
                OfficeLanguage::EnUs,
                UpdateChannel::Current,
                DEFAULT_EXCLUDED_APPS
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
            )
        };
        let app = Self {
            page: Page::Home,
            system,
            detected_apps,
            edition,
            language,
            channel,
            excluded_apps,
            prefix_path: default_prefix,
            custom_odt_path: String::new(),
            job_kind: JobKind::Install,
            active_config: None,
            active_prefix: None,
            running: false,
            cancelling: false,
            cancelled: Arc::new(AtomicBool::new(false)),
            progress_percent: 0,
            progress_text: String::new(),
            error_message: None,
            show_details: false,
            logs: Vec::new(),
            pending_uninstall_apps: Vec::new(),
            pending_install_config: None,
            notice: None,
            done_from_job: false,
        };
        (app, Task::none())
    }

    fn expand_tilde(path: &str) -> String {
        let trimmed = path.trim();
        if let Some(rest) = trimmed.strip_prefix("~/") {
            if let Some(home) = dirs::home_dir() {
                return home.join(rest).to_string_lossy().to_string();
            }
        }
        trimmed.to_string()
    }

    fn effective_prefix(&self) -> String {
        let p = Self::expand_tilde(&self.prefix_path);
        if p.is_empty() {
            self.system.default_prefix.clone()
        } else {
            p
        }
    }

    fn build_advanced_config(&self) -> InstallConfig {
        let custom_odt = Self::expand_tilde(&self.custom_odt_path);
        InstallConfig {
            prefix_path: self.effective_prefix(),
            wine_arch: "win64".to_string(),
            product_id: self.edition.product_id().to_string(),
            channel: self.channel.id().to_string(),
            language: self.language.code().to_string(),
            excluded_apps: self.excluded_apps.clone(),
            winetricks_verbs: vec!["msxml6".to_string()],
            apply_registry_fixes: true,
            custom_odt_path: if custom_odt.is_empty() {
                None
            } else {
                Some(custom_odt)
            },
        }
    }

    fn build_quick_config(&self) -> InstallConfig {
        InstallConfig::default_for_prefix(self.system.default_prefix.clone())
    }

    fn check_uninstall_conflict(config: &InstallConfig) -> Vec<String> {
        desktop::scan_installed_apps(config.prefix_path.clone())
            .into_iter()
            .filter(|installed| {
                config
                    .excluded_apps
                    .iter()
                    .any(|ex| ex.eq_ignore_ascii_case(&installed.id))
            })
            .map(|a| a.name)
            .collect()
    }

    fn begin_install(&mut self, config: InstallConfig, allow_uninstall: bool) -> Task<Message> {
        if self.running {
            return Task::none();
        }
        if !self.system.ready {
            self.system = check_system();
            if !self.system.ready {
                return Task::none();
            }
        }
        if !allow_uninstall {
            let removed = Self::check_uninstall_conflict(&config);
            if !removed.is_empty() {
                self.pending_uninstall_apps = removed;
                self.pending_install_config = Some(config);
                return Task::none();
            }
        }

        self.pending_uninstall_apps.clear();
        self.pending_install_config = None;
        self.notice = None;
        self.page = Page::Installing;
        self.job_kind = JobKind::Install;
        self.running = true;
        self.cancelling = false;
        self.cancelled = Arc::new(AtomicBool::new(false));
        self.progress_percent = 2;
        self.progress_text = "Starting installation...".to_string();
        self.error_message = None;
        self.show_details = false;
        self.logs.clear();
        self.active_prefix = Some(config.prefix_path.clone());
        self.active_config = Some(config.clone());

        let cancelled = self.cancelled.clone();
        Task::stream(iced::stream::channel(
            64,
            move |mut output: iced::futures::channel::mpsc::Sender<Message>| async move {
                let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
                let prefix_for_shortcuts = config.prefix_path.clone();
                let mut worker = tokio::spawn(async move {
                    let res = run_installation(Some(tx.clone()), cancelled.clone(), config).await;
                    if res.is_ok() && !cancelled.load(Ordering::Relaxed) {
                        let _ = tx.send(InstallerEvent::Progress {
                            step: "Creating app shortcuts...".to_string(),
                            percent: 98,
                        });
                        if let Err(err) = desktop::create_desktop_entries(prefix_for_shortcuts) {
                            let _ = tx.send(InstallerEvent::Log(format!(
                                ">>> Desktop shortcut warning: {}",
                                err
                            )));
                        }
                    }
                    res
                });

                let final_res = loop {
                    tokio::select! {
                        biased;
                        res = &mut worker => {
                            break match res {
                                Ok(r) => r,
                                Err(err) => Err(format!("Installer task failed: {}", err)),
                            };
                        }
                        maybe_ev = rx.recv() => {
                            if let Some(ev) = maybe_ev {
                                let msg = match ev {
                                    InstallerEvent::Log(line) => Message::Worker(WorkerUpdate::Log(line)),
                                    InstallerEvent::Progress { step, percent } => {
                                        Message::Worker(WorkerUpdate::Progress { step, percent })
                                    }
                                };
                                let _ = output.send(msg).await;
                            }
                        }
                    }
                };

                while let Ok(ev) = rx.try_recv() {
                    let msg = match ev {
                        InstallerEvent::Log(line) => Message::Worker(WorkerUpdate::Log(line)),
                        InstallerEvent::Progress { step, percent } => {
                            Message::Worker(WorkerUpdate::Progress { step, percent })
                        }
                    };
                    let _ = output.send(msg).await;
                }

                let _ = output
                    .send(Message::Worker(WorkerUpdate::Finished(final_res)))
                    .await;
            },
        ))
    }

    fn begin_update(
        &mut self,
        prefix_path: String,
        custom_odt_path: Option<String>,
    ) -> Task<Message> {
        if self.running {
            return Task::none();
        }
        if !self.system.ready {
            self.system = check_system();
            if !self.system.ready {
                return Task::none();
            }
        }
        self.pending_uninstall_apps.clear();
        self.pending_install_config = None;
        self.notice = None;
        self.page = Page::Installing;
        self.job_kind = JobKind::Update;
        self.running = true;
        self.cancelling = false;
        self.cancelled = Arc::new(AtomicBool::new(false));
        self.progress_percent = 4;
        self.progress_text = "Starting update...".to_string();
        self.error_message = None;
        self.show_details = false;
        self.logs.clear();
        self.active_prefix = Some(prefix_path.clone());

        let cancelled = self.cancelled.clone();
        Task::stream(iced::stream::channel(
            64,
            move |mut output: iced::futures::channel::mpsc::Sender<Message>| async move {
                let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
                let prefix_for_shortcuts = prefix_path.clone();
                let mut worker = tokio::spawn(async move {
                    let res =
                        run_update(Some(tx.clone()), cancelled.clone(), prefix_path, custom_odt_path)
                            .await;
                    if res.is_ok() && !cancelled.load(Ordering::Relaxed) {
                        let _ = tx.send(InstallerEvent::Progress {
                            step: "Updating app shortcuts...".to_string(),
                            percent: 98,
                        });
                        match desktop::update_matching_desktop_entries(prefix_for_shortcuts.clone())
                        {
                            Ok((0, 0)) => {
                                if let Err(err) =
                                    desktop::create_desktop_entries(prefix_for_shortcuts)
                                {
                                    let _ = tx.send(InstallerEvent::Log(format!(
                                        ">>> Desktop shortcut warning: {}",
                                        err
                                    )));
                                }
                            }
                            Err(err) => {
                                let _ = tx.send(InstallerEvent::Log(format!(
                                    ">>> Shortcut update warning: {}",
                                    err
                                )));
                            }
                            Ok(_) => {}
                        }
                    }
                    res
                });

                let final_res = loop {
                    tokio::select! {
                        biased;
                        res = &mut worker => {
                            break match res {
                                Ok(r) => r,
                                Err(err) => Err(format!("Update task failed: {}", err)),
                            };
                        }
                        maybe_ev = rx.recv() => {
                            if let Some(ev) = maybe_ev {
                                let msg = match ev {
                                    InstallerEvent::Log(line) => Message::Worker(WorkerUpdate::Log(line)),
                                    InstallerEvent::Progress { step, percent } => {
                                        Message::Worker(WorkerUpdate::Progress { step, percent })
                                    }
                                };
                                let _ = output.send(msg).await;
                            }
                        }
                    }
                };

                while let Ok(ev) = rx.try_recv() {
                    let msg = match ev {
                        InstallerEvent::Log(line) => Message::Worker(WorkerUpdate::Log(line)),
                        InstallerEvent::Progress { step, percent } => {
                            Message::Worker(WorkerUpdate::Progress { step, percent })
                        }
                    };
                    let _ = output.send(msg).await;
                }

                let _ = output
                    .send(Message::Worker(WorkerUpdate::Finished(final_res)))
                    .await;
            },
        ))
    }

    fn begin_repair(&mut self, prefix_path: String, product_id: String) -> Task<Message> {
        if self.running {
            return Task::none();
        }
        if !self.system.ready {
            self.system = check_system();
            if !self.system.ready {
                return Task::none();
            }
        }
        self.notice = None;
        self.page = Page::Installing;
        self.job_kind = JobKind::Repair;
        self.running = true;
        self.cancelling = false;
        self.cancelled = Arc::new(AtomicBool::new(false));
        self.progress_percent = 5;
        self.progress_text = "Starting repair...".to_string();
        self.error_message = None;
        self.show_details = false;
        self.logs.clear();
        self.active_prefix = Some(prefix_path.clone());

        let cancelled = self.cancelled.clone();
        Task::stream(iced::stream::channel(
            64,
            move |mut output: iced::futures::channel::mpsc::Sender<Message>| async move {
                let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
                let prefix_for_shortcuts = prefix_path.clone();
                let mut worker = tokio::spawn(async move {
                    let res =
                        run_repair(Some(tx.clone()), cancelled.clone(), prefix_path, product_id)
                            .await;
                    if res.is_ok() && !cancelled.load(Ordering::Relaxed) {
                        if let Err(err) =
                            desktop::update_matching_desktop_entries(prefix_for_shortcuts)
                        {
                            let _ = tx.send(InstallerEvent::Log(format!(
                                ">>> Shortcut update warning: {}",
                                err
                            )));
                        }
                    }
                    res
                });

                let final_res = loop {
                    tokio::select! {
                        biased;
                        res = &mut worker => {
                            break match res {
                                Ok(r) => r,
                                Err(err) => Err(format!("Repair task failed: {}", err)),
                            };
                        }
                        maybe_ev = rx.recv() => {
                            if let Some(ev) = maybe_ev {
                                let msg = match ev {
                                    InstallerEvent::Log(line) => Message::Worker(WorkerUpdate::Log(line)),
                                    InstallerEvent::Progress { step, percent } => {
                                        Message::Worker(WorkerUpdate::Progress { step, percent })
                                    }
                                };
                                let _ = output.send(msg).await;
                            }
                        }
                    }
                };

                while let Ok(ev) = rx.try_recv() {
                    let msg = match ev {
                        InstallerEvent::Log(line) => Message::Worker(WorkerUpdate::Log(line)),
                        InstallerEvent::Progress { step, percent } => {
                            Message::Worker(WorkerUpdate::Progress { step, percent })
                        }
                    };
                    let _ = output.send(msg).await;
                }

                let _ = output
                    .send(Message::Worker(WorkerUpdate::Finished(final_res)))
                    .await;
            },
        ))
    }

    fn refresh_detected_apps(&mut self) {
        let prefix = self
            .active_prefix
            .clone()
            .unwrap_or_else(|| self.effective_prefix());
        self.detected_apps = desktop::scan_installed_apps(prefix);
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::RecheckSystem => {
                self.system = check_system();
                self.refresh_detected_apps();
            }
            Message::OpenAdvanced => {
                if !self.running {
                    self.pending_uninstall_apps.clear();
                    self.pending_install_config = None;
                    self.notice = None;
                    self.page = Page::Advanced;
                }
            }
            Message::OpenApps => {
                if !self.running {
                    self.notice = None;
                    self.done_from_job = false;
                    let prefix = self.system.default_prefix.clone();
                    self.active_prefix = Some(prefix.clone());
                    self.detected_apps = desktop::scan_installed_apps(prefix);
                    self.page = Page::Done;
                }
            }
            Message::BackHome => {
                if !self.running {
                    self.pending_uninstall_apps.clear();
                    self.pending_install_config = None;
                    self.error_message = None;
                    self.notice = None;
                    self.active_prefix = None;
                    self.detected_apps =
                        desktop::scan_installed_apps(self.system.default_prefix.clone());
                    self.page = Page::Home;
                }
            }
            Message::StartQuickInstall => {
                let config = self.build_quick_config();
                return self.begin_install(config, false);
            }
            Message::StartAdvancedInstall => {
                let config = self.build_advanced_config();
                return self.begin_install(config, false);
            }
            Message::StartUpdate => {
                let (prefix, custom_odt) = if self.page == Page::Advanced {
                    let odt = Self::expand_tilde(&self.custom_odt_path);
                    (
                        self.effective_prefix(),
                        if odt.is_empty() { None } else { Some(odt) },
                    )
                } else {
                    (self.system.default_prefix.clone(), None)
                };
                return self.begin_update(prefix, custom_odt);
            }
            Message::ConfirmUninstallAndInstall => {
                if let Some(config) = self.pending_install_config.take() {
                    return self.begin_install(config, true);
                }
            }
            Message::DismissUninstallWarning => {
                self.pending_uninstall_apps.clear();
                self.pending_install_config = None;
            }
            Message::StartRepair => {
                let prefix = if self.page == Page::Advanced {
                    self.effective_prefix()
                } else {
                    self.active_prefix
                        .clone()
                        .unwrap_or_else(|| self.effective_prefix())
                };
                let product = self.edition.product_id().to_string();
                return self.begin_repair(prefix, product);
            }
            Message::CancelJob => {
                if self.running && !self.cancelling {
                    self.cancelling = true;
                    self.progress_text = "Cancelling...".to_string();
                    request_cancel(&self.cancelled, self.active_prefix.as_deref());
                }
            }
            Message::Worker(update) => match update {
                WorkerUpdate::Progress { step, percent } => {
                    if !self.cancelling {
                        self.progress_text = step;
                        self.progress_percent = self.progress_percent.max(percent);
                    }
                }
                WorkerUpdate::Log(line) => {
                    if self.logs.len() >= 250 {
                        self.logs.remove(0);
                    }
                    self.logs.push(line);
                }
                WorkerUpdate::Finished(result) => {
                    self.running = false;
                    self.cancelling = false;
                    if self.cancelled.load(Ordering::Relaxed) {
                        self.error_message = Some("Cancelled.".to_string());
                    } else {
                        match result {
                            Ok(_) => {
                                self.progress_percent = 100;
                                self.progress_text = match self.job_kind {
                                    JobKind::Install => "Installation complete".to_string(),
                                    JobKind::Update => "Update complete".to_string(),
                                    JobKind::Repair => "Repair complete".to_string(),
                                };
                                self.done_from_job = true;
                                self.refresh_detected_apps();
                                self.page = Page::Done;
                            }
                            Err(err) => {
                                self.error_message = Some(err);
                            }
                        }
                    }
                }
            },
            Message::ToggleErrorDetails => {
                self.show_details = !self.show_details;
            }
            Message::RetryLastJob => match self.job_kind {
                JobKind::Install => {
                    let config = self
                        .active_config
                        .clone()
                        .unwrap_or_else(|| self.build_quick_config());
                    return self.begin_install(config, true);
                }
                JobKind::Update => {
                    let prefix = self
                        .active_prefix
                        .clone()
                        .unwrap_or_else(|| self.system.default_prefix.clone());
                    let odt = Self::expand_tilde(&self.custom_odt_path);
                    let custom_odt = if odt.is_empty() { None } else { Some(odt) };
                    return self.begin_update(prefix, custom_odt);
                }
                JobKind::Repair => {
                    let prefix = self
                        .active_prefix
                        .clone()
                        .unwrap_or_else(|| self.effective_prefix());
                    return self.begin_repair(prefix, self.edition.product_id().to_string());
                }
            },
            Message::EditionSelected(edition) => {
                self.edition = edition;
                self.pending_uninstall_apps.clear();
                self.pending_install_config = None;
            }
            Message::LanguageSelected(language) => {
                self.language = language;
                self.pending_uninstall_apps.clear();
                self.pending_install_config = None;
            }
            Message::ChannelSelected(channel) => {
                self.channel = channel;
                self.pending_uninstall_apps.clear();
                self.pending_install_config = None;
            }
            Message::AppToggled(app_id, checked) => {
                if checked {
                    self.excluded_apps
                        .retain(|x| !x.eq_ignore_ascii_case(app_id));
                } else if !self
                    .excluded_apps
                    .iter()
                    .any(|x| x.eq_ignore_ascii_case(app_id))
                {
                    self.excluded_apps.push(app_id.to_string());
                }
                self.pending_uninstall_apps.clear();
                self.pending_install_config = None;
            }
            Message::PrefixChanged(path) => {
                self.prefix_path = path;
                self.pending_uninstall_apps.clear();
                self.pending_install_config = None;
            }
            Message::CustomOdtChanged(path) => {
                self.custom_odt_path = path;
                self.pending_uninstall_apps.clear();
                self.pending_install_config = None;
            }
            Message::CreateShortcuts => {
                let prefix = self.effective_prefix();
                match desktop::create_desktop_entries(prefix) {
                    Ok(0) => {
                        self.notice = Some(("No installed apps found.".to_string(), false));
                    }
                    Ok(n) => {
                        self.notice = Some((format!("{} shortcuts created.", n), true));
                        self.refresh_detected_apps();
                    }
                    Err(err) => {
                        self.notice = Some((err, false));
                    }
                }
            }
            Message::LaunchApp(exe_path) => {
                let prefix = self
                    .active_prefix
                    .clone()
                    .unwrap_or_else(|| self.effective_prefix());
                match desktop::launch_wine_tool(prefix, exe_path) {
                    Ok(()) => {
                        self.notice = Some(("Starting application...".to_string(), true));
                    }
                    Err(err) => {
                        self.notice = Some((err, false));
                    }
                }
            }
            Message::LaunchWineCfg => {
                let prefix = self.effective_prefix();
                match desktop::launch_wine_tool(prefix, "winecfg".to_string()) {
                    Ok(()) => {
                        self.notice = None;
                    }
                    Err(err) => {
                        self.notice = Some((err, false));
                    }
                }
            }
            Message::StopServices => {
                let prefix = self.effective_prefix();
                match desktop::launch_wine_tool(prefix, "kill".to_string()) {
                    Ok(()) => {
                        self.notice = Some(("Background services stopped.".to_string(), true));
                    }
                    Err(err) => {
                        self.notice = Some((err, false));
                    }
                }
            }
            Message::CloseApp => {
                return iced::exit();
            }
        }

        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let content = match self.page {
            Page::Home => self.view_home(),
            Page::Advanced => self.view_advanced(),
            Page::Installing => self.view_installing(),
            Page::Done => self.view_done(),
        };

        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .padding(24)
            .style(root_style)
            .into()
    }

    fn view_home(&self) -> Element<'_, Message> {
        let is_installed = !self.detected_apps.is_empty();

        let subtitle = if is_installed {
            text("Microsoft 365 installed").size(15).color(SUCCESS)
        } else {
            text("Microsoft 365").size(15).color(TEXT_MUTED)
        };

        let apps_summary = if is_installed {
            self.detected_apps
                .iter()
                .map(|a| a.name.strip_prefix("Microsoft ").unwrap_or(&a.name))
                .collect::<Vec<_>>()
                .join("  ·  ")
        } else {
            "Word  ·  Excel  ·  PowerPoint  ·  Outlook  ·  OneNote".to_string()
        };

        let mut body = column![
            text("Office363").size(30).color(TEXT_PRIMARY),
            subtitle,
            space::vertical().height(6),
            container(text(apps_summary).size(13).color(TEXT_MUTED))
                .padding([8, 14])
                .style(pill_style),
        ]
        .spacing(6)
        .align_x(Alignment::Center);

        if !self.system.ready {
            body = body
                .push(space::vertical().height(10))
                .push(self.view_missing_packages());
        }

        if !self.pending_uninstall_apps.is_empty() {
            body = body
                .push(space::vertical().height(10))
                .push(self.view_uninstall_confirm());
        }

        let (primary_label, primary_msg) = if is_installed {
            ("Update", Message::StartUpdate)
        } else {
            ("Quick Install", Message::StartQuickInstall)
        };

        let primary_btn = button(
            container(text(primary_label).size(15))
                .width(Length::Fill)
                .center_x(Length::Fill),
        )
        .width(Length::Fill)
        .padding([13, 20])
        .style(primary_button_style);

        let primary_btn = if self.system.ready {
            primary_btn.on_press(primary_msg)
        } else {
            primary_btn
        };

        let mut secondary_row = row![].spacing(10).width(Length::Fill);

        if is_installed {
            secondary_row = secondary_row.push(
                button(
                    container(text("Open Apps").size(14))
                        .width(Length::Fill)
                        .center_x(Length::Fill),
                )
                .width(Length::Fill)
                .padding([10, 16])
                .on_press(Message::OpenApps)
                .style(secondary_button_style),
            );
        }

        secondary_row = secondary_row.push(
            button(
                container(text("Advanced").size(14))
                    .width(Length::Fill)
                    .center_x(Length::Fill),
            )
            .width(Length::Fill)
            .padding([10, 16])
            .on_press(Message::OpenAdvanced)
            .style(secondary_button_style),
        );

        body = body
            .push(space::vertical().height(20))
            .push(primary_btn)
            .push(space::vertical().height(4))
            .push(secondary_row);

        container(body)
            .max_width(440)
            .width(Length::Fill)
            .padding(30)
            .style(card_style)
            .into()
    }

    fn view_advanced(&self) -> Element<'_, Message> {
        let header = row![text("Advanced").size(22).color(TEXT_PRIMARY)]
            .align_y(Alignment::Center);

        let edition_field = column![
            text("Edition").size(13).color(TEXT_MUTED),
            pick_list(Edition::ALL, Some(self.edition), Message::EditionSelected)
                .width(Length::Fill)
                .padding([8, 12]),
        ]
        .spacing(6);

        let lang_channel_row = row![
            column![
                text("Language").size(13).color(TEXT_MUTED),
                pick_list(
                    OfficeLanguage::ALL,
                    Some(self.language),
                    Message::LanguageSelected,
                )
                .width(Length::Fill)
                .padding([8, 12]),
            ]
            .spacing(6)
            .width(Length::Fill),
            column![
                text("Update Channel").size(13).color(TEXT_MUTED),
                pick_list(
                    UpdateChannel::ALL,
                    Some(self.channel),
                    Message::ChannelSelected,
                )
                .width(Length::Fill)
                .padding([8, 12]),
            ]
            .spacing(6)
            .width(Length::Fill),
        ]
        .spacing(12);

        let mut left_apps = column![].spacing(8).width(Length::Fill);
        let mut right_apps = column![].spacing(8).width(Length::Fill);
        for (idx, (id, label)) in APP_CHOICES.iter().enumerate() {
            let included = !self
                .excluded_apps
                .iter()
                .any(|ex| ex.eq_ignore_ascii_case(id));
            let app_id = *id;
            let chk = checkbox(included)
                .label(*label)
                .size(16)
                .text_size(14)
                .on_toggle(move |v| Message::AppToggled(app_id, v));
            if idx < 5 {
                left_apps = left_apps.push(chk);
            } else {
                right_apps = right_apps.push(chk);
            }
        }

        let apps_section = column![
            text("Apps").size(13).color(TEXT_MUTED),
            container(row![left_apps, right_apps].spacing(16))
                .width(Length::Fill)
                .padding(12)
                .style(inner_panel_style),
        ]
        .spacing(6);

        let paths_section = column![
            column![
                text("Install Folder").size(13).color(TEXT_MUTED),
                text_input("~/.local/share/office363/proton_prefix", &self.prefix_path)
                    .on_input(Message::PrefixChanged)
                    .padding([8, 12])
                    .size(13),
            ]
            .spacing(6),
            column![
                text("Local Setup File").size(13).color(TEXT_MUTED),
                text_input("Optional (downloads automatically)", &self.custom_odt_path)
                    .on_input(Message::CustomOdtChanged)
                    .padding([8, 12])
                    .size(13),
            ]
            .spacing(6),
        ]
        .spacing(10);

        let update_btn = button(text("Update").size(13))
            .padding([7, 12])
            .style(secondary_button_style);
        let update_btn = if self.system.ready {
            update_btn.on_press(Message::StartUpdate)
        } else {
            update_btn
        };

        let repair_btn = button(text("Repair").size(13))
            .padding([7, 12])
            .style(secondary_button_style);
        let repair_btn = if self.system.ready {
            repair_btn.on_press(Message::StartRepair)
        } else {
            repair_btn
        };

        let maintenance = column![
            text("Tools").size(13).color(TEXT_MUTED),
            row![
                update_btn,
                repair_btn,
                button(text("Shortcuts").size(13))
                    .padding([7, 12])
                    .on_press(Message::CreateShortcuts)
                    .style(secondary_button_style),
                button(text("Wine Config").size(13))
                    .padding([7, 12])
                    .on_press(Message::LaunchWineCfg)
                    .style(secondary_button_style),
                button(text("Stop Services").size(13))
                    .padding([7, 12])
                    .on_press(Message::StopServices)
                    .style(secondary_button_style),
            ]
            .spacing(8),
        ]
        .spacing(6);

        let form = column![
            edition_field,
            lang_channel_row,
            apps_section,
            paths_section,
            rule::horizontal(1),
            maintenance,
        ]
        .spacing(14)
        .padding(iced::Padding::new(0.0).right(14.0).bottom(4.0));

        let install_btn = button(text("Install").size(14))
            .padding([10, 24])
            .style(primary_button_style);
        let install_btn = if self.system.ready {
            install_btn.on_press(Message::StartAdvancedInstall)
        } else {
            install_btn
        };

        let footer = row![
            button(text("Back").size(14))
                .padding([10, 18])
                .on_press(Message::BackHome)
                .style(secondary_button_style),
            space::horizontal(),
            install_btn,
        ]
        .align_y(Alignment::Center);

        let mut layout = column![
            header,
            rule::horizontal(1),
            scrollable(form).height(Length::Fill),
        ]
        .spacing(14)
        .height(Length::Fill);

        if !self.system.ready {
            layout = layout.push(self.view_missing_packages());
        }

        if let Some((msg, ok)) = &self.notice {
            let color = if *ok { SUCCESS } else { DANGER };
            layout = layout.push(text(msg).size(13).color(color));
        }

        if !self.pending_uninstall_apps.is_empty() {
            layout = layout.push(self.view_uninstall_confirm());
        }

        layout = layout.push(rule::horizontal(1)).push(footer);

        container(layout)
            .max_width(580)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(24)
            .style(card_style)
            .into()
    }

    fn view_installing(&self) -> Element<'_, Message> {
        let heading = match self.job_kind {
            JobKind::Install => "Installing Microsoft 365",
            JobKind::Update => "Updating Microsoft 365",
            JobKind::Repair => "Repairing Microsoft 365",
        };

        let mut body = column![
            text(heading).size(22).color(TEXT_PRIMARY),
            row![
                text(&self.progress_text).size(14).color(TEXT_MUTED),
                space::horizontal(),
                text(format!("{}%", self.progress_percent))
                    .size(14)
                    .color(TEXT_MUTED),
            ]
            .width(Length::Fill),
            progress_bar(0.0..=100.0, self.progress_percent as f32).girth(10),
        ]
        .spacing(14)
        .width(Length::Fill);

        if let Some(err) = &self.error_message {
            let err_box = container(
                column![
                    text(err).size(13).color(TEXT_PRIMARY),
                    button(
                        text(if self.show_details {
                            "Hide details"
                        } else {
                            "Show details"
                        })
                        .size(12),
                    )
                    .padding([4, 10])
                    .on_press(Message::ToggleErrorDetails)
                    .style(secondary_button_style),
                ]
                .spacing(8),
            )
            .width(Length::Fill)
            .padding(14)
            .style(error_box_style);

            body = body.push(err_box);

            if self.show_details {
                let log_text = if self.logs.is_empty() {
                    "Log file: ~/.local/share/office363/install.log".to_string()
                } else {
                    self.logs.join("\n")
                };
                body = body.push(
                    container(scrollable(text(log_text).size(11).color(TEXT_MUTED)).height(130))
                        .width(Length::Fill)
                        .padding(10)
                        .style(code_box_style),
                );
            }

            let actions = row![
                button(text("Back").size(14))
                    .padding([10, 18])
                    .on_press(Message::BackHome)
                    .style(secondary_button_style),
                space::horizontal(),
                button(text("Try again").size(14))
                    .padding([10, 20])
                    .on_press(Message::RetryLastJob)
                    .style(primary_button_style),
            ]
            .width(Length::Fill);

            body = body.push(actions);
        } else {
            let cancel_btn = button(
                text(if self.cancelling {
                    "Cancelling..."
                } else {
                    "Cancel"
                })
                .size(14),
            )
            .padding([9, 18])
            .style(secondary_button_style);

            let cancel_btn = if self.cancelling {
                cancel_btn
            } else {
                cancel_btn.on_press(Message::CancelJob)
            };

            body = body.push(row![space::horizontal(), cancel_btn].width(Length::Fill));
        }

        container(body)
            .max_width(480)
            .width(Length::Fill)
            .padding(28)
            .style(card_style)
            .into()
    }

    fn view_done(&self) -> Element<'_, Message> {
        let title = if self.done_from_job {
            match self.job_kind {
                JobKind::Install => "Microsoft 365 is ready",
                JobKind::Update => "Microsoft 365 is up to date",
                JobKind::Repair => "Repair complete",
            }
        } else {
            "Installed Apps"
        };

        let mut list = column![].spacing(8).width(Length::Fill);
        if self.detected_apps.is_empty() {
            list = list.push(
                text("No Microsoft 365 apps found.")
                    .size(14)
                    .color(TEXT_MUTED),
            );
        } else {
            for app in &self.detected_apps {
                let exe = app.exe_path.clone();
                let item = container(
                    row![
                        text(&app.name).size(14).color(TEXT_PRIMARY),
                        space::horizontal(),
                        button(text("Open").size(13))
                            .padding([6, 16])
                            .on_press(Message::LaunchApp(exe))
                            .style(secondary_button_style),
                    ]
                    .align_y(Alignment::Center)
                    .width(Length::Fill),
                )
                .width(Length::Fill)
                .padding([10, 14])
                .style(inner_panel_style);
                list = list.push(item);
            }
        }

        let list_view = container(scrollable(list).height(Length::Shrink))
            .max_height(260)
            .width(Length::Fill);

        let mut body = column![
            text(title).size(22).color(TEXT_PRIMARY),
            list_view,
        ]
        .spacing(16)
        .width(Length::Fill);

        if let Some((msg, ok)) = &self.notice {
            let color = if *ok { SUCCESS } else { DANGER };
            body = body.push(text(msg).size(13).color(color));
        }

        let repair_btn = button(text("Repair").size(14))
            .padding([10, 18])
            .style(secondary_button_style);
        let repair_btn = if self.system.ready {
            repair_btn.on_press(Message::StartRepair)
        } else {
            repair_btn
        };

        let footer = row![
            button(text("Back").size(14))
                .padding([10, 18])
                .on_press(Message::BackHome)
                .style(secondary_button_style),
            repair_btn,
            space::horizontal(),
            button(text("Done").size(14))
                .padding([10, 22])
                .on_press(Message::CloseApp)
                .style(primary_button_style),
        ]
        .spacing(8)
        .width(Length::Fill);

        body = body.push(footer);

        container(body)
            .max_width(480)
            .width(Length::Fill)
            .padding(28)
            .style(card_style)
            .into()
    }

    fn view_missing_packages(&self) -> Element<'_, Message> {
        container(
            column![
                text("Missing required packages")
                    .size(13)
                    .color(Color::from_rgb(0.98, 0.78, 0.36)),
                container(text(&self.system.install_hint).size(12).color(TEXT_PRIMARY))
                    .width(Length::Fill)
                    .padding([8, 10])
                    .style(code_box_style),
                button(text("Check again").size(13))
                    .on_press(Message::RecheckSystem)
                    .padding([7, 14])
                    .style(secondary_button_style),
            ]
            .spacing(8)
            .align_x(Alignment::Start),
        )
        .width(Length::Fill)
        .padding(14)
        .style(warning_box_style)
        .into()
    }

    fn view_uninstall_confirm(&self) -> Element<'_, Message> {
        container(
            column![
                text(format!(
                    "Remove {}?",
                    self.pending_uninstall_apps.join(", ")
                ))
                .size(13)
                .color(Color::from_rgb(0.98, 0.78, 0.36)),
                row![
                    button(text("Continue").size(13))
                        .padding([7, 14])
                        .on_press(Message::ConfirmUninstallAndInstall)
                        .style(danger_button_style),
                    button(text("Cancel").size(13))
                        .padding([7, 14])
                        .on_press(Message::DismissUninstallWarning)
                        .style(secondary_button_style),
                ]
                .spacing(8),
            ]
            .spacing(10),
        )
        .width(Length::Fill)
        .padding(14)
        .style(warning_box_style)
        .into()
    }
}

fn load_window_icon() -> Option<iced::window::Icon> {
    let decoder = png::Decoder::new(std::io::Cursor::new(ICON_PNG_BYTES));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => buf[..info.buffer_size()]
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect(),
        _ => return None,
    };
    iced::window::icon::from_rgba(rgba, info.width, info.height).ok()
}

fn root_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_DARK)),
        text_color: Some(TEXT_PRIMARY),
        ..Default::default()
    }
}

fn card_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE)),
        text_color: Some(TEXT_PRIMARY),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 14.0.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
            offset: Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
        ..Default::default()
    }
}

fn inner_panel_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE_ALT)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

fn pill_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE_ALT)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 20.0.into(),
        },
        ..Default::default()
    }
}

fn code_box_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(BG_DARK)),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 8.0.into(),
        },
        ..Default::default()
    }
}

fn warning_box_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(WARN_BG)),
        border: Border {
            color: WARN_BORDER,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

fn error_box_style(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(ERR_BG)),
        border: Border {
            color: DANGER,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..Default::default()
    }
}

fn primary_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => ACCENT_HOVER,
        button::Status::Disabled => Color::from_rgb(0.20, 0.28, 0.38),
        button::Status::Active => ACCENT,
    };
    let text_color = match status {
        button::Status::Disabled => TEXT_MUTED,
        _ => Color::WHITE,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            radius: 9.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn secondary_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => {
            Color::from_rgb(0.204, 0.231, 0.282)
        }
        button::Status::Disabled => SURFACE,
        button::Status::Active => SURFACE_ALT,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: TEXT_PRIMARY,
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 9.0.into(),
        },
        ..Default::default()
    }
}

fn danger_button_style(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => DANGER_HOVER,
        _ => DANGER,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: Color::WHITE,
        border: Border {
            radius: 9.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn run() -> iced::Result {
    let window = iced::window::Settings {
        size: iced::Size::new(680.0, 520.0),
        min_size: Some(iced::Size::new(540.0, 440.0)),
        position: iced::window::Position::Centered,
        icon: load_window_icon(),
        platform_specific: iced::window::settings::PlatformSpecific {
            application_id: "office363".to_string(),
            ..Default::default()
        },
        ..Default::default()
    };

    iced::application(App::boot, App::update, App::view)
        .title("Office363")
        .theme(Theme::Dark)
        .window(window)
        .run()
}

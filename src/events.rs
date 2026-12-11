use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug, Clone)]
pub enum InstallerEvent {
    Log(String),
    Progress { step: String, percent: u8 },
}

pub type EventSink = UnboundedSender<InstallerEvent>;

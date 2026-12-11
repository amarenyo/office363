pub mod cli;
pub mod desktop;
pub mod events;
pub mod odt;
pub mod runner;
pub mod system_check;
pub mod ui;
pub mod webservices;
pub mod wine_installer;

pub fn run() {
    if let Some(code) = cli::maybe_run_cli() {
        std::process::exit(code);
    }

    if let Err(err) = ui::run() {
        eprintln!("Office363 UI error: {}", err);
        std::process::exit(1);
    }
}

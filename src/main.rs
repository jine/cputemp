#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(unix)]
mod cli;
#[cfg(any(windows, test))]
mod fans;
#[cfg(any(windows, test))]
mod msi;
mod reading;
#[cfg(any(windows, test))]
mod store;
#[cfg(any(windows, test))]
mod watch;
#[cfg(windows)]
mod win;

fn main() {
    #[cfg(unix)]
    std::process::exit(cli::run());
    #[cfg(windows)]
    std::process::exit(win::run());
}

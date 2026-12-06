#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    let code = smartbulb_lan::gui::run_gui();
    std::process::exit(code);
}

#[cfg(not(windows))]
fn main() {
    eprintln!("SmartBulbLAN native desktop GUI requires Windows; use SmartBulbLAN-CLI on Linux/macOS.");
    std::process::exit(1);
}

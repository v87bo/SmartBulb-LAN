#![windows_subsystem = "windows"]

fn main() {
    let code = smartbulb_lan::gui::run_gui();
    std::process::exit(code);
}

#![windows_subsystem = "windows"]

fn main() {
    if let Err(e) = float::app::run() {
        float::app::show_error(&e.to_string());
        std::process::exit(1);
    }
}

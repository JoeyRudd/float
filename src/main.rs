#![windows_subsystem = "windows"]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let [_, flag, person] = &args[..]
        && flag == float::access::FLAG
    {
        std::process::exit(float::access::grant(person));
    }
    let in_tray = args[1..].iter().any(|a| a == float::app::IN_TRAY);
    if let Err(e) = float::app::run(in_tray) {
        float::app::show_error(&e.to_string());
        std::process::exit(1);
    }
}

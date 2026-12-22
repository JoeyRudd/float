#![windows_subsystem = "windows"]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let [_, flag, person] = &args[..]
        && flag == float::access::FLAG
    {
        std::process::exit(float::access::grant(person));
    }
    if let Err(e) = float::app::run() {
        float::app::show_error(&e.to_string());
        std::process::exit(1);
    }
}

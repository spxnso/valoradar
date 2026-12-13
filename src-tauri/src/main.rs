#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

fn main() {
    let mock = std::env::args().any(|arg| arg == "--mock")
        || std::env::var("VALORADAR_MOCK").is_ok_and(|v| v == "1");
    if let Err(err) = valoradar_lib::run(mock) {
        eprintln!("valoradar: failed to start: {err}");
        std::process::exit(1);
    }
}

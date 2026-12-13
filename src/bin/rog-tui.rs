fn main() {
    if let Err(e) = rogd::tui::run_tui() {
        eprintln!("rog-tui error: {e}");
        std::process::exit(1);
    }
}

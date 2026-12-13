fn main() {
    if let Err(e) = rogd::tui::run_tui() {
        eprintln!("Error en rog-tui: {e}");
        std::process::exit(1);
    }
}

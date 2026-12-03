fn main() {
    if let Err(e) = rog_g614::tui::run_tui() {
        eprintln!("Error en rog-tui: {e}");
        std::process::exit(1);
    }
}

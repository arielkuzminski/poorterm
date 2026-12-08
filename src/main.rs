//! Punkt wejścia: `poorterm [#kanał]`.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = poorterm::run::run(args) {
        eprintln!("poorterm: {e}");
        std::process::exit(1);
    }
}

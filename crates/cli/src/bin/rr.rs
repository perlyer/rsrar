#![forbid(unsafe_code)]

fn main() {
    let code = rsrar_cli::run_cli();
    std::process::exit(code.code());
}

//! JJ wallet (wallet only). For the all-in-one program: jjnet <command> ...
fn main() {
    if let Err(e) = jj_core::wallet_cli::run(std::env::args().skip(1).collect()) { eprintln!("ERROR: {}", e); std::process::exit(1); }
}

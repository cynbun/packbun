use clap::Parser;
use packbun_core::{Cli, cmd};

fn main() {
    let cli = Cli::parse();
    match cmd::run(cli) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("error: {e:#}");
            std::process::exit(2);
        }
    }
}

//! The freefall binary: parse arguments, delegate to the surface
//! library, print its result. Domain errors print to stderr and
//! exit 1; clap's own parse errors exit with clap's codes.

#![forbid(unsafe_code)]

use clap::Parser;
use freefall_cli::{Cli, run};

fn main() {
    let cli = Cli::parse();
    match run(cli) {
        Ok(text) => println!("{text}"),
        Err(e) => {
            eprintln!("freefall: {e}");
            std::process::exit(1);
        }
    }
}

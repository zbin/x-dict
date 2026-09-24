//! x-dict command-line entrypoint.

use clap::Parser;

fn main() {
    let cli = x_dict_cli::Cli::parse();
    std::process::exit(x_dict_cli::execute(cli));
}

use anyhow::Result;
use clap::Parser;
use jobmatch::{app, cli::Cli};

fn main() -> Result<()> {
    app::run(Cli::parse())
}

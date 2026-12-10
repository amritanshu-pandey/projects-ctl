mod cli;
mod config;
mod projects;
mod shell;

use anyhow::Result;
use clap::Parser;
use cli::{Cli, Command};
use config::{Config, canonicalise_path};
use projects::Lookup;

fn main() {
    env_logger::init();
    if let Err(error) = run(Cli::parse()) {
        eprintln!("{:#} ❌", error);
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    // Runs from shell startup files, so it must not touch the config or print anything else
    if let Command::ShellInit { shell, cmd } = &cli.command {
        print!("{}", shell::init_script(*shell, cmd));
        return Ok(());
    }

    let config = Config::init(&cli.config_home())?;

    match cli.command {
        Command::Add {
            repository,
            remote_url,
            remote_name,
            name,
        } => projects::add_project(
            &config,
            &canonicalise_path(&repository)?,
            remote_url,
            &remote_name,
            name,
        ),
        Command::Remove { repository } => {
            projects::remove_project(&config, &canonicalise_path(&repository)?)
        }
        Command::List { wide } => projects::list_repositories(&config, wide),
        Command::Open {
            id,
            name,
            path,
            value,
            ide,
            show,
        } => {
            let lookup = if id {
                Lookup::Id
            } else if path {
                Lookup::Path
            } else if name {
                Lookup::Name
            } else {
                Lookup::Auto
            };
            projects::open_project(&config, lookup, &value, &ide, show)
        }
        Command::ShellInit { .. } => unreachable!("handled before loading the config"),
    }
}

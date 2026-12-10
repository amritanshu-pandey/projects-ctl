use clap::{Parser, Subcommand};
use std::env;

pub const DEFAULT_CONFIG_HOME: &str = "~/.config/projects";

#[derive(Debug, Parser)]
#[command(about = "Manage git repos", version)]
pub struct Cli {
    /// Directory holding projects.yaml [default: ~/.config/projects]
    #[arg(long = "config-home", env = "PROJECTS_CTL_CONFIG_HOME")]
    config_home: Option<String>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Add a project
    Add {
        repository: String,
        #[arg(long)]
        remote_url: Option<String>,
        #[arg(long, default_value = "origin")]
        remote_name: String,
        #[arg(long)]
        name: Option<String>,
    },
    /// Remove a project by its path
    Remove { repository: String },
    /// List projects
    List {
        #[arg(long)]
        wide: bool,
    },
    /// Open a project in an editor
    Open {
        /// Find project by name (default: try ID, then name, then path)
        #[arg(short, long, group = "lookup")]
        name: bool,
        /// Find project by ID
        #[arg(short, long, group = "lookup")]
        id: bool,
        /// Find project by path
        #[arg(short, long, group = "lookup")]
        path: bool,
        value: String,
        #[arg(long, env = "PROJECTS_CTL_IDE_PATH", default_value = "code")]
        ide: String,
        /// Print path on stdout
        #[arg(short, long)]
        show: bool,
    },
}

impl Cli {
    pub fn config_home(&self) -> String {
        // Keep honouring the old variable name used before the PROJECTS_CTL_ prefix
        self.config_home
            .clone()
            .or_else(|| env::var("PROJECTS_CLI_CONFIG_HOME").ok())
            .unwrap_or_else(|| DEFAULT_CONFIG_HOME.to_string())
    }
}

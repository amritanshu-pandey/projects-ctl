use crate::projects::Lookup;
use clap::{Args, Parser, Subcommand, ValueEnum};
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
    /// Remove a project, by ID, name or exact path
    Remove {
        #[command(flatten)]
        project: Selector,
    },
    /// Remove projects whose directory no longer exists
    Prune {
        /// Only print what would be removed
        #[arg(long)]
        dry_run: bool,
    },
    /// Find git repos under a directory and add the ones not added yet
    ///
    /// Each repo is named after its directory unless a project already has
    /// that name. Hidden directories are skipped, and scanning stops at a repo,
    /// so repos nested inside other repos are not added.
    Scan {
        directory: String,
        /// How many directory levels below DIRECTORY to look
        #[arg(long, default_value_t = 4)]
        depth: usize,
        /// Only print what would be added
        #[arg(long)]
        dry_run: bool,
    },
    /// List projects
    List {
        #[arg(long)]
        wide: bool,
    },
    /// Open a project in an editor
    Open {
        #[command(flatten)]
        project: Selector,
        #[arg(long, env = "PROJECTS_CTL_IDE_PATH", default_value = "code")]
        ide: String,
        /// Print path on stdout
        #[arg(short, long)]
        show: bool,
    },
    /// Print a shell function that cds into a project
    ///
    /// Add `eval "$(projectsctl shell-init bash)"` to ~/.bashrc (or zsh), or
    /// `projectsctl shell-init fish | source` to ~/.config/fish/config.fish.
    /// The function takes the same arguments as `open`, e.g. `pcd api` or `pcd -i 3`.
    ShellInit {
        shell: Shell,
        /// Name of the function to define
        #[arg(long, default_value = "pcd", value_parser = parse_function_name)]
        cmd: String,
    },
}

/// Which project a command applies to
#[derive(Debug, Args)]
pub struct Selector {
    /// Find project by name (default: try ID, then name, then path)
    #[arg(short = 'n', long = "name", group = "lookup")]
    by_name: bool,
    /// Find project by ID
    #[arg(short = 'i', long = "id", group = "lookup")]
    by_id: bool,
    /// Find project by path
    #[arg(short = 'p', long = "path", group = "lookup")]
    by_path: bool,
    pub value: String,
}

impl Selector {
    pub fn lookup(&self) -> Lookup {
        if self.by_id {
            Lookup::Id
        } else if self.by_name {
            Lookup::Name
        } else if self.by_path {
            Lookup::Path
        } else {
            Lookup::Auto
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Shell {
    Bash,
    Zsh,
    Fish,
}

fn parse_function_name(name: &str) -> Result<String, String> {
    let valid = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if valid {
        Ok(name.to_string())
    } else {
        Err("must start with a letter or _ and contain only letters, digits, _ or -".to_string())
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn function_names_must_be_plain_identifiers() {
        for ok in ["pcd", "p", "_go", "go-proj", "p2"] {
            assert!(parse_function_name(ok).is_ok(), "{ok}");
        }
        for bad in ["", "2p", "-p", "x;rm", "a b", "$(x)"] {
            assert!(parse_function_name(bad).is_err(), "{bad}");
        }
    }
}

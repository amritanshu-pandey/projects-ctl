use crate::config::{Config, canonicalise_path};
use anyhow::{Context, Result, bail};
use colored::*;
use git2::Repository;
use prettytable::{Table, format, row};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub path: String,
    pub git_remote: Option<String>,
    pub name: Option<String>,
    pub id: u64,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Projects {
    pub projects: Vec<Project>,
    // Highest ID ever handed out; missing in configs written before 0.2.0
    #[serde(default)]
    pub last_id: u64,
}

pub enum Lookup {
    Auto,
    Id,
    Name,
    Path,
}

fn load_projects(config: &Config) -> Result<Projects> {
    let content = config.read()?;
    serde_yaml_ng::from_str(&content).with_context(|| {
        format!(
            "Unable to parse config file as yaml 💔: {}",
            config.path().display()
        )
    })
}

fn save_projects(config: &Config, projects: &Projects) -> Result<()> {
    let content =
        serde_yaml_ng::to_string(projects).context("Unable to serialise project config")?;
    config.write(&content)
}

// IDs are never reused, so an ID never silently starts pointing at a different project
fn next_id(projects: &Projects) -> u64 {
    let highest = projects.projects.iter().map(|p| p.id).max().unwrap_or(0);
    highest.max(projects.last_id) + 1
}

pub fn add_project(
    config: &Config,
    path: &str,
    remote_url: Option<String>,
    remote_name: &str,
    name: Option<String>,
) -> Result<()> {
    if !Path::new(path).exists() {
        bail!("Path does not exist: {}", path);
    }

    let mut projects = load_projects(config)?;

    if projects.projects.iter().any(|p| p.path == path) {
        bail!("Project with same path already added: {}", path);
    }
    if let Some(proj_name) = &name
        && projects
            .projects
            .iter()
            .any(|p| p.name.as_ref() == Some(proj_name))
    {
        bail!("Project with same name already added: {}", proj_name);
    }

    let remote_url = remote_url.or_else(|| find_git_remote(path, remote_name));

    let project = Project {
        path: path.to_string(),
        git_remote: remote_url,
        name,
        id: next_id(&projects),
    };
    projects.last_id = project.id;
    projects.projects.push(project);
    save_projects(config, &projects)?;
    println!("Project added: {} ✔️", path);
    Ok(())
}

pub fn remove_project(config: &Config, path: &str) -> Result<()> {
    let mut projects = load_projects(config)?;

    if !projects.projects.iter().any(|p| p.path == path) {
        bail!("Project not found: {}", path);
    }
    projects.projects.retain(|p| p.path != path);
    save_projects(config, &projects)?;
    println!("Project deleted: {} ✔️", path);
    Ok(())
}

fn tick(ok: bool) -> &'static str {
    if ok { "✔️" } else { "❌" }
}

fn find_git_remote(path: &str, remote_name: &str) -> Option<String> {
    let repo = Repository::open(path).ok()?;
    match repo.find_remote(remote_name) {
        Ok(remote) => remote.url().ok().map(|url| url.to_string()),
        Err(..) => {
            eprintln!(
                "Git remote '{}' not found in {}, adding without a remote",
                remote_name, path
            );
            None
        }
    }
}

pub fn list_repositories(config: &Config, wide: bool) -> Result<()> {
    let projects = load_projects(config)?.projects;

    if !wide {
        for project in &projects {
            println!(
                "{}: {} ({})",
                project.id.to_string().blue(),
                project.path.italic(),
                project.name.as_deref().unwrap_or("-").green()
            )
        }
        return Ok(());
    }

    if projects.is_empty() {
        return Ok(());
    }
    let mut table = Table::new();
    table.set_format(*format::consts::FORMAT_NO_BORDER);
    table.set_titles(row!("Id", "Path", "Name", "Exists", "Git", "Remote"));
    for project in &projects {
        table.add_row(row!(
            project.id.to_string().blue(),
            project.path,
            project.name.as_deref().unwrap_or("-").green(),
            tick(Path::new(&project.path).exists()),
            tick(Repository::open(&project.path).is_ok()),
            project.git_remote.as_deref().unwrap_or("-")
        ));
    }
    println!("\n");
    table.printstd();
    println!("\n");
    Ok(())
}

// An exact match wins over prefix matches, so "api" can still be opened when "api-v2" exists
fn find_matches<'a, F>(projects: &'a [Project], value: &str, field: F) -> Vec<&'a Project>
where
    F: Fn(&Project) -> Option<&str>,
{
    let exact: Vec<&Project> = projects
        .iter()
        .filter(|p| field(p) == Some(value))
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    projects
        .iter()
        .filter(|p| field(p).is_some_and(|f| f.starts_with(value)))
        .collect()
}

fn find_by_id<'a>(projects: &'a [Project], value: &str) -> Vec<&'a Project> {
    match value.parse::<u64>() {
        Ok(id) => projects.iter().filter(|p| p.id == id).collect(),
        Err(..) => Vec::new(),
    }
}

fn find_by_name<'a>(projects: &'a [Project], value: &str) -> Vec<&'a Project> {
    find_matches(projects, value, |p| p.name.as_deref())
}

fn find_by_path<'a>(projects: &'a [Project], value: &str) -> Result<Vec<&'a Project>> {
    let path = canonicalise_path(value)?;
    Ok(find_matches(projects, &path, |p| Some(p.path.as_str())))
}

fn find_candidates<'a>(
    projects: &'a [Project],
    lookup: Lookup,
    value: &str,
) -> Result<Vec<&'a Project>> {
    Ok(match lookup {
        Lookup::Id => {
            if value.parse::<u64>().is_err() {
                bail!("Not a valid project ID: {}", value);
            }
            find_by_id(projects, value)
        }
        Lookup::Name => find_by_name(projects, value),
        Lookup::Path => find_by_path(projects, value)?,
        Lookup::Auto => {
            let mut candidates = find_by_id(projects, value);
            if candidates.is_empty() {
                candidates = find_by_name(projects, value);
            }
            if candidates.is_empty() {
                candidates = find_by_path(projects, value)?;
            }
            candidates
        }
    })
}

pub fn open_project(
    config: &Config,
    lookup: Lookup,
    value: &str,
    ide: &str,
    show: bool,
) -> Result<()> {
    let projects = load_projects(config)?.projects;
    let candidates = find_candidates(&projects, lookup, value)?;

    match candidates.as_slice() {
        [] => bail!("Project not found: {}", value),
        [project] => launch(project, ide, show),
        _ => {
            let mut message = format!("'{}' matches multiple projects:", value);
            for project in candidates {
                message.push_str(&format!(
                    "\n  {}: {} ({})",
                    project.id,
                    project.path,
                    project.name.as_deref().unwrap_or("-")
                ));
            }
            bail!(message)
        }
    }
}

fn launch(project: &Project, ide: &str, show: bool) -> Result<()> {
    if show {
        println!("{}", project.path);
        return Ok(());
    }

    println!("Opening project '{}' in program '{}'", project.path, ide);
    // status() inherits the terminal, so terminal editors like vim work too
    let status = Command::new(ide)
        .arg(&project.path)
        .status()
        .with_context(|| format!("Unable to run '{}'", ide))?;
    if !status.success() {
        bail!("'{}' exited with {}", ide, status);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(id: u64, path: &str, name: Option<&str>) -> Project {
        Project {
            path: path.to_string(),
            git_remote: None,
            name: name.map(str::to_string),
            id,
        }
    }

    fn ids(found: Vec<&Project>) -> Vec<u64> {
        found.iter().map(|p| p.id).collect()
    }

    #[test]
    fn next_id_never_reuses_removed_ids() {
        let projects = Projects {
            projects: vec![project(2, "/a", None)],
            last_id: 5,
        };
        assert_eq!(next_id(&projects), 6);
        assert_eq!(next_id(&Projects::default()), 1);
    }

    #[test]
    fn configs_without_last_id_still_load() {
        let projects: Projects = serde_yaml_ng::from_str(
            "projects:\n- path: /a\n  git_remote: null\n  name: a\n  id: 4\n",
        )
        .unwrap();
        assert_eq!(projects.last_id, 0);
        assert_eq!(next_id(&projects), 5);
    }

    #[test]
    fn exact_name_beats_prefix() {
        let projects = [
            project(1, "/api", Some("api")),
            project(2, "/api-v2", Some("api-v2")),
        ];
        assert_eq!(ids(find_by_name(&projects, "api")), vec![1]);
        assert_eq!(ids(find_by_name(&projects, "ap")), vec![1, 2]);
    }

    #[test]
    fn auto_lookup_tries_id_then_name() {
        let projects = [project(1, "/x", Some("2")), project(2, "/y", Some("y"))];
        let found = find_candidates(&projects, Lookup::Auto, "2").unwrap();
        assert_eq!(ids(found), vec![2]);
        let found = find_candidates(&projects, Lookup::Name, "2").unwrap();
        assert_eq!(ids(found), vec![1]);
    }

    #[test]
    fn id_lookup_rejects_non_numbers() {
        assert!(find_candidates(&[], Lookup::Id, "abc").is_err());
    }
}

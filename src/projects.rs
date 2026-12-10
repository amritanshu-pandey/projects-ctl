use crate::config::{Config, canonicalise_path};
use anyhow::{Context, Result, bail};
use colored::*;
use git2::Repository;
use prettytable::{Table, format, row};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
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
        && name_taken(&projects, proj_name)
    {
        bail!("Project with same name already added: {}", proj_name);
    }

    let remote_url = remote_url.or_else(|| {
        let remote = find_git_remote(path, remote_name);
        if remote.is_none() && Repository::open(path).is_ok() {
            eprintln!(
                "Git remote '{}' not found in {}, adding without a remote",
                remote_name, path
            );
        }
        remote
    });

    push_project(&mut projects, path.to_string(), remote_url, name);
    save_projects(config, &projects)?;
    println!("Project added: {} ✔️", path);
    Ok(())
}

fn name_taken(projects: &Projects, name: &str) -> bool {
    projects
        .projects
        .iter()
        .any(|p| p.name.as_deref() == Some(name))
}

fn push_project(
    projects: &mut Projects,
    path: String,
    git_remote: Option<String>,
    name: Option<String>,
) {
    let id = next_id(projects);
    projects.last_id = id;
    projects.projects.push(Project {
        path,
        git_remote,
        name,
        id,
    });
}

pub fn remove_project(config: &Config, lookup: Lookup, value: &str) -> Result<()> {
    let mut projects = load_projects(config)?;
    // Exact matches only: a prefix should never be enough to delete something
    let id = {
        let candidates = find_candidates(&projects.projects, lookup, value, true)?;
        single(candidates, value)?.id
    };
    let index = projects
        .projects
        .iter()
        .position(|p| p.id == id)
        .expect("candidate comes from the same list");
    let removed = projects.projects.remove(index);
    save_projects(config, &projects)?;
    println!("Project deleted: {} ({}) ✔️", removed.path, removed.id);
    Ok(())
}

pub fn prune(config: &Config, dry_run: bool) -> Result<()> {
    let mut projects = load_projects(config)?;
    let (missing, kept): (Vec<Project>, Vec<Project>) = projects
        .projects
        .into_iter()
        .partition(|p| !Path::new(&p.path).exists());
    projects.projects = kept;

    if missing.is_empty() {
        println!("Nothing to prune ✔️");
        return Ok(());
    }
    let verb = if dry_run { "Would remove" } else { "Removed" };
    for project in &missing {
        println!("{}: {} ({})", verb, project.path, project.id);
    }
    if !dry_run {
        save_projects(config, &projects)?;
        println!("Pruned {} project(s) ✔️", missing.len());
    }
    Ok(())
}

pub fn scan(config: &Config, directory: &str, depth: usize, dry_run: bool) -> Result<()> {
    let root = Path::new(directory);
    if !root.is_dir() {
        bail!("Not a directory: {}", directory);
    }

    let mut repos = Vec::new();
    find_repos(root, depth, &mut repos);

    let mut projects = load_projects(config)?;
    let mut added = 0;
    for repo in repos {
        let Some(path) = repo.to_str().map(str::to_string) else {
            eprintln!("Skipping path that is not valid UTF-8: {}", repo.display());
            continue;
        };
        if projects.projects.iter().any(|p| p.path == path) {
            continue;
        }
        let name = repo
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !name_taken(&projects, n))
            .map(str::to_string);
        let remote = find_git_remote(&path, "origin");

        println!(
            "{}: {} ({})",
            if dry_run { "Would add" } else { "Added" },
            path,
            name.as_deref().unwrap_or("-")
        );
        push_project(&mut projects, path, remote, name);
        added += 1;
    }

    if added == 0 {
        println!("No new repos found ✔️");
    } else if !dry_run {
        save_projects(config, &projects)?;
        println!("Added {} project(s) ✔️", added);
    }
    Ok(())
}

// Collects git repos at or below `dir`, sorted by path. Does not descend into
// repos, hidden directories or symlinks (which could loop).
fn find_repos(dir: &Path, depth: usize, repos: &mut Vec<PathBuf>) {
    if dir.join(".git").exists() {
        repos.push(dir.to_path_buf());
        return;
    }
    if depth == 0 {
        return;
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            log::debug!("Skipping {}: {}", dir.display(), error);
            return;
        }
    };
    let mut subdirs: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path())
        .collect();
    subdirs.sort();
    for subdir in subdirs {
        find_repos(&subdir, depth - 1, repos);
    }
}

fn tick(ok: bool) -> &'static str {
    if ok { "✔️" } else { "❌" }
}

fn find_git_remote(path: &str, remote_name: &str) -> Option<String> {
    let repo = Repository::open(path).ok()?;
    let remote = repo.find_remote(remote_name).ok()?;
    remote.url().ok().map(str::to_string)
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
fn find_matches<'a, F>(
    projects: &'a [Project],
    value: &str,
    exact: bool,
    field: F,
) -> Vec<&'a Project>
where
    F: Fn(&Project) -> Option<&str>,
{
    let exact_matches: Vec<&Project> = projects
        .iter()
        .filter(|p| field(p) == Some(value))
        .collect();
    if exact || !exact_matches.is_empty() {
        return exact_matches;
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

fn find_by_name<'a>(projects: &'a [Project], value: &str, exact: bool) -> Vec<&'a Project> {
    find_matches(projects, value, exact, |p| p.name.as_deref())
}

fn find_by_path<'a>(projects: &'a [Project], value: &str, exact: bool) -> Result<Vec<&'a Project>> {
    let path = canonicalise_path(value)?;
    Ok(find_matches(projects, &path, exact, |p| {
        Some(p.path.as_str())
    }))
}

fn find_candidates<'a>(
    projects: &'a [Project],
    lookup: Lookup,
    value: &str,
    exact: bool,
) -> Result<Vec<&'a Project>> {
    Ok(match lookup {
        Lookup::Id => {
            if value.parse::<u64>().is_err() {
                bail!("Not a valid project ID: {}", value);
            }
            find_by_id(projects, value)
        }
        Lookup::Name => find_by_name(projects, value, exact),
        Lookup::Path => find_by_path(projects, value, exact)?,
        Lookup::Auto => {
            let mut candidates = find_by_id(projects, value);
            if candidates.is_empty() {
                candidates = find_by_name(projects, value, exact);
            }
            if candidates.is_empty() {
                candidates = find_by_path(projects, value, exact)?;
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
    let candidates = find_candidates(&projects, lookup, value, false)?;
    launch(single(candidates, value)?, ide, show)
}

fn single<'a>(candidates: Vec<&'a Project>, value: &str) -> Result<&'a Project> {
    match candidates.as_slice() {
        [] => bail!("Project not found: {}", value),
        [project] => Ok(project),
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
        assert_eq!(ids(find_by_name(&projects, "api", false)), vec![1]);
        assert_eq!(ids(find_by_name(&projects, "ap", false)), vec![1, 2]);
    }

    #[test]
    fn auto_lookup_tries_id_then_name() {
        let projects = [project(1, "/x", Some("2")), project(2, "/y", Some("y"))];
        let found = find_candidates(&projects, Lookup::Auto, "2", false).unwrap();
        assert_eq!(ids(found), vec![2]);
        let found = find_candidates(&projects, Lookup::Name, "2", false).unwrap();
        assert_eq!(ids(found), vec![1]);
    }

    #[test]
    fn id_lookup_rejects_non_numbers() {
        assert!(find_candidates(&[], Lookup::Id, "abc", false).is_err());
    }

    #[test]
    fn exact_lookup_ignores_prefixes() {
        let projects = [project(1, "/api-v2", Some("api-v2"))];
        assert!(
            find_candidates(&projects, Lookup::Name, "api", true)
                .unwrap()
                .is_empty()
        );
        assert!(
            find_candidates(&projects, Lookup::Path, "/api", true)
                .unwrap()
                .is_empty()
        );
        let found = find_candidates(&projects, Lookup::Auto, "api-v2", true).unwrap();
        assert_eq!(ids(found), vec![1]);
    }

    #[test]
    fn ambiguous_matches_are_an_error() {
        let projects = [project(1, "/a1", Some("a1")), project(2, "/a2", Some("a2"))];
        let found = find_candidates(&projects, Lookup::Name, "a", false).unwrap();
        let error = single(found, "a").unwrap_err().to_string();
        assert!(error.contains("matches multiple projects"));
    }

    #[test]
    fn find_repos_stops_at_repos_and_skips_hidden_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for repo in [
            "a/repo1",
            "a/repo1/nested",
            "b/c/repo2",
            ".hidden/repo3",
            "x/y/z/w/deep",
        ] {
            fs::create_dir_all(root.join(repo).join(".git")).unwrap();
        }
        fs::create_dir_all(root.join("not-a-repo/src")).unwrap();

        let mut repos = Vec::new();
        find_repos(root, 3, &mut repos);
        let found: Vec<_> = repos
            .iter()
            .map(|r| r.strip_prefix(root).unwrap())
            .collect();
        assert_eq!(found, vec![Path::new("a/repo1"), Path::new("b/c/repo2")]);
    }

    #[test]
    fn scan_and_prune_update_the_config() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::init(dir.path().join("config").to_str().unwrap()).unwrap();
        let repos = dir.path().join("repos");
        for repo in ["one/app", "two/app", "lib"] {
            fs::create_dir_all(repos.join(repo).join(".git")).unwrap();
        }
        let repos_str = repos.to_str().unwrap();

        scan(&config, repos_str, 4, true).unwrap();
        assert!(load_projects(&config).unwrap().projects.is_empty());

        scan(&config, repos_str, 4, false).unwrap();
        let names: Vec<_> = load_projects(&config)
            .unwrap()
            .projects
            .into_iter()
            .map(|p| p.name)
            .collect();
        // The second "app" can't reuse the name, so it is left unnamed
        assert_eq!(names, vec![Some("lib".into()), Some("app".into()), None]);

        scan(&config, repos_str, 4, false).unwrap();
        assert_eq!(load_projects(&config).unwrap().projects.len(), 3);

        fs::remove_dir_all(repos.join("lib")).unwrap();
        prune(&config, false).unwrap();
        let projects = load_projects(&config).unwrap();
        assert_eq!(projects.projects.len(), 2);
        assert_eq!(projects.last_id, 3);
    }
}

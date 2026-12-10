use anyhow::{Context, Result};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

const CONFIG_FILE: &str = "projects.yaml";

/// Expands `~` and makes the path absolute, resolving symlinks when the path exists.
pub fn canonicalise_path(path: &str) -> Result<String> {
    let expanded = shellexpand::tilde(path);
    let expanded = Path::new(expanded.as_ref());
    let resolved = match fs::canonicalize(expanded) {
        Ok(path) => path,
        Err(..) => std::path::absolute(expanded)
            .with_context(|| format!("Unable to resolve path: {}", expanded.display()))?,
    };
    resolved
        .into_os_string()
        .into_string()
        .map_err(|p| anyhow::anyhow!("Path is not valid UTF-8: {}", p.to_string_lossy()))
}

pub struct Config {
    file: PathBuf,
}

impl Config {
    /// Creates the config directory and an empty projects file if they are missing.
    pub fn init(home: &str) -> Result<Config> {
        let home = PathBuf::from(canonicalise_path(home)?);
        if !home.exists() {
            eprintln!("Creating config 🏠: {}", home.display());
            fs::create_dir_all(&home)
                .with_context(|| format!("Unable to create config home: {}", home.display()))?;
        }

        let file = home.join(CONFIG_FILE);
        if !file.exists() {
            eprintln!("Creating config 🗃: {}", file.display());
            write_atomic(&file, "---\nprojects: []\n")?;
        }
        Ok(Config { file })
    }

    pub fn read(&self) -> Result<String> {
        fs::read_to_string(&self.file)
            .with_context(|| format!("Unable to read config file: {}", self.file.display()))
    }

    pub fn write(&self, content: &str) -> Result<()> {
        write_atomic(&self.file, content)
    }

    pub fn path(&self) -> &Path {
        &self.file
    }
}

// Write to a temporary file next to the target and rename it over, so an
// interrupted write never leaves a half-written config behind.
fn write_atomic(path: &Path, content: &str) -> Result<()> {
    let tmp = path.with_extension("yaml.tmp");
    let result = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.with_context(|| format!("Unable to write config file: {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_creates_empty_config() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("nested/config");
        let config = Config::init(home.to_str().unwrap()).unwrap();
        assert_eq!(config.read().unwrap(), "---\nprojects: []\n");
    }

    #[test]
    fn write_replaces_content_and_leaves_no_temp_file() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::init(dir.path().to_str().unwrap()).unwrap();
        config.write("projects: []\nlast_id: 3\n").unwrap();
        assert_eq!(config.read().unwrap(), "projects: []\nlast_id: 3\n");
        assert!(!dir.path().join("projects.yaml.tmp").exists());
    }

    #[test]
    fn canonicalise_makes_missing_paths_absolute() {
        let path = canonicalise_path("does-not-exist").unwrap();
        assert!(Path::new(&path).is_absolute());
        assert!(path.ends_with("does-not-exist"));
    }
}

use std::path::PathBuf;
use std::sync::OnceLock;

/// Resolved platform paths, computed once at startup.
pub struct PlatformPaths {
    pub home: PathBuf,
    pub config_dir: PathBuf,
    pub claude_compat_dir: PathBuf,
    pub tmp_dir: PathBuf,
    pub prefix: Option<PathBuf>,
    pub data_dir: PathBuf,
}

static PATHS: OnceLock<PlatformPaths> = OnceLock::new();

pub fn paths() -> &'static PlatformPaths {
    PATHS.get_or_init(resolve_paths)
}

fn resolve_paths() -> PlatformPaths {
    let home = std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| dirs::home_dir().expect("Cannot determine home directory"));

    let prefix = std::env::var("PREFIX").ok().map(PathBuf::from);

    // Temp directory resolution order:
    // 1. $TMPDIR (Termux sets this correctly)
    // 2. $PREFIX/tmp (Termux fallback)
    // 3. $HOME/.tmp (last resort on Android)
    // 4. /tmp (standard POSIX, will fail on Android)
    let tmp_dir = std::env::var("TMPDIR")
        .map(PathBuf::from)
        .ok()
        .filter(|p| p.exists() || std::fs::create_dir_all(p).is_ok())
        .or_else(|| {
            prefix
                .as_ref()
                .map(|p| p.join("tmp"))
                .filter(|p| p.exists() || std::fs::create_dir_all(p).is_ok())
        })
        .or_else(|| {
            let p = home.join(".tmp");
            std::fs::create_dir_all(&p).ok().map(|_| p)
        })
        .unwrap_or_else(|| PathBuf::from("/tmp"));

    let config_dir = home.join(".andromix");
    let claude_compat_dir = home.join(".claude");
    let data_dir = config_dir.join("data");

    PlatformPaths {
        home,
        config_dir,
        claude_compat_dir,
        tmp_dir,
        prefix,
        data_dir,
    }
}

impl PlatformPaths {
    /// Is this running inside Termux?
    pub fn is_termux(&self) -> bool {
        self.prefix.is_some() && self.home.to_str().is_some_and(|h| h.contains("com.termux"))
    }

    /// Resolve a path that might contain ~ or $HOME
    pub fn resolve(&self, path: &str) -> PathBuf {
        if let Some(rest) = path.strip_prefix("~/") {
            self.home.join(rest)
        } else if let Some(rest) = path.strip_prefix("$HOME/") {
            self.home.join(rest)
        } else {
            PathBuf::from(path)
        }
    }

    /// Ensure all required directories exist
    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.config_dir)?;
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.tmp_dir)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_resolve_tilde() {
        let p = paths();
        let resolved = p.resolve("~/test.txt");
        assert!(resolved.starts_with(&p.home));
        assert!(resolved.ends_with("test.txt"));
    }

    #[test]
    fn test_resolve_absolute() {
        let p = paths();
        let resolved = p.resolve("/absolute/path");
        assert_eq!(resolved, PathBuf::from("/absolute/path"));
    }
}

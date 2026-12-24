//! Platform integration points.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OperatingSystem {
    Linux,
    MacOS,
    Windows,
    Other,
}

pub fn current_os() -> OperatingSystem {
    match std::env::consts::OS {
        "linux" => OperatingSystem::Linux,
        "macos" => OperatingSystem::MacOS,
        "windows" => OperatingSystem::Windows,
        _ => OperatingSystem::Other,
    }
}

pub fn downloads_dir() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("ZEN_DOWNLOADS_DIR") {
        return dir.into();
    }
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| ".".into())
        .join("Downloads")
}

pub fn executable_risk(path: &std::path::Path) -> bool {
    matches!(
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_lowercase())
            .as_deref(),
        Some(
            "appimage"
                | "bat"
                | "bin"
                | "cmd"
                | "com"
                | "deb"
                | "dmg"
                | "exe"
                | "msi"
                | "pkg"
                | "rpm"
                | "sh"
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn executable_detection() {
        assert!(executable_risk(std::path::Path::new("x.exe")));
        assert!(!executable_risk(std::path::Path::new("x.txt")));
    }
}

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_REPO: &str = "playaemor/AmorikFM";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomColors {
    pub accent: String,
    pub bg_base: String,
    pub bg_elevated: String,
    pub text_primary: String,
}

impl Default for CustomColors {
    fn default() -> Self {
        Self {
            accent: "#00e5a3".to_string(),
            bg_base: "#0e1218".to_string(),
            bg_elevated: "#161c26".to_string(),
            text_primary: "#f3f6fb".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub port: u16,
    pub auto_download: bool,
    pub data_saver: bool,
    pub video_bg_mode: String, // "auto" | "always" | "off"
    pub glass_blur: bool,
    pub perf_mode: bool,
    pub theme: String,
    pub surface_style: String, // "glass" | "matte" | "oled" | "neon" | "retro"
    pub custom_colors: CustomColors,
    pub custom_bg_file: Option<String>,
    pub autostart: bool,
    pub minimize_to_tray: bool,
    pub cover_repair_v21: bool,
    pub download_format: String, // "mp3" | "flac" | "original"
    pub export_to_music: bool,
    pub auto_cache_frequent: bool,
    pub loudness_normalization: bool,
    pub auto_download_video: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            port: 8765,
            auto_download: false,
            data_saver: false,
            video_bg_mode: "auto".to_string(),
            glass_blur: true,
            perf_mode: false,
            theme: "amorik".to_string(),
            surface_style: "glass".to_string(),
            custom_colors: CustomColors::default(),
            custom_bg_file: None,
            autostart: false,
            minimize_to_tray: true,
            cover_repair_v21: false,
            download_format: "mp3".to_string(),
            export_to_music: true,
            auto_cache_frequent: true,
            loudness_normalization: true,
            auto_download_video: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub root_dir: PathBuf,
    pub bin_dir: PathBuf,
    pub data_dir: PathBuf,
    pub covers_dir: PathBuf,
    pub audio_dir: PathBuf,
    pub preview_dir: PathBuf,
    pub video_dir: PathBuf,
    pub db_path: PathBuf,
    pub seed_path: PathBuf,
    pub settings_path: PathBuf,
    pub frontend_dir: PathBuf,
    pub ytdlp_bin: PathBuf,
    pub ffmpeg_bin: PathBuf,
}

impl AppPaths {
    pub fn discover() -> Self {
        Self::from_data_dir(resolve_root_dir())
    }

    pub fn from_data_dir(root_dir: PathBuf) -> Self {
        let bin_dir = root_dir.join("bin");
        let data_dir = root_dir.join("data");
        let covers_dir = data_dir.join("covers");
        let audio_dir = data_dir.join("audio");
        let preview_dir = audio_dir.join("previews");
        let video_dir = data_dir.join("video");
        let ytdlp_name = if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" };
        let ffmpeg_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };

        Self {
            ytdlp_bin: bin_dir.join(ytdlp_name),
            ffmpeg_bin: bin_dir.join(ffmpeg_name),
            db_path: data_dir.join("library.db"),
            seed_path: data_dir.join("spotify_seed.json"),
            settings_path: data_dir.join("settings.json"),
            frontend_dir: root_dir.join("frontend"),
            root_dir,
            bin_dir,
            data_dir,
            covers_dir,
            audio_dir,
            preview_dir,
            video_dir,
        }
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        for dir in [
            &self.data_dir,
            &self.covers_dir,
            &self.audio_dir,
            &self.preview_dir,
            &self.video_dir,
        ] {
            fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    pub fn load_settings(&self) -> AppSettings {
        if let Ok(raw) = fs::read_to_string(&self.settings_path) {
            if let Ok(parsed) = serde_json::from_str::<AppSettings>(&raw) {
                return parsed;
            }
        }
        AppSettings::default()
    }

    pub fn save_settings(&self, settings: &AppSettings) -> std::io::Result<()> {
        self.ensure_dirs()?;
        let text = serde_json::to_string_pretty(settings)?;
        fs::write(&self.settings_path, text)
    }
}

fn has_project_markers(dir: &Path) -> bool {
    dir.join("data").is_dir() || dir.join("bin").is_dir() || dir.join("frontend").is_dir()
}

fn resolve_root_dir() -> PathBuf {
    if let Ok(explicit) = std::env::var("AMORIK_ROOT") {
        let p = PathBuf::from(explicit);
        if p.is_dir() {
            return p;
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        let mut cur: Option<&Path> = Some(cwd.as_path());
        while let Some(dir) = cur {
            if has_project_markers(dir) {
                return dir.to_path_buf();
            }
            cur = dir.parent();
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent();
        while let Some(dir) = cur {
            if has_project_markers(dir) {
                return dir.to_path_buf();
            }
            cur = dir.parent();
        }
        if let Some(parent) = exe.parent() {
            return parent.to_path_buf();
        }
    }

    PathBuf::from(".")
}

/// Toggle Windows user-level startup via HKCU Run registry key.
pub fn set_windows_autostart(enabled: bool) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
        let exe = std::env::current_exe()?;
        let exe_str = format!("\"{}\"", exe.to_string_lossy());
        let mut cmd = Command::new("reg.exe");
        let _ = cmd.args(["delete", key, "/v", "Spotik", "/f"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status();

        let mut cmd2 = Command::new("reg.exe");
        if enabled {
            cmd2.args(["add", key, "/v", "AmorikFM", "/t", "REG_SZ", "/d", &exe_str, "/f"]);
        } else {
            cmd2.args(["delete", key, "/v", "AmorikFM", "/f"]);
        }
        cmd2.stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000);
        let _ = cmd2.status();
    }
    #[cfg(not(windows))]
    let _ = enabled;
    Ok(())
}

pub fn user_music_export_dir(paths: &AppPaths) -> PathBuf {
    #[cfg(target_os = "ios")]
    {
        return paths.data_dir.join("Music");
    }
    #[cfg(not(target_os = "ios"))]
    {
        if let Ok(profile) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
            let trimmed = profile.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed).join("Music").join("AmorikFM");
            }
        }
        paths.audio_dir.join("exports")
    }
}

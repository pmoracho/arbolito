use std::{
    fs,
    path::{Path, PathBuf},
    os::unix::fs::MetadataExt,
    time::SystemTime,
};

use chrono::{DateTime, Local};
use uzers::{Groups, Users, UsersCache};

/// Fecha de modificación en formato YYYY-MM-DD HH:MM.
pub fn format_time(t: Option<SystemTime>) -> String {
    t.map(|t| DateTime::<Local>::from(t).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "-".to_string())
}

/// Entrada del panel de árbol (lista aplanada de directorios visibles).
#[derive(Clone, Debug)]
pub struct TreeEntry {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub expanded: bool,
    /// Tiene al menos un subdirectorio (para mostrar el `+`).
    pub has_children: bool,
}

/// Devuelve true si el directorio contiene al menos un subdirectorio.
pub fn has_subdirs(path: &Path) -> bool {
    fs::read_dir(path)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .any(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        })
        .unwrap_or(false)
}

/// Entrada del panel de archivos del directorio actual.
#[derive(Clone, Debug)]
pub struct FileEntry {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// Bits de permisos (`st_mode`).
    pub mode: u32,
    /// `usuario:grupo`.
    pub owner: String,
}

/// Icono según la extensión del archivo.
pub fn icon_for(name: &str) -> &'static str {
    let ext = Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "rs" | "py" | "go" | "js" | "ts" | "c" | "h" | "cpp" | "java" | "sh" | "lua" => "💻",
        "md" | "txt" | "pdf" | "doc" | "docx" | "odt" | "rtf" => "📄",
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "bmp" | "webp" | "ico" => "📷",
        "mp3" | "flac" | "wav" | "ogg" | "m4a" => "🎵",
        "mp4" | "mkv" | "avi" | "mov" | "webm" => "🎬",
        "zip" | "tar" | "gz" | "xz" | "bz2" | "7z" | "rar" | "deb" => "📦",
        "toml" | "json" | "yaml" | "yml" | "ini" | "conf" | "cfg" | "xml" => "🔧",
        "csv" | "xls" | "xlsx" | "ods" => "📊",
        "exe" | "bin" | "appimage" => "🚀",
        _ => "📃",
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

/// Subdirectorios inmediatos, ordenados por nombre. Los errores de permisos se ignoran.
pub fn subdirs(path: &Path) -> Vec<TreeEntry> {
    let mut dirs: Vec<PathBuf> = match fs::read_dir(path) {
        Ok(rd) => rd
            .filter_map(Result::ok)
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .map(|e| e.path())
            .collect(),
        Err(_) => Vec::new(),
    };
    dirs.sort_by_key(|p| file_name(p).to_lowercase());
    dirs.into_iter()
        .map(|p| TreeEntry {
            name: file_name(&p),
            has_children: has_subdirs(&p),
            path: p,
            depth: 0,
            expanded: false,
        })
        .collect()
}

/// Archivos (no directorios) del directorio, ordenados por nombre.
pub fn list_files(path: &Path) -> Vec<FileEntry> {
    let users = UsersCache::new();
    let mut files: Vec<FileEntry> = match fs::read_dir(path) {
        Ok(rd) => rd
            .filter_map(Result::ok)
            .filter_map(|e| {
                let md = e.metadata().ok()?;
                if md.is_dir() {
                    return None;
                }
                Some(FileEntry {
                    name: e.file_name().to_string_lossy().into_owned(),
                    path: e.path(),
                    size: md.len(),
                    modified: md.modified().ok(),
                    mode: md.mode(),
                    owner: format!(
                        "{}:{}",
                        users
                            .get_user_by_uid(md.uid())
                            .map(|u| u.name().to_string_lossy().into_owned())
                            .unwrap_or_else(|| md.uid().to_string()),
                        users
                            .get_group_by_gid(md.gid())
                            .map(|g| g.name().to_string_lossy().into_owned())
                            .unwrap_or_else(|| md.gid().to_string()),
                    ),
                })
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    files.sort_by_key(|f| f.name.to_lowercase());
    files
}

/// Permisos estilo `ls -l`: `rwxr-xr-x` (con s/S/t/T para setuid, setgid y sticky).
pub fn mode_string(mode: u32) -> String {
    let bit = |mask: u32, c: char| if mode & mask != 0 { c } else { '-' };
    let special = |exec: u32, flag: u32, on: char, off: char| match (mode & exec != 0, mode & flag != 0) {
        (true, true) => on,
        (false, true) => off,
        (true, false) => 'x',
        (false, false) => '-',
    };
    [
        bit(0o400, 'r'),
        bit(0o200, 'w'),
        special(0o100, 0o4000, 's', 'S'),
        bit(0o040, 'r'),
        bit(0o020, 'w'),
        special(0o010, 0o2000, 's', 'S'),
        bit(0o004, 'r'),
        bit(0o002, 'w'),
        special(0o001, 0o1000, 't', 'T'),
    ]
    .iter()
    .collect()
}

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "K", "M", "G"];
    let mut size = bytes as f64;
    let mut unit = 0;
    while size >= 1024.0 && unit < UNITS.len() - 1 {
        size /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{size:.1} {}", UNITS[unit])
    }
}

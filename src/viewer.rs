//! Visor de archivos: detecta si el contenido es texto o binario y lo muestra
//! como texto (con números de línea) o como volcado hexadecimal.

use std::{cell::Cell, fmt::Write as _, fs::File, io::Read, path::Path, time::SystemTime};

use crate::fs::FileEntry;

/// Máximo de bytes que se cargan en memoria.
pub const MAX_LOAD: u64 = 8 * 1024 * 1024;
/// Bytes que se inspeccionan para decidir entre texto y binario.
const SNIFF: usize = 8192;
/// Bytes por fila en la vista hexadecimal.
pub const HEX_COLS: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewKind {
    Text,
    Hex,
}

pub struct Viewer {
    pub name: String,
    /// Tamaño real en disco (puede ser mayor que lo cargado).
    pub size: u64,
    pub truncated: bool,
    pub kind: ViewKind,
    /// Lo que decidió la detección automática.
    pub detected: ViewKind,
    pub error: Option<String>,
    /// Metadatos del archivo (para el panel de información).
    pub mode: Option<u32>,
    pub owner: String,
    pub modified: Option<SystemTime>,
    data: Vec<u8>,
    lines: Vec<String>,
    max_width: usize,
    /// Línea (texto) o fila (hex) superior visible.
    pub scroll: usize,
    pub hscroll: usize,
    /// Alto de la ventana en la última pantalla dibujada.
    pub height: Cell<usize>,
}

impl Viewer {
    /// Abre el archivo de una entrada del listado, conservando sus metadatos.
    pub fn open_entry(e: &FileEntry) -> Self {
        let mut v = Self::open(&e.path);
        v.mode = Some(e.mode);
        v.owner = e.owner.clone();
        v.modified = e.modified;
        v
    }

    pub fn open(path: &Path) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        match Self::read(path) {
            Ok((data, size, truncated)) => Self::from_bytes(name, size, data, truncated),
            Err(e) => {
                let mut v = Self::from_bytes(name, 0, Vec::new(), false);
                v.error = Some(e);
                v
            }
        }
    }

    fn read(path: &Path) -> Result<(Vec<u8>, u64, bool), String> {
        let md = std::fs::metadata(path).map_err(|e| format!("No se pudo leer: {e}"))?;
        // Evita abrir FIFOs, dispositivos, etc. (podrían bloquear).
        if !md.is_file() {
            return Err("No es un archivo regular".into());
        }
        let size = md.len();
        let mut data = Vec::new();
        File::open(path)
            .and_then(|f| f.take(MAX_LOAD).read_to_end(&mut data))
            .map_err(|e| format!("No se pudo abrir: {e}"))?;
        Ok((data, size, size > MAX_LOAD))
    }

    pub fn from_bytes(name: String, size: u64, data: Vec<u8>, truncated: bool) -> Self {
        let detected = detect(&data[..data.len().min(SNIFF)]);
        let mut v = Viewer {
            name,
            size,
            truncated,
            kind: detected,
            detected,
            error: None,
            mode: None,
            owner: String::new(),
            modified: None,
            data,
            lines: Vec::new(),
            max_width: 0,
            scroll: 0,
            hscroll: 0,
            height: Cell::new(20),
        };
        if detected == ViewKind::Text {
            v.build_lines();
        }
        v
    }

    fn build_lines(&mut self) {
        self.lines = String::from_utf8_lossy(&self.data)
            .lines()
            .map(sanitize)
            .collect();
        self.max_width = self.lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    }

    /// Cambia entre texto y hexadecimal.
    pub fn toggle(&mut self) {
        self.kind = match self.kind {
            ViewKind::Text => ViewKind::Hex,
            ViewKind::Hex => ViewKind::Text,
        };
        if self.kind == ViewKind::Text && self.lines.is_empty() {
            self.build_lines();
        }
        self.scroll = 0;
        self.hscroll = 0;
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn loaded_len(&self) -> usize {
        self.data.len()
    }

    /// Filas totales de la vista actual.
    pub fn total_rows(&self) -> usize {
        match self.kind {
            ViewKind::Text => self.lines.len(),
            ViewKind::Hex => self.data.len().div_ceil(HEX_COLS),
        }
    }

    /// Rango de filas visibles `(primera, fin)` según el alto de la última pantalla.
    pub fn window(&self) -> (usize, usize) {
        let total = self.total_rows();
        let h = self.height.get().max(1);
        let scroll = self.scroll.min(total.saturating_sub(h));
        (scroll, (scroll + h).min(total))
    }

    /// Texto de posición para el panel de información.
    pub fn position(&self) -> String {
        let total = self.total_rows();
        if total == 0 {
            return "-".into();
        }
        let (scroll, end) = self.window();
        let pct = (end * 100).checked_div(total).unwrap_or(100);
        match self.kind {
            ViewKind::Text => format!("línea {}-{} de {} ({pct}%)", scroll + 1, end, total),
            ViewKind::Hex => format!("offset 0x{:08x} ({pct}%)", scroll * HEX_COLS),
        }
    }

    pub fn max_scroll(&self) -> usize {
        self.total_rows().saturating_sub(self.height.get().max(1))
    }

    pub fn scroll_by(&mut self, delta: isize) {
        let max = self.max_scroll() as isize;
        self.scroll = (self.scroll as isize + delta).clamp(0, max) as usize;
    }

    pub fn page(&mut self, dir: isize) {
        let h = self.height.get().max(2) as isize - 1;
        self.scroll_by(dir * h);
    }

    pub fn top(&mut self) {
        self.scroll = 0;
    }

    pub fn bottom(&mut self) {
        self.scroll = self.max_scroll();
    }

    pub fn hscroll_by(&mut self, delta: isize) {
        if self.kind == ViewKind::Text {
            let max = self.max_width.saturating_sub(1) as isize;
            self.hscroll = (self.hscroll as isize + delta).clamp(0, max) as usize;
        }
    }

    /// Fila hexadecimal: (offset, bytes en hex, columna ASCII).
    pub fn hex_row(&self, row: usize) -> (String, String, String) {
        let start = row * HEX_COLS;
        let chunk = &self.data[start.min(self.data.len())..(start + HEX_COLS).min(self.data.len())];
        let mut hex = String::with_capacity(HEX_COLS * 3 + 1);
        for i in 0..HEX_COLS {
            if i == HEX_COLS / 2 {
                hex.push(' ');
            }
            match chunk.get(i) {
                Some(b) => {
                    let _ = write!(hex, "{b:02x} ");
                }
                None => hex.push_str("   "),
            }
        }
        let ascii: String = chunk
            .iter()
            .map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { '.' })
            .collect();
        (format!("{start:08x}"), hex, format!("|{ascii}|"))
    }
}

/// Decide si una muestra es texto o binario: un NUL, o muchos bytes inválidos/de control, es binario.
pub fn detect(sample: &[u8]) -> ViewKind {
    if sample.contains(&0) {
        return ViewKind::Hex;
    }
    let text = String::from_utf8_lossy(sample);
    let (mut bad, mut total) = (0usize, 0usize);
    for c in text.chars() {
        total += 1;
        let ok_control = matches!(c, '\t' | '\n' | '\r' | '\x0c' | '\x1b');
        if c == '\u{FFFD}' || (c.is_control() && !ok_control) {
            bad += 1;
        }
    }
    if total > 0 && bad * 10 > total {
        ViewKind::Hex
    } else {
        ViewKind::Text
    }
}

/// Tabs a 4 espacios y caracteres de control como `·`.
fn sanitize(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for c in line.chars() {
        match c {
            '\t' => out.push_str("    "),
            c if c.is_control() => out.push('·'),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_text() {
        assert_eq!(detect("hola mundo\ncon ñ y tildes áé\n".as_bytes()), ViewKind::Text);
        assert_eq!(detect(b""), ViewKind::Text);
    }

    #[test]
    fn detects_binary() {
        assert_eq!(detect(&[0x7f, b'E', b'L', b'F', 0, 1, 2]), ViewKind::Hex);
        let noise: Vec<u8> = (0..255u8).filter(|b| *b != 0).collect();
        assert_eq!(detect(&noise), ViewKind::Hex);
    }

    #[test]
    fn hex_row_format() {
        let v = Viewer::from_bytes("t".into(), 5, b"Hello".to_vec(), false);
        let (off, hex, ascii) = v.hex_row(0);
        assert_eq!(off, "00000000");
        assert!(hex.starts_with("48 65 6c 6c 6f "));
        assert_eq!(ascii, "|Hello|");
    }

    #[test]
    fn toggle_builds_lines() {
        let mut v = Viewer::from_bytes("b".into(), 4, vec![0, 1, 2, 3], false);
        assert_eq!(v.kind, ViewKind::Hex);
        v.toggle();
        assert_eq!(v.kind, ViewKind::Text);
        assert_eq!(v.lines().len(), 1);
    }
}
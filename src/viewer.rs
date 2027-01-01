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
/// Máximo de coincidencias que se guardan.
const MAX_MATCHES: usize = 100_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewKind {
    Text,
    Hex,
}

/// Resultado de una búsqueda. Las coincidencias no se solapan y están ordenadas.
pub struct Search {
    pub query: String,
    /// Vista en la que se buscó.
    pub kind: ViewKind,
    /// Texto: (línea, columna en caracteres). Hex: (offset en bytes, 0).
    pub matches: Vec<(usize, usize)>,
    /// Índice de la coincidencia actual.
    pub cur: usize,
    /// Largo de cada coincidencia (caracteres o bytes).
    pub len: usize,
    /// Se llegó al máximo de coincidencias guardadas.
    pub capped: bool,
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
    /// Texto que se está escribiendo en el prompt de búsqueda (`/`).
    pub input: Option<String>,
    search: Option<Search>,
    /// Mensaje de la última búsqueda fallida.
    pub search_msg: Option<String>,
    data: Vec<u8>,
    lines: Vec<String>,
    max_width: usize,
    /// Línea (texto) o fila (hex) superior visible.
    pub scroll: usize,
    pub hscroll: usize,
    /// Alto de la ventana en la última pantalla dibujada.
    pub height: Cell<usize>,
    /// Ancho útil del texto en la última pantalla dibujada.
    pub width: Cell<usize>,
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
            input: None,
            search: None,
            search_msg: None,
            data,
            lines: Vec::new(),
            max_width: 0,
            scroll: 0,
            hscroll: 0,
            height: Cell::new(20),
            width: Cell::new(80),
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
        self.search = None;
        self.input = None;
        self.search_msg = None;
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

    /// `g`: alterna entre el inicio y el final del archivo.
    pub fn toggle_edge(&mut self) {
        if self.scroll == 0 {
            self.bottom();
        } else {
            self.top();
        }
    }

    // ---- Búsqueda ----

    pub fn search(&self) -> Option<&Search> {
        self.search.as_ref()
    }

    pub fn start_search(&mut self) {
        self.input = Some(String::new());
        self.search_msg = None;
    }

    pub fn input_char(&mut self, c: char) {
        if let Some(buf) = self.input.as_mut() {
            buf.push(c);
        }
    }

    pub fn input_backspace(&mut self) {
        if let Some(buf) = self.input.as_mut() {
            buf.pop();
        }
    }

    pub fn cancel_input(&mut self) {
        self.input = None;
    }

    /// Ejecuta la búsqueda con lo escrito. Texto en la vista de texto; bytes en la hex
    /// (hex como `de ad be ef`, o `"texto"` entre comillas). Vacío limpia la búsqueda.
    pub fn submit_search(&mut self) {
        let Some(q) = self.input.take() else { return };
        self.search_msg = None;
        if q.trim().is_empty() {
            self.search = None;
            return;
        }
        let (len, matches, capped) = match self.kind {
            ViewKind::Text => {
                let (m, c) = find_text(&self.lines, &q);
                (q.chars().count(), m, c)
            }
            ViewKind::Hex => match parse_bytes_query(&q) {
                Some(needle) => {
                    let (offs, c) = find_bytes(&self.data, &needle);
                    (needle.len(), offs.into_iter().map(|o| (o, 0)).collect(), c)
                }
                None => {
                    self.search = None;
                    self.search_msg =
                        Some(format!("Bytes inválidos: '{q}' (usá hex: de ad be ef, o \"texto\")"));
                    return;
                }
            },
        };
        if matches.is_empty() {
            self.search = None;
            self.search_msg = Some(format!("Sin coincidencias para '{q}'"));
            return;
        }
        // Primera coincidencia a partir de la fila superior visible (o la primera del archivo).
        let top = self.window().0;
        let cur = matches
            .iter()
            .position(|&(a, _)| match self.kind {
                ViewKind::Text => a >= top,
                ViewKind::Hex => a / HEX_COLS >= top,
            })
            .unwrap_or(0);
        self.search = Some(Search {
            query: q,
            kind: self.kind,
            matches,
            cur,
            len,
            capped,
        });
        self.reveal_current();
    }

    /// `n` / `N`: siguiente o anterior coincidencia (circular).
    pub fn next_match(&mut self, dir: isize) {
        if let Some(s) = self.search.as_mut() {
            let n = s.matches.len();
            s.cur = if dir >= 0 { (s.cur + 1) % n } else { (s.cur + n - 1) % n };
            self.reveal_current();
        }
    }

    /// Lleva la coincidencia actual a la pantalla.
    fn reveal_current(&mut self) {
        let Some(s) = self.search.as_ref() else { return };
        let (a, b) = s.matches[s.cur];
        let (row, col, len) = match s.kind {
            ViewKind::Text => (a, b, s.len),
            ViewKind::Hex => (a / HEX_COLS, 0, 0),
        };
        let (top, end) = self.window();
        if row < top || row >= end {
            let h = self.height.get().max(1);
            self.scroll = row.saturating_sub(h / 3).min(self.max_scroll());
        }
        if s.kind == ViewKind::Text {
            let w = self.width.get().max(1);
            if col < self.hscroll || col + len > self.hscroll + w {
                self.hscroll = col.saturating_sub(w / 4);
            }
        }
    }

    /// Coincidencias de una línea de texto: (columna, largo, es la actual).
    pub fn line_matches(&self, line: usize) -> Vec<(usize, usize, bool)> {
        let Some(s) = self.search.as_ref().filter(|s| s.kind == ViewKind::Text) else {
            return Vec::new();
        };
        let start = s.matches.partition_point(|&(l, _)| l < line);
        s.matches[start..]
            .iter()
            .enumerate()
            .take_while(|(_, m)| m.0 == line)
            .map(|(i, m)| (m.1, s.len, start + i == s.cur))
            .collect()
    }

    /// Coincidencias hex que tocan los bytes `[from, to)`: (offset, largo, es la actual).
    pub fn byte_matches(&self, from: usize, to: usize) -> Vec<(usize, usize, bool)> {
        let Some(s) = self.search.as_ref().filter(|s| s.kind == ViewKind::Hex) else {
            return Vec::new();
        };
        let first = s.matches.partition_point(|&(o, _)| o + s.len <= from);
        s.matches[first..]
            .iter()
            .enumerate()
            .take_while(|(_, m)| m.0 < to)
            .map(|(i, m)| (m.0, s.len, first + i == s.cur))
            .collect()
    }

    /// Bytes de una fila hexadecimal.
    pub fn row_bytes(&self, row: usize) -> &[u8] {
        let start = (row * HEX_COLS).min(self.data.len());
        &self.data[start..(start + HEX_COLS).min(self.data.len())]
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

/// Busca `query` en las líneas (sin distinguir mayúsculas, salvo que la consulta tenga alguna).
/// Devuelve (línea, columna) de cada coincidencia, sin solaparse.
fn find_text(lines: &[String], query: &str) -> (Vec<(usize, usize)>, bool) {
    let case_sensitive = query.chars().any(|c| c.is_uppercase());
    let fold = |c: char| {
        if case_sensitive {
            c
        } else {
            c.to_lowercase().next().unwrap_or(c)
        }
    };
    let q: Vec<char> = query.chars().map(fold).collect();
    let mut out = Vec::new();
    for (li, line) in lines.iter().enumerate() {
        let cs: Vec<char> = line.chars().map(fold).collect();
        let mut i = 0;
        while i + q.len() <= cs.len() {
            if cs[i..i + q.len()] == q[..] {
                out.push((li, i));
                if out.len() >= MAX_MATCHES {
                    return (out, true);
                }
                i += q.len();
            } else {
                i += 1;
            }
        }
    }
    (out, false)
}

/// Busca `needle` en `data`; devuelve los offsets, sin solaparse.
fn find_bytes(data: &[u8], needle: &[u8]) -> (Vec<usize>, bool) {
    let n = needle.len();
    let mut out = Vec::new();
    if n == 0 {
        return (out, false);
    }
    let mut i = 0;
    while i + n <= data.len() {
        if data[i] == needle[0] && &data[i..i + n] == needle {
            out.push(i);
            if out.len() >= MAX_MATCHES {
                return (out, true);
            }
            i += n;
        } else {
            i += 1;
        }
    }
    (out, false)
}

/// Interpreta la consulta de la vista hex: `"texto"` (bytes UTF-8) o bytes en hexadecimal
/// (`de ad be ef`, `0xDEADBEEF`, `deadbeef`).
fn parse_bytes_query(q: &str) -> Option<Vec<u8>> {
    let q = q.trim();
    if let Some(rest) = q.strip_prefix('"') {
        let text = rest.strip_suffix('"').unwrap_or(rest);
        return (!text.is_empty()).then(|| text.as_bytes().to_vec());
    }
    let digits: String = q
        .split(|c: char| c.is_whitespace() || c == ',')
        .map(|t| t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t))
        .collect();
    if digits.is_empty()
        || !digits.len().is_multiple_of(2)
        || !digits.chars().all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }
    (0..digits.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&digits[i..i + 2], 16).ok())
        .collect()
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

    fn search(v: &mut Viewer, q: &str) {
        v.start_search();
        for c in q.chars() {
            v.input_char(c);
        }
        v.submit_search();
    }

    #[test]
    fn g_toggles_top_and_bottom() {
        let text: String = (0..100).map(|i| format!("l{i}\n")).collect();
        let mut v = Viewer::from_bytes("t".into(), text.len() as u64, text.into_bytes(), false);
        v.height.set(10);
        assert_eq!(v.scroll, 0);
        v.toggle_edge();
        assert_eq!(v.scroll, 90);
        v.toggle_edge();
        assert_eq!(v.scroll, 0);
        v.scroll_by(5);
        v.toggle_edge();
        assert_eq!(v.scroll, 0, "desde el medio, g va al inicio");
    }

    #[test]
    fn text_search_smart_case_and_navigation() {
        let data = b"foo\nbar Foo foo\nBAZ\n".to_vec();
        let mut v = Viewer::from_bytes("t".into(), data.len() as u64, data, false);
        search(&mut v, "foo"); // minúsculas: sin distinguir mayúsculas
        let s = v.search().unwrap();
        assert_eq!(s.matches, vec![(0, 0), (1, 4), (1, 8)]);
        v.next_match(1);
        assert_eq!(v.search().unwrap().cur, 1);
        v.next_match(-1);
        v.next_match(-1);
        assert_eq!(v.search().unwrap().cur, 2, "circular hacia atrás");
        search(&mut v, "Foo"); // con mayúscula: distingue
        assert_eq!(v.search().unwrap().matches, vec![(1, 4)]);
        search(&mut v, "nada");
        assert!(v.search().is_none() && v.search_msg.is_some());
        search(&mut v, "");
        assert!(v.search().is_none());
    }

    #[test]
    fn byte_search_hex_and_quoted() {
        let data = vec![0, 0xde, 0xad, 0xbe, 0xef, 0, b'h', b'i', 0xde, 0xad];
        let mut v = Viewer::from_bytes("b".into(), data.len() as u64, data, false);
        assert_eq!(v.kind, ViewKind::Hex);
        search(&mut v, "de ad");
        assert_eq!(v.search().unwrap().matches, vec![(1, 0), (8, 0)]);
        assert_eq!(v.byte_matches(0, 16).len(), 2);
        search(&mut v, "0xDEADBEEF");
        assert_eq!(v.search().unwrap().matches, vec![(1, 0)]);
        search(&mut v, "\"hi\"");
        assert_eq!(v.search().unwrap().matches, vec![(6, 0)]);
        search(&mut v, "xyz");
        assert!(v.search().is_none());
        assert!(v.search_msg.as_deref().unwrap().contains("inválidos"));
        search(&mut v, "abc"); // impar
        assert!(v.search().is_none());
    }

    #[test]
    fn toggling_view_clears_search() {
        let mut v = Viewer::from_bytes("t".into(), 7, b"hola ho".to_vec(), false);
        search(&mut v, "ho");
        assert!(v.search().is_some());
        v.toggle();
        assert!(v.search().is_none());
    }
}
use std::fs;
use std::io;
use std::path::PathBuf;

/// Eine Zeile der Alias-Datei: entweder ein alias-Eintrag oder alles
/// andere (Kommentare, Blankzeilen, andere Befehle) - wird 1:1 erhalten.
#[derive(Clone)]
pub enum Line {
    Alias { name: String, value: String },
    Raw(String),
}

pub struct ZshFile {
    pub path: PathBuf,
    pub lines: Vec<Line>,
}

impl ZshFile {
    pub fn load() -> Self {
        let path = Self::default_path();
        let content = fs::read_to_string(&path).unwrap_or_default();
        let lines = content.lines().map(parse_line).collect();
        Self { path, lines }
    }

    fn default_path() -> PathBuf {
        if let Some(home) = std::env::var_os("HOME") {
            PathBuf::from(home).join(".zsh_aliases")
        } else {
            PathBuf::from(".zsh_aliases")
        }
    }

    /// Alle Alias-Zeilen als (Zeilenindex, Name, Wert) in Dateireihenfolge.
    pub fn alias_list(&self) -> Vec<(usize, String, String)> {
        self.lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| match l {
                Line::Alias { name, value } => Some((i, name.clone(), value.clone())),
                Line::Raw(_) => None,
            })
            .collect()
    }

    /// Wert eines Alias anhand des Namens holen.
    pub fn get(&self, name: &str) -> Option<String> {
        self.lines.iter().find_map(|l| match l {
            Line::Alias { name: n, value } if n == name => Some(value.clone()),
            _ => None,
        })
    }

    /// Wert einer Alias-Zeile anhand des Zeilenindex holen.
    pub fn get_by_line(&self, idx: usize) -> Option<String> {
        match self.lines.get(idx) {
            Some(Line::Alias { value, .. }) => Some(value.clone()),
            _ => None,
        }
    }

    /// Alias anlegen oder Wert aktualisieren (Name eindeutig).
    pub fn set(&mut self, name: &str, value: &str) {
        for l in &mut self.lines {
            if let Line::Alias { name: n, value: v } = l {
                if n == name {
                    *v = value.to_string();
                    return;
                }
            }
        }
        // Am Ende einfuegen, aber vor nachfolgende Leerzeilen:
        let insert_at = self
            .lines
            .iter()
            .rposition(|l| !matches!(l, Line::Raw(r) if r.trim().is_empty()))
            .map(|i| i + 1)
            .unwrap_or(0);
        self.lines.insert(
            insert_at,
            Line::Alias { name: name.to_string(), value: value.to_string() },
        );
    }

    /// Komplette Zeile (anhand Zeilenindex) entfernen.
    pub fn remove_line(&mut self, idx: usize) {
        if idx < self.lines.len() {
            self.lines.remove(idx);
        }
    }

    pub fn save(&self) -> io::Result<()> {
        let mut out = String::new();
        for l in &self.lines {
            match l {
                Line::Alias { name, value } => {
                    out.push_str(&format!("alias {}={}\n", name, quote(value)));
                }
                Line::Raw(r) => {
                    out.push_str(r);
                    out.push('\n');
                }
            }
        }
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(&self.path, out)
    }

    /// Sicherstellen, dass ~/.zshrc die Alias-Datei laedt.
    /// Gibt true zurueck, wenn ein Source-Block angehaengt wurde.
    pub fn ensure_sourced(&self) -> io::Result<bool> {
        let home = match std::env::var_os("HOME") {
            Some(h) => PathBuf::from(h),
            None => return Ok(false),
        };
        let zshrc = home.join(".zshrc");
        let content = fs::read_to_string(&zshrc).unwrap_or_default();
        if content.contains("zsh_aliases") {
            return Ok(false);
        }
        // Einmaliges Backup der .zshrc, bevor wir sie aendern.
        let bak = zshrc.with_file_name(".zshrc.bak-bcmd");
        if !bak.exists() && zshrc.exists() {
            let _ = fs::copy(&zshrc, &bak);
        }
        let mut content = content;
        if !content.is_empty() && !content.ends_with('\n') {
            content.push('\n');
        }
        content.push_str(
            "\n# bcmd: Aliases aus der Alias-Datei laden\n[ -f \"$HOME/.zsh_aliases\" ] && source \"$HOME/.zsh_aliases\"\n",
        );
        fs::write(&zshrc, content)?;
        Ok(true)
    }
}

/// Prueft, ob ein Alias-Name fuer die Datei geeignet ist.
pub fn valid_alias_name(name: &str) -> bool {
    !name.is_empty()
        && !name.chars().any(|c| {
            c.is_whitespace()
                || matches!(c, '\'' | '"' | '=' | ';' | '|' | '&' | '$' | '`' | '(' | ')' | '<' | '>' | '\\')
        })
}

fn parse_line(raw: &str) -> Line {
    let trimmed = raw.trim_start();
    if let Some(rest) = trimmed.strip_prefix("alias") {
        if rest.starts_with(' ') || rest.starts_with('\t') {
            let rest = rest.trim_start();
            if let Some(eq) = rest.find('=') {
                let name = rest[..eq].trim();
                if valid_alias_name(name) {
                    let value = unquote(rest[eq + 1..].trim());
                    return Line::Alias { name: name.to_string(), value };
                }
            }
        }
    }
    Line::Raw(raw.to_string())
}

fn unquote(v: &str) -> String {
    if v.len() >= 2 {
        let bytes = v.as_bytes();
        if (bytes[0] == b'\'' && bytes[v.len() - 1] == b'\'')
            || (bytes[0] == b'"' && bytes[v.len() - 1] == b'"')
        {
            return v[1..v.len() - 1].to_string();
        }
    }
    v.to_string()
}

fn quote(value: &str) -> String {
    if value.contains('\'') {
        format!("'{}'", value.replace('\'', "'\\''"))
    } else {
        format!("'{}'", value)
    }
}

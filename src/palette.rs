//! Palette ANSI résolue pour l'export SVG (snapshots).
//!
//! En live, le TUI n'utilise que `Color::Reset` et `Color::Indexed(0..=15)` :
//! le terminal applique lui-même son thème. Pour les captures headless, on
//! relit le `colors.toml` du thème Omarchy (courant par défaut, ou `--palette <nom>`)
//! et on applique le même mapping que `kitty.conf` :
//!   color0 = background, 1 red, 2 green, 3 yellow, 4 blue, 5 magenta, 6 cyan,
//!   7 foreground, 8 muted, 9..15 = bright_*.
use ratatui::style::Color;
use std::collections::HashMap;
use std::path::PathBuf;

pub type Rgb = (u8, u8, u8);

#[derive(Clone)]
pub struct Palette {
    pub name: String,
    pub bg: Rgb,
    pub fg: Rgb,
    pub ansi: [Rgb; 16],
}

fn parse_hex(s: &str) -> Option<Rgb> {
    let s = s.trim().trim_matches('"').trim_start_matches('#').trim();
    if s.len() != 6 {
        return None;
    }
    Some((
        u8::from_str_radix(&s[0..2], 16).ok()?,
        u8::from_str_radix(&s[2..4], 16).ok()?,
        u8::from_str_radix(&s[4..6], 16).ok()?,
    ))
}

fn parse_colors_toml(text: &str) -> HashMap<String, Rgb> {
    let mut map = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') || !line.contains('=') {
            continue;
        }
        let (k, v) = line.split_once('=').unwrap();
        let key = k.trim().to_string();
        if let Some(rgb) = parse_hex(v) {
            map.insert(key, rgb);
        }
    }
    map
}

fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

/// Nom du thème Omarchy courant (fichier state/current/theme.name).
pub fn current_theme_name() -> Option<String> {
    let p = PathBuf::from(format!(
        "{}/.local/state/omarchy/current/theme.name",
        home()
    ));
    let s = std::fs::read_to_string(p).ok()?;
    let n = s.trim().to_string();
    if n.is_empty() { None } else { Some(n) }
}

impl Palette {
    /// Charge la palette du thème demandé (ou du thème courant).
    pub fn load(name: Option<&str>) -> Self {
        let current = current_theme_name();
        let chosen = name
            .map(|s| s.to_string())
            .or_else(|| current.clone())
            .unwrap_or_else(|| "gruvbox".to_string());

        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(n) = name {
            // --palette explicite : on privilégie le thème nommé
            candidates.push(PathBuf::from(format!(
                "/usr/share/omarchy/themes/{n}/colors.toml"
            )));
            candidates.push(PathBuf::from(format!(
                "{}/.config/omarchy/themes/{n}/colors.toml",
                home()
            )));
            candidates.push(PathBuf::from(format!(
                "{}/.local/state/omarchy/current/theme/colors.toml",
                home()
            )));
        } else {
            // thème courant : le dossier "current" est le plus fiable
            candidates.push(PathBuf::from(format!(
                "{}/.local/state/omarchy/current/theme/colors.toml",
                home()
            )));
            candidates.push(PathBuf::from(format!(
                "/usr/share/omarchy/themes/{chosen}/colors.toml"
            )));
            if let Some(c) = &current {
                candidates.push(PathBuf::from(format!(
                    "/usr/share/omarchy/themes/{c}/colors.toml"
                )));
            }
        }

        for path in &candidates {
            if let Ok(text) = std::fs::read_to_string(path) {
                let map = parse_colors_toml(&text);
                if !map.is_empty() {
                    return Self::from_map(chosen, map);
                }
            }
        }
        // Dernier recours : gruvbox en dur (pour ne pas planter sans Omarchy)
        Self::from_map("fallback".into(), parse_colors_toml(FALLBACK))
    }

    fn from_map(name: String, map: HashMap<String, Rgb>) -> Self {
        let fbk: Rgb = (0x28, 0x28, 0x28);
        let ffg: Rgb = (0xeb, 0xdb, 0xb2);
        let get = |k: &str, fb: Rgb| -> Rgb { map.get(k).copied().unwrap_or(fb) };
        let bg = get("background", fbk);
        let fg = get("foreground", ffg);
        let red = get("red", (0xcc, 0x24, 0x1d));
        let green = get("green", (0x98, 0x97, 0x1a));
        let yellow = get("yellow", (0xd7, 0x99, 0x21));
        let blue = get("blue", (0x45, 0x85, 0x88));
        let magenta = get("magenta", (0xb1, 0x62, 0x86));
        let cyan = get("cyan", (0x68, 0x9d, 0x6a));
        let muted = map.get("muted").copied().unwrap_or((0x7c, 0x6f, 0x64));
        let ansi = [
            bg,
            red,
            green,
            yellow,
            blue,
            magenta,
            cyan,
            fg,
            muted,
            map.get("bright_red").copied().unwrap_or(red),
            map.get("bright_green").copied().unwrap_or(green),
            map.get("bright_yellow").copied().unwrap_or(yellow),
            map.get("bright_blue").copied().unwrap_or(blue),
            map.get("bright_magenta").copied().unwrap_or(magenta),
            map.get("bright_cyan").copied().unwrap_or(cyan),
            map.get("bright_foreground").copied().unwrap_or(fg),
        ];
        Self { name, bg, fg, ansi }
    }

    /// Traduit une couleur ratatui (Reset / Indexed / Rgb / nommée) en RGB.
    pub fn resolve(&self, c: Color, default: Rgb) -> Rgb {
        match c {
            Color::Reset => default,
            Color::Rgb(r, g, b) => (r, g, b),
            Color::Indexed(i) => {
                if (i as usize) < 16 {
                    self.ansi[i as usize]
                } else {
                    // approximation xterm 256 basique
                    let i = i as usize;
                    if i >= 232 {
                        let v = (8 + (i - 232) * 10) as u8;
                        (v, v, v)
                    } else {
                        default
                    }
                }
            }
            Color::Black => self.ansi[0],
            Color::Red => self.ansi[1],
            Color::Green => self.ansi[2],
            Color::Yellow => self.ansi[3],
            Color::Blue => self.ansi[4],
            Color::Magenta => self.ansi[5],
            Color::Cyan => self.ansi[6],
            Color::Gray => self.ansi[7],
            Color::DarkGray => self.ansi[8],
            Color::LightRed => self.ansi[9],
            Color::LightGreen => self.ansi[10],
            Color::LightYellow => self.ansi[11],
            Color::LightBlue => self.ansi[12],
            Color::LightMagenta => self.ansi[13],
            Color::LightCyan => self.ansi[14],
            Color::White => self.ansi[15],
        }
    }
}

pub fn hex(rgb: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb.0, rgb.1, rgb.2)
}

const FALLBACK: &str = r##"
background = "#282828"
foreground = "#ebdbb2"
red = "#cc241d"
green = "#98971a"
yellow = "#d79921"
blue = "#458588"
magenta = "#b16286"
cyan = "#689d6a"
muted = "#7c6f64"
bright_red = "#fb4934"
bright_green = "#b8bb26"
bright_yellow = "#fabd2f"
bright_blue = "#83a598"
bright_magenta = "#d3869b"
bright_cyan = "#8ec07c"
bright_foreground = "#fbf1c7"
"##;

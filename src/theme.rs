//! Thème 100 % ANSI : suit automatiquement le thème du terminal (Omarchy).
//!
//! Aucune couleur RGB en dur : uniquement `Color::Reset` (fond / texte par
//! défaut du terminal) et `Color::Indexed(0..=15)` (palette ANSI, que le
//! terminal remappe selon le thème courant). Mapping Omarchy (kitty.conf) :
//!   0 = background, 1 red, 2 green, 3 yellow, 4 blue, 5 magenta, 6 cyan,
//!   7 = foreground, 8 = muted, 9..15 = bright_*.
//!
//! Les animations sont "quantifiées" sur la palette (pas de lerp RGB possible
//! avec des indices ANSI) : on cycle dans l'échelle de couleurs du terminal.
use ratatui::style::{Color, Style};

#[derive(Clone, Copy)]
pub struct Theme {
    /// Fond : Reset = fond par défaut du terminal.
    pub bg: Color,
    /// Texte posé sur un aplat de couleur (chip) : couleur de fond du thème.
    pub on_accent: Color,
    /// Fond de cartouche (Indexed 0 = couleur de fond ANSI).
    pub surface1: Color,
    /// Fond de code inline / cases vides (Indexed 8 = muted).
    pub surface2: Color,
    pub border: Color,
    pub text: Color,
    pub subtext0: Color,
    pub subtext1: Color,
    pub overlay0: Color,
    pub red: Color,
    pub orange: Color,
    pub yellow: Color,
    pub green: Color,
    pub aqua: Color,
    pub blue: Color,
    pub purple: Color,
    /// Texte des messages utilisateur : blanc franc (bright foreground).
    pub white: Color,
    /// Texte des messages informatifs : blanc gris pâle (foreground).
    pub pale_gray: Color,
    /// Échelle de couleurs (palette ANSI) pour gradients & animations.
    pub scale: [Color; 8],
}

impl Theme {
    pub const fn terminal() -> Self {
        Self {
            bg: Color::Reset,
            on_accent: Color::Indexed(0),
            surface1: Color::Indexed(0),
            surface2: Color::Indexed(8),
            border: Color::Indexed(8),
            text: Color::Reset,
            subtext0: Color::Indexed(7),
            subtext1: Color::Indexed(7),
            overlay0: Color::Indexed(8),
            red: Color::Indexed(1),
            orange: Color::Indexed(9),
            yellow: Color::Indexed(3),
            green: Color::Indexed(2),
            aqua: Color::Indexed(6),
            blue: Color::Indexed(4),
            purple: Color::Indexed(5),
            white: Color::Indexed(15),
            pale_gray: Color::Indexed(7),
            scale: [
                Color::Indexed(6),  // cyan
                Color::Indexed(2),  // green
                Color::Indexed(3),  // yellow
                Color::Indexed(9),  // bright red (orange-ish)
                Color::Indexed(1),  // red
                Color::Indexed(5),  // magenta
                Color::Indexed(13), // bright magenta
                Color::Indexed(14), // bright cyan
            ],
        }
    }

    /// Échantillonne l'échelle (discrète : un pas = une couleur de la palette ANSI).
    pub fn scale_at(&self, t: f32) -> Color {
        let n = self.scale.len();
        let idx = ((t.rem_euclid(1.0) * n as f32) as usize).min(n - 1);
        self.scale[idx]
    }

    /// Fait défiler l'échelle dans le temps (bordure de header, hélice…).
    pub fn rainbow(&self, tick: u64, period: f32) -> Color {
        self.scale_at(tick as f32 / period.max(1.0))
    }

    pub fn base_style(&self) -> Style {
        Style::default().fg(self.text).bg(self.bg)
    }
}

/// Cycle entre plusieurs couleurs de la palette (remplace l'ancien pulse RGB :
/// pas de fondu continu possible en ANSI, on change de couleur par paliers).
pub fn cycle(colors: &[Color], tick: u64, period: f32) -> Color {
    if colors.is_empty() {
        return Color::Reset;
    }
    let phase = (tick as f32 / period.max(1.0)).rem_euclid(1.0);
    let idx = ((phase * colors.len() as f32) as usize).min(colors.len() - 1);
    colors[idx]
}

//! Palette "gruvbox_dark", reprise du thème SuperSeedr de l'utilisateur
//! (~/.config/jagalite.superseedr/themes/templates/gruvbox_dark.toml).
use ratatui::style::{Color, Style};

#[derive(Clone, Copy)]
pub struct Theme {
    pub bg: Color,
    pub surface1: Color,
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
    /// Échelle de couleurs utilisée pour les gradients animés (comme [scale] de SuperSeedr).
    pub scale: [Color; 8],
}

impl Theme {
    pub const fn gruvbox_dark() -> Self {
        Self {
            bg: Color::Rgb(0x28, 0x28, 0x28),
            surface1: Color::Rgb(0x32, 0x30, 0x2f),
            surface2: Color::Rgb(0x42, 0x3d, 0x3a),
            border: Color::Rgb(0x61, 0x58, 0x4e),
            text: Color::Rgb(0xeb, 0xdb, 0xb2),
            subtext0: Color::Rgb(0xa8, 0x99, 0x84),
            subtext1: Color::Rgb(0xd5, 0xc4, 0xa1),
            overlay0: Color::Rgb(0x7c, 0x6f, 0x64),
            red: Color::Rgb(0xfb, 0x49, 0x34),
            orange: Color::Rgb(0xfe, 0x80, 0x19),
            yellow: Color::Rgb(0xfa, 0xbd, 0x2f),
            green: Color::Rgb(0xb8, 0xbb, 0x26),
            aqua: Color::Rgb(0x83, 0xa5, 0x98),
            blue: Color::Rgb(0x45, 0x85, 0x88),
            purple: Color::Rgb(0xd3, 0x86, 0x9b),
            scale: [
                Color::Rgb(0x83, 0xa5, 0x98),
                Color::Rgb(0xb8, 0xbb, 0x26),
                Color::Rgb(0xfa, 0xbd, 0x2f),
                Color::Rgb(0xfe, 0x80, 0x19),
                Color::Rgb(0xfb, 0x49, 0x34),
                Color::Rgb(0xcc, 0x24, 0x1d),
                Color::Rgb(0xd3, 0x86, 0x9b),
                Color::Rgb(0xd6, 0x5d, 0x0e),
            ],
        }
    }

    /// Échantillonne l'échelle de couleurs (t dans [0,1], boucle).
    pub fn scale_at(&self, t: f32) -> Color {
        let n = self.scale.len() as f32;
        let x = t.rem_euclid(1.0) * (n - 1.0);
        let i = x.floor() as usize;
        let f = x - i as f32;
        lerp(self.scale[i], self.scale[(i + 1) % self.scale.len()], f)
    }

    pub fn base_style(&self) -> Style {
        Style::default().fg(self.text).bg(self.bg)
    }
}

pub fn rgb(c: Color) -> (u8, u8, u8) {
    match c {
        Color::Rgb(r, g, b) => (r, g, b),
        Color::Black => (0, 0, 0),
        Color::Red => (205, 49, 49),
        Color::Green => (13, 188, 121),
        Color::Yellow => (229, 229, 16),
        Color::Blue => (36, 114, 200),
        Color::Magenta => (188, 63, 188),
        Color::Cyan => (17, 168, 205),
        Color::Gray => (229, 229, 229),
        Color::DarkGray => (102, 102, 102),
        Color::LightRed => (241, 76, 76),
        Color::LightGreen => (35, 209, 139),
        Color::LightYellow => (245, 245, 67),
        Color::LightBlue => (59, 142, 234),
        Color::LightMagenta => (214, 112, 214),
        Color::LightCyan => (41, 184, 219),
        Color::White => (255, 255, 255),
        _ => (235, 219, 178),
    }
}

pub fn lerp(a: Color, b: Color, t: f32) -> Color {
    let (ar, ag, ab) = rgb(a);
    let (br, bg, bb) = rgb(b);
    let t = t.clamp(0.0, 1.0);
    Color::Rgb(
        (ar as f32 + (br as f32 - ar as f32) * t) as u8,
        (ag as f32 + (bg as f32 - ag as f32) * t) as u8,
        (ab as f32 + (bb as f32 - ab as f32) * t) as u8,
    )
}

/// Couleur qui pulse sinusoïdalement entre `a` et `b`.
pub fn pulse(a: Color, b: Color, tick: u64, period: f32) -> Color {
    let phase = (tick as f32) * std::f32::consts::TAU / period;
    lerp(a, b, phase.sin() * 0.5 + 0.5)
}

pub fn hex(c: Color) -> String {
    let (r, g, b) = rgb(c);
    format!("#{r:02x}{g:02x}{b:02x}")
}

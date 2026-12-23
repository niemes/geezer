//! Export d'un Buffer ratatui en SVG (captures headless via TestBackend).
//! Les couleurs ANSI (Reset / Indexed) sont résolues avec la palette du thème
//! Omarchy (voir palette.rs) pour refléter ce que le terminal affichera.
use ratatui::buffer::Buffer;
use ratatui::style::Modifier;

use crate::palette::{Palette, hex};

const CW: u16 = 10; // largeur cellule px
const CH: u16 = 20; // hauteur cellule px
const PAD: u16 = 16;

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn buffer_to_svg(buf: &Buffer, pal: &Palette) -> String {
    let area = *buf.area();
    let cols = area.width;
    let rows = area.height;
    let width = PAD * 2 + cols * CW;
    let height = PAD * 2 + rows * CH;
    let base_bg = hex(pal.bg);
    let base_fg = hex(pal.fg);

    let mut s = String::new();
    s.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" viewBox=\"0 0 {width} {height}\">\n"
    ));
    s.push_str("<style>text { font-family: 'JetBrainsMono Nerd Font', 'DejaVu Sans Mono', monospace; font-size: 16px; white-space: pre; }</style>\n");
    s.push_str(&format!(
        "<rect x=\"0\" y=\"0\" width=\"{width}\" height=\"{height}\" rx=\"14\" fill=\"{base_bg}\"/>\n"
    ));
    s.push_str(&format!(
        "<rect x=\"{PAD}\" y=\"{PAD}\" width=\"{}\" height=\"{}\" fill=\"{base_bg}\"/>\n",
        cols * CW,
        rows * CH
    ));

    // 1. fonds colorés (uniquement quand ils diffèrent du fond du terminal)
    for y in 0..rows {
        for x in 0..cols {
            let cell = &buf[(x, y)];
            let cell_bg = pal.resolve(cell.bg, pal.bg);
            if cell_bg != pal.bg {
                s.push_str(&format!(
                    "<rect x=\"{}\" y=\"{}\" width=\"{CW}\" height=\"{CH}\" fill=\"{}\"/>\n",
                    PAD + x * CW,
                    PAD + y * CH,
                    hex(cell_bg)
                ));
            }
        }
    }

    // 2. texte
    for y in 0..rows {
        for x in 0..cols {
            let cell = &buf[(x, y)];
            let sym = cell.symbol();
            if sym.is_empty() || sym == " " || sym == "\u{0}" {
                continue;
            }
            let mut color = pal.resolve(cell.fg, pal.fg);
            let mut bgc = pal.resolve(cell.bg, pal.bg);
            if cell.modifier.contains(Modifier::REVERSED) {
                std::mem::swap(&mut color, &mut bgc);
            }
            let weight = if cell.modifier.contains(Modifier::BOLD) { "bold" } else { "normal" };
            let italic = if cell.modifier.contains(Modifier::ITALIC) { "italic" } else { "normal" };
            let fill = hex(color);
            let tx = PAD + x * CW;
            let ty = PAD + y * CH + 15;
            s.push_str(&format!(
                "<text x=\"{tx}\" y=\"{ty}\" fill=\"{fill}\" font-weight=\"{weight}\" font-style=\"{italic}\">{}</text>\n",
                xml_escape(sym)
            ));
        }
    }

    s.push_str("</svg>\n");
    s
}

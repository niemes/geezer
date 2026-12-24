//! Rendu ratatui du POC : sidebar | transcript | colonne header/activité/débit + input + footer.
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph, Sparkline};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::acp::FileChange;
use crate::app::{
    Accent, App, DotStyle, Msg, PickerKind, ProcTarget, Role, SubAgentStatus, ToolInfo, ToolStatus,
    truncate,
};
use crate::theme::Theme;

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// Logo ASCII de l'écran d'accueil : oie à corne de licorne (48 × 24,
/// demi-blocs), silhouette fidèle au logo, colorisée en dégradé ANSI.
const WELCOME_LOGO: [&str; 24] = [
    "  █▄",
    " ████▄",
    " ██████▄",
    "  ▀██████▄                            ▄▄██",
    "███▄███████▄▄                      ▄████▀",
    "██████████████▄                  ▄██████",
    "▀▀▀██████████████▄              ██████▀",
    " ▄▄▄▄██████████████           ▄█████▀",
    " ▀██████████████████▄      ▄▄████▀",
    "  ███████████████████▄   ▄█████▀",
    "     ▄▄███████████████████████",
    "    ▀███████████████████████▀",
    "      ▀██████▀▀▄████████████",
    "        ▀██▀ ▄███████████████▄▄",
    "           ▄████████████████████▄▄",
    "         ▄█████████████████████████▄",
    "        ████████████████████████████▄",
    "       ███████████████████████████████",
    "      █████████████████████████████████▄",
    "     ▄██████████▀   ▀████████████████████▄",
    "    ▄███████▀▀        ▀████▀███████████████▄",
    "    ███▀▀               ▀█▀ █████▀███████████▄",
    "                            █████ ▀████▄▀██████▄",
    "                               ▀▀  █████  ▀▀▀▀",
];

const SLASH_SUGGESTIONS: [(&str, &str); 6] = [
    ("/help", "Show help"),
    ("/mode", "Tool approval mode"),
    ("/t dark", "Toggle the theme"),
    ("/compact", "Compact the context"),
    ("/clear", "Clear the conversation"),
    ("/quit", "Quit"),
];

fn spinner(tick: u64) -> &'static str {
    SPINNER[((tick / 2) % SPINNER.len() as u64) as usize]
}

fn accent(th: &Theme, a: Accent) -> Color {
    match a {
        Accent::Aqua => th.aqua,
        Accent::Yellow => th.yellow,
        Accent::Orange => th.orange,
        Accent::Green => th.green,
        Accent::Purple => th.purple,
        Accent::Red => th.red,
        Accent::Text => th.text,
        Accent::Subtext => th.subtext0,
    }
}

fn fmt_secs(ticks: u64) -> String {
    let s = ticks / 30;
    format!("{:02}:{:02}", s / 60, s % 60)
}

fn dim(c: Color) -> Style {
    Style::default().fg(c)
}

fn bold(c: Color) -> Style {
    Style::default().fg(c).add_modifier(Modifier::BOLD)
}

/// Tronque une string pour qu'elle tienne dans `w` colonnes.
fn fit(s: &str, w: usize) -> String {
    let mut out = String::new();
    let mut cur = 0usize;
    for ch in s.chars() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(1);
        if cur + cw > w {
            break;
        }
        out.push(ch);
        cur += cw;
    }
    out
}

// ---------------------------------------------------------------------------
// Markdown minimal (gras, code inline, titres, bullets) -> spans stylés
// ---------------------------------------------------------------------------

fn inline_spans(s: &str, th: &Theme, base: Style) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut cur = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let flush = |cur: &mut String, spans: &mut Vec<Span<'static>>, style: Style| {
        if !cur.is_empty() {
            spans.push(Span::styled(std::mem::take(cur), style));
        }
    };
    while i < chars.len() {
        let c = chars[i];
        if c == '`' {
            flush(&mut cur, &mut spans, base);
            let mut code = String::new();
            i += 1;
            while i < chars.len() && chars[i] != '`' {
                code.push(chars[i]);
                i += 1;
            }
            spans.push(Span::styled(
                format!(" {code} "),
                Style::default().fg(th.orange).bg(th.surface2),
            ));
            i += 1;
            continue;
        }
        if c == '*' && i + 1 < chars.len() && chars[i + 1] == '*' {
            flush(&mut cur, &mut spans, base);
            let mut text = String::new();
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '*') {
                text.push(chars[i]);
                i += 1;
            }
            spans.push(Span::styled(text, base.add_modifier(Modifier::BOLD)));
            i += 2;
            continue;
        }
        cur.push(c);
        i += 1;
    }
    flush(&mut cur, &mut spans, base);
    spans
}

fn md_line(raw: &str, th: &Theme, base: Style) -> Line<'static> {
    if let Some(rest) = raw.strip_prefix("## ").or_else(|| raw.strip_prefix("### ")) {
        let mut spans = vec![Span::styled("▍ ", bold(th.orange))];
        spans.extend(inline_spans(rest, th, bold(th.yellow)));
        return Line::from(spans);
    }
    if let Some(rest) = raw.strip_prefix("# ") {
        let mut spans = vec![Span::styled("▍ ", bold(th.orange))];
        spans.extend(inline_spans(rest, th, bold(th.yellow)));
        return Line::from(spans);
    }
    if raw.trim() == "---" || raw.trim() == "***" {
        return Line::from(Span::styled("─".repeat(8), dim(th.overlay0)));
    }
    if let Some(rest) = raw.strip_prefix("- ") {
        let mut spans = vec![Span::styled("  • ", bold(th.aqua))];
        spans.extend(inline_spans(rest, th, base));
        return Line::from(spans);
    }
    Line::from(inline_spans(raw, th, base))
}

// ---------------------------------------------------------------------------
// Wrapping (par largeur d'affichage, en conservant les styles)
// ---------------------------------------------------------------------------

fn wrap_lines(lines: Vec<Line<'static>>, width: usize) -> Vec<Line<'static>> {
    if width == 0 {
        return lines;
    }
    let mut out: Vec<Line<'static>> = Vec::new();
    for line in lines {
        let total: usize = line
            .spans
            .iter()
            .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
            .sum();
        if total <= width {
            out.push(line);
            continue;
        }
        // aplatit la ligne en (char, style) puis retourne à la ligne sur les espaces
        let mut cells: Vec<(char, Style)> = Vec::new();
        for span in line.spans {
            for ch in span.content.chars() {
                cells.push((ch, span.style));
            }
        }
        let mut pos = 0usize;
        while pos < cells.len() {
            let mut w = 0usize;
            let mut idx = pos;
            let mut last_space: Option<usize> = None;
            while idx < cells.len() {
                let cw = UnicodeWidthChar::width(cells[idx].0).unwrap_or(1).max(1);
                if w + cw > width && w > 0 {
                    break;
                }
                if cells[idx].0 == ' ' {
                    last_space = Some(idx);
                }
                w += cw;
                idx += 1;
            }
            let mut brk = idx;
            if idx < cells.len() {
                if let Some(sp) = last_space {
                    if sp > pos {
                        brk = sp;
                    }
                }
            }
            // construit les spans [pos..brk] en regroupant par style
            let mut spans: Vec<Span<'static>> = Vec::new();
            let mut buf = String::new();
            let mut cur_style: Option<Style> = None;
            for &(ch, st) in &cells[pos..brk] {
                if cur_style != Some(st) && !buf.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut buf), cur_style.unwrap()));
                }
                cur_style = Some(st);
                buf.push(ch);
            }
            if !buf.is_empty() {
                spans.push(Span::styled(buf, cur_style.unwrap()));
            }
            out.push(Line::from(spans));
            pos = brk;
            // saute les espaces en début de ligne suivante
            while pos < cells.len() && cells[pos].0 == ' ' {
                pos += 1;
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Transcript : messages + boîtes d'outils
// ---------------------------------------------------------------------------

fn box_row(mut spans: Vec<Span<'static>>, border: Color, w: usize, _th: &Theme) -> Line<'static> {
    let cw = w.saturating_sub(4);
    let mut used: usize = spans
        .iter()
        .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
        .sum();
    if used > cw {
        // tronque grossièrement le dernier span
        let extra = used - cw;
        if let Some(last) = spans.last_mut() {
            let s = last.content.as_ref();
            let cut = s.chars().count().saturating_sub(extra);
            last.content = std::borrow::Cow::Owned(s.chars().take(cut).collect());
        }
        used = cw;
    }
    let pad = cw.saturating_sub(used);
    let mut v = vec![Span::styled("│ ", dim(border))];
    v.extend(spans);
    v.push(Span::styled(" ".repeat(pad), Style::default()));
    v.push(Span::styled(" │", dim(border)));
    Line::from(v)
}

/// Diff minimal entre deux blocs (`before` → `after`) : on retire le préfixe et
/// le suffixe communs, le reste devient des lignes `-` (retirées) / `+`
/// (ajoutées), encadrées d'au plus une ligne de contexte de chaque côté.
/// Renvoie `(lignes, ajoutées, retirées)`.
fn edit_diff_rows(before: &str, after: &str) -> (Vec<(char, String)>, usize, usize) {
    let b: Vec<&str> = before.lines().collect();
    let a: Vec<&str> = after.lines().collect();
    let mut p = 0;
    while p < b.len() && p < a.len() && b[p] == a[p] {
        p += 1;
    }
    let mut s = 0;
    while s < b.len() - p && s < a.len() - p && b[b.len() - 1 - s] == a[a.len() - 1 - s] {
        s += 1;
    }
    let r0 = p;
    let r1 = b.len() - s;
    let a0 = p;
    let a1 = a.len() - s;
    let mut rows: Vec<(char, String)> = Vec::new();
    if p > 0 {
        rows.push((' ', b[p - 1].to_string()));
    }
    for l in &b[r0..r1] {
        rows.push(('-', l.to_string()));
    }
    for l in &a[a0..a1] {
        rows.push(('+', l.to_string()));
    }
    if s > 0 {
        rows.push((' ', b[r1].to_string()));
    }
    (rows, a1 - a0, r1 - r0)
}

fn diff_row_spans(tag: char, text: &str, cw: usize, th: &Theme) -> Vec<Span<'static>> {
    match tag {
        '-' => vec![
            Span::styled("  - ", dim(th.red)),
            Span::styled(fit(text, cw.saturating_sub(4)), dim(th.red)),
        ],
        '+' => vec![
            Span::styled("  + ", dim(th.green)),
            Span::styled(fit(text, cw.saturating_sub(4)), dim(th.green)),
        ],
        _ => vec![
            Span::styled("    ", Style::default()),
            Span::styled(fit(text, cw.saturating_sub(4)), dim(th.overlay0)),
        ],
    }
}

fn diff_stat_spans(added: usize, removed: usize, th: &Theme) -> Vec<Span<'static>> {
    let mut v = Vec::new();
    if added > 0 {
        v.push(Span::styled(format!("+{added}"), dim(th.green)));
    }
    if removed > 0 {
        if !v.is_empty() {
            v.push(Span::styled(" ", Style::default()));
        }
        v.push(Span::styled(format!("−{removed}"), dim(th.red)));
    }
    v
}

fn file_change_stats(f: &FileChange, th: &Theme) -> Vec<Span<'static>> {
    if f.write {
        diff_stat_spans(f.after.lines().count(), 0, th)
    } else {
        let (_, added, removed) = edit_diff_rows(&f.before, &f.after);
        diff_stat_spans(added, removed, th)
    }
}

/// Rendu d'un outil `write` / `edit` terminé : une ligne de tête façon Claude
/// Code (`✓ edit · src/ui.rs · +22 −1 · 0.4s`) puis un mini-diff, au lieu du
/// chemin + contenu brut de l'argument.
fn file_tool_done_lines(
    t: &ToolInfo,
    f: &FileChange,
    cw: usize,
    th: &Theme,
) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = Vec::new();
    let (glyph, gcol) = match t.status {
        ToolStatus::Error => ("✗", th.red),
        _ => ("✓", th.green),
    };
    let verb = if f.write { "write" } else { "edit" };
    let mut head: Vec<Span<'static>> = vec![
        Span::styled(format!(" {glyph} "), dim(gcol)),
        Span::styled(format!("{verb} · "), dim(th.subtext0)),
        Span::styled(
            truncate(&f.path, cw.saturating_sub(24)),
            Style::default().fg(th.subtext1),
        ),
    ];
    if t.status != ToolStatus::Error {
        let stats = file_change_stats(f, th);
        if !stats.is_empty() {
            head.push(Span::styled(" · ", dim(th.overlay0)));
            head.extend(stats);
        }
        if t.duration_ms > 0 {
            head.push(Span::styled(
                format!(" · {:.1}s", t.duration_ms as f32 / 1000.0),
                dim(th.subtext1),
            ));
        }
    }
    out.push(Line::from(head));

    if t.status == ToolStatus::Error {
        // la raison de l'échec (ex. bloc `before` introuvable) est utile
        for l in t.output.iter().take(3) {
            for wl in wrap_text(l, cw, 1) {
                out.push(Line::from(vec![
                    Span::styled("   ", Style::default()),
                    Span::styled(fit(&wl, cw), dim(th.red)),
                ]));
            }
        }
        return out;
    }

    if !f.write {
        let (rows, _, _) = edit_diff_rows(&f.before, &f.after);
        let max_rows = 4usize;
        let hidden = rows.len().saturating_sub(max_rows);
        for (tag, text) in rows.iter().take(max_rows) {
            let mut spans = vec![Span::styled("  ", Style::default())];
            spans.extend(diff_row_spans(*tag, text, cw, th));
            out.push(Line::from(spans));
        }
        if hidden > 0 {
            out.push(Line::from(vec![
                Span::styled("   ", Style::default()),
                Span::styled(
                    format!(
                        "… +{hidden} line{} · click or Ctrl+O to see all",
                        if hidden > 1 { "s" } else { "" }
                    ),
                    dim(th.overlay0),
                ),
            ]));
        }
    }
    out
}

fn tool_box(t: &ToolInfo, width: usize, app: &App, th: &Theme) -> Vec<Line<'static>> {
    let w = width.max(36);
    let pending = app.tool_pending_permission(&t.id);
    let active = pending || t.status == ToolStatus::Running;
    let cw = w.saturating_sub(4);

    // Outil terminé / en erreur : pas de cadre, lignes sobres.
    // Seul l'outil en cours (ou en attente de permission) garde une bordure.
    if !active {
        if let Some(f) = &t.file {
            return file_tool_done_lines(t, f, cw, th);
        }
        let mut out: Vec<Line<'static>> = Vec::new();
        let (glyph, gcol, status_txt) = match t.status {
            ToolStatus::Error => ("✗", th.red, " · error".to_string()),
            _ => (
                "✓",
                th.green,
                if t.duration_ms == 0 {
                    String::new()
                } else {
                    format!(" · {:.1}s", t.duration_ms as f32 / 1000.0)
                },
            ),
        };
        let mut head = vec![
            Span::styled(format!(" {} ", glyph), dim(gcol)),
            Span::styled(format!("{} · {}", t.ext, t.name), dim(th.subtext0)),
        ];
        if !status_txt.is_empty() {
            head.push(Span::styled(status_txt, dim(th.subtext1)));
        }
        out.push(Line::from(head));

        let cmd_lines = wrap_text(&format!("❯ {}", t.args), cw, 3);
        for cl in cmd_lines {
            out.push(Line::from(vec![
                Span::styled("   ", Style::default()),
                Span::styled(fit(&cl, cw), dim(th.aqua)),
            ]));
        }

        let max_preview = 6usize;
        let wrapped_out: Vec<String> = t
            .output
            .iter()
            .flat_map(|l| wrap_text(l, cw, usize::MAX))
            .collect();
        let hidden = wrapped_out.len().saturating_sub(max_preview);
        for line in &wrapped_out[hidden..] {
            out.push(Line::from(vec![
                Span::styled("   ", Style::default()),
                Span::styled(fit(line, cw), dim(th.subtext1)),
            ]));
        }
        if hidden > 0 {
            out.push(Line::from(vec![
                Span::styled("   ", Style::default()),
                Span::styled(
                    format!(
                        "… +{} line{} · click or Ctrl+O to see all",
                        hidden,
                        if hidden > 1 { "s" } else { "" }
                    ),
                    dim(th.overlay0),
                ),
            ]));
        }
        return out;
    }

    let (border, status_txt) = if pending {
        (th.yellow, "⏸ permission".to_string())
    } else {
        match t.status {
            ToolStatus::Running => {
                let elapsed = app.tick.saturating_sub(t.started_tick);
                let txt = if t.eta_ticks > 0 {
                    format!(
                        "{} {} · {:.0}%",
                        spinner(app.tick),
                        fmt_secs(elapsed),
                        (elapsed as f32 / t.eta_ticks as f32).min(0.995) * 100.0
                    )
                } else {
                    format!("{} {} · running", spinner(app.tick), fmt_secs(elapsed))
                };
                (th.yellow, txt)
            }
            ToolStatus::Done => (
                th.green,
                if t.duration_ms == 0 {
                    "✓".to_string()
                } else {
                    format!("✓ {:.1}s", t.duration_ms as f32 / 1000.0)
                },
            ),
            ToolStatus::Error => (th.red, "✗ error".to_string()),
        }
    };

    let title = match &t.file {
        Some(f) => format!(
            " ✎ {} · {} ",
            if f.write { "write" } else { "edit" },
            truncate(&f.path, w.saturating_sub(28))
        ),
        None => format!(" {} · {} ", t.ext, t.name),
    };
    let prefix = format!("╭─{title}");
    let suffix = format!(" {status_txt} ─╮");
    let fill = w.saturating_sub(
        UnicodeWidthStr::width(prefix.as_str()) + UnicodeWidthStr::width(suffix.as_str()),
    );

    let mut out: Vec<Line<'static>> = Vec::new();
    out.push(Line::from(vec![
        Span::styled(prefix, bold(border)),
        Span::styled("─".repeat(fill), dim(border)),
        Span::styled(suffix, bold(border)),
    ]));

    if let Some(f) = &t.file {
        // write/edit en cours : le mini-diff (ou la taille écrite) tient lieu d'aperçu
        if f.write {
            let n = f.after.lines().count();
            out.push(box_row(
                vec![
                    Span::styled("  + ", dim(th.green)),
                    Span::styled(format!("{n} lines"), dim(th.green)),
                ],
                border,
                w,
                th,
            ));
        } else {
            let (rows, _, _) = edit_diff_rows(&f.before, &f.after);
            let max_rows = 4usize;
            let hidden = rows.len().saturating_sub(max_rows);
            for (tag, text) in rows.iter().take(max_rows) {
                out.push(box_row(diff_row_spans(*tag, text, cw, th), border, w, th));
            }
            if hidden > 0 {
                out.push(box_row(
                    vec![Span::styled(
                        format!("… +{} line{} · click or Ctrl+O to see all", hidden, if hidden > 1 { "s" } else { "" }),
                        dim(th.overlay0),
                    )],
                    border,
                    w,
                    th,
                ));
            }
        }
    } else {
        // commande / arguments (sur plusieurs lignes si nécessaire, max 3)
        let cmd_lines = wrap_text(&format!("❯ {}", t.args), cw, 3);
        for (i, cl) in cmd_lines.iter().enumerate() {
            let prefix = if i == 0 { "" } else { "  " };
            out.push(box_row(
                vec![Span::styled(
                    fit(&format!("{prefix}{cl}"), cw),
                    dim(th.aqua),
                )],
                border,
                w,
                th,
            ));
        }

        // sortie : aperçu (6 lignes max) ; le détail complet est dispo au clic / Ctrl+O
        let max_preview = 6usize;
        let wrapped_out: Vec<String> = t
            .output
            .iter()
            .flat_map(|l| wrap_text(l, cw, usize::MAX))
            .collect();
        let hidden = wrapped_out.len().saturating_sub(max_preview);
        let shown = &wrapped_out[hidden..];
        for line in shown {
            out.push(box_row(
                vec![Span::styled(fit(line, cw), dim(th.subtext1))],
                border,
                w,
                th,
            ));
        }
        if hidden > 0 {
            out.push(box_row(
                vec![Span::styled(
                    format!("… +{} line{} · click or Ctrl+O to see all", hidden, if hidden > 1 { "s" } else { "" }),
                    dim(th.overlay0),
                )],
                border,
                w,
                th,
            ));
        }
    }

    if pending {
        out.push(box_row(
            vec![Span::styled(
                "⏸ waiting for your approval (y allow · a always · n deny)",
                Style::default().fg(th.on_accent).bg(th.yellow).add_modifier(Modifier::BOLD),
            )],
            border,
            w,
            th,
        ));
    } else if t.status == ToolStatus::Running {
        // barre de progression si en cours (démo avec durée connue ; en réel : animation indéterminée)
        let elapsed = app.tick.saturating_sub(t.started_tick);
        let real = t.eta_ticks == 0;
        let ratio = if real {
            // remplissage animé (pulse) pour un outil réel sans ETA
            0.5 + 0.42 * ((elapsed as f32 / 9.0).sin())
        } else {
            (elapsed as f32 / t.eta_ticks as f32).min(0.995)
        };
        let label = format!(
            "{} {} · {}",
            spinner(app.tick),
            if real { "running" } else { "compiling" },
            fmt_secs(elapsed)
        );
        let pct = if real { " … ".to_string() } else { format!(" {:.0}%", ratio * 100.0) };
        let fixed = UnicodeWidthStr::width(label.as_str())
            + UnicodeWidthStr::width(pct.as_str())
            + 1;
        let bar_w = cw.saturating_sub(fixed);
        if bar_w >= 6 {
            let mut spans = vec![Span::styled(label, dim(border)), Span::styled(" ", dim(th.subtext0))];
            spans.extend(gauge_spans(ratio, bar_w, th, app.style, th.aqua));
            spans.push(Span::styled(pct, dim(th.subtext1)));
            out.push(box_row(spans, border, w, th));
        }
    }
    out.push(Line::from(Span::styled(
        format!("╰{}╯", "─".repeat(w.saturating_sub(2))),
        dim(border),
    )));
    out
}

/// Découpe un texte en lignes de largeur `width` (au mot si possible), max `max_lines`.
fn wrap_text(s: &str, width: usize, max_lines: usize) -> Vec<String> {
    if width == 0 {
        return vec![];
    }
    let mut out: Vec<String> = Vec::new();
    for raw in s.split('\n') {
        let line = Line::from(Span::raw(raw.to_string()));
        let wrapped = wrap_lines(vec![line], width);
        for l in wrapped {
            let txt: String = l.spans.iter().map(|sp| sp.content.as_ref()).collect();
            out.push(txt);
        }
    }
    if out.len() > max_lines {
        let extra = out.len() - max_lines;
        out.truncate(max_lines);
        if let Some(last) = out.last_mut() {
            *last = format!("{} …(+{extra})", fit(last, width.saturating_sub(10)));
        }
    }
    out
}

/// Texte coloré en dégradé, un pas de palette par colonne (même principe que
/// le logo de la carte GEEZER). Les espaces restent neutres.
fn gradient_spans(text: &str, th: &Theme, t0: f32, step: f32, strong: bool) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut col = 0usize;
    for ch in text.chars() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(1);
        if ch == ' ' {
            spans.push(Span::raw(" ".repeat(cw)));
        } else {
            let mut st = Style::default().fg(th.scale_at(t0 + col as f32 * step));
            if strong {
                st = st.add_modifier(Modifier::BOLD);
            }
            spans.push(Span::styled(ch.to_string(), st));
        }
        col += cw;
    }
    spans
}

/// Ligne centrée horizontalement dans `width`.
fn centered_line(spans: Vec<Span<'static>>, text_w: usize, width: usize) -> Line<'static> {
    let pad = width.saturating_sub(text_w) / 2;
    let mut out: Vec<Span<'static>> = Vec::new();
    if pad > 0 {
        out.push(Span::raw(" ".repeat(pad)));
    }
    out.extend(spans);
    Line::from(out)
}

/// Écran d'accueil : logo ASCII (oie à corne de licorne) en dégradé animé,
/// puis le message de bienvenue. Affiché tant que la conversation est vide.
fn welcome_lines(th: &Theme, width: usize, height: usize) -> Vec<Line<'static>> {
    let logo_w = WELCOME_LOGO
        .iter()
        .map(|l| UnicodeWidthStr::width(*l))
        .max()
        .unwrap_or(0);
    let logo_h = WELCOME_LOGO.len();

    let title = "Welcome to Geezer";
    let hint1 = "type a message to get started";
    let hint2 = "/ commands · ↑↓ history · Ctrl+C quit";
    let engine = if crate::acp::embedded() {
        "embedded goose engine"
    } else {
        "external goose engine"
    };
    let version = format!(
        "v{} · {} v{}",
        env!("CARGO_PKG_VERSION"),
        engine,
        crate::acp::GOOSE_VERSION
    );

    let show_version = height >= 6;
    let text_h = 3 + usize::from(show_version);
    // le logo n'est affiché que s'il tient entièrement (sinon : texte seul)
    let use_logo = width >= logo_w && height >= logo_h + 1 + text_h;
    let content_h = if use_logo { logo_h + 1 + text_h } else { text_h };
    let top = height.saturating_sub(content_h) / 2;

    let mut lines: Vec<Line<'static>> = Vec::new();
    for _ in 0..top {
        lines.push(Line::from(""));
    }

    if use_logo {
        let pad = width.saturating_sub(logo_w) / 2;
        for (ri, raw) in WELCOME_LOGO.iter().enumerate() {
            let mut spans: Vec<Span<'static>> = Vec::new();
            if pad > 0 {
                spans.push(Span::raw(" ".repeat(pad)));
            }
            let mut col = 0usize;
            for ch in raw.chars() {
                let cw = UnicodeWidthChar::width(ch).unwrap_or(1);
                if ch == ' ' {
                    spans.push(Span::raw(" ".repeat(cw)));
                } else {
                    let t = col as f32 * 0.042 + ri as f32 * 0.045;
                    spans.push(Span::styled(
                        ch.to_string(),
                        Style::default().fg(th.scale_at(t)).add_modifier(Modifier::BOLD),
                    ));
                }
                col += cw;
            }
            lines.push(Line::from(spans));
        }
        lines.push(Line::from(""));
    }

    let tw = UnicodeWidthStr::width(title);
    lines.push(centered_line(
        gradient_spans(title, th, 0.15, 0.07, true),
        tw,
        width,
    ));
    for (txt, col) in [(&hint1.to_string(), th.subtext0), (&hint2.to_string(), th.overlay0)] {
        lines.push(centered_line(
            vec![Span::styled(txt.clone(), dim(col))],
            UnicodeWidthStr::width(txt.as_str()),
            width,
        ));
    }
    if show_version {
        lines.push(centered_line(
            vec![Span::styled(version.clone(), dim(th.overlay0))],
            UnicodeWidthStr::width(version.as_str()),
            width,
        ));
    }
    lines
}

/// Nettoie un message utilisateur rejoué : retire le préfixe `Subagent ID: …`
/// injecté par goose pour les sous-agents et les blocs `<turn-context>` (bruit
/// du harnais). Renvoie `None` si le message n'était que du bruit.
pub fn tidy_user_text(raw: &str) -> Option<String> {
    let mut text = raw.to_string();
    if let Some(rest) = text.strip_prefix("Subagent ID:") {
        match rest.find('\n') {
            Some(pos) => text = rest[pos + 1..].trim_start_matches('\n').to_string(),
            None => text.clear(),
        }
    }
    loop {
        let Some(start) = text.find("<turn-context>") else { break };
        let Some(rel_end) = text[start..].find("</turn-context>") else { break };
        let end = start + rel_end + "</turn-context>".len();
        let mut next = String::with_capacity(text.len());
        next.push_str(text[..start].trim_end());
        let rest = text[end..].trim_start_matches('\n');
        if !next.is_empty() && !rest.is_empty() {
            next.push('\n');
        }
        next.push_str(rest);
        text = next;
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Déballe le résultat final d'un sous-agent (`{"summary": "…"}`) pour l'afficher
/// comme une réponse normale plutôt que comme du JSON brut. Gère aussi le cas
/// partiel pendant le streaming.
pub fn tidy_assistant_text(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || !trimmed.starts_with('{') {
        return raw.to_string();
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) {
        if let Some(obj) = v.as_object() {
            if obj.len() == 1 {
                if let Some(s) = obj.get("summary").and_then(|x| x.as_str()) {
                    return s.to_string();
                }
            }
        }
        return raw.to_string();
    }
    // JSON incomplet (en cours de streaming) : on retire l'emballage au vol
    let Some(body) = summary_wrapper_body(trimmed) else {
        return raw.to_string();
    };
    let body = body.strip_suffix("\"}").unwrap_or(body);
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                match u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    Some(ch) => out.push(ch),
                    None => {
                        out.push_str("\\u");
                        out.push_str(&hex);
                    }
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

fn summary_wrapper_body(t: &str) -> Option<&str> {
    let rest = t.strip_prefix('{')?.trim_start();
    let rest = rest.strip_prefix("\"summary\"")?.trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    rest.strip_prefix('"')
}

fn build_transcript(app: &App, width: usize) -> Vec<(usize, Line<'static>)> {
    let th = &app.theme;
    let base = Style::default().fg(th.yellow);
    let mut out: Vec<(usize, Line<'static>)> = Vec::new();
    for (mi, m) in app.msgs.iter().enumerate() {
        match m.role {
            Role::System => {
                out.push((
                    mi,
                    Line::from(vec![
                        Span::styled(" ◆ ", dim(th.aqua)),
                        Span::styled(truncate(&m.text, width.saturating_sub(4)), dim(th.pale_gray)),
                    ]),
                ));
            }
            Role::User => {
                // retire le bruit du harnais (préfixe « Subagent ID: … », blocs <turn-context>)
                let Some(text) = tidy_user_text(&m.text) else {
                    continue;
                };
                out.push((mi, Line::from("")));
                let mut spans = vec![Span::styled("❯ ", bold(th.aqua))];
                spans.extend(inline_spans(
                    &text,
                    th,
                    Style::default().fg(th.white).add_modifier(Modifier::BOLD),
                ));
                out.push((mi, Line::from(spans)));
            }
            Role::Assistant => {
                out.push((mi, Line::from("")));
                let text = tidy_assistant_text(&m.text);
                let raw_lines: Vec<&str> = text.split('\n').collect();
                let last_raw = raw_lines.len().saturating_sub(1);
                let mut in_code = false;
                // point de rôle devant la première ligne non vide de l'agent
                let mut marker = true;
                for (i, raw) in raw_lines.iter().enumerate() {
                    let mut line = if raw.trim_start().starts_with("```") {
                        in_code = !in_code;
                        let lang = raw.trim().trim_start_matches('`').trim();
                        if in_code && !lang.is_empty() {
                            Line::from(Span::styled(
                                format!("  ╭─ {lang}"),
                                dim(th.overlay0),
                            ))
                        } else {
                            Line::from(Span::styled("  ╰─", dim(th.overlay0)))
                        }
                    } else if in_code {
                        Line::from(vec![
                            Span::styled("  │ ", dim(th.overlay0)),
                            Span::styled(
                                raw.to_string(),
                                Style::default().fg(th.subtext1).bg(th.surface1),
                            ),
                        ])
                    } else {
                        md_line(raw, th, base)
                    };
                    if marker && !raw.trim().is_empty() {
                        line.spans.insert(0, Span::styled("● ", bold(th.yellow)));
                        marker = false;
                    }
                    if m.streaming && i == last_raw {
                        let blink = (app.tick / 8) % 2 == 0;
                        let cursor_col = if blink { th.yellow } else { th.orange };
                        line.spans.push(Span::styled("▌", dim(cursor_col)));
                    }
                    out.push((mi, line));
                }
                if in_code {
                    out.push((mi, Line::from(Span::styled("  ╰─", dim(th.overlay0)))));
                }
            }
            Role::Tool => {
                if let Some(t) = &m.tool {
                    // `final_output` est la plomberie interne des sous-agents : son
                    // résumé est déjà rendu juste après comme réponse de l'assistant,
                    // inutile de l'afficher deux fois.
                    if t.name == "final_output" {
                        continue;
                    }
                    out.push((mi, Line::from("")));
                    for l in tool_box(t, width, app, th) {
                        out.push((mi, l));
                    }
                }
            }
        }
    }
    out
}

/// Variante de `wrap_lines` qui conserve le tag (index de message) de chaque ligne.
fn wrap_tagged(items: Vec<(usize, Line<'static>)>, width: usize) -> Vec<(usize, Line<'static>)> {
    let mut out: Vec<(usize, Line<'static>)> = Vec::new();
    for (tag, line) in items {
        for l in wrap_lines(vec![line], width) {
            out.push((tag, l));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Panneaux
// ---------------------------------------------------------------------------

fn sec_spans(th: &Theme, name: &str) -> Vec<Span<'static>> {
    vec![
        Span::styled(" ▍", dim(th.aqua)),
        Span::styled(name.to_string(), Style::default().fg(th.subtext0).add_modifier(Modifier::BOLD)),
    ]
}

fn short_ext(name: &str) -> &str {
    match name {
        "extensionmanager" => "ext.mgr",
        "code_execution" => "code.exec",
        other => other,
    }
}

fn fmt_ctx(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f32 / 1_000_000.0)
    } else if n >= 1000 {
        format!("{:.1}k", n as f32 / 1000.0)
    } else {
        n.to_string()
    }
}

fn fmt_tok(n: u64) -> String {
    if n >= 1000 {
        format!("{:.1}k", n as f32 / 1000.0)
    } else {
        n.to_string()
    }
}

/// Hélice d'ADN animée en braille (double brin + barreaux).
/// La vitesse de rotation suit le débit de tokens.
fn draw_helix(frame: &mut Frame, area: Rect, app: &App) {
    let th = &app.theme;
    let border = th.border;
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim(border))
        .title(Line::from(vec![
            Span::styled(" ∿ ", bold(th.aqua)),
            Span::styled("HELIX", bold(th.text)),
            Span::styled(" · I/O flow", dim(th.overlay0)),
        ]));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let w = inner.width as usize;
    let h = inner.height as usize;
    if w < 10 || h < 2 {
        return;
    }

    let dw = w * 2; // points braille en largeur
    let dh = h * 4;
    let mut bits = vec![0u8; w * h];

    let set = |bits: &mut Vec<u8>, dx: usize, dy: isize| {
        if dx >= dw || dy < 0 || dy as usize >= dh {
            return;
        }
        let (dx, dy) = (dx, dy as usize);
        let bit = match (dx % 2, dy % 4) {
            (0, 0) => 0x01,
            (0, 1) => 0x02,
            (0, 2) => 0x04,
            (1, 0) => 0x08,
            (1, 1) => 0x10,
            (1, 2) => 0x20,
            (0, 3) => 0x40,
            (1, 3) => 0x80,
            _ => 0,
        };
        bits[(dy / 4) * w + dx / 2] |= bit;
    };

    // Rotation très lente (≈70 s/tour au repos) ; elle ne s'accélère qu'un peu quand ça streame.
    let speed = 0.003 + app.tok_now as f32 / 8000.0;
    let phase = app.tick as f32 * speed;
    let mid = (dh as f32 - 1.0) / 2.0;
    let amp = (dh as f32 / 2.0 - 2.5).max(1.0);
    let k = 1.45 * std::f32::consts::TAU / dw as f32;

    for dx in 0..dw {
        let t = k * dx as f32 + phase;
        let y1 = mid + amp * t.sin();
        let y2 = mid - amp * t.sin();
        for y in [y1, y2] {
            let lo = y.floor() as isize;
            set(&mut bits, dx, lo);
            set(&mut bits, dx, lo + 1);
        }
        // barreaux entre les deux brins (pointillés)
        if dx % 9 == 4 {
            let (ya, yb) = if y1 < y2 { (y1, y2) } else { (y2, y1) };
            let mut y = ya.round() as isize + 2;
            let end = yb.round() as isize - 1;
            while y < end {
                set(&mut bits, dx, y);
                y += 2;
            }
        }
    }

    for cy in 0..h {
        let mut spans: Vec<Span<'static>> = Vec::new();
        let mut cur = String::new();
        let mut cur_col: Option<Color> = None;
        for cx in 0..w {
            let b = bits[cy * w + cx];
            let ch = if b == 0 {
                ' '
            } else {
                char::from_u32(0x2800 + b as u32).unwrap_or(' ')
            };
            // dégradé qui glisse le long de l'hélice + dans le temps
            let grad = cx as f32 / w as f32 * 0.85 + app.tick as f32 / 2400.0;
            let col = th.scale_at(grad);
            if cur_col == Some(col) {
                cur.push(ch);
            } else {
                if !cur.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut cur), dim(cur_col.unwrap_or(th.text))));
                }
                cur.push(ch);
                cur_col = Some(col);
            }
        }
        if !cur.is_empty() {
            spans.push(Span::styled(cur, dim(cur_col.unwrap_or(th.text))));
        }
        let r = Rect {
            x: inner.x,
            y: inner.y + cy as u16,
            width: inner.width,
            height: 1,
        };
        frame.render_widget(Paragraph::new(Line::from(spans)), r);
    }
}

fn acp_embedded() -> bool {
    crate::acp::embedded()
}

fn draw_session_panel(frame: &mut Frame, area: Rect, app: &mut App) {
    let th = &app.theme;
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim(th.border))
        .title(Line::from(vec![
            Span::styled(" ◈ ", dim(th.aqua)),
            Span::styled("SESSION", bold(th.text)),
        ]));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 8 || inner.height < 2 {
        return;
    }
    let w = inner.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();

    let cur_title = if app.session_title.is_empty() {
        "geezer".to_string()
    } else {
        app.session_title.clone()
    };
    lines.push(Line::from(Span::styled(
        format!(" {} ", fit(&cur_title, w.saturating_sub(2))),
        bold(th.text),
    )));
    lines.push(Line::from(vec![
        Span::styled(format!(" #{}", fit(&app.session, 14)), dim(th.subtext0)),
        Span::styled(
            format!(" · {} · {} turn{}", fmt_secs(app.tick), app.turns, if app.turns > 1 { "s" } else { "" }),
            dim(th.subtext1),
        ),
    ]));
    let room = (inner.height as usize).saturating_sub(lines.len());
    let sess = app.sidebar_sessions(room);
    let mut hits: Vec<(u16, u16, u16, usize)> = Vec::new();
    let hit_for = |lines: &[Line<'static>], idx: usize| -> (u16, u16, u16, usize) {
        let line = lines.last().unwrap();
        let tw: usize = line
            .spans
            .iter()
            .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
            .sum::<usize>()
            .min(w);
        (
            inner.y + lines.len() as u16 - 1,
            inner.x,
            inner.x + tw as u16,
            idx,
        )
    };
    // clic sur le titre / l'id de la session courante → ouvre le picker des sessions
    for r in 0..lines.len().min(2) {
        let line = &lines[r];
        let tw: usize = line
            .spans
            .iter()
            .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
            .sum::<usize>()
            .min(w);
        hits.push((inner.y + r as u16, inner.x, inner.x + tw as u16, usize::MAX));
    }
    for (i, (is_cur, title, _id)) in sess.iter().enumerate() {
        if lines.len() >= inner.height as usize {
            break;
        }
        let style = if *is_cur {
            Style::default().fg(th.on_accent).bg(th.aqua).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(th.subtext0)
        };
        let marker = if *is_cur { " ▸ " } else { "   " };
        lines.push(Line::from(vec![
            Span::styled(marker.to_string(), style),
            Span::styled(fit(title, w.saturating_sub(4)), style),
        ]));
        hits.push(hit_for(&lines, i));
    }
    app.sessions_hit = hits;
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Contenu de la ligne MODÈLE (affiché à droite dans le titre de la boîte MESSAGE).
fn model_spans(app: &App) -> Vec<Span<'static>> {
    let th = &app.theme;
    let think = if app.thinking_enabled {
        format!("think {}", fmt_tok(app.thinking_tokens))
    } else {
        "think off".to_string()
    };
    let ratio = app.context_used as f32 / app.context_limit.max(1) as f32;
    let ctx_col = if ratio > 0.85 {
        th.red
    } else if ratio > 0.65 {
        th.yellow
    } else {
        th.green
    };
    let mut spans: Vec<Span<'static>> = vec![
        Span::styled(" ◆ ", dim(th.aqua)),
        Span::styled(app.model.clone(), bold(th.yellow)),
        Span::styled(format!(" · {}", app.provider), dim(th.subtext0)),
        Span::styled(format!(" · {think}"), dim(th.subtext0)),
        Span::styled("  ", Style::default()),
    ];
    for i in 0..5u8 {
        let on = i < app.effort;
        let (ch, c) = if app.style == DotStyle::Blocks {
            (if on { "▰" } else { "▱" }, if on { th.green } else { th.surface2 })
        } else {
            (if on { "●" } else { "○" }, if on { th.green } else { th.surface2 })
        };
        spans.push(Span::styled(ch, dim(c)));
    }
    spans.push(Span::styled(format!(" {}", app.effort_label), dim(th.yellow)));
    spans.push(Span::styled("  ctx ", dim(th.subtext1)));
    spans.push(Span::styled(
        format!("{}/{}", fmt_ctx(app.context_used), fmt_ctx(app.context_limit)),
        dim(th.text),
    ));
    spans.push(Span::styled(
        format!(" {:.0}%", ratio * 100.0),
        dim(ctx_col),
    ));
    spans.push(Span::styled("  ", Style::default()));
    spans.push(Span::styled(
        format!(" {} ", app.mode),
        Style::default().fg(th.on_accent).bg(th.aqua).add_modifier(Modifier::BOLD),
    ));
    let enabled = app.extensions.iter().filter(|e| e.enabled).count();
    spans.push(Span::styled(
        format!("  ext {}/{}", enabled, app.extensions.len()),
        dim(th.subtext1),
    ));
    spans
}

/// Contenu de la ligne GIT (affiché à gauche dans le titre de la boîte MESSAGE).
fn git_spans(app: &App) -> Vec<Span<'static>> {
    let th = &app.theme;
    let g = &app.git;
    let mut spans: Vec<Span<'static>> = sec_spans(th, "⎇ GIT ");
    spans.push(Span::styled(g.branch.clone(), dim(th.purple)));
    if g.dirty {
        spans.push(Span::styled(" ●", dim(th.yellow)));
    }
    spans.push(Span::styled(format!(" · {}", g.repo), dim(th.subtext0)));
    if g.ahead > 0 || g.behind > 0 {
        spans.push(Span::styled(format!(" ↑{} ↓{}", g.ahead, g.behind), dim(th.subtext0)));
    }
    spans.push(Span::styled(
        format!("  ±{} file{}", g.changed, if g.changed > 1 { "s" } else { "" }),
        dim(th.subtext1),
    ));
    if g.added > 0 {
        spans.push(Span::styled(format!(" · +{}", g.added), dim(th.green)));
    }
    if g.removed > 0 {
        spans.push(Span::styled(format!(" −{}", g.removed), dim(th.red)));
    }
    if g.changed == 0 {
        spans.push(Span::styled(" · clean", dim(th.green)));
    }
    let commit = if g.commit.is_empty() { "no commit" } else { &g.commit };
    spans.push(Span::styled(format!("  {}", truncate(commit, 24)), dim(th.subtext0)));
    spans
}

fn spans_width(spans: &[Span<'static>]) -> usize {
    spans
        .iter()
        .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
        .sum()
}

/// Coupe une liste de spans pour tenir dans `max` colonnes (ajoute « … »).
fn clip_spans(spans: Vec<Span<'static>>, max: usize, th: &Theme) -> Vec<Span<'static>> {
    if max == 0 {
        return Vec::new();
    }
    let mut out: Vec<Span<'static>> = Vec::new();
    let mut used = 0usize;
    for sp in spans {
        let w = UnicodeWidthStr::width(sp.content.as_ref());
        if used + w <= max {
            used += w;
            out.push(sp);
        } else {
            let avail = max.saturating_sub(used);
            if avail > 1 {
                let mut s = String::new();
                let mut uw = 0usize;
                for ch in sp.content.chars() {
                    let cw = UnicodeWidthChar::width(ch).unwrap_or(1);
                    if uw + cw > avail - 1 {
                        break;
                    }
                    s.push(ch);
                    uw += cw;
                }
                if !s.is_empty() {
                    out.push(Span::styled(s, sp.style));
                }
                out.push(Span::styled("…", dim(th.overlay0)));
            } else if avail == 1 {
                out.push(Span::styled("…", dim(th.overlay0)));
            }
            break;
        }
    }
    out
}

fn draw_chat(frame: &mut Frame, area: Rect, app: &mut App) {
    let th = &app.theme;
    let follow_txt = if app.follow {
        " ⟳ following ".to_string()
    } else {
        format!(" ↑ scrolled {} lines ", app.scroll_back)
    };
    app.subagent_back_hit = None;
    app.chat_counter = None;
    let title = if let Some(f) = &app.subagent_focus {
        let state = match app.focused_subagent().map(|a| a.status) {
            Some(SubAgentStatus::Running) => format!(" {} ", spinner(app.tick)),
            Some(SubAgentStatus::Done) => " ✓ ".to_string(),
            Some(SubAgentStatus::Failed) => " ✗ ".to_string(),
            None => String::new(),
        };
        vec![
            Span::styled(" ↳ ", bold(th.yellow)),
            Span::styled("SUB-AGENT", bold(th.yellow)),
            Span::styled(state, bold(th.yellow)),
            Span::styled(format!(" · #{}", f.id), dim(th.subtext0)),
            Span::styled(
                format!(" · {}", truncate(&f.task, 36)),
                dim(th.subtext1),
            ),
        ]
    } else {
        let mut t = vec![
            Span::styled(" ◉ ", dim(th.aqua)),
            Span::styled("CONVERSATION", bold(th.text)),
        ];
        if !app.session_title.is_empty() {
            t.push(Span::styled(
                format!(" · {}", truncate(&app.session_title, 34)),
                dim(th.subtext0),
            ));
        }
        t
    };

    // Pas de cadre autour de la conversation : le titre reste sur la première
    // ligne (état de suivi à droite) et l'indicateur de position sur la
    // dernière, le transcript garde la même hauteur que sous l'ancien cadre.
    let (head, inner, _foot) = if area.height >= 3 {
        (
            Rect {
                x: area.x,
                y: area.y,
                width: area.width,
                height: 1,
            },
            Rect {
                x: area.x,
                y: area.y + 1,
                width: area.width,
                height: area.height - 2,
            },
            Rect {
                x: area.x,
                y: area.y + area.height - 1,
                width: area.width,
                height: 1,
            },
        )
    } else {
        (Rect::default(), area, Rect::default())
    };
    if head.height > 0 {
        // l'état de suivi a sa place réservée à droite pour ne pas recouvrir le titre
        let follow_w = (UnicodeWidthStr::width(follow_txt.as_str()) as u16).min(head.width);
        let back_txt = " ← main (Esc) ";
        let back_w = if app.subagent_focus.is_some() {
            (UnicodeWidthStr::width(back_txt) as u16).min(head.width)
        } else {
            0
        };
        let title_area = Rect {
            width: head.width.saturating_sub(follow_w + back_w),
            ..head
        };
        frame.render_widget(Paragraph::new(Line::from(title)), title_area);
        let follow_area = Rect {
            x: head.x + head.width - follow_w,
            width: follow_w,
            ..head
        };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(follow_txt, dim(th.overlay0)))).right_aligned(),
            follow_area,
        );
        if back_w > 0 {
            let bx = head.x + head.width - follow_w - back_w;
            let back_area = Rect {
                x: bx,
                width: back_w,
                ..head
            };
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    back_txt,
                    Style::default()
                        .fg(th.on_accent)
                        .bg(th.aqua)
                        .add_modifier(Modifier::BOLD),
                ))),
                back_area,
            );
            app.subagent_back_hit = Some((head.y, bx, bx + back_w));
        }
    }

    // Conversation vide (ouverture, /clear) : écran d'accueil avec le logo.
    let tagged: Vec<(usize, Line<'static>)> = if app.msgs.is_empty() && !app.replaying {
        welcome_lines(th, inner.width as usize, inner.height as usize)
            .into_iter()
            .map(|l| (usize::MAX, l))
            .collect()
    } else {
        wrap_tagged(build_transcript(app, inner.width as usize), inner.width as usize)
    };
    let total = tagged.len();
    let view = inner.height as usize;
    let max_off = total.saturating_sub(view);
    let off = if app.follow {
        max_off
    } else {
        max_off.saturating_sub(app.scroll_back.min(max_off))
    };

    // mémorise ce qui est visible (pour la sélection souris / clic sur un outil)
    app.chat_inner = inner;
    app.chat_view = (0..view)
        .map(|i| match tagged.get(off + i) {
            Some((_, l)) => l.spans.iter().map(|sp| sp.content.as_ref()).collect::<String>(),
            None => String::new(),
        })
        .collect();
    app.chat_row_msg = (0..view)
        .map(|i| tagged.get(off + i).map(|(tag, _)| *tag))
        .collect();

    let lines: Vec<Line<'static>> = tagged.into_iter().map(|(_, l)| l).collect();
    let paragraph = Paragraph::new(lines).scroll((off as u16, 0));
    frame.render_widget(paragraph, inner);

    // indicateur de position : plus en bas à gauche, il est repris par
    // `draw_input` à droite de la bordure haute du panneau MESSAGE.
    app.chat_counter = if total > view {
        Some(format!("{} / {}", off + view, total))
    } else {
        None
    };
}

fn draw_processes(frame: &mut Frame, area: Rect, app: &mut App) {
    let th = &app.theme;
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim(th.border))
        .title(Line::from(vec![
            Span::styled(" ⚙ ", dim(th.yellow)),
            Span::styled("PROCESSES", bold(th.text)),
        ]))
        .title(Line::from(Span::styled(" x kill ", dim(th.overlay0))).right_aligned());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    app.proc_hit.clear();

    let focused_id = app.subagent_focus.as_ref().map(|f| f.id.clone());
    let runs = app.running_tools();
    let subs: Vec<crate::app::SubAgent> = {
        let mut v: Vec<_> = app.subagents.clone();
        v.sort_by_key(|a| {
            (
                a.status != SubAgentStatus::Running,
                std::cmp::Reverse(a.started_tick),
            )
        });
        v
    };
    let mut hits: Vec<(u16, ProcTarget)> = Vec::new();
    let mut lines: Vec<Line<'static>> = Vec::new();
    let inner_w = inner.width as usize;
    let max_lines = inner.height as usize;
    // vue sous-agent : « main » en tête, cliquable pour revenir au process principal
    if focused_id.is_some() && max_lines > 0 {
        let title = if app.session_title.is_empty() {
            format!("session #{}", app.session)
        } else {
            app.session_title.clone()
        };
        let label = truncate(
            &format!("main · {}", title),
            inner_w.saturating_sub(6),
        );
        lines.push(Line::from(vec![
            Span::styled(" ◉ ", bold(th.aqua)),
            Span::styled(
                label,
                Style::default()
                    .fg(th.aqua)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
        hits.push((inner.y + lines.len() as u16 - 1, ProcTarget::Main));
    }
    for (mi, t) in runs.iter() {
        if lines.len() >= max_lines {
            break;
        }
        let pending = app.tool_pending_permission(&t.id);
        let (mark, col) = if pending {
            ("⏸", th.yellow)
        } else {
            (spinner(app.tick), th.yellow)
        };
        let elapsed = fmt_secs(app.tick.saturating_sub(t.started_tick));
        let kind = if let Some(f) = &t.file {
            if f.write { "write" } else { "edit" }.to_string()
        } else if t.ext == "developer" && t.name == "shell" {
            "shell".to_string()
        } else {
            format!("{}.{}", t.ext, t.name)
        };
        let label = truncate(
            &format!("{} · {}", kind, t.args),
            inner_w.saturating_sub(14),
        );
        lines.push(Line::from(vec![
            Span::styled(format!(" {mark} "), dim(col)),
            Span::styled(format!("{elapsed} "), dim(th.subtext0)),
            Span::styled(label, dim(if pending { th.yellow } else { th.text })),
        ]));
        hits.push((inner.y + lines.len() as u16 - 1, ProcTarget::Tool(*mi)));
    }
    for a in &subs {
        if lines.len() >= max_lines {
            break;
        }
        let focused = focused_id.as_deref() == Some(a.id.as_str());
        let (mark, col) = match a.status {
            SubAgentStatus::Running => (spinner(app.tick), th.yellow),
            SubAgentStatus::Done => ("✓", th.green),
            SubAgentStatus::Failed => ("✗", th.red),
        };
        let end = a.finished_tick.unwrap_or(app.tick);
        let elapsed = fmt_secs(end.saturating_sub(a.started_tick));
        let label = truncate(
            &format!("sub-agent · {}", a.task),
            inner_w.saturating_sub(14),
        );
        if focused {
            // surbrillance pleine ligne : c'est le sous-agent affiché dans le panneau principal
            let hi = Style::default()
                .fg(th.on_accent)
                .bg(th.yellow)
                .add_modifier(Modifier::BOLD);
            let pad = inner_w.saturating_sub(
                3 + 2 + elapsed.chars().count() + 1 + label.chars().count(),
            );
            lines.push(Line::from(vec![
                Span::styled(" ▸ ", hi),
                Span::styled(format!("{mark} "), hi),
                Span::styled(format!("{elapsed} "), hi),
                Span::styled(label, hi),
                Span::styled(" ".repeat(pad), hi),
            ]));
        } else {
            lines.push(Line::from(vec![
                Span::styled(format!(" {mark} "), dim(col)),
                Span::styled(format!("{elapsed} "), dim(th.subtext0)),
                Span::styled(
                    label,
                    dim(if a.status == SubAgentStatus::Running {
                        th.text
                    } else {
                        th.subtext0
                    }),
                ),
            ]));
        }
        hits.push((inner.y + lines.len() as u16 - 1, ProcTarget::SubAgent(a.id.clone())));
    }
    if lines.is_empty() {
        lines.push(Line::from(Span::styled(
            "  no running shells / sub-agents",
            dim(th.overlay0),
        )));
    }
    app.proc_hit = hits;
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_header(frame: &mut Frame, area: Rect, app: &App) {
    let th = &app.theme;
    let busy = app.is_busy();
    let pulse_col = th.aqua;
    let version = env!("CARGO_PKG_VERSION");
    let chip = if busy {
        format!(" v{version} · {} LIVE ", spinner(app.tick))
    } else {
        format!(" v{version} · ● ready ")
    };
    let chip_col = if busy { th.yellow } else { th.green };
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim(th.border))
        .style(Style::default().bg(th.surface1))
        .title(Line::from(vec![
            Span::styled(" ◆ ", dim(pulse_col)),
            Span::styled("GEEZER", bold(th.text)),
        ]))
        .title(Line::from(Span::styled(chip, bold(chip_col))).right_aligned());
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // Logo 3 lignes "GOOSE" en blocs, gradient animé
    let glyphs: [[&str; 3]; 6] = [
        ["▄▀▀▀", "█ ▀█", "▀▀▀▀"], // G
        ["█▀▀▀", "█▀▀ ", "▀▀▀▀"], // E
        ["█▀▀▀", "█▀▀ ", "▀▀▀▀"], // E
        ["▀▀▀▄", "▄▀▀ ", "▀▀▀▀"], // Z
        ["█▀▀▀", "█▀▀ ", "▀▀▀▀"], // E
        ["█▀▀▄", "█▀▀▄", "▀  ▀"], // R
    ];
    let logo_w = 6 * 5 - 1; // 6 lettres de 4 cols + 1 espace
    let pad = (inner.width as usize).saturating_sub(logo_w) / 2;
    for row in 0..3 {
        let mut spans: Vec<Span<'static>> = vec![Span::styled(" ".repeat(pad), Style::default())];
        let mut col = 0usize;
        for (li, letter) in glyphs.iter().enumerate() {
            for ch in letter[row].chars() {
                let t = (col as f32 + pad as f32) / 30.0 + li as f32 * 0.07;
                spans.push(Span::styled(
                    ch.to_string(),
                    Style::default().fg(th.scale_at(t)).add_modifier(Modifier::BOLD),
                ));
                col += 1;
            }
            if li + 1 < glyphs.len() {
                spans.push(Span::styled(" ", Style::default()));
                col += 1;
            }
        }
        let r = Rect {
            x: inner.x,
            y: inner.y + row as u16,
            width: inner.width,
            height: 1,
        };
        frame.render_widget(Paragraph::new(Line::from(spans)), r);
    }

    // ligne statut
    let status_col = if busy { th.yellow } else { th.subtext0 };
    let status_word = match app.phase() {
        "perm" => "permission",
        "tool" => "tool",
        "stream" => "generating",
        "thinking" => "thinking",
        "replay" => "replaying",
        _ => "ready",
    };
    // spinner uniquement quand quelque chose tourne ; au repos c'est un point fixe
    let (status_glyph, glyph_col) = if busy {
        (spinner(app.tick), status_col)
    } else {
        ("●", th.green)
    };
    let status_line = Line::from(vec![
        Span::styled(" ", Style::default()),
        Span::styled(format!("{} ", status_glyph), dim(glyph_col)),
        Span::styled(status_word.to_string(), dim(status_col)),
        Span::styled(format!(" · {} tok/s", app.tok_now), dim(th.green)),
        Span::styled(format!(" · ${:.4}", app.cost_usd), dim(th.yellow)),
    ]);
    frame.render_widget(
        Paragraph::new(status_line),
        Rect { x: inner.x, y: inner.y + 4, width: inner.width, height: 1 },
    );

    // mini sparkline dans le header
    if inner.height > 6 {
        let spark_area = Rect {
            x: inner.x + 1,
            y: inner.y + 5,
            width: inner.width.saturating_sub(2),
            height: inner.height.saturating_sub(5),
        };
        draw_spark(frame, spark_area, &app.tok_hist, 80, th, app.style, th.surface1);
    }
}

fn draw_activity(frame: &mut Frame, area: Rect, app: &App) {
    let th = &app.theme;
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim(th.border))
        .title(Line::from(vec![
            Span::styled(" ⚡ ", dim(th.yellow)),
            Span::styled("ACTIVITY", bold(th.text)),
        ]));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let max_lines = inner.height as usize;
    let start = app.activity.len().saturating_sub(max_lines);
    let mut lines: Vec<Line<'static>> = Vec::new();
    for a in &app.activity[start..] {
        let width_avail = (inner.width as usize).saturating_sub(9);
        lines.push(Line::from(vec![
            Span::styled(format!(" +{:>5.1}s ", a.tick as f32 / 30.0), dim(th.subtext0)),
            Span::styled(format!("{} ", a.glyph), dim(accent(th, a.accent))),
            Span::styled(truncate(&a.text, width_avail), dim(th.subtext1)),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_model_panel(frame: &mut Frame, area: Rect, app: &App) {
    let th = &app.theme;
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim(th.border))
        .title(Line::from(vec![
            Span::styled(" ◆ ", dim(th.aqua)),
            Span::styled("MODEL", bold(th.text)),
        ]))
        .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let w = inner.width as usize;
    let think = if app.thinking_enabled {
        format!("think {}", fmt_tok(app.thinking_tokens))
    } else {
        "think off".to_string()
    };
    let lines = vec![
        Line::from(Span::styled(truncate(&app.model, w.saturating_sub(1)), bold(th.yellow))),
        Line::from(Span::styled(truncate(&app.provider, w.saturating_sub(1)), dim(th.subtext0))),
        Line::from(vec![
            Span::styled(truncate(&think, w.saturating_sub(1)), dim(th.subtext0)),
            Span::styled("  ", Style::default()),
            Span::styled(format!("{} {}", app.effort_label, app.mode), dim(th.subtext1)),
        ]),
    ];
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Hauteur de la carte QUEUE : 0 si la file est vide, sinon 3 lignes
/// (bordure + prochain message) ou 4 s'il y a d'autres messages derrière.
fn queue_height(app: &App, avail: u16) -> u16 {
    if app.queue.is_empty() {
        return 0;
    }
    let h = if app.queue.len() > 1 { 4 } else { 3 };
    h.min(avail.saturating_sub(2))
}

/// Carte compacte montrant le prochain message en file d'attente (celui qui
/// partira dès que goose — ou le sous-agent — aura fini son tour en cours).
fn draw_queue(frame: &mut Frame, area: Rect, app: &App) {
    let th = &app.theme;
    let n = app.queue.len();
    let mut left = vec![
        Span::styled(" ⏳ ", dim(th.yellow)),
        Span::styled("QUEUE", bold(th.text)),
    ];
    if let Some(f) = &app.subagent_focus {
        left.push(Span::styled(
            format!(" → sub-agent #{}", truncate(&f.id, 16)),
            dim(th.yellow),
        ));
    }
    left.push(Span::styled(" ", Style::default()));
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim(th.yellow))
        .title(Line::from(left))
        .title(
            Line::from(Span::styled(
                format!(" {} queued ", n),
                dim(th.subtext0),
            ))
            .right_aligned(),
        );
    let inner = block.inner(area);
    let cw = inner.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    if let Some(next) = app.queue.front() {
        let first = next.lines().next().unwrap_or("").trim();
        let room = cw.saturating_sub(4);
        let cut = first.chars().count() > room;
        let shown = if cut { truncate(first, room) } else { first.to_string() };
        let mut spans = vec![
            Span::styled(" ❯ ", bold(th.aqua)),
            Span::styled(
                format!("{:<width$}", shown, width = room),
                Style::default().fg(th.text).add_modifier(Modifier::BOLD),
            ),
        ];
        if !cut && next.lines().count() > 1 {
            // message sur plusieurs lignes : suite dans le panneau, pas dans la file
            spans.push(Span::styled(" …", dim(th.overlay0)));
        }
        lines.push(Line::from(spans));
        if n > 1 && inner.height > 1 {
            lines.push(Line::from(vec![
                Span::styled("   ", Style::default()),
                Span::styled(
                    format!("+{} more queued · sent automatically once the current turn ends", n - 1),
                    dim(th.overlay0),
                ),
            ]));
        }
    }
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_input(frame: &mut Frame, area: Rect, app: &App) -> Option<(u16, u16)> {
    let th = &app.theme;
    let sub_focus = app.subagent_focus.as_ref();
    let border_col = if app.pending_permission().is_some() {
        th.yellow
    } else if sub_focus.is_some() {
        th.yellow
    } else if app.input.starts_with('/') {
        th.yellow
    } else if !app.input.is_empty() {
        th.aqua
    } else {
        th.border
    };
    // Titre haut : « ✎ MESSAGE » ou « ↳ SUB-AGENT » quand on écrit au sous-agent.
    let left = if let Some(f) = sub_focus {
        vec![
            Span::styled(" ↳ ", bold(th.yellow)),
            Span::styled("MESSAGE → SUB-AGENT", bold(th.yellow)),
            Span::styled(
                format!(" #{} ", truncate(&f.id, 16)),
                dim(th.subtext0),
            ),
        ]
    } else {
        vec![
            Span::styled(" ✎ ", bold(th.aqua)),
            Span::styled("MESSAGE", bold(th.text)),
            Span::styled(" ", Style::default()),
        ]
    };

    let mut block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim(border_col))
        .title(Line::from(left));
    let inner = block.inner(area);

    let text_w = (inner.width as usize).saturating_sub(2).max(1);

    if app.input.is_empty() {
        let placeholder = if let Some(f) = sub_focus {
            format!(
                "Message to sub-agent #{}… (Esc or click « ← main » to go back)",
                truncate(&f.id, 18)
            )
        } else if app.real && acp_embedded() {
            "Write a message to goose… (embedded goose)".to_string()
        } else if app.real {
            "Write a message to goose… (goose acp)".to_string()
        } else {
            "Write a message to goose…".to_string()
        };
        let spans = vec![
            Span::styled("❯ ", bold(if sub_focus.is_some() { th.yellow } else { th.aqua })),
            Span::styled(
                placeholder,
                Style::default().fg(th.subtext0).add_modifier(Modifier::ITALIC),
            ),
        ];
        if let Some(c) = &app.chat_counter {
            block = block.title(
                Line::from(Span::styled(format!(" {c} lines "), dim(th.overlay0))).right_aligned(),
            );
        }
        frame.render_widget(block, area);
        frame.render_widget(Paragraph::new(Line::from(spans)), inner);
        return if app.live { Some((inner.x + 2, inner.y)) } else { None };
    }

    // wrapping de l'input (avec position du curseur écran)
    let mut lines: Vec<Vec<char>> = vec![Vec::new()];
    let mut cursor_pos = (0usize, 0usize);
    let mut cur_w = 0usize;
    let mut idx = 0usize; // offset octet, comme app.cursor
    let mut cursor_placed = false;
    for ch in app.input.chars() {
        if idx == app.cursor {
            cursor_pos = (lines.len() - 1, cur_w);
            cursor_placed = true;
        }
        if ch == '\n' {
            lines.push(Vec::new());
            cur_w = 0;
        } else {
            let cw = UnicodeWidthChar::width(ch).unwrap_or(1).max(1);
            if cur_w + cw > text_w {
                lines.push(Vec::new());
                cur_w = 0;
            }
            lines.last_mut().unwrap().push(ch);
            cur_w += cw;
        }
        idx += ch.len_utf8();
    }
    if !cursor_placed {
        cursor_pos = (lines.len() - 1, cur_w);
    }

    let max_rows = inner.height as usize;
    // La carte MESSAGE a une hauteur max (6 lignes) : au-delà, on fait défiler
    // le texte pour garder le curseur visible.
    let scroll = if max_rows == 0 || cursor_pos.0 < max_rows {
        0
    } else {
        cursor_pos.0 + 1 - max_rows
    };
    let scroll = scroll.min(lines.len().saturating_sub(max_rows));
    let total = lines.len();
    // Bordure haute, à droite : position dans l'input (si défilant) puis
    // compteur de lignes du transcript (« 42 / 120 lines »).
    let mut right_parts: Vec<String> = Vec::new();
    if total > max_rows {
        let end = (scroll + max_rows).min(total);
        right_parts.push(format!("{}–{}/{}", scroll + 1, end, total));
    }
    if let Some(c) = &app.chat_counter {
        right_parts.push(c.clone());
    }
    if !right_parts.is_empty() {
        block = block.title(
            Line::from(Span::styled(
                format!(" {} lines ", right_parts.join(" · ")),
                dim(th.overlay0),
            ))
            .right_aligned(),
        );
    }
    frame.render_widget(block, area);

    let mut out_lines: Vec<Line<'static>> = Vec::new();
    for (i, chars) in lines.iter().enumerate().skip(scroll).take(max_rows) {
        let prefix = if i == 0 {
            Span::styled("❯ ", bold(th.aqua))
        } else {
            Span::styled("  ", Style::default())
        };
        let mut spans = vec![prefix];
        let text: String = chars.iter().collect();
        spans.push(Span::styled(text, Style::default().fg(th.text)));
        if !app.live && i == cursor_pos.0 {
            let blink = (app.tick / 8) % 2 == 0;
            spans.push(Span::styled("▌", dim(if blink { th.yellow } else { th.orange })));
        }
        out_lines.push(Line::from(spans));
    }
    frame.render_widget(Paragraph::new(out_lines), inner);

    if app.live {
        let x = inner.x + 2 + cursor_pos.1 as u16;
        let y = inner.y + (cursor_pos.0.saturating_sub(scroll)) as u16;
        let x = x.min(inner.x + inner.width.saturating_sub(1));
        let y = y.min(inner.y + inner.height.saturating_sub(1));
        Some((x, y))
    } else {
        None
    }
}

fn draw_slash_popup(frame: &mut Frame, input_area: Rect, app: &App) {
    let th = &app.theme;
    let matches = app.slash_matches();
    if matches.is_empty() {
        return;
    }
    let n = matches.len().min(6);
    let height = (n + 2) as u16;
    let width = 60u16.min(frame.area().width);
    let x = input_area.x + 2;
    let y = input_area.y.saturating_sub(height);
    let popup = Rect { x, y: y.max(frame.area().y), width, height };

    frame.render_widget(Clear, popup);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim(th.yellow))
        .style(Style::default().bg(th.surface1))
        .title(Line::from(vec![
            Span::styled(" ⌘ ", dim(th.yellow)),
            Span::styled("COMMANDS", bold(th.text)),
        ]))
        .title(Line::from(Span::styled(" Tab complete · ↑↓ ", dim(th.overlay0))).right_aligned());
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let sel = app.slash_sel % matches.len().max(1);
    let mut lines: Vec<Line<'static>> = Vec::new();
    for (i, (cmd, desc)) in matches.iter().take(n).enumerate() {
        let highlight = i == sel;
        let style = if highlight {
            Style::default().fg(th.on_accent).bg(th.aqua).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(th.text)
        };
        lines.push(Line::from(vec![
            Span::styled(if highlight { " ▸ " } else { "   " }.to_string(), style),
            Span::styled(format!("{:<12}", cmd), style),
            Span::styled(
                format!(" {}", truncate(desc, (inner.width as usize).saturating_sub(18))),
                if highlight { style } else { dim(th.subtext0) },
            ),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_permission_box(frame: &mut Frame, input_area: Rect, app: &App) {
    let Some(p) = app.pending_permission() else {
        return;
    };
    let th = &app.theme;
    let area = frame.area();
    let width = 86u16.min(area.width.saturating_sub(4));
    let inner_w = width.saturating_sub(2) as usize;

    // contenu : titre, commande (tronquée), options
    let cmd_txt = p.command.as_deref().unwrap_or(p.title.as_str());
    let cmd_lines = wrap_text(&format!("❯ {cmd_txt}"), inner_w.saturating_sub(2), 2);
    let mut opt_spans: Vec<Span<'static>> = vec![];
    let keys: Vec<(&str, &str)> = vec![
        ("y", "allow once"),
        ("a", "always allow"),
        ("n", "deny"),
    ];
    for (i, (k, lbl)) in keys.iter().enumerate() {
        if i > 0 {
            opt_spans.push(Span::styled("   ", Style::default()));
        }
        opt_spans.push(Span::styled(
            format!("[{k}]"),
            Style::default().fg(th.on_accent).bg(th.aqua).add_modifier(Modifier::BOLD),
        ));
        opt_spans.push(Span::styled(format!(" {lbl}"), dim(th.subtext0)));
    }
    let content_h = (cmd_lines.len() + 2) as u16; // titre+cmd + options
    let height = content_h + 2;
    let x = input_area.x + 2;
    let y = input_area.y.saturating_sub(height).max(area.y);
    let popup = Rect { x, y, width, height };

    frame.render_widget(Clear, popup);
    let border_col = th.yellow;
    let badge = if app.pending_permissions.len() > 1 {
        format!(" {} PENDING PERMISSIONS ", app.pending_permissions.len())
    } else {
        " PERMISSION REQUEST ".to_string()
    };
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim(border_col))
        .style(Style::default().bg(th.surface1))
        .title(Line::from(vec![
            Span::styled(" ✋ ", dim(th.yellow)),
            Span::styled(badge, bold(th.text)),
        ]))
        .title(Line::from(Span::styled(" ✎ ", dim(th.overlay0))).right_aligned());
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let mut lines: Vec<Line<'static>> = Vec::new();
    lines.push(Line::from(vec![
        Span::styled(" ", Style::default()),
        Span::styled(format!("tool: {}", truncate(&p.title, inner_w.saturating_sub(11))), dim(th.subtext0)),
    ]));
    for cl in &cmd_lines {
        lines.push(Line::from(vec![
            Span::styled(" ", Style::default()),
            Span::styled(truncate(cl, inner_w.saturating_sub(2)), bold(th.text)),
        ]));
    }
    lines.push(Line::from({
        let mut v = vec![Span::styled(" ", Style::default())];
        v.extend(opt_spans);
        v
    }));
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_tool_overlay(frame: &mut Frame, app: &App) {
    let Some(tv) = &app.tool_view else { return };
    let Some(t) = app.viewed_tool() else { return };
    let th = &app.theme;
    let screen = frame.area();
    let width = (screen.width as f32 * 0.88) as u16;
    let height = (screen.height as f32 * 0.86) as u16;
    let width = width.max(40).min(screen.width.saturating_sub(2));
    let height = height.max(8).min(screen.height.saturating_sub(2));
    let x = screen.x + (screen.width - width) / 2;
    let y = screen.y + (screen.height - height) / 2;
    let area = Rect { x, y, width, height };
    frame.render_widget(Clear, area);

    let pending = app.tool_pending_permission(&t.id);
    let status = if pending {
        "⏸ waiting for permission".to_string()
    } else {
        match t.status {
            ToolStatus::Running => format!(
                "{} running · {}",
                spinner(app.tick),
                fmt_secs(app.tick.saturating_sub(t.started_tick))
            ),
            ToolStatus::Done => {
                if t.duration_ms == 0 {
                    "✓ done".to_string()
                } else {
                    format!("✓ done in {:.1}s", t.duration_ms as f32 / 1000.0)
                }
            }
            ToolStatus::Error => "✗ error".to_string(),
        }
    };
    let border = if pending {
        th.yellow
    } else {
        match t.status {
            ToolStatus::Running => th.yellow,
            ToolStatus::Done => th.green,
            ToolStatus::Error => th.red,
        }
    };
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim(border))
        .style(Style::default().bg(th.surface1))
        .title(Line::from(vec![
            Span::styled(" ⛭ ", dim(border)),
            Span::styled(format!("{}.{}", t.ext, t.name), bold(th.text)),
            Span::styled(format!(" · {status}"), dim(th.subtext0)),
        ]))
        .title_bottom(
            Line::from(Span::styled(
                if t.status == ToolStatus::Running || pending {
                    " ↑↓ scroll · x kill / stop the tool · s stop the turn · Esc close "
                } else {
                    " ↑↓ / PgUp PgDn scroll · wheel · Esc / click outside to close "
                },
                dim(th.overlay0),
            ))
            .right_aligned(),
        );
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let cw = inner.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();

    // commande complète — ou diff complet pour write/edit
    if let Some(f) = &t.file {
        if f.write {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("✎ write · {}", f.path),
                    bold(th.aqua),
                ),
                Span::styled(format!(" · {} lines", f.after.lines().count()), dim(th.subtext0)),
            ]));
        } else {
            let (rows, _, _) = edit_diff_rows(&f.before, &f.after);
            for (tag, text) in &rows {
                for (i, wl) in wrap_text(text, cw.saturating_sub(2), usize::MAX).iter().enumerate() {
                    let mark = if i == 0 { format!("{tag} ") } else { "  ".to_string() };
                    let col = match tag {
                        '-' => th.red,
                        '+' => th.green,
                        _ => th.overlay0,
                    };
                    lines.push(Line::from(vec![
                        Span::styled(mark, bold(col)),
                        Span::styled(wl.clone(), dim(col)),
                    ]));
                }
            }
        }
    } else {
        for cl in wrap_text(&format!("$ {}", t.args), cw, 6).iter() {
            lines.push(Line::from(Span::styled(cl.clone(), bold(th.aqua))));
        }
    }
    lines.push(Line::from(Span::styled("─".repeat(cw), dim(th.overlay0))));

    let header_lines = lines.len();
    // sortie complète
    if t.output.is_empty() {
        lines.push(Line::from(Span::styled(
            if pending {
                "  ⏸ waiting for your approval — answer y / a / n"
            } else if t.status == ToolStatus::Running {
                "  (no output yet…)"
            } else {
                "  (no output)"
            },
            dim(th.subtext0),
        )));
    } else {
        for out_line in &t.output {
            for wl in wrap_text(out_line, cw, usize::MAX) {
                lines.push(Line::from(Span::styled(wl, dim(th.subtext1))));
            }
        }
    }

    let view_h = (inner.height as usize).saturating_sub(header_lines);
    let body_total = lines.len().saturating_sub(header_lines);
    let max_scroll = body_total.saturating_sub(view_h);
    let scroll = tv.scroll.min(max_scroll);
    let visible: Vec<Line<'static>> = lines
        .into_iter()
        .skip(scroll)
        .take(inner.height as usize)
        .collect();
    frame.render_widget(Paragraph::new(visible), inner);

    // position dans la sortie
    if body_total > view_h {
        let pos = format!(" {}–{} / {} ", scroll + 1, (scroll + view_h).min(body_total), body_total);
        let r = Rect {
            x: area.x + 2,
            y: area.y + area.height.saturating_sub(1),
            width: (UnicodeWidthStr::width(pos.as_str()) as u16).min(area.width.saturating_sub(4)),
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(pos, dim(th.overlay0))))
                .style(Style::default().bg(th.surface1)),
            r,
        );
    }
}

fn draw_picker(frame: &mut Frame, input_area: Rect, app: &App) {
    let Some(p) = &app.picker else { return };
    let th = &app.theme;
    let items = app.picker_items();
    if items.is_empty() {
        return;
    }
    let (title, icon) = match p.kind {
        PickerKind::Resume => ("RESUME SESSION", "⟲"),
        PickerKind::Model => ("CHOOSE A MODEL", "◆"),
        PickerKind::Provider => ("CHOOSE A PROVIDER", "◆"),
    };
    let visible = items.len().min(9);
    let height = (visible + 2) as u16;
    let width = 78u16.min(frame.area().width.saturating_sub(4));
    let x = input_area.x + 2;
    let y = input_area.y.saturating_sub(height);
    let popup = Rect { x, y: y.max(frame.area().y), width, height };

    frame.render_widget(Clear, popup);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim(th.aqua))
        .style(Style::default().bg(th.surface1))
        .title(Line::from(vec![
            Span::styled(format!(" {icon} "), dim(th.aqua)),
            Span::styled(title, bold(th.text)),
        ]))
        .title(Line::from(Span::styled(" ↑↓ select · Enter confirm · Esc cancel ", dim(th.overlay0))).right_aligned());
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let sel = p.sel.min(items.len().saturating_sub(1));
    let start = if sel >= visible { sel + 1 - visible } else { 0 };
    let inner_w = inner.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();
    for (i, (_, label, detail)) in items.iter().enumerate().skip(start).take(visible) {
        let highlight = i == sel;
        let style = if highlight {
            Style::default().fg(th.on_accent).bg(th.aqua).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(th.text)
        };
        let lbl = fit(label, inner_w.saturating_sub(20));
        let det_w = inner_w.saturating_sub(UnicodeWidthStr::width(lbl.as_str()) + 6);
        lines.push(Line::from(vec![
            Span::styled(if highlight { " ▸ " } else { "   " }.to_string(), style),
            Span::styled(lbl, style),
            Span::styled("  ", style),
            Span::styled(
                truncate(detail, det_w.max(6)),
                if highlight { style } else { dim(th.overlay0) },
            ),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Ligne du bas : infos git à gauche, session à droite (les raccourcis sont
/// accessibles via la commande `/shortcut`).
fn draw_footer(frame: &mut Frame, area: Rect, app: &App) {
    let th = &app.theme;
    let right = if let Some(f) = &app.subagent_focus {
        format!(" ↳ sub-agent #{} · Esc ← main ", fit(&f.id, 14))
    } else {
        format!(" session #{} ", fit(&app.session, 14))
    };
    let total = area.width as usize;
    let rw = UnicodeWidthStr::width(right.as_str());
    let max_left = total.saturating_sub(rw + 1);

    let mut left = git_spans(app);
    if spans_width(&left) > max_left {
        left = clip_spans(left, max_left, th);
    }
    let lw = spans_width(&left);
    let pad = total.saturating_sub(lw + rw).max(1);
    left.push(Span::styled(" ".repeat(pad), Style::default()));
    left.push(Span::styled(right, dim(th.subtext0)));
    frame.render_widget(Paragraph::new(Line::from(left)), area);
}

// ---------------------------------------------------------------------------
// Entrée principale de rendu
// ---------------------------------------------------------------------------

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let th = &app.theme;
    // fond global
    frame.render_widget(Block::default().style(Style::default().bg(th.bg)), area);

    // Footer pleine largeur en bas. Au-dessus : panneau principal à gauche
    // (conversation + input MESSAGE à sa largeur), espace d'une colonne, puis
    // la sidebar à droite sur toute la hauteur.
    let rows = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(area);
    let content = rows[0];
    let footer = rows[1];

    let cols = if app.sidebar_hidden {
        // Alt+B : sidebar masquée, la conversation prend toute la largeur
        app.sessions_hit.clear();
        app.proc_hit.clear();
        None
    } else {
        Some(
            Layout::horizontal([
                Constraint::Min(50),
                Constraint::Length(1),
                Constraint::Length(36),
            ])
            .split(content),
        )
    };
    let main_rect = match &cols {
        Some(c) => c[0],
        None => content,
    };
    let input_lines = input_line_count(app, main_rect.width.saturating_sub(4));
    let input_h = (2 + input_lines).min(main_rect.height.saturating_sub(1));
    // carte QUEUE (messages tapés pendant que goose est occupé), juste au-dessus
    // de l'input : visible seulement quand la file n'est pas vide.
    let queue_h = queue_height(app, main_rect.height);
    let mut main_cons = vec![Constraint::Min(1)];
    if queue_h > 0 {
        main_cons.push(Constraint::Length(queue_h));
    }
    main_cons.push(Constraint::Length(input_h));
    let main_rows = Layout::vertical(main_cons).split(main_rect);
    let chat_area = main_rows[0];
    let (queue_area, input_area) = if queue_h > 0 {
        (Some(main_rows[1]), main_rows[2])
    } else {
        (None, main_rows[1])
    };

    draw_chat(frame, chat_area, app);
    if let Some(qa) = queue_area {
        draw_queue(frame, qa, app);
    }

    // surbrillance de la sélection souris dans la conversation
    if let Some(sel) = app.sel {
        highlight_selection(frame, app, sel);
    }

    let cursor = draw_input(frame, input_area, app);

    if let Some(cols) = cols {
        // Hauteurs fixes pour toutes les cartes de la sidebar (5 lignes de
        // processus, 3 d'activité) : un shell qui démarre ou se termine ne
        // décale plus les autres cartes. Seule SESSION reste flexible.
        let right = Layout::vertical([
            Constraint::Length(10),
            Constraint::Length(7),
            Constraint::Length(5),
            Constraint::Length(7),
            Constraint::Min(6),
            Constraint::Length(5),
        ])
        .split(cols[2]);
        draw_header(frame, right[0], app);
        draw_processes(frame, right[1], app);
        draw_activity(frame, right[2], app);
        draw_helix(frame, right[3], app);
        draw_session_panel(frame, right[4], app);
        draw_model_panel(frame, right[5], app);
    }
    if app.picker.is_some() {
        draw_picker(frame, input_area, app);
    } else if app.pending_permission().is_some() {
        draw_permission_box(frame, input_area, app);
    } else if app.input.starts_with('/') {
        draw_slash_popup(frame, input_area, app);
    }
    draw_footer(frame, footer, app);

    if app.tool_view.is_some() {
        draw_tool_overlay(frame, app);
    }

    if let Some((x, y)) = cursor {
        if app.pending_permission().is_none()
            && app.picker.is_none()
            && app.tool_view.is_none()
            && !app.input.starts_with('/')
        {
            frame.set_cursor_position((x, y));
        }
    }
}

fn highlight_selection(frame: &mut Frame, app: &App, sel: crate::app::Selection) {
    let inner = app.chat_inner;
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let clamp = |p: (u16, u16)| -> (u16, u16) {
        (
            p.0.clamp(inner.x, inner.x + inner.width.saturating_sub(1)),
            p.1.clamp(inner.y, inner.y + inner.height.saturating_sub(1)),
        )
    };
    let (a_x, a_y) = clamp(sel.anchor);
    let (c_x, c_y) = clamp(sel.cursor);
    let ((sx, sy), (ex, ey)) = if (a_y, a_x) <= (c_y, c_x) {
        ((a_x, a_y), (c_x, c_y))
    } else {
        ((c_x, c_y), (a_x, a_y))
    };
    let buf = frame.buffer_mut();
    for y in sy..=ey {
        let x0 = if y == sy { sx } else { inner.x };
        let x1 = if y == ey { ex } else { inner.x + inner.width.saturating_sub(1) };
        for x in x0..=x1 {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.modifier.insert(Modifier::REVERSED);
            }
        }
    }
}

/// Nombre de lignes affichées par l'input (wrap sur la largeur donnée).
fn input_line_count(app: &App, text_w: u16) -> u16 {
    let w = text_w.max(10) as usize;
    let mut lines: usize = 1;
    let mut cur = 0usize;
    for ch in app.input.chars() {
        if ch == '\n' {
            lines += 1;
            cur = 0;
            continue;
        }
        let cw = UnicodeWidthChar::width(ch).unwrap_or(1).max(1);
        if cur + cw > w {
            lines += 1;
            cur = 0;
        }
        cur += cw;
    }
    lines.clamp(1, 6) as u16
}

// ---------------------------------------------------------------------------
// Charts & gauges « en points » (styles braille / stipple / density)
// ---------------------------------------------------------------------------

const DOT_ORDER: [u8; 8] = [0x40, 0x80, 0x04, 0x20, 0x02, 0x10, 0x01, 0x08];

fn value_color(th: &Theme, f: f32) -> Color {
    th.scale_at(0.125 + 0.43 * f.clamp(0.0, 1.0))
}

fn resample_max(data: &[u64], n: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(n);
    if data.is_empty() || n == 0 {
        return out;
    }
    let len = data.len();
    for i in 0..n {
        if len >= n {
            let a = i * len / n;
            let b = (((i + 1) * len / n).max(a + 1)).min(len);
            out.push(data[a..b].iter().copied().max().unwrap_or(0) as f32);
        } else {
            let idx = (i * len / n).min(len - 1);
            out.push(data[idx] as f32);
        }
    }
    out
}

fn grid_set(grid: &mut [u8], w: usize, dw: usize, dh: usize, dx: usize, dy: isize) {
    if dx >= dw || dy < 0 || dy as usize >= dh {
        return;
    }
    let (dx, dy) = (dx, dy as usize);
    let bit = match (dx % 2, dy % 4) {
        (0, 0) => 0x01,
        (0, 1) => 0x02,
        (0, 2) => 0x04,
        (1, 0) => 0x08,
        (1, 1) => 0x10,
        (1, 2) => 0x20,
        (0, 3) => 0x40,
        (1, 3) => 0x80,
        _ => 0,
    };
    grid[(dy / 4) * w + dx / 2] |= bit;
}

fn render_braille_rows(frame: &mut Frame, area: Rect, grid: &[u8], colors: &[Color]) {
    let w = area.width as usize;
    let h = area.height as usize;
    for cy in 0..h {
        let mut spans: Vec<Span<'static>> = Vec::new();
        let mut cur = String::new();
        let mut cur_col: Option<Color> = None;
        for cx in 0..w {
            let b = grid[cy * w + cx];
            let ch = if b == 0 {
                ' '
            } else {
                char::from_u32(0x2800 + b as u32).unwrap_or(' ')
            };
            let col = colors.get(cx).copied().unwrap_or(Color::Reset);
            if cur_col == Some(col) {
                cur.push(ch);
            } else {
                if !cur.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut cur), dim(cur_col.unwrap_or(col))));
                }
                cur.push(ch);
                cur_col = Some(col);
            }
        }
        if !cur.is_empty() {
            spans.push(Span::styled(cur, dim(cur_col.unwrap_or(Color::Reset))));
        }
        let r = Rect {
            x: area.x,
            y: area.y + cy as u16,
            width: area.width,
            height: 1,
        };
        frame.render_widget(Paragraph::new(Line::from(spans)), r);
    }
}

fn draw_spark(
    frame: &mut Frame,
    area: Rect,
    data: &[u64],
    max: u64,
    th: &Theme,
    style: DotStyle,
    bg: Color,
) {
    let w = area.width as usize;
    let h = area.height as usize;
    if w == 0 || h == 0 || data.is_empty() {
        return;
    }
    let maxv = max.max(1) as f32;
    match style {
        DotStyle::Blocks => {
            let spark = Sparkline::default()
                .data(data.iter().copied())
                .max(max)
                .style(Style::default().fg(th.green).bg(bg));
            frame.render_widget(spark, area);
        }
        // Mix : les sparklines/charts sont en braille (petits points, courbe lisible).
        DotStyle::Braille | DotStyle::Mix => {
            // Courbe en braille (2x4 points par cellule), interpolation linéaire.
            let dw = w * 2;
            let dh = h * 4;
            let mut grid = vec![0u8; w * h];
            let n = data.len();
            let mut prev_y: Option<f32> = None;
            for dx in 0..dw {
                let x = if dw <= 1 {
                    0.0
                } else {
                    dx as f32 * (n as f32 - 1.0) / (dw as f32 - 1.0)
                };
                let i = (x.floor() as usize).min(n - 1);
                let f = x - i as f32;
                let a = data[i] as f32;
                let b = if i + 1 < n { data[i + 1] as f32 } else { a };
                let v = a + (b - a) * f;
                let norm = (v / maxv).clamp(0.0, 1.0);
                let y = (dh as f32 - 1.0) * (1.0 - norm);
                if let Some(py) = prev_y {
                    let (lo, hi) = if py < y { (py, y) } else { (y, py) };
                    let mut yy = lo;
                    while yy <= hi {
                        grid_set(&mut grid, w, dw, dh, dx, yy.round() as isize);
                        yy += 1.0;
                    }
                }
                grid_set(&mut grid, w, dw, dh, dx, y.round() as isize);
                grid_set(&mut grid, w, dw, dh, dx, y.round() as isize + 1);
                prev_y = Some(y);
            }
            let vals = resample_max(data, w);
            let colors: Vec<Color> = vals
                .iter()
                .map(|v| value_color(th, v / maxv))
                .collect();
            render_braille_rows(frame, area, &grid, &colors);
        }
        DotStyle::Stipple => {
            // Barres en colonnes de points : un "•" par ligne remplie.
            let vals = resample_max(data, w);
            for cy in 0..h {
                let row_from_bottom = h - 1 - cy;
                let mut spans: Vec<Span<'static>> = Vec::with_capacity(w);
                for cx in 0..w {
                    let f = (vals[cx] / maxv).clamp(0.0, 1.0);
                    let filled = (f * h as f32).round() as usize;
                    let (ch, col) = if row_from_bottom < filled {
                        ('•', value_color(th, f))
                    } else if row_from_bottom == 0 {
                        ('·', th.surface2)
                    } else {
                        (' ', th.subtext0)
                    };
                    spans.push(Span::styled(ch.to_string(), dim(col)));
                }
                let r = Rect {
                    x: area.x,
                    y: area.y + cy as u16,
                    width: area.width,
                    height: 1,
                };
                frame.render_widget(Paragraph::new(Line::from(spans)), r);
            }
        }
        DotStyle::Density => {
            // Matrice de points : chaque cellule braille porte k/8 points selon la valeur.
            let vals = resample_max(data, w);
            let mut grid = vec![0u8; w * h];
            let mut colors: Vec<Color> = vec![th.surface2; w];
            for cx in 0..w {
                let f = (vals[cx] / maxv).clamp(0.0, 1.0);
                let k = (f * 8.0).round() as usize;
                let bits = DOT_ORDER.iter().take(k).fold(0u8, |acc, b| acc | b);
                for cy in 0..h {
                    grid[cy * w + cx] = bits;
                }
                if k > 0 {
                    colors[cx] = value_color(th, f);
                }
            }
            render_braille_rows(frame, area, &grid, &colors);
        }
    }
}

fn gauge_spans(
    value: f32,
    width: usize,
    th: &Theme,
    style: DotStyle,
    col: Color,
) -> Vec<Span<'static>> {
    let v = value.clamp(0.0, 1.0);
    match style {
        DotStyle::Blocks => {
            let filled = ((v * width as f32).round() as usize).min(width);
            vec![
                Span::styled("█".repeat(filled), dim(col)),
                Span::styled("░".repeat(width - filled), dim(th.surface2)),
            ]
        }
        DotStyle::Braille => {
            let lit = (v * (width * 8) as f32).round() as usize;
            let full = lit / 8;
            let rem = lit % 8;
            let mut spans: Vec<Span<'static>> = Vec::new();
            let mut cur = String::new();
            let mut cur_col: Option<Color> = None;
            for i in 0..width {
                let k = if i < full {
                    8
                } else if i == full {
                    rem
                } else {
                    0
                };
                let bits = DOT_ORDER.iter().take(k).fold(0u8, |acc, b| acc | b);
                let ch = if bits == 0 {
                    ' '
                } else {
                    char::from_u32(0x2800 + bits as u32).unwrap_or(' ')
                };
                let c = if k > 0 { col } else { th.surface2 };
                if cur_col == Some(c) {
                    cur.push(ch);
                } else {
                    if !cur.is_empty() {
                        spans.push(Span::styled(
                            std::mem::take(&mut cur),
                            dim(cur_col.unwrap_or(th.text)),
                        ));
                    }
                    cur.push(ch);
                    cur_col = Some(c);
                }
            }
            if !cur.is_empty() {
                spans.push(Span::styled(cur, dim(cur_col.unwrap_or(col))));
            }
            spans
        }
        DotStyle::Stipple => {
            let dots = ((v * width as f32).round() as usize).min(width);
            vec![
                Span::styled("●".repeat(dots), dim(col)),
                Span::styled("·".repeat(width - dots), dim(th.overlay0)),
            ]
        }
        // Mix : gauges & barres de chargement (tools dans le chat) en densité, "plein".
        DotStyle::Density | DotStyle::Mix => {
            let k = (v * 8.0).round() as usize;
            let bits = DOT_ORDER.iter().take(k).fold(0u8, |acc, b| acc | b);
            let ch = if bits == 0 {
                ' '
            } else {
                char::from_u32(0x2800 + bits as u32).unwrap_or(' ')
            };
            let c = if k == 0 { th.surface2 } else { col };
            vec![Span::styled(ch.to_string().repeat(width), dim(c))]
        }
    }
}

#[allow(dead_code)]
fn _alignment_hint(_: Alignment, _: Msg) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::DotStyle;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    #[test]
    fn input_card_scrolls_to_keep_cursor_visible() {
        let th = Theme::terminal();
        let mut app = App::new(th, false, true, DotStyle::Mix);
        app.live = true;
        app.input = (1..=12)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        app.cursor = app.input.len();

        let mut terminal = Terminal::new(TestBackend::new(60, 20)).unwrap();
        let area = Rect::new(0, 0, 60, 8); // inner height = 6 rows
        let mut cur = None;
        terminal
            .draw(|f| {
                cur = draw_input(f, area, &app);
            })
            .unwrap();

        // 12 lines, 6 visible: the last line sits on the last inner row
        let (_, y) = cur.unwrap();
        assert_eq!(y, area.y + 1 + 5);

        let buf = terminal.backend().buffer();
        let mut screen = String::new();
        for row in 0..8 {
            for col in 0..60 {
                screen.push_str(buf.cell((col, row)).unwrap().symbol());
            }
            screen.push('\n');
        }
        assert!(screen.contains("line 12"), "last line must be visible:\n{screen}");
        assert!(screen.contains("line 7"), "scrolled page starts at line 7:\n{screen}");
        assert!(!screen.contains("line 6"), "line 6 should be scrolled out:\n{screen}");
        assert!(screen.contains("7–12/12 lines"), "scroll indicator missing:\n{screen}");
    }

    #[test]
    fn subagent_focus_is_marked_and_has_back_affordances() {
        use crate::app::{SubAgent, SubAgentFocus, SubAgentStatus};
        let th = Theme::terminal();
        let mut app = App::new(th, true, false, DotStyle::Mix);
        app.subagents.push(SubAgent {
            id: "20261224_70".into(),
            task: "Research the API".into(),
            tool_id: "tool-1".into(),
            cwd: "/tmp".into(),
            started_tick: 0,
            finished_tick: None,
            status: SubAgentStatus::Running,
        });
        app.subagent_focus = Some(SubAgentFocus {
            id: "20261224_70".into(),
            task: "Research the API".into(),
            parent_input: String::new(),
            parent_cursor: 0,
            parent_queue: Default::default(),
            parent_permissions: Default::default(),
            parent_prompt_in_flight: false,
            parent_follow: true,
            parent_scroll_back: 0,
        });

        let mut terminal = Terminal::new(TestBackend::new(140, 42)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();

        let buf = terminal.backend().buffer();
        let mut screen = String::new();
        for row in 0..42 {
            for col in 0..140 {
                screen.push_str(buf.cell((col, row)).unwrap().symbol());
            }
            screen.push('\n');
        }
        assert!(screen.contains("SUB-AGENT"), "sub-agent marker missing:\n{screen}");
        assert!(screen.contains("← main (Esc)"), "back chip missing:\n{screen}");
        assert!(screen.contains("MESSAGE → SUB-AGENT"), "input not marked:\n{screen}");
        assert!(screen.contains("sub-agent · "), "process row missing:\n{screen}");
        assert!(screen.contains("▸"), "focused sub-agent marker missing:\n{screen}");
        assert!(screen.contains("main ·"), "main row missing:\n{screen}");
        assert!(app.subagent_back_hit.is_some(), "back chip must be clickable");
        assert!(app.proc_hit.iter().any(|(_, t)| matches!(t, ProcTarget::Main)));
        assert!(app
            .proc_hit
            .iter()
            .any(|(_, t)| matches!(t, ProcTarget::SubAgent(id) if id == "20261224_70")));
    }

    #[test]
    fn subagent_transcript_hides_harness_noise_and_json_wrap() {
        let th = Theme::terminal();
        let mut app = App::new(th, true, false, DotStyle::Mix);
        app.msgs = vec![
            Msg {
                role: Role::User,
                text: "Subagent ID: 20261224_81\n\nTâche de test : attendre".into(),
                tool: None,
                streaming: false,
            },
            Msg {
                role: Role::User,
                text: "<turn-context>\n<current-time>2026-12-24 05:03:00 +02:00</current-time>\n</turn-context>".into(),
                tool: None,
                streaming: false,
            },
            Msg {
                role: Role::Tool,
                text: String::new(),
                tool: Some(ToolInfo {
                    id: "t1".into(),
                    ext: "tool".into(),
                    name: "final_output".into(),
                    args: "sous-agent réveillé et prêt".into(),
                    output: Vec::new(),
                    status: ToolStatus::Done,
                    started_tick: 0,
                    eta_ticks: 0,
                    duration_ms: 0,
                    file: None,
                }),
                streaming: false,
            },
            Msg {
                role: Role::Assistant,
                text: "{\"summary\":\"sous-agent réveillé et prêt\"}".into(),
                tool: None,
                streaming: false,
            },
        ];

        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let buf = terminal.backend().buffer();
        let mut screen = String::new();
        for row in 0..40 {
            for col in 0..120 {
                screen.push_str(buf.cell((col, row)).unwrap().symbol());
            }
            screen.push('\n');
        }
        assert!(!screen.contains("Subagent ID:"), "harness prefix leaked:\n{screen}");
        assert!(!screen.contains("turn-context"), "turn-context leaked:\n{screen}");
        assert!(!screen.contains("{\"summary\""), "raw JSON summary leaked:\n{screen}");
        assert!(!screen.contains("final_output"), "final_output box must not duplicate the reply:\n{screen}");
        assert!(screen.contains("Tâche de test : attendre"), "task text missing:\n{screen}");
        assert!(screen.contains("sous-agent réveillé et prêt"), "summary missing:\n{screen}");
        assert_eq!(
            screen.matches("sous-agent réveillé et prêt").count(),
            1,
            "the reply must appear exactly once:\n{screen}"
        );
    }

    #[test]
    fn queue_is_visible_and_line_counter_sits_on_input_border() {
        let th = Theme::terminal();
        let mut app = App::new(th, true, true, DotStyle::Mix);
        app.live = false;
        // un long transcript pour que le compteur de lignes soit affiché
        app.msgs = (0..80)
            .map(|i| Msg {
                role: Role::Assistant,
                text: format!("message {i}"),
                tool: None,
                streaming: false,
            })
            .collect();
        app.queue.push_back("next queued message".into());
        app.queue.push_back("second one".into());

        let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let buf = terminal.backend().buffer();
        let rows: Vec<String> = (0..40)
            .map(|row| {
                (0..120)
                    .map(|col| buf.cell((col, row)).unwrap().symbol().to_string())
                    .collect::<String>()
            })
            .collect();
        let screen = rows.join("\n");

        let queue_row = rows.iter().position(|r| r.contains("QUEUE")).expect("queue card missing");
        let input_row = rows
            .iter()
            .position(|r| r.contains("MESSAGE") && r.contains("lines"))
            .expect("line counter must sit on the input's top border");
        assert!(rows[queue_row].contains("2 queued"), "queue count missing:\n{screen}");
        assert!(rows[queue_row + 1].contains("next queued message"), "next message missing:\n{screen}");
        assert!(rows[queue_row + 2].contains("+1 more queued"), "follow-up count missing:\n{screen}");
        assert!(input_row > queue_row + 2, "queue card must sit above the input");
        // le compteur de lignes est bien sur la bordure haute de l'input, à droite
        assert!(rows[input_row].contains(" / 160 lines"), "line counter missing on input border:\n{screen}");
        let col_counter = rows[input_row].find("lines").unwrap();
        assert!(col_counter > 80, "line counter should be right-aligned:\n{}", rows[input_row]);
        // ... et plus en bas à gauche du panneau de conversation
        let foot = &rows[input_row - 1];
        assert!(!foot.contains("lines"), "old bottom-left counter still rendered:\n{foot}");
    }

    #[test]
    fn file_edits_render_as_compact_diff() {
        let th = Theme::terminal();
        let app = App::new(th, true, false, DotStyle::Mix);

        let edit = ToolInfo {
            id: "e1".into(),
            ext: "developer".into(),
            name: "edit".into(),
            args: "src/ui.rs".into(),
            output: vec!["Edited src/ui.rs (1 lines -> 2 lines)".into()],
            status: ToolStatus::Done,
            started_tick: 0,
            eta_ticks: 0,
            duration_ms: 420,
            file: Some(FileChange {
                path: "src/ui.rs".into(),
                before: "old line".into(),
                after: "new line 1\nnew line 2".into(),
                write: false,
            }),
        };
        let text: String = tool_box(&edit, 80, &app, &th)
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|sp| sp.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("edit · src/ui.rs"), "verb+path missing:\n{text}");
        assert!(text.contains("+2") && text.contains("−1"), "diff stats missing:\n{text}");
        assert!(text.contains("- old line"), "removed line missing:\n{text}");
        assert!(text.contains("+ new line 1"), "added line missing:\n{text}");
        assert!(!text.contains("before:"), "raw args leaked:\n{text}");
        assert!(!text.contains("Edited src/ui.rs"), "verbose output leaked:\n{text}");

        let write = ToolInfo {
            id: "w1".into(),
            ext: "developer".into(),
            name: "write".into(),
            args: "src/new.rs".into(),
            output: vec!["Created src/new.rs (3 lines)".into()],
            status: ToolStatus::Done,
            started_tick: 0,
            eta_ticks: 0,
            duration_ms: 90,
            file: Some(FileChange {
                path: "src/new.rs".into(),
                before: String::new(),
                after: "a\nb\nc".into(),
                write: true,
            }),
        };
        let text: String = tool_box(&write, 80, &app, &th)
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|sp| sp.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("write · src/new.rs"), "write header missing:\n{text}");
        assert!(text.contains("+3"), "write line count missing:\n{text}");
        assert!(!text.contains("Created src/new.rs"), "verbose output leaked:\n{text}");
    }

    #[test]
    fn tidy_assistant_text_unwraps_summary() {
        assert_eq!(
            tidy_assistant_text("{\"summary\":\"salut\\nça va ?\"}"),
            "salut\nça va ?"
        );
        // en cours de streaming : l'emballage disparaît au vol
        assert_eq!(tidy_assistant_text("{\"summary\":\"salut\\nça"), "salut\nça");
        assert_eq!(tidy_assistant_text("texte normal"), "texte normal");
        assert_eq!(tidy_assistant_text("{\"a\":1}"), "{\"a\":1}");
    }
}

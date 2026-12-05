//! gianni's visual identity: a pixel wordmark rendered with half blocks and an
//! ordered-dither (Bayer) gradient, a dither-dissolve entrance, Italian copy.

use super::theme::{self, Rgb};
use std::io::Write;
use std::time::Duration;

/// 8×8 Bayer matrix, values 0..64.
const BAYER: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

pub fn bayer(x: usize, y: usize) -> f32 {
    (BAYER[y % 8][x % 8] as f32 + 0.5) / 64.0
}

/// Lowercase pixel font. Rows 0-1: i-dot area, 2-6: x-height, 7-8: descender.
const GLYPHS: &[(char, [&str; 9])] = &[
    ('g', ["......", "......", ".####.", "##..##", "##..##", "##..##", ".#####", "....##", ".####."]),
    ('i', ["##", "..", "##", "##", "##", "##", "##", "..", ".."]),
    ('a', ["......", "......", ".####.", "....##", ".#####", "##..##", ".#####", "......", "......"]),
    ('n', ["......", "......", "#####.", "##..##", "##..##", "##..##", "##..##", "......", "......"]),
];

#[derive(Clone, Copy, PartialEq)]
enum Px {
    Off,
    On(Rgb),
}

/// Letter mask (column-major) of a word plus the columns holding i-dots.
fn mask(word: &str) -> (Vec<Vec<bool>>, Vec<usize>) {
    let mut cols: Vec<Vec<bool>> = Vec::new();
    let mut dots: Vec<usize> = Vec::new();
    for (n, ch) in word.chars().enumerate() {
        let Some((_, g)) = GLYPHS.iter().find(|(c, _)| *c == ch) else { continue };
        if n > 0 {
            cols.push(vec![false; 10]);
            cols.push(vec![false; 10]);
        }
        for x in 0..g[0].len() {
            let mut col = vec![false; 10];
            for (y, row) in g.iter().enumerate() {
                col[y] = row.as_bytes()[x] == b'#';
            }
            if ch == 'i' {
                dots.push(cols.len());
            }
            cols.push(col);
        }
    }
    (cols, dots)
}

fn dot_color(dots: &[usize], x: usize) -> Rgb {
    let p = theme::pal();
    if dots.iter().position(|c| *c == x).unwrap_or(0) < 2 {
        p.flag.0
    } else {
        p.flag.1
    }
}

/// Pixel wordmark: smooth gradient fill, tricolore i-dots, hard drop shadow.
#[allow(clippy::needless_range_loop)] // a 2D pixel grid reads clearer with indices
fn pixels(word: &str) -> Vec<Vec<Px>> {
    let p = theme::pal();
    let (mut cols, dots) = mask(word);
    cols.push(vec![false; 10]); // room for the shadow
    let w = cols.len();
    let h = 10;
    let lit = |x: usize, y: usize| x < w && y < h && cols[x][y];
    let mut grid = vec![vec![Px::Off; w]; h];
    for x in 0..w {
        for y in 0..h {
            if lit(x, y) {
                grid[y][x] = if y == 0 && dots.contains(&x) {
                    Px::On(dot_color(&dots, x))
                } else {
                    let t = (x as f32 / (w - 1) as f32) * 0.92 + (y as f32 / h as f32) * 0.12;
                    Px::On(theme::lerp(p.accent, p.accent2, t))
                };
            } else if x > 0 && y > 0 && lit(x - 1, y - 1) {
                grid[y][x] = Px::On(p.shadow);
            }
        }
    }
    grid
}

/// The word lit by a sunset (letters filled with an ordered-dithered sky
/// gradient) and mirrored on dark water below, rippling with `wave`.
#[allow(clippy::needless_range_loop)]
fn sunset(word: &str, wave: usize) -> Vec<Vec<Px>> {
    let p = theme::pal();
    let (mut cols, dots) = mask(word);
    cols.push(vec![false; 10]);
    let w = cols.len();
    let h = 14usize;
    let lit = |x: i32, y: i32| x >= 0 && y >= 0 && (x as usize) < w && y < 10 && cols[x as usize][y as usize];
    let stops = [p.sun, p.sky[3], p.sky[2], p.accent];
    let mut grid = vec![vec![Px::Off; w]; h];
    for y in 0..10 {
        for x in 0..w {
            if lit(x as i32, y as i32) {
                grid[y][x] = if y == 0 && dots.contains(&x) {
                    Px::On(dot_color(&dots, x))
                } else {
                    let f = ((y as f32 - 1.5) / 7.5).clamp(0.0, 1.0) * 3.0;
                    let i = (f.floor() as usize).min(2);
                    Px::On(if f - i as f32 > bayer(x, y) { stops[i + 1] } else { stops[i] })
                };
            } else if x > 0 && y > 0 && lit(x as i32 - 1, y as i32 - 1) {
                grid[y][x] = Px::On(p.shadow);
            }
        }
    }
    // water: rows 10..15 reflect the x-height (rows 6, 5, 4, ...) with ripples
    for k in 0..(h - 10) {
        let y = 10 + k;
        let shift = ((k as f32 * 1.3 + wave as f32 * 0.45).sin() * 1.2).round() as i32;
        let fade = 0.85 - k as f32 * 0.17;
        for x in 0..w {
            let cx = x.min(w - 1 - x);
            if cx + k.min(h - 1 - y) < 1 {
                continue; // soften the corners
            }
            let src = 6 - k as i32;
            let b = bayer(x + wave, y);
            grid[y][x] = if lit(x as i32 - shift, src) && b < fade {
                Px::On(theme::lerp(p.sea[2], p.sea[1], k as f32 / 5.0))
            } else if b < 0.18 - k as f32 * 0.03 {
                Px::On(p.sea[1])
            } else {
                Px::On(p.sea[0])
            };
        }
    }
    grid
}

/// Render the grid as half-block terminal rows. `reveal` in 0..=1 dissolves
/// pixels in following the Bayer threshold.
#[allow(clippy::needless_range_loop)]
fn render(grid: &[Vec<Px>], reveal: f32) -> Vec<String> {
    let w = grid[0].len();
    let mut rows = Vec::new();
    for ty in 0..grid.len() / 2 {
        let mut s = String::new();
        for x in 0..w {
            let vis = |y: usize| -> Px {
                let p = grid[y][x];
                if reveal >= 1.0 || bayer(x * 3 + 1, y * 5 + 2) < reveal {
                    p
                } else {
                    Px::Off
                }
            };
            let (top, bot) = (vis(ty * 2), vis(ty * 2 + 1));
            let cell = match (top, bot) {
                (Px::Off, Px::Off) => " ".to_string(),
                (Px::On(c), Px::Off) => format!("\x1b[{}m▀\x1b[0m", theme::fg_code(c)),
                (Px::Off, Px::On(c)) => format!("\x1b[{}m▄\x1b[0m", theme::fg_code(c)),
                (Px::On(a), Px::On(b)) if a == b => format!("\x1b[{}m█\x1b[0m", theme::fg_code(a)),
                (Px::On(a), Px::On(b)) => format!("\x1b[{};{}m▀\x1b[0m", theme::fg_code(a), theme::bg_code(b)),
            };
            s.push_str(&cell);
        }
        rows.push(s);
    }
    rows
}

pub fn greeting() -> &'static str {
    use chrono::Timelike;
    match chrono::Local::now().hour() {
        5..=11 => "Buongiorno",
        12..=17 => "Buon pomeriggio",
        18..=23 => "Buonasera",
        _ => "Ancora sveglio?",
    }
}

const THINKING: &[&str] = &[
    "Ci ragiono",
    "Rimugino",
    "Impasto le idee",
    "Faccio due conti",
    "Preparo la moka",
    "Metto insieme i pezzi",
    "Studio la situazione",
    "Assaggio il sugo",
    "Ci penso un attimo",
    "Giro la pasta",
];

const AFTER_TOOLS: &[&str] = &["Tiro le somme", "Guardo i risultati", "Ragiono su quello che ho visto", "Metto in ordine"];

fn pick(list: &'static [&'static str]) -> &'static str {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos() as usize).unwrap_or(0);
    list[(n / 7) % list.len()]
}

pub fn thinking() -> &'static str {
    pick(THINKING)
}

pub fn after_tools() -> &'static str {
    pick(AFTER_TOOLS)
}

/// The startup banner, in the style chosen in the settings.
pub fn banner(info: &[String]) {
    let mut err = std::io::stderr();
    let prefs = theme::prefs();
    let style = prefs.banner.as_str();
    if style == "off" {
        return;
    }
    if !theme::caps().color {
        let _ = writeln!(err, "\n  gianni");
        for l in info {
            let _ = writeln!(err, "  {}", theme::strip_ansi(l));
        }
        let _ = writeln!(err);
        return;
    }
    if style == "compatto" {
        let p = theme::pal();
        let word = theme::Style::new().bold().paint(&theme::gradient("gianni", p.accent, p.accent2));
        let mark = format!("{}{}", theme::paint(p.flag.0, "▪"), theme::paint(p.flag.1, "▪"));
        let _ = writeln!(err, "\n  {mark} {word}  {}", info.first().cloned().unwrap_or_default());
        let rest: Vec<String> = info.iter().skip(1).map(|l| theme::strip_ansi(l)).collect();
        if !rest.is_empty() {
            let line = theme::truncate(&rest.join(" · "), theme::width().saturating_sub(6));
            let _ = writeln!(err, "     {}", theme::faint(&line));
        }
        let _ = writeln!(err);
        return;
    }
    let tramonto = style != "pixel";
    let frame_grid = |f: usize| -> Vec<Vec<Px>> {
        if tramonto {
            sunset("gianni", f)
        } else {
            pixels("gianni")
        }
    };
    let gw = frame_grid(1)[0].len();
    let wide = theme::width() >= gw + 8 + 30;
    let offset = if tramonto { 1 } else { 0 };
    let compose = |rows: Vec<String>, info_visible: bool| -> Vec<String> {
        let mut out = Vec::new();
        for (i, r) in rows.iter().enumerate() {
            let mut line = format!("  {r}");
            if wide && info_visible && i >= offset {
                if let Some(t) = info.get(i - offset) {
                    line.push_str("    ");
                    line.push_str(t);
                }
            }
            out.push(line);
        }
        if !wide && info_visible {
            out.push(String::new());
            for t in info {
                out.push(format!("  {t}"));
            }
        }
        out
    };
    let _ = err.write_all(b"\n");
    if theme::animate() {
        let _ = err.write_all(b"\x1b[?25l");
        let frames = if tramonto { 30 } else { 18 };
        let mut drawn = 0;
        for f in 0..=frames {
            let reveal = (f as f32 / (frames as f32 * 0.7)).min(1.0).powf(0.8);
            let lines = compose(render(&frame_grid(f), reveal), f == frames);
            let mut s = String::new();
            if drawn > 0 {
                s.push_str(&format!("\x1b[{drawn}A\r"));
            }
            for l in &lines {
                s.push_str("\x1b[2K");
                s.push_str(l);
                s.push('\n');
            }
            drawn = lines.len();
            let _ = err.write_all(s.as_bytes());
            let _ = err.flush();
            std::thread::sleep(Duration::from_millis(24));
        }
        let _ = err.write_all(b"\x1b[?25h");
    } else {
        for l in compose(render(&frame_grid(1), 1.0), true) {
            let _ = writeln!(err, "{l}");
        }
    }
    let _ = writeln!(err);
}

/// Small preview of the banner (used by the settings panel).
pub fn banner_preview(style: &str) -> Vec<String> {
    match style {
        "off" => vec![theme::faint("(nessun banner)")],
        "compatto" => {
            let p = theme::pal();
            vec![format!(
                "{}{} {}",
                theme::paint(p.flag.0, "▪"),
                theme::paint(p.flag.1, "▪"),
                theme::Style::new().bold().paint(&theme::gradient("gianni", p.accent, p.accent2))
            )]
        }
        "pixel" => render(&pixels("gianni"), 1.0),
        _ => render(&sunset("gianni", 0), 1.0),
    }
}

/// Spinner glyph for the current style.
pub fn spinner_glyph(frame: usize) -> String {
    let p = theme::pal();
    if !theme::animate() {
        return theme::accent("◆");
    }
    match theme::prefs().spinner.as_str() {
        "onda" => onda(frame, 6),
        "pixel" => plasma(frame),
        "punti" => {
            const F: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
            theme::paint(theme::lerp(p.accent, p.accent2, ((frame as f32 * 0.15).sin() + 1.0) / 2.0), F[frame % F.len()])
        }
        _ => wave(frame, 6),
    }
}

/// A dithered sine wave of shade glyphs.
fn onda(frame: usize, width: usize) -> String {
    const SHADES: [&str; 5] = [" ", "░", "▒", "▓", "█"];
    let p = theme::pal();
    let mut s = String::new();
    for i in 0..width {
        let v = ((frame as f32 * 0.35 - i as f32 * 0.9).sin() + 1.0) / 2.0;
        let idx = (v * 4.0 + bayer(i, frame) * 0.9).floor().clamp(1.0, 4.0) as usize;
        let c = theme::lerp(p.accent, p.accent2, i as f32 / width.max(2) as f32);
        s.push_str(&format!("\x1b[{}m{}", theme::fg_code(c), SHADES[idx]));
    }
    s.push_str("\x1b[0m");
    s
}

/// A tiny 6×2-pixel plasma, color-quantized with ordered dithering.
fn plasma(frame: usize) -> String {
    let p = theme::pal();
    let stops = [p.faint, p.accent, p.accent2, p.text];
    let f = frame as f32;
    let px = |x: usize, y: usize| -> Rgb {
        let v = ((x as f32 * 0.8 + f * 0.33).sin() + (y as f32 * 1.7 - f * 0.21).sin() + ((x + y) as f32 * 0.5 + f * 0.12).sin()) / 3.0;
        let t = ((v + 1.0) / 2.0 * 3.0).clamp(0.0, 2.999);
        let i = t.floor() as usize;
        if t - i as f32 > bayer(x + frame / 3, y) {
            stops[i + 1]
        } else {
            stops[i]
        }
    };
    let mut s = String::new();
    for x in 0..6 {
        s.push_str(&format!("\x1b[{};{}m▀", theme::fg_code(px(x, 0)), theme::bg_code(px(x, 1))));
    }
    s.push_str("\x1b[0m");
    s
}

/// Horizontal rule that fades from a heavy accent line to a faint hairline,
/// with the transition ordered-dithered.
pub fn rule(width: usize) -> String {
    let p = theme::pal();
    if !theme::caps().color {
        return "─".repeat(width);
    }
    let dither = theme::prefs().dither;
    let mut s = String::new();
    for i in 0..width {
        let t = (i as f32 / (width as f32 * 0.55)).min(1.0);
        let c = theme::lerp(p.accent, p.faint, t.powf(0.7));
        let heavy = dither && t < 1.0 && bayer(i, i / 8) > t * 1.25;
        s.push_str(&format!("\x1b[{}m{}", theme::fg_code(c), if heavy { "━" } else { "─" }));
    }
    s.push_str("\x1b[0m");
    s
}

/// A thin meter for `frac` in 0..=1: a heavy colored line over a faint
/// hairline, with an ordered-dithered edge between the two.
pub fn meter(frac: f32, width: usize) -> String {
    let p = theme::pal();
    let frac = frac.clamp(0.0, 1.0);
    let hot = if frac > 0.85 {
        p.err
    } else if frac > 0.65 {
        p.warn
    } else {
        p.accent2
    };
    let fill = frac * width as f32;
    if !theme::caps().color {
        let n = fill.round() as usize;
        return format!("{}{}", "━".repeat(n), "─".repeat(width - n));
    }
    let dither = theme::prefs().dither;
    let mut s = String::new();
    for i in 0..width {
        // distance from the fill edge, in cells; dither a soft 2-cell edge
        let d = fill - i as f32;
        let on = if dither {
            d > 0.0 && (d >= 1.0 || bayer(i, 5) < d) || (d > -1.0 && d <= 0.0 && fill > 0.0 && bayer(i, 2) < (1.0 + d) * 0.35)
        } else {
            d >= 0.5
        };
        let on = on || (i == 0 && frac > 0.0);
        if on {
            let c = theme::lerp(p.accent, hot, i as f32 / width.max(2) as f32);
            s.push_str(&format!("\x1b[{}m━", theme::fg_code(c)));
        } else {
            s.push_str(&format!("\x1b[{}m─", theme::fg_code(theme::lerp(p.faint, p.user_bg, 0.35))));
        }
    }
    s.push_str("\x1b[0m");
    s
}

/// A row of the palette as dithered swatches (settings preview).
pub fn swatch(p: &theme::Palette, width: usize) -> String {
    let stops = [p.sky[0], p.sky[1], p.accent, p.sky[2], p.accent2, p.sky[3], p.sun];
    let mut s = String::new();
    for x in 0..width {
        let t = x as f32 / (width.max(2) - 1) as f32 * (stops.len() - 1) as f32;
        let i = (t.floor() as usize).min(stops.len() - 2);
        let col = |y: usize| if t - i as f32 > bayer(x, y) { stops[i + 1] } else { stops[i] };
        s.push_str(&format!("\x1b[{};{}m▀", theme::fg_code(col(0)), theme::bg_code(col(1))));
    }
    s.push_str("\x1b[0m");
    s
}

/// A dithered comet bouncing back and forth, used by the spinner.
fn wave(frame: usize, width: usize) -> String {
    const TRAIL: [&str; 4] = ["█", "▓", "▒", "░"];
    let p = theme::pal();
    let span = width.max(2) - 1;
    let period = span * 2;
    let pos = frame % period;
    let (head, dir): (i32, i32) = if pos <= span { (pos as i32, 1) } else { ((period - pos) as i32, -1) };
    let mut s = String::new();
    for i in 0..width as i32 {
        let behind = (head - i) * dir; // distance behind the head along the motion
        let cell = if (0..TRAIL.len() as i32).contains(&behind) { TRAIL[behind as usize] } else { "·" };
        let c = if cell == "·" { p.faint } else { theme::lerp(p.accent2, p.accent, behind as f32 / 3.0) };
        s.push_str(&format!("\x1b[{}m{}", theme::fg_code(c), cell));
    }
    s.push_str("\x1b[0m");
    s
}

/// Animated goodbye on exit.
pub fn goodbye() {
    if !theme::interactive() {
        return;
    }
    let mut err = std::io::stderr();
    let msg = "Ciao, alla prossima!";
    let p = theme::pal();
    if !theme::caps().color {
        let _ = writeln!(err, "  {msg}");
        return;
    }
    if !theme::animate() {
        let _ = writeln!(err, "  {}", theme::gradient(msg, p.accent, p.accent2));
        return;
    }
    let chars: Vec<char> = msg.chars().collect();
    let _ = err.write_all(b"\x1b[?25l");
    for f in 0..=chars.len() + 6 {
        let mut s = String::from("\r\x1b[2K  ");
        for (i, c) in chars.iter().enumerate() {
            let age = f as i32 - i as i32;
            if age < 0 {
                break;
            }
            let t = (age as f32 / 6.0).min(1.0);
            let target = theme::lerp(p.accent, p.accent2, i as f32 / chars.len() as f32);
            let col = theme::lerp(p.user_bg, target, t);
            s.push_str(&format!("\x1b[{}m{}", theme::fg_code(col), c));
        }
        s.push_str("\x1b[0m");
        let _ = err.write_all(s.as_bytes());
        let _ = err.flush();
        std::thread::sleep(Duration::from_millis(14));
    }
    let _ = err.write_all(b"\x1b[?25h\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wordmark_shape() {
        let g = pixels("gianni");
        assert_eq!(g.len(), 10);
        assert_eq!(g[0].len(), 6 + 2 + 2 + 2 + 6 + 2 + 6 + 2 + 6 + 2 + 2 + 1);
        // both i-dots are lit
        assert!(matches!(g[0][8], Px::On(_)));
        assert_eq!(render(&g, 1.0).len(), 5);
        let s = sunset("gianni", 0);
        assert_eq!(s.len(), 14);
        assert_eq!(render(&s, 1.0).len(), 7);
    }
}

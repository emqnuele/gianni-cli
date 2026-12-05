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

const SHADOW: Rgb = (92, 44, 34);

#[derive(Clone, Copy, PartialEq)]
enum Px {
    Off,
    On(Rgb),
}

/// Pixel grid of the word: smooth terracotta→limoncello fill, tricolore
/// i-dots and a hard drop shadow.
#[allow(clippy::needless_range_loop)] // 2D pixel grid reads clearer with indices
fn pixels(word: &str) -> Vec<Vec<Px>> {
    let mut cols: Vec<Vec<bool>> = Vec::new(); // column-major
    let mut dots: Vec<usize> = Vec::new(); // columns of i-dots
    for (n, ch) in word.chars().enumerate() {
        let Some((_, g)) = GLYPHS.iter().find(|(c, _)| *c == ch) else { continue };
        if n > 0 {
            cols.push(vec![false; 10]);
            cols.push(vec![false; 10]);
        }
        let w = g[0].len();
        for x in 0..w {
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
    cols.push(vec![false; 10]); // room for the shadow
    let w = cols.len();
    let h = 10;
    let lit = |x: usize, y: usize| x < w && y < h && cols[x][y];
    let mut grid = vec![vec![Px::Off; w]; h];
    for x in 0..w {
        for y in 0..h {
            if lit(x, y) {
                if y == 0 && dots.contains(&x) {
                    let first_i = dots.iter().position(|c| *c == x).unwrap_or(0) < 2;
                    grid[y][x] = Px::On(if first_i { theme::VERDE } else { theme::ROSSO });
                } else {
                    let t = (x as f32 / (w - 1) as f32) * 0.92 + (y as f32 / h as f32) * 0.12;
                    grid[y][x] = Px::On(theme::lerp(theme::ACCENT, theme::ACCENT2, t));
                }
            } else if x > 0 && y > 0 && lit(x - 1, y - 1) {
                grid[y][x] = Px::On(SHADOW);
            }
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

/// Dither-dissolve the wordmark in, with info lines on its right.
pub fn banner(info: &[String]) {
    let mut err = std::io::stderr();
    let grid = pixels("gianni");
    let gw = grid[0].len();
    let wide = theme::width() >= gw + 12 + 30;
    let animate = theme::interactive() && theme::caps().color;
    if !theme::caps().color {
        let _ = writeln!(err, "\n  gianni");
        for l in info {
            let _ = writeln!(err, "  {}", theme::strip_ansi(l));
        }
        let _ = writeln!(err);
        return;
    }
    let compose = |rows: Vec<String>, info_visible: bool| -> Vec<String> {
        let mut out = Vec::new();
        for (i, r) in rows.iter().enumerate() {
            let mut line = format!("  {r}");
            if wide && info_visible {
                if let Some(t) = info.get(i) {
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
    if animate {
        let _ = err.write_all(b"\x1b[?25l");
        let frames = 18;
        let mut drawn = 0;
        for f in 0..=frames {
            let reveal = (f as f32 / frames as f32).powf(0.8);
            let lines = compose(render(&grid, reveal), f == frames);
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
            std::thread::sleep(Duration::from_millis(22));
        }
        let _ = err.write_all(b"\x1b[?25h");
    } else {
        for l in compose(render(&grid, 1.0), true) {
            let _ = writeln!(err, "{l}");
        }
    }
    let _ = writeln!(err);
}

/// A dithered comet bouncing back and forth, used by the spinner.
pub fn wave(frame: usize, width: usize) -> String {
    const TRAIL: [&str; 4] = ["█", "▓", "▒", "░"];
    let span = width.max(2) - 1;
    let period = span * 2;
    let p = frame % period;
    let (head, dir): (i32, i32) = if p <= span { (p as i32, 1) } else { ((period - p) as i32, -1) };
    let mut s = String::new();
    for i in 0..width as i32 {
        let behind = (head - i) * dir; // distance behind the head along the motion
        let cell = if (0..TRAIL.len() as i32).contains(&behind) { TRAIL[behind as usize] } else { "·" };
        let c = if cell == "·" { theme::FAINT } else { theme::lerp(theme::ACCENT2, theme::ACCENT, behind as f32 / 3.0) };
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
    if !theme::caps().color {
        let _ = writeln!(err, "  {msg}");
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
            let target = theme::lerp(theme::ACCENT, theme::ACCENT2, i as f32 / chars.len() as f32);
            let col = theme::lerp((50, 44, 40), target, t);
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
    }
}

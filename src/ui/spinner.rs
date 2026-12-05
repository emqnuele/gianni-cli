//! A global, thread-driven activity indicator drawn on stderr.
//!
//! It renders an animated glyph, a shimmering label, elapsed time, a live token
//! counter and, optionally, the last few lines of a running command's output.
//! Every other piece of UI must call [`stop`] before writing to the terminal;
//! all helpers in `ui::out` do that automatically.

use super::theme::{self, caps, Rgb};
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const TAIL_MAX: usize = 5;

struct State {
    generation: u64,
    label: String,
    detail: String,
    start: Instant,
    tokens: u64,
    tail: Vec<String>,
    rows_drawn: usize,
    frame: usize,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static GEN: AtomicU64 = AtomicU64::new(0);

fn enabled() -> bool {
    theme::interactive() && caps().color
}

/// Start (or restart) the spinner with a label. Keeps the timer when the
/// spinner is already running so phases of a single action read as one.
pub fn start(label: &str) {
    if !enabled() {
        return;
    }
    let mut guard = STATE.lock().unwrap();
    if let Some(st) = guard.as_mut() {
        st.label = label.to_string();
        return;
    }
    let generation = GEN.fetch_add(1, Ordering::SeqCst) + 1;
    *guard = Some(State {
        generation,
        label: label.to_string(),
        detail: String::new(),
        start: Instant::now(),
        tokens: 0,
        tail: Vec::new(),
        rows_drawn: 0,
        frame: 0,
    });
    drop(guard);
    let _ = std::io::stderr().write_all(b"\x1b[?25l");
    std::thread::spawn(move || loop {
        {
            let mut guard = STATE.lock().unwrap();
            match guard.as_mut() {
                Some(st) if st.generation == generation => draw(st),
                _ => break,
            }
        }
        std::thread::sleep(Duration::from_millis(70));
    });
}

pub fn set_label(label: &str) {
    if let Some(st) = STATE.lock().unwrap().as_mut() {
        st.label = label.to_string();
    }
}

pub fn set_detail(detail: &str) {
    if let Some(st) = STATE.lock().unwrap().as_mut() {
        st.detail = detail.to_string();
    }
}

pub fn add_tokens(n: u64) {
    if let Some(st) = STATE.lock().unwrap().as_mut() {
        st.tokens += n;
    }
}

pub fn push_tail(line: &str) {
    if let Some(st) = STATE.lock().unwrap().as_mut() {
        let clean = theme::strip_ansi(line);
        let clean = clean.trim_end();
        if clean.is_empty() {
            return;
        }
        st.tail.push(clean.to_string());
        if st.tail.len() > TAIL_MAX {
            let excess = st.tail.len() - TAIL_MAX;
            st.tail.drain(..excess);
        }
    }
}

pub fn is_running() -> bool {
    STATE.lock().unwrap().is_some()
}

/// Stop and erase the spinner. Safe to call when it is not running.
pub fn stop() {
    let mut guard = STATE.lock().unwrap();
    if let Some(st) = guard.take() {
        let mut err = std::io::stderr().lock();
        let _ = err.write_all(clear_seq(st.rows_drawn).as_bytes());
        let _ = err.write_all(b"\x1b[?25h");
        let _ = err.flush();
    }
}

fn clear_seq(rows: usize) -> String {
    if rows == 0 {
        return String::new();
    }
    let mut s = String::from("\r");
    if rows > 1 {
        s.push_str(&format!("\x1b[{}A", rows - 1));
    }
    s.push_str("\x1b[J");
    s
}

fn shimmer(label: &str, frame: usize) -> String {
    let chars: Vec<char> = label.chars().collect();
    let n = chars.len();
    let period = n + 12;
    let pos = (frame % period) as f32 - 6.0;
    let base: Rgb = (150, 152, 162);
    let hi: Rgb = (250, 252, 255);
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        let d = (i as f32 - pos).abs();
        let t = (1.0 - d / 4.0).max(0.0);
        let col = theme::lerp(base, hi, t);
        out.push_str(&format!("\x1b[{}m{}", theme::fg_code(col), c));
    }
    out.push_str("\x1b[0m");
    out
}

fn draw(st: &mut State) {
    st.frame += 1;
    let width = theme::width();
    let elapsed = st.start.elapsed();
    let hue = (st.frame as f32 * 0.08).sin() * 0.5 + 0.5;
    let glyph_col = theme::lerp(theme::ACCENT, theme::ACCENT2, hue);
    let glyph = FRAMES[st.frame % FRAMES.len()];

    let mut meta = vec![theme::human_duration(Duration::from_secs(elapsed.as_secs()))];
    if st.tokens > 0 {
        meta.push(format!("↓ {} tok", theme::human_tokens(st.tokens)));
    }
    if elapsed > Duration::from_secs(2) {
        meta.push("ctrl+c interrompe".into());
    }
    let meta = meta.join(" · ");

    let label_room = width.saturating_sub(theme::visible_width(&meta) + 8).max(10);
    let label = theme::truncate(&st.label, label_room);
    let detail_room = label_room.saturating_sub(theme::visible_width(&label) + 1);
    let detail = if st.detail.is_empty() || detail_room < 6 {
        String::new()
    } else {
        format!(" {}", theme::muted(&theme::truncate(&st.detail, detail_room)))
    };

    let mut frame = clear_seq(st.rows_drawn);
    frame.push_str(&format!(
        "{} {}{} {}",
        theme::paint(glyph_col, glyph),
        shimmer(&label, st.frame),
        detail,
        theme::faint(&format!("({meta})"))
    ));
    let mut rows = 1;
    for line in &st.tail {
        frame.push_str("\r\n");
        frame.push_str(&theme::faint(&format!("  │ {}", theme::truncate(line, width.saturating_sub(6)))));
        rows += 1;
    }
    st.rows_drawn = rows;
    let mut err = std::io::stderr().lock();
    let _ = err.write_all(frame.as_bytes());
    let _ = err.flush();
}

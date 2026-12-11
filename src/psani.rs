//! Typing plan, typo generation and timing (port of `psani.py`).

use std::collections::HashSet;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use rand::seq::{IndexedRandom, index};
use rand::{Rng, RngExt};
use rand_distr::{Distribution, LogNormal};

/// Czech QWERTZ letter rows and their horizontal stagger.
const ROWS: [&str; 3] = ["qwertzuiop", "asdfghjkl", "yxcvbnm"];
const ROW_OFFSET: [f64; 3] = [0.0, 0.25, 0.75];
const DIAKRITIKA: &str = "áéíóúůýčďěňřšťžÁÉÍÓÚŮÝČĎĚŇŘŠŤŽ";

// ---------------------------------------------------------------------------
// Stop flag (replacement for threading.Event)
// ---------------------------------------------------------------------------

/// A settable flag whose `wait` can be cut short, so ESC also interrupts long pauses.
pub struct StopFlag {
    set: Mutex<bool>,
    cv: Condvar,
}

impl StopFlag {
    pub const fn new() -> Self {
        Self { set: Mutex::new(false), cv: Condvar::new() }
    }

    pub fn set(&self) {
        *self.set.lock().unwrap() = true;
        self.cv.notify_all();
    }

    pub fn clear(&self) {
        *self.set.lock().unwrap() = false;
    }

    /// Wait up to `timeout`; returns `true` if the flag is (or becomes) set.
    pub fn wait(&self, timeout: Duration) -> bool {
        let guard = self.set.lock().unwrap();
        let (guard, _) = self.cv.wait_timeout_while(guard, timeout, |set| !*set).unwrap();
        *guard
    }
}

pub static STOP: StopFlag = StopFlag::new();

// ---------------------------------------------------------------------------
// Keyboard geometry
// ---------------------------------------------------------------------------

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn upper(c: char) -> char {
    c.to_uppercase().next().unwrap_or(c)
}

/// (x, row, index in row) of a letter key, if it is on the letter rows.
fn key_info(c: char) -> Option<(f64, usize, usize)> {
    let c = lower(c);
    ROWS.iter().enumerate().find_map(|(r, row)| {
        row.chars().position(|k| k == c).map(|i| (i as f64 + ROW_OFFSET[r], r, i))
    })
}

fn key_pos(c: char) -> Option<(f64, usize)> {
    key_info(c).map(|(x, r, _)| (x, r))
}

/// A random horizontal neighbour on the same row, keeping the case.
fn neighbor(c: char, rng: &mut impl Rng) -> Option<char> {
    let (_, r, i) = key_info(c)?;
    let row: Vec<char> = ROWS[r].chars().collect();
    let mut options = Vec::with_capacity(2);
    if i > 0 {
        options.push(row[i - 1]);
    }
    if i + 1 < row.len() {
        options.push(row[i + 1]);
    }
    let w = *options.choose(rng)?; // every row has >= 2 keys
    Some(if c.is_uppercase() { upper(w) } else { w })
}

fn has_neighbor(c: char) -> bool {
    key_info(c).is_some()
}

// ---------------------------------------------------------------------------
// Plan (what gets typed, typos included)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum Typo {
    Near,
    Swap,
    Double,
}

/// Returns the wrong characters to type and how many source characters they replace.
fn pick_error(
    text: &[char],
    i: usize,
    natural: bool,
    positions: &HashSet<usize>,
    rng: &mut impl Rng,
) -> Option<(Vec<char>, usize)> {
    let c = text[i];
    let mut options: Vec<(Typo, u32)> = Vec::new();
    let nb = neighbor(c, rng);
    if nb.is_some() {
        options.push((Typo::Near, if natural { 6 } else { 1 }));
    }
    if natural && c.is_alphabetic() {
        if let Some(&next) = text.get(i + 1) {
            if !positions.contains(&(i + 1)) && next.is_alphabetic() && lower(next) != lower(c) {
                options.push((Typo::Swap, 2));
            }
        }
        options.push((Typo::Double, 2));
    }
    let total: u32 = options.iter().map(|o| o.1).sum();
    if total == 0 {
        return None;
    }
    let mut roll = rng.random_range(0..total);
    let kind = options
        .iter()
        .find(|(_, w)| {
            if roll < *w {
                true
            } else {
                roll -= w;
                false
            }
        })
        .map(|o| o.0)?;
    Some(match kind {
        Typo::Near => (vec![nb?], 1),
        Typo::Swap => (vec![text[i + 1], c], 2),
        Typo::Double => (vec![c, c], 1),
    })
}

pub fn build_plan(text: &[char], mistakes: usize, natural: bool, rng: &mut impl Rng) -> Vec<char> {
    let candidates: Vec<usize> = (0..text.len())
        .filter(|&i| if natural { text[i].is_alphabetic() } else { has_neighbor(text[i]) })
        .collect();
    let amount = mistakes.min(candidates.len());
    let positions: HashSet<usize> =
        index::sample(rng, candidates.len(), amount).into_iter().map(|k| candidates[k]).collect();

    let mut plan = Vec::with_capacity(text.len() + amount);
    let mut i = 0;
    while i < text.len() {
        let err = if positions.contains(&i) { pick_error(text, i, natural, &positions, rng) } else { None };
        match err {
            Some((wrong, span)) => {
                plan.extend(wrong);
                i += span;
            }
            None => {
                plan.push(text[i]);
                i += 1;
            }
        }
    }
    plan
}

// ---------------------------------------------------------------------------
// Timing
// ---------------------------------------------------------------------------

fn char_weight(prev: Option<char>, a: char) -> f64 {
    let mut w = 1.0;
    if DIAKRITIKA.contains(a) {
        w *= 1.35;
    } else if a.is_uppercase() {
        w *= 1.25;
    } else if a.is_numeric() || !(a.is_alphabetic() || a == ' ' || a == '\n') {
        w *= 1.25;
    }
    if let (Some(p), Some(p1), Some(p2)) = (prev, prev.and_then(key_pos), key_pos(a)) {
        if lower(p) == lower(a) {
            w *= 0.85;
        } else {
            let d = (p1.0 - p2.0).hypot(p1.1 as f64 - p2.1 as f64);
            w *= (0.85 + 0.08 * d).min(1.35);
        }
    }
    w
}

/// Delay before each keystroke, in seconds, summing to `duration`.
pub fn build_delays(plan: &[char], duration: f64, natural: bool, rng: &mut impl Rng) -> Vec<f64> {
    let drift = LogNormal::new(0.0, 0.07).unwrap();
    let jitter = LogNormal::new(0.0, 0.33).unwrap();
    let mut weights = Vec::with_capacity(plan.len());
    let mut speed: f64 = 1.0;
    let mut prev: Option<char> = None;
    for &a in plan {
        let w = if natural {
            speed = 1.0 + (speed * drift.sample(rng) - 1.0) * 0.95;
            speed = speed.clamp(0.75, 1.3);
            let mut w = jitter.sample(rng) * speed * char_weight(prev, a);
            if a == '\n' {
                w += rng.random_range(2.0..6.0);
            } else if a == ' ' {
                match prev {
                    Some('.' | '!' | '?') => w += rng.random_range(2.0..5.0),
                    Some(',' | ';' | ':') => w += rng.random_range(0.8..2.0),
                    _ => {}
                }
            } else if prev == Some(' ') && rng.random_bool(0.10) {
                w += rng.random_range(2.0..6.0);
            }
            w
        } else {
            let mut w = rng.random_range(0.8..1.2);
            if " \n.,;:!?".contains(a) {
                w *= 2.2;
            }
            w
        };
        prev = Some(a);
        weights.push(w);
    }
    let total: f64 = weights.iter().sum();
    if total <= 0.0 {
        return weights;
    }
    weights.iter().map(|w| w / total * duration).collect()
}

// ---------------------------------------------------------------------------
// Worker
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Total duration in seconds.
    Sec,
    /// Keystrokes per minute.
    Cpm,
}

pub struct Job {
    pub text: String,
    pub mode: Mode,
    pub value: f64,
    pub mistakes: usize,
    pub countdown: u32,
    pub natural: bool,
}

fn press(kb: &mut Enigo, a: char) -> enigo::InputResult<()> {
    if a == '\n' {
        kb.key(Key::Return, Direction::Click)
    } else {
        let mut buf = [0u8; 4];
        kb.text(a.encode_utf8(&mut buf))
    }
}

/// Runs a typing job; meant to be called on its own thread.
pub fn worker(job: Job, set_status: impl Fn(String)) {
    for s in (1..=job.countdown).rev() {
        set_status(format!("Začínám za {s} s - klikni do cílového okna…"));
        if STOP.wait(Duration::from_secs(1)) {
            set_status("Přerušeno.".into());
            return;
        }
    }

    let mut kb = match Enigo::new(&Settings::default()) {
        Ok(kb) => kb,
        Err(e) => {
            set_status(format!("Nelze ovládat klávesnici: {e}"));
            return;
        }
    };

    let mut rng = rand::rng();
    let text: Vec<char> = job.text.replace("\r\n", "\n").chars().collect();
    let plan = build_plan(&text, job.mistakes, job.natural, &mut rng);
    let duration = match job.mode {
        Mode::Cpm => plan.len() as f64 / job.value * 60.0,
        Mode::Sec => job.value,
    };
    let delays = build_delays(&plan, duration, job.natural, &mut rng);

    let start = Instant::now();
    let mut t = 0.0;
    for (n, (&a, &d)) in plan.iter().zip(&delays).enumerate() {
        t += d;
        let due = start + Duration::from_secs_f64(t);
        // wait on the stop flag instead of sleeping: ESC also interrupts the long pauses
        if STOP.wait(due.saturating_duration_since(Instant::now())) {
            set_status("Přerušeno (ESC).".into());
            return;
        }
        if let Err(e) = press(&mut kb, a) {
            set_status(format!("Chyba při psaní: {e}"));
            return;
        }
        if (n + 1) % 20 == 0 {
            set_status(format!("Píšu… {}/{} (celkem asi {duration:.0} s)", n + 1, plan.len()));
        }
    }
    set_status("Hotovo.".into());
}

// ---------------------------------------------------------------------------
// Global ESC listener
// ---------------------------------------------------------------------------

/// Start the global ESC watcher (sets [`STOP`] whenever ESC goes down, in any window).
#[cfg(windows)]
pub fn start_esc_listener() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
    std::thread::spawn(|| {
        let mut was_down = false;
        loop {
            // high bit = key is currently down, regardless of which window has focus
            let down = unsafe { GetAsyncKeyState(VK_ESCAPE as i32) } as u16 & 0x8000 != 0;
            if down && !was_down {
                STOP.set();
            }
            was_down = down;
            std::thread::sleep(Duration::from_millis(15));
        }
    });
}

/// Outside Windows there is no global hook; ESC still works while Klávesník has focus.
#[cfg(not(windows))]
pub fn start_esc_listener() {}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    fn chars(s: &str) -> Vec<char> {
        s.chars().collect()
    }

    #[test]
    fn neighbors_stay_on_row_and_keep_case() {
        let mut rng = StdRng::seed_from_u64(1);
        for _ in 0..200 {
            let n = neighbor('S', &mut rng).unwrap();
            assert!(n == 'A' || n == 'D', "{n}");
            let q = neighbor('q', &mut rng).unwrap();
            assert_eq!(q, 'w');
        }
        assert!(neighbor('č', &mut rng).is_none());
        assert!(neighbor('1', &mut rng).is_none());
    }

    #[test]
    fn plan_without_mistakes_is_identity() {
        let mut rng = StdRng::seed_from_u64(2);
        let t = chars("Ahoj, světe!\nDruhý řádek.");
        assert_eq!(build_plan(&t, 0, true, &mut rng), t);
        assert_eq!(build_plan(&t, 0, false, &mut rng), t);
    }

    #[test]
    fn plan_has_typos_and_same_rough_length() {
        let t = chars("Příliš žluťoučký kůň úpěl ďábelské ódy a pak šel spát domů.");
        for seed in 0..50 {
            let mut rng = StdRng::seed_from_u64(seed);
            let p = build_plan(&t, 5, true, &mut rng);
            assert_ne!(p, t);
            assert!(p.len() >= t.len() && p.len() <= t.len() + 5);
            let p = build_plan(&t, 5, false, &mut rng);
            assert_eq!(p.len(), t.len()); // simple mode only uses neighbour typos
            assert_eq!(p.iter().zip(&t).filter(|(a, b)| a != b).count(), 5);
        }
    }

    #[test]
    fn more_mistakes_than_letters_is_fine() {
        let mut rng = StdRng::seed_from_u64(3);
        let t = chars("ab 12");
        let p = build_plan(&t, 100, true, &mut rng);
        assert!(!p.is_empty());
    }

    #[test]
    fn delays_sum_to_duration() {
        let t = chars("Věta jedna. Věta dva, tři!\nKonec");
        for natural in [true, false] {
            let mut rng = StdRng::seed_from_u64(4);
            let d = build_delays(&t, 42.0, natural, &mut rng);
            assert_eq!(d.len(), t.len());
            assert!((d.iter().sum::<f64>() - 42.0).abs() < 1e-9);
            assert!(d.iter().all(|&x| x > 0.0));
        }
    }

    #[test]
    fn stop_flag_interrupts_wait() {
        static F: StopFlag = StopFlag::new();
        assert!(!F.wait(Duration::from_millis(10)));
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(30));
            F.set();
        });
        let t0 = Instant::now();
        assert!(F.wait(Duration::from_secs(10)));
        assert!(t0.elapsed() < Duration::from_secs(2));
        F.clear();
        assert!(!F.wait(Duration::ZERO));
    }
}

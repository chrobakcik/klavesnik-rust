//! Offline OCR through the Tesseract command-line tool (port of `ocr.py`).

use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use image::{DynamicImage, ImageFormat, RgbaImage, imageops::FilterType};

const LANG: &str = "ces";
/// Tesseract reads screen-sized text much better when upscaled.
const SCALE: u32 = 2;
/// Default location of the UB Mannheim Windows installer.
const WINDOWS_DEFAULT: &str = r"C:\Program Files\Tesseract-OCR\tesseract.exe";

static READY: Mutex<Option<PathBuf>> = Mutex::new(None);

/// One recognised line (or word) with its bounding box.
#[derive(Clone, Debug)]
pub struct TextBox {
    pub l: f64,
    pub t: f64,
    #[allow(dead_code)]
    pub r: f64,
    pub b: f64,
    pub text: String,
}

/// Put recognised boxes back together into lines and paragraphs by position.
pub fn boxes_to_text(boxes: &[TextBox], join_lines: bool) -> String {
    struct Item<'a> {
        x0: f64,
        yc: f64,
        h: f64,
        t: &'a str,
    }
    let mut items: Vec<Item> = boxes
        .iter()
        .filter_map(|b| {
            let t = b.text.trim();
            (!t.is_empty()).then(|| Item { x0: b.l, yc: (b.t + b.b) / 2.0, h: b.b - b.t, t })
        })
        .collect();
    if items.is_empty() {
        return String::new();
    }
    let mut hs: Vec<f64> = items.iter().map(|it| it.h).collect();
    hs.sort_by(f64::total_cmp);
    let h = hs[hs.len() / 2].max(1.0);

    items.sort_by(|a, b| a.yc.total_cmp(&b.yc));
    struct Line<'a> {
        yc: f64,
        items: Vec<Item<'a>>,
    }
    let mut lines: Vec<Line> = Vec::new();
    for it in items {
        match lines.last_mut() {
            Some(ln) if (it.yc - ln.yc).abs() <= 0.5 * h => {
                ln.items.push(it);
                ln.yc = ln.items.iter().map(|x| x.yc).sum::<f64>() / ln.items.len() as f64;
            }
            _ => lines.push(Line { yc: it.yc, items: vec![it] }),
        }
    }

    let mut texts: Vec<String> = Vec::with_capacity(lines.len());
    let mut ycs: Vec<f64> = Vec::with_capacity(lines.len());
    for mut ln in lines {
        ln.items.sort_by(|a, b| a.x0.total_cmp(&b.x0));
        let mut s = ln.items[0].t.to_string();
        for pair in ln.items.windows(2) {
            let (a, b) = (pair[0].t, pair[1].t);
            let attach = b.chars().next().is_some_and(|c| ",.;:!?)»”".contains(c))
                || a.chars().last().is_some_and(|c| "(«„".contains(c));
            if !attach {
                s.push(' ');
            }
            s.push_str(b);
        }
        texts.push(s);
        ycs.push(ln.yc);
    }

    let mut out = texts[0].clone();
    for k in 1..texts.len() {
        if ycs[k] - ycs[k - 1] > 1.8 * h {
            out.push_str("\n\n");
            out.push_str(&texts[k]);
        } else if join_lines {
            if out.ends_with('-') && texts[k].chars().next().is_some_and(char::is_lowercase) {
                out.pop(); // re-join a word hyphenated across lines
                out.push_str(&texts[k]);
            } else {
                out.push(' ');
                out.push_str(&texts[k]);
            }
        } else {
            out.push('\n');
            out.push_str(&texts[k]);
        }
    }
    out
}

/// Collapse runs of 2+ spaces/tabs into one space (like `re.sub(r"[ \t]{2,}", " ", s)`).
fn squeeze_spaces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut run = String::new();
    for c in s.chars() {
        if c == ' ' || c == '\t' {
            run.push(c);
            continue;
        }
        flush_run(&mut out, &mut run);
        out.push(c);
    }
    flush_run(&mut out, &mut run);
    out
}

fn flush_run(out: &mut String, run: &mut String) {
    if run.chars().count() >= 2 {
        out.push(' ');
    } else {
        out.push_str(run);
    }
    run.clear();
}

fn command(exe: &Path) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(exe);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000; // no console flashing up per OCR run
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn find_tesseract() -> Option<PathBuf> {
    let name = if cfg!(windows) { "tesseract.exe" } else { "tesseract" };
    let in_path = std::env::var_os("PATH")
        .into_iter()
        .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
        .map(|dir| dir.join(name))
        .find(|p| p.is_file());
    in_path.or_else(|| {
        let exe = PathBuf::from(WINDOWS_DEFAULT);
        (cfg!(windows) && exe.is_file()).then_some(exe)
    })
}

/// Find the Tesseract binary and check it has Czech data (once; failures are retried).
pub fn load() -> Result<PathBuf, String> {
    let mut ready = READY.lock().unwrap();
    if let Some(exe) = ready.as_ref() {
        return Ok(exe.clone());
    }
    let exe = find_tesseract()
        .ok_or_else(|| "Tesseract není nainstalovaný nebo není v PATH (viz README).".to_string())?;
    let out = command(&exe)
        .arg("--list-langs")
        .output()
        .map_err(|e| format!("Tesseract nejde spustit: {e}"))?;
    // older versions print the list to stderr
    let listing = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if !listing.lines().any(|l| l.trim() == LANG) {
        return Err(format!("Tesseract nemá jazykovou sadu '{LANG}' (viz README)."));
    }
    *ready = Some(exe.clone());
    Ok(exe)
}

/// Parse `tesseract ... tsv` output into one box per Tesseract line
/// (or per word if line information is missing).
fn parse_tsv(tsv: &str) -> Result<Vec<TextBox>, String> {
    let mut rows = tsv.lines();
    let header: Vec<&str> = rows.next().unwrap_or_default().split('\t').collect();
    // column by exact name, then name + "_num", then any column starting with name
    let col = |name: &str| {
        let alt = format!("{name}_num");
        header
            .iter()
            .position(|h| *h == name)
            .or_else(|| header.iter().position(|h| *h == alt))
            .or_else(|| header.iter().position(|h| h.starts_with(name)))
    };
    let (Some(text), Some(left), Some(top), Some(width), Some(height)) =
        (col("text"), col("left"), col("top"), col("width"), col("height"))
    else {
        return Err(format!("Neznámý výstup Tesseractu, sloupce: {}", header.join(", ")));
    };
    let conf = col("conf");
    let grp = (col("block"), col("par"), col("line"));

    let mut order: Vec<String> = Vec::new();
    let mut lines: HashMap<String, (f64, f64, f64, f64, Vec<String>)> = HashMap::new();
    for (i, row) in rows.enumerate() {
        let f: Vec<&str> = row.split('\t').collect();
        let get = |c: usize| f.get(c).copied().unwrap_or("");
        let num = |c: usize| get(c).trim().parse::<f64>().unwrap_or(0.0);
        let word = get(text).trim();
        if word.is_empty() || conf.is_some_and(|c| num(c) < 0.0) {
            continue; // -1 = not a word
        }
        let key = match grp {
            (Some(b), Some(p), Some(l)) => format!("{}|{}|{}", get(b), get(p), get(l)),
            _ => format!("#{i}"),
        };
        let (l, t) = (num(left), num(top));
        let (r, b) = (l + num(width), t + num(height));
        let entry = lines.entry(key.clone()).or_insert_with(|| {
            order.push(key);
            (l, t, r, b, Vec::new())
        });
        entry.0 = entry.0.min(l);
        entry.1 = entry.1.min(t);
        entry.2 = entry.2.max(r);
        entry.3 = entry.3.max(b);
        entry.4.push(word.to_string());
    }
    Ok(order
        .into_iter()
        .filter_map(|k| lines.remove(&k))
        .map(|(l, t, r, b, w)| TextBox { l, t, r, b, text: w.join(" ") })
        .collect())
}

/// Recognise the text in a screenshot crop.
pub fn read_text(img: &RgbaImage, join_lines: bool) -> Result<String, String> {
    let exe = load()?;

    let gray = DynamicImage::ImageRgba8(img.clone()).into_luma8();
    let big = image::imageops::resize(&gray, gray.width() * SCALE, gray.height() * SCALE, FilterType::Lanczos3);
    let mut png = Vec::new();
    big.write_to(&mut Cursor::new(&mut png), ImageFormat::Png).map_err(|e| e.to_string())?;

    let mut child = command(&exe)
        .args(["stdin", "stdout", "-l", LANG, "--psm", "6", "tsv"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Tesseract nejde spustit: {e}"))?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    let writer = std::thread::spawn(move || stdin.write_all(&png));
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    writer.join().ok();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("Tesseract skončil s chybou: {}", err.trim()));
    }

    let boxes = parse_tsv(&String::from_utf8_lossy(&out.stdout))?;
    Ok(squeeze_spaces(&boxes_to_text(&boxes, join_lines)).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(l: f64, t: f64, r: f64, bot: f64, text: &str) -> TextBox {
        TextBox { l, t, r, b: bot, text: text.into() }
    }

    #[test]
    fn joins_lines_and_hyphenation() {
        let boxes = [
            b(0.0, 0.0, 100.0, 20.0, "Dobrý den, toto je dlou-"),
            b(0.0, 25.0, 100.0, 45.0, "hý řádek"),
            b(0.0, 90.0, 100.0, 110.0, "Nový odstavec."),
        ];
        assert_eq!(boxes_to_text(&boxes, true), "Dobrý den, toto je dlouhý řádek\n\nNový odstavec.");
        assert_eq!(boxes_to_text(&boxes, false), "Dobrý den, toto je dlou-\nhý řádek\n\nNový odstavec.");
    }

    #[test]
    fn same_line_words_sorted_and_punctuation_attached() {
        let boxes = [b(60.0, 2.0, 90.0, 20.0, ", svět"), b(0.0, 0.0, 50.0, 20.0, "Ahoj"), b(95.0, 1.0, 99.0, 20.0, "!")];
        assert_eq!(boxes_to_text(&boxes, true), "Ahoj, svět!");
    }

    #[test]
    fn empty_input() {
        assert_eq!(boxes_to_text(&[], true), "");
        assert_eq!(boxes_to_text(&[b(0.0, 0.0, 1.0, 1.0, "  ")], true), "");
    }

    #[test]
    fn squeezes_only_runs() {
        assert_eq!(squeeze_spaces("a  b\tc \t d"), "a b\tc d");
    }

    #[test]
    fn parses_tsv_into_lines() {
        let tsv = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
                   1\t1\t0\t0\t0\t0\t0\t0\t500\t100\t-1\t\n\
                   5\t1\t1\t1\t1\t1\t10\t10\t40\t20\t95.0\tAhoj\n\
                   5\t1\t1\t1\t1\t2\t60\t12\t40\t20\t93.1\tsvěte\n\
                   5\t1\t1\t1\t2\t1\t10\t40\t40\t20\t90.0\tdruhý\n";
        let boxes = parse_tsv(tsv).unwrap();
        assert_eq!(boxes.len(), 2);
        assert_eq!(boxes[0].text, "Ahoj světe");
        assert_eq!((boxes[0].l, boxes[0].t, boxes[0].r, boxes[0].b), (10.0, 10.0, 100.0, 32.0));
        assert_eq!(boxes_to_text(&boxes, true), "Ahoj světe druhý");
        assert!(parse_tsv("foo\tbar\n").is_err());
    }
}

#[cfg(test)]
mod live {
    /// Needs Tesseract with Czech data and KLAV_OCR_IMG=<png>; run with `--ignored`.
    #[test]
    #[ignore]
    fn reads_real_image() {
        let path = std::env::var("KLAV_OCR_IMG").expect("KLAV_OCR_IMG");
        let img = image::open(path).unwrap().to_rgba8();
        let out = super::read_text(&img, true).unwrap();
        println!("OCR: {out:?}");
        assert!(out.contains("žluťoučký") && out.contains("Nový odstavec"));
    }
}

//! What the studio reads out of what a creator typed: caption files, chapter timestamps
//! in a description, and the phrases a guideline rule looks for.
use super::{Chapter, Cue};

/// `83_500` -> `1:23`.
pub fn clock_ms(ms: u64) -> String {
    let s = ms / 1000;
    match (s / 3600, (s / 60) % 60, s % 60) {
        (0, m, s) => format!("{m}:{s:02}"),
        (h, m, s) => format!("{h}:{m:02}:{s:02}"),
    }
}

/// A word or phrase, whole, case-insensitive: "gun" is not in "begun".
pub fn has_phrase(hay: &str, phrase: &str) -> bool {
    let words = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let hay = words(hay);
    let needle = words(phrase);
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle.as_slice())
}

/// `00:01:02,500` (SubRip) or `00:01:02.500` / `01:02.500` (WebVTT) -> milliseconds.
fn timestamp(t: &str) -> Option<u64> {
    let t = t.trim().replace(',', ".");
    let (hms, frac) = t.split_once('.')?;
    if frac.len() != 3 || !frac.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let parts: Vec<u64> = hms
        .split(':')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let (h, m, s) = match parts.as_slice() {
        [h, m, s] => (*h, *m, *s),
        [m, s] => (0, *m, *s),
        _ => return None,
    };
    if m > 59 || s > 59 {
        return None;
    }
    Some(((h * 60 + m) * 60 + s) * 1000 + frac.parse::<u64>().ok()?)
}

/// A caption file, SubRip or WebVTT, checked the way an upload form checks it: every cue
/// has a start before its end, cues do not run backwards, and none ends after the video.
pub fn captions(text: &str, duration_ms: u64) -> std::result::Result<(String, Vec<Cue>), String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let body = text.trim_start_matches('\u{feff}').trim();
    let format = if body.starts_with("WEBVTT") {
        "vtt"
    } else {
        "srt"
    };
    let mut cues = vec![];
    for (n, block) in body.split("\n\n").enumerate() {
        let lines: Vec<&str> = block.lines().map(str::trim_end).collect();
        let Some(at) = lines.iter().position(|l| l.contains("-->")) else {
            if format == "vtt" && (n == 0 || block.starts_with("NOTE")) {
                continue;
            }
            if block.trim().is_empty() {
                continue;
            }
            return Err(format!("cue {} has no timing line", n + 1));
        };
        let (a, b) = lines[at].split_once("-->").expect("checked above");
        let b = b.split_whitespace().next().unwrap_or("");
        let (start, end) = match (timestamp(a), timestamp(b)) {
            (Some(s), Some(e)) => (s, e),
            _ => return Err(format!("cue {} has a malformed time: {}", n + 1, lines[at])),
        };
        if end <= start {
            return Err(format!("cue {} ends before it starts", n + 1));
        }
        if let Some(prev) = cues.last().map(|c: &Cue| c.start_ms) {
            if start < prev {
                return Err(format!("cue {} starts before the cue ahead of it", n + 1));
            }
        }
        if duration_ms > 0 && end > duration_ms + 1000 {
            return Err(format!(
                "cue {} ends at {}, after the video ends at {}",
                n + 1,
                clock_ms(end),
                clock_ms(duration_ms)
            ));
        }
        let words = lines[at + 1..].join("\n").trim().to_owned();
        if words.is_empty() {
            return Err(format!("cue {} has no text", n + 1));
        }
        cues.push(Cue {
            start_ms: start,
            end_ms: end,
            text: words,
        });
    }
    if cues.is_empty() {
        return Err("the file has no cues".into());
    }
    Ok((format.into(), cues))
}

/// `1:23` or `01:02:03` at the start of a line -> seconds.
fn line_stamp(line: &str) -> Option<(u64, String)> {
    let line = line.trim();
    let (stamp, rest) = line.split_once(char::is_whitespace)?;
    let parts: Vec<u64> = stamp
        .split(':')
        .map(|p| {
            (!p.is_empty() && p.len() <= 2 && p.chars().all(|c| c.is_ascii_digit()))
                .then(|| p.parse().ok())
                .flatten()
        })
        .collect::<Option<_>>()?;
    let s = match parts.as_slice() {
        [m, s] if *s < 60 => m * 60 + s,
        [h, m, s] if *m < 60 && *s < 60 => (h * 60 + m) * 60 + s,
        _ => return None,
    };
    let title = rest.trim().trim_start_matches(['-', '–', '—']).trim();
    (!title.is_empty()).then(|| (s, title.to_owned()))
}

/// Chapters from a description, by the platform's rules: the first timestamp is 0:00,
/// there are at least three, they ascend, and each chapter runs at least ten seconds.
/// A description that breaks a rule simply has no chapters.
pub fn chapters(description: &str, duration_s: u64) -> Vec<Chapter> {
    let marks: Vec<(u64, String)> = description.lines().filter_map(line_stamp).collect();
    if marks.len() < 3 || marks[0].0 != 0 {
        return vec![];
    }
    let mut ends: Vec<u64> = marks.iter().skip(1).map(|m| m.0).collect();
    ends.push(duration_s.max(marks.last().map(|m| m.0).unwrap_or(0)));
    let ok = marks
        .iter()
        .zip(&ends)
        .all(|((start, _), end)| *end >= start + 10);
    if !ok {
        return vec![];
    }
    marks
        .into_iter()
        .map(|(start_s, title)| Chapter { start_s, title })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subrip_and_webvtt_parse_and_bad_files_are_refused() {
        let srt = "1\n00:00:00,500 --> 00:00:02,000\nHello.\n\n2\n00:00:02,500 --> 00:00:04,000\nThe rover, unboxed.\n";
        let (f, cues) = captions(srt, 5000).unwrap();
        assert_eq!(f, "srt");
        assert_eq!(cues.len(), 2);
        assert_eq!((cues[1].start_ms, cues[1].end_ms), (2500, 4000));
        let vtt = "WEBVTT\n\n00:01.000 --> 00:02.000 align:start\nHi\n";
        assert_eq!(captions(vtt, 5000).unwrap().1[0].start_ms, 1000);
        assert!(captions("1\n00:00:03,000 --> 00:00:02,000\nx\n", 5000).is_err());
        assert!(captions("1\n00:00:01,000 --> 00:00:09,000\nx\n", 5000).is_err());
        assert!(captions("", 5000).is_err());
    }
    #[test]
    fn chapters_follow_the_rules() {
        let d = "The launch.\n0:00 Intro\n0:12 The rover\n0:25 Pricing\nThanks";
        let c = chapters(d, 40);
        assert_eq!(c.len(), 3);
        assert_eq!((c[1].start_s, c[1].title.as_str()), (12, "The rover"));
        assert!(chapters("0:05 a\n0:20 b\n0:40 c", 60).is_empty());
        assert!(chapters("0:00 a\n0:05 b\n0:40 c", 60).is_empty());
        assert!(chapters("0:00 a\n0:20 b", 60).is_empty());
    }
    #[test]
    fn phrases_match_whole_words() {
        assert!(has_phrase("How to BUILD a bomb, safely", "build a bomb"));
        assert!(!has_phrase("Begun", "gun"));
    }
}

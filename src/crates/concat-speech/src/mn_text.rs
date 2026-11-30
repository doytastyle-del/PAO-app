// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Mongolian text as a voice should say it: numbers, prices and
//! percentages written out in words, before OmniVoice or Orpheus reads
//! them. Neither was taught digits well: Orpheus's own demo writes them
//! out first, the way this does, and OmniVoice's training text had none.
//!
//! - `50000₮`, `50,000 төгрөг` → `тавин мянган төгрөг`
//! - `30%` → `гучин хувь`
//! - `1.5` → `нэг арваны тав`
//! - `Б.Бат` (an initial) → `Б Бат`, so the dot is not read as a stop
//!
//! A number read before a word takes the attributive form Mongolian puts
//! before a noun (`таван цүнх`, `тавин мянган`); one that ends a phrase
//! takes the plain form (`үнэ нь тав`). Inside a number every part but the
//! last is attributive: `хорин таван мянган`, `нэг зуун хорь`.

const UNITS: [(&str, &str); 10] = [
    ("тэг", "тэг"),
    ("нэг", "нэг"),
    ("хоёр", "хоёр"),
    ("гурав", "гурван"),
    ("дөрөв", "дөрвөн"),
    ("тав", "таван"),
    ("зургаа", "зургаан"),
    ("долоо", "долоон"),
    ("найм", "найман"),
    ("ес", "есөн"),
];

const TENS: [(&str, &str); 10] = [
    ("", ""),
    ("арав", "арван"),
    ("хорь", "хорин"),
    ("гуч", "гучин"),
    ("дөч", "дөчин"),
    ("тавь", "тавин"),
    ("жар", "жаран"),
    ("дал", "далан"),
    ("ная", "наян"),
    ("ер", "ерэн"),
];

/// The scales above a thousand, largest first: the plain and the
/// attributive word.
const SCALES: [(u64, &str, &str); 3] = [
    (1_000_000_000, "тэрбум", "тэрбум"),
    (1_000_000, "сая", "сая"),
    (1_000, "мянга", "мянган"),
];

/// The words of `n`, each as (plain, attributive).
fn parts(n: u64, out: &mut Vec<(&'static str, &'static str)>) {
    let mut n = n;
    for (scale, plain, attributive) in SCALES {
        if n >= scale {
            parts(n / scale, out);
            out.push((plain, attributive));
            n %= scale;
        }
    }
    if n >= 100 {
        out.push(UNITS[(n / 100) as usize]);
        out.push(("зуу", "зуун"));
        n %= 100;
    }
    if n >= 10 {
        out.push(TENS[(n / 10) as usize]);
        n %= 10;
    }
    if n > 0 {
        out.push(UNITS[n as usize]);
    }
}

/// `n` in words: attributive throughout when a noun follows, else with
/// its last word plain.
pub fn number(n: u64, before_noun: bool) -> String {
    if n == 0 {
        return "тэг".to_owned();
    }
    let mut words = Vec::new();
    parts(n, &mut words);
    let last = words.len() - 1;
    words
        .iter()
        .enumerate()
        .map(|(at, (plain, attributive))| {
            if at < last || before_noun {
                *attributive
            } else {
                *plain
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The decimal places' word, as Orpheus's demo writes it: tenths,
/// hundredths, thousandths.
const PLACES: [&str; 3] = ["арваны", "зууны", "мянганы"];

/// `text` with its numbers in words, its currency and percent signs as
/// words, and initials' dots made spaces; spaces collapsed.
pub fn normalize(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 16);
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        if c.is_ascii_digit() {
            // The digits, with thousands separated by commas taken whole.
            let mut digits = String::new();
            let mut end = at;
            while end < chars.len() {
                if chars[end].is_ascii_digit() {
                    digits.push(chars[end]);
                    end += 1;
                } else if chars[end] == ','
                    && end + 3 < chars.len() + 1
                    && chars[end + 1..]
                        .iter()
                        .take(3)
                        .filter(|d| d.is_ascii_digit())
                        .count()
                        == 3
                    && chars.get(end + 4).is_none_or(|next| !next.is_ascii_digit())
                {
                    end += 1;
                } else {
                    break;
                }
            }
            // A decimal part.
            let mut decimals = String::new();
            if chars.get(end) == Some(&'.')
                && chars.get(end + 1).is_some_and(|d| d.is_ascii_digit())
            {
                end += 1;
                while end < chars.len() && chars[end].is_ascii_digit() {
                    decimals.push(chars[end]);
                    end += 1;
                }
            }
            // What follows decides the form: a word (or a sign that will
            // be one) after a space takes the attributive.
            let mut look = end;
            while look < chars.len() && chars[look] == ' ' {
                look += 1;
            }
            let before_noun = chars
                .get(look)
                .is_some_and(|next| next.is_alphabetic() || matches!(next, '₮' | '%'));
            let whole: u64 = digits.parse().unwrap_or(0);
            let trimmed = decimals.trim_end_matches('0');
            if !trimmed.is_empty() && decimals.len() <= PLACES.len() {
                out.push_str(&number(whole, true));
                out.push(' ');
                out.push_str(PLACES[decimals.len() - 1]);
                out.push(' ');
                out.push_str(&number(decimals.parse().unwrap_or(0), before_noun));
            } else {
                out.push_str(&number(whole, before_noun));
            }
            at = end;
            continue;
        }
        match c {
            '₮' => out.push_str(" төгрөг "),
            '%' => out.push_str(" хувь "),
            '-' => out.push(' '),
            // An initial: a capital, a dot, a letter straight after.
            '.' if at > 0
                && chars[at - 1].is_uppercase()
                && chars.get(at + 1).is_some_and(|next| next.is_alphabetic())
                && (at < 2 || !chars[at - 2].is_alphabetic()) =>
            {
                out.push(' ');
            }
            c => out.push(c),
        }
        at += 1;
    }
    // One space at most, and none before punctuation the signs left.
    let mut tidy = String::with_capacity(out.len());
    for c in out.chars() {
        if c == ' ' && (tidy.ends_with(' ') || tidy.is_empty()) {
            continue;
        }
        if matches!(c, '.' | ',' | '!' | '?') && tidy.ends_with(' ') {
            tidy.pop();
        }
        tidy.push(c);
    }
    tidy.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_out_in_the_form_their_place_asks() {
        assert_eq!(number(5, false), "тав");
        assert_eq!(number(5, true), "таван");
        assert_eq!(number(25, false), "хорин тав");
        assert_eq!(number(50, true), "тавин");
        assert_eq!(number(120, false), "нэг зуун хорь");
        assert_eq!(number(300, true), "гурван зуун");
        assert_eq!(number(1000, false), "нэг мянга");
        assert_eq!(number(50_000, true), "тавин мянган");
        assert_eq!(number(25_000, true), "хорин таван мянган");
        assert_eq!(number(1_500_000, false), "нэг сая таван зуун мянга");
        assert_eq!(number(2_000_000_000, true), "хоёр тэрбум");
        assert_eq!(number(0, true), "тэг");
    }

    #[test]
    fn prices_percentages_and_initials_read_as_words() {
        assert_eq!(normalize("Үнэ нь 50000₮."), "Үнэ нь тавин мянган төгрөг.");
        assert_eq!(
            normalize("Үнэ нь 50,000 төгрөг!"),
            "Үнэ нь тавин мянган төгрөг!"
        );
        assert_eq!(normalize("30% хямдрал"), "гучин хувь хямдрал");
        assert_eq!(normalize("Үлдсэн нь 5."), "Үлдсэн нь тав.");
        assert_eq!(normalize("5 цүнх"), "таван цүнх");
        assert_eq!(normalize("1.5 тэрбум"), "нэг арваны таван тэрбум");
        assert_eq!(normalize("2.0 хувь"), "хоёр хувь");
        assert_eq!(normalize("Б.Бат ирлээ."), "Б Бат ирлээ.");
        assert_eq!(normalize("Цаг 3-4."), "Цаг гурав дөрөв.");
        assert_eq!(normalize("Сайн байна уу?"), "Сайн байна уу?");
        // A comma that separates numbers is no thousands separator.
        assert_eq!(normalize("1,2,3"), "нэг,хоёр,гурав");
    }
}

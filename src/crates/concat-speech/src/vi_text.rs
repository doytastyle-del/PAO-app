// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Vietnamese text as a voice should say it: numbers, prices, percentages,
//! phone numbers, dates and times written out in words, the way a shop
//! writes them and a person reads them aloud.
//!
//! The Vietnamese voices read through espeak-ng, which says "199k" and
//! "50%" as nothing anyone would recognise, and a phone number as one huge
//! amount. [`normalize`] runs before every read with one of them, so
//! "Giá 199k, giảm 50%" is read as "Giá một trăm chín mươi chín nghìn, giảm
//! năm mươi phần trăm".
//!
//! What it knows, in the order it tries them at a digit:
//!
//! - a phone number: 10 or 11 digits starting with 0, in groups split by
//!   spaces, dots or hyphens, read digit by digit;
//! - a time: `10h`, `8h30`, `8:30`;
//! - a date: `21/11`, `21/11/2026`, with "ngày" in front unless it is
//!   already there;
//! - an amount: `120.000` and `120,000` (groups of three are thousands),
//!   `1,5` (anything else is a decimal), `199k`, `1tr5`, `1.5tr`, then
//!   `%`, `đ`/`₫`/`VNĐ`/`VND`, a few units (`kg`, `ml`, ...), and `/hộp`
//!   for "một hộp".
//!
//! Besides those: `-30%` is "giảm ba mươi phần trăm", `x2` is "nhân hai",
//! a hyphen between two numbers is "đến", and "Freeship" is "miễn phí vận
//! chuyển". The text is brought to NFC first, so a letter typed as a base
//! and its marks reads as the one letter it is. The result has no digits
//! left in it, which is what makes a second pass change nothing.

/// The digits, as they are read alone.
const DIGITS: [&str; 10] = [
    "không", "một", "hai", "ba", "bốn", "năm", "sáu", "bảy", "tám", "chín",
];

/// The names of each group of three digits, from the units up. A number
/// past the last is read digit by digit.
const SCALES: [&str; 4] = ["", "nghìn", "triệu", "tỷ"];

/// Shop words that are not Vietnamese, as a Vietnamese voice should say
/// them. Matched whole and in any case.
const WORDS: &[(&str, &str)] = &[
    ("freeship", "miễn phí vận chuyển"),
    ("free ship", "miễn phí vận chuyển"),
    ("free-ship", "miễn phí vận chuyển"),
];

/// Units written after a number, longest first so `kg` is not read as `k`
/// and a stray `g`.
const UNITS: &[(&str, &str)] = &[
    ("kg", "ki lô gam"),
    ("km", "ki lô mét"),
    ("ml", "mi li lít"),
    ("cm", "xăng ti mét"),
    ("mm", "mi li mét"),
    ("gr", "gam"),
    ("g", "gam"),
    ("l", "lít"),
    ("m", "mét"),
];

/// Currency marks after an amount, in lower case; the amount is then said
/// in "đồng".
const CURRENCIES: &[&str] = &["vnđ", "vnd", "đ", "₫"];

/// `text` with its numbers, prices, percentages, phone numbers, dates and
/// times written out as a Vietnamese voice should read them, and in NFC.
/// Text with none of those comes back as it went in.
pub fn normalize(text: &str) -> String {
    let text = icu_normalizer::ComposingNormalizerBorrowed::new_nfc().normalize(text);
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 32);
    let mut at = 0;
    while at < chars.len() {
        match token(&chars, at, &out) {
            Some((end, words)) => {
                put(&mut out, &words, chars.get(end).copied());
                at = end;
            }
            None => {
                out.push(chars[at]);
                at += 1;
            }
        }
    }
    out
}

/// What an amount was, which decides what a minus in front of it means.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    /// A plain number.
    Plain,
    /// A price: in thousands, millions, or with a currency mark.
    Price,
    /// A percentage.
    Percent,
}

/// The words for whatever starts at `at`, and where it ends; `None` when
/// the character there is copied as it is.
fn token(chars: &[char], at: usize, out: &str) -> Option<(usize, String)> {
    let first = chars[at];
    let word_start = at == 0 || !chars[at - 1].is_alphanumeric();
    if word_start {
        if let Some(found) = shop_word(chars, at) {
            return Some(found);
        }
        // x2, ×3: so many of something.
        if matches!(first, 'x' | 'X' | '×') && chars.get(at + 1).is_some_and(char::is_ascii_digit)
        {
            let (end, digits) = run(chars, at + 1);
            if !chars.get(end).is_some_and(|c| c.is_alphanumeric()) {
                return Some((end, format!("nhân {}", integer(&digits))));
            }
        }
        // -30% is a discount; -5 below zero.
        if first == '-' && chars.get(at + 1).is_some_and(char::is_ascii_digit) {
            let (end, words, kind) = amount(chars, at + 1);
            let words = match kind {
                Kind::Plain => format!("âm {words}"),
                _ if last_word(out) == "giảm" => words,
                _ => format!("giảm {words}"),
            };
            return Some(range(chars, end, words));
        }
    }
    if !first.is_ascii_digit() {
        return None;
    }
    if let Some(found) = phone(chars, at) {
        return Some(found);
    }
    if let Some((end, words)) = time(chars, at).or_else(|| date(chars, at, out)) {
        return Some(range(chars, end, words));
    }
    let (end, words, _) = amount(chars, at);
    Some(range(chars, end, words))
}

/// A hyphen straight after a number and straight before another is "đến":
/// 10-20%, 10h-22h. The second number is read as a token of its own.
fn range(chars: &[char], end: usize, words: String) -> (usize, String) {
    if chars.get(end) == Some(&'-') && chars.get(end + 1).is_some_and(char::is_ascii_digit) {
        (end + 1, format!("{words} đến"))
    } else {
        (end, words)
    }
}

/// Writes `words` into `out`, spaced off a letter or digit on either side.
fn put(out: &mut String, words: &str, next: Option<char>) {
    if out.chars().next_back().is_some_and(char::is_alphanumeric) {
        out.push(' ');
    }
    out.push_str(words);
    if next.is_some_and(char::is_alphanumeric) {
        out.push(' ');
    }
}

/// The last word written, in lower case.
fn last_word(out: &str) -> String {
    out.split_whitespace()
        .next_back()
        .unwrap_or_default()
        .to_lowercase()
}

/// Whether `chars` at `at` reads `word`, in any case, and ends there: not
/// followed by a letter.
fn reads(chars: &[char], at: usize, word: &str) -> Option<usize> {
    let mut end = at;
    for expected in word.chars() {
        let got = chars.get(end)?;
        if !got.to_lowercase().eq(expected.to_lowercase()) {
            return None;
        }
        end += 1;
    }
    (!chars.get(end).is_some_and(|c| c.is_alphabetic())).then_some(end)
}

/// One of [`WORDS`], starting at `at`.
fn shop_word(chars: &[char], at: usize) -> Option<(usize, String)> {
    WORDS
        .iter()
        .find_map(|(word, said)| reads(chars, at, word).map(|end| (end, (*said).to_owned())))
}

/// The digits from `at`, and where they stop.
fn run(chars: &[char], at: usize) -> (usize, String) {
    let mut end = at;
    let mut digits = String::new();
    while let Some(c) = chars.get(end).filter(|c| c.is_ascii_digit()) {
        digits.push(*c);
        end += 1;
    }
    (end, digits)
}

/// Digits read one by one: a phone number, or a number too long to say.
fn spelled(digits: &str) -> String {
    digits
        .chars()
        .filter_map(|c| c.to_digit(10))
        .map(|d| DIGITS[d as usize])
        .collect::<Vec<_>>()
        .join(" ")
}

/// A phone number: 10 or 11 digits starting with 0, in groups split by a
/// space, a dot or a hyphen, ending where the tenth digit's group does
/// unless the next group makes eleven.
fn phone(chars: &[char], at: usize) -> Option<(usize, String)> {
    if chars[at] != '0' {
        return None;
    }
    let mut digits = String::new();
    let mut end = at;
    loop {
        let (stop, group) = run(chars, end);
        digits.push_str(&group);
        end = stop;
        if digits.len() >= 10 {
            break;
        }
        let split = chars.get(end).is_some_and(|c| matches!(c, ' ' | '.' | '-'));
        if split && chars.get(end + 1).is_some_and(char::is_ascii_digit) {
            end += 1;
        } else {
            break;
        }
    }
    let whole = (10..=11).contains(&digits.len());
    (whole && !chars.get(end).is_some_and(|c| c.is_alphanumeric())).then(|| (end, spelled(&digits)))
}

/// A time: `10h`, `8h30`, `8:30`, the hour at most 24 and the minutes two
/// digits under 60. "8h30" is "tám giờ ba mươi phút": the minutes said
/// with their unit, which reads the same for 8h05 as for 8h30.
fn time(chars: &[char], at: usize) -> Option<(usize, String)> {
    let (end, hour) = run(chars, at);
    if hour.len() > 2 {
        return None;
    }
    let hour: u32 = hour.parse().ok()?;
    let mark = *chars.get(end)?;
    let (stop, minutes) = run(chars, end + 1);
    let minutes = match mark {
        'h' | 'H' if minutes.is_empty() => None,
        'h' | 'H' | ':' if minutes.len() == 2 => Some(minutes.parse::<u32>().ok()?),
        _ => return None,
    };
    let stop = if minutes.is_some() { stop } else { end + 1 };
    if hour > 24
        || minutes.is_some_and(|m| m >= 60)
        || chars
            .get(stop)
            .is_some_and(|c| c.is_alphanumeric() || *c == ':')
    {
        return None;
    }
    let mut words = format!("{} giờ", integer(&hour.to_string()));
    if let Some(minutes) = minutes.filter(|m| *m > 0) {
        words.push_str(&format!(" {} phút", integer(&minutes.to_string())));
    }
    Some((stop, words))
}

/// A date: `21/11`, `21/11/2026`, `21/11/26`. "ngày" goes in front unless
/// the text already has it there. `24/7`, round the clock, is no date.
fn date(chars: &[char], at: usize, out: &str) -> Option<(usize, String)> {
    let (slash, day) = run(chars, at);
    if day.len() > 2 || chars.get(slash) != Some(&'/') {
        return None;
    }
    let (end, month) = run(chars, slash + 1);
    if month.is_empty() || month.len() > 2 {
        return None;
    }
    let (day, month): (u32, u32) = (day.parse().ok()?, month.parse().ok()?);
    let (end, year) = if chars.get(end) == Some(&'/') {
        let (stop, year) = run(chars, end + 1);
        if year.len() != 2 && year.len() != 4 {
            return None;
        }
        (stop, Some(year))
    } else {
        (end, None)
    };
    if chars
        .get(end)
        .is_some_and(|c| c.is_alphanumeric() || *c == '/')
    {
        return None;
    }
    if (day, month, &year) == (24, 7, &None) {
        return Some((end, "hai mươi tư trên bảy".to_owned()));
    }
    if !(1..=31).contains(&day) || !(1..=12).contains(&month) {
        return None;
    }
    let mut words = String::new();
    if !matches!(last_word(out).as_str(), "ngày" | "mồng" | "mùng") {
        words.push_str("ngày ");
    }
    // April is "tháng tư", never "tháng bốn".
    let month = if month == 4 {
        "tư".to_owned()
    } else {
        integer(&month.to_string())
    };
    words.push_str(&format!("{} tháng {month}", integer(&day.to_string())));
    if let Some(year) = year {
        words.push_str(&format!(" năm {}", integer(&year)));
    }
    Some((end, words))
}

/// An amount from `at`: the number, what multiplies it, and what follows
/// it - a percent sign, a currency, a unit, a "per". Always reads at least
/// the digit at `at`.
fn amount(chars: &[char], at: usize) -> (usize, String, Kind) {
    let (mut end, whole, mut fraction) = numeral(chars, at);
    let mut kind = Kind::Plain;
    let letter_at = |end: usize| chars.get(end).is_some_and(|c| c.is_alphabetic());

    // 199k, 1k5; 2tr, 1tr5, 1tr500k.
    let mut scale = 0;
    if matches!(chars.get(end), Some('k' | 'K')) && !letter_at(end + 1) {
        scale = 3;
        end += 1;
    } else if let Some(stop) = reads_prefix(chars, end, "tr")
        && !letter_at(stop)
    {
        scale = 6;
        end = stop;
    }
    if scale > 0 {
        kind = Kind::Price;
        if fraction.is_none() && chars.get(end).is_some_and(char::is_ascii_digit) {
            let (stop, tail) = run(chars, end);
            fraction = Some(tail);
            end = stop;
            if scale == 6 && matches!(chars.get(end), Some('k' | 'K')) && !letter_at(end + 1) {
                end += 1;
            }
        }
    }
    let mut words = number(&whole, fraction.as_deref(), scale);

    // What follows: a percent sign or a currency, maybe after a space.
    let after_spaces = (end..chars.len())
        .find(|&index| chars[index] != ' ')
        .unwrap_or(chars.len());
    if chars.get(after_spaces) == Some(&'%') {
        words.push_str(" phần trăm");
        return (after_spaces + 1, words, Kind::Percent);
    }
    if let Some(stop) = CURRENCIES
        .iter()
        .find_map(|mark| reads(chars, after_spaces, mark))
    {
        words.push_str(" đồng");
        kind = Kind::Price;
        end = stop;
    } else if let Some((stop, unit)) = unit(chars, end) {
        words.push(' ');
        words.push_str(unit);
        end = stop;
    }

    // 500k/hộp, 50k/kg: a price per something. 3/50: three in fifty.
    if chars.get(end) == Some(&'/') {
        if let Some((stop, unit)) = unit(chars, end + 1) {
            words.push_str(" một ");
            words.push_str(unit);
            end = stop;
        } else if letter_at(end + 1) {
            words.push_str(" một");
            end += 1;
        } else if chars.get(end + 1).is_some_and(char::is_ascii_digit) {
            words.push_str(" trên");
            end += 1;
        }
    }
    (end, words, kind)
}

/// One of [`UNITS`] at `at`, not followed by a letter. A unit of one
/// letter only in lower case: 5G is a network, not five grams.
fn unit(chars: &[char], at: usize) -> Option<(usize, &'static str)> {
    UNITS.iter().find_map(|(mark, said)| {
        let found = if mark.chars().count() > 1 {
            reads(chars, at, mark)
        } else {
            (chars.get(at) == mark.chars().next().as_ref()
                && !chars.get(at + 1).is_some_and(|c| c.is_alphabetic()))
            .then_some(at + 1)
        };
        found.map(|end| (end, *said))
    })
}

/// Whether `chars` at `at` starts with `prefix`, in any case; where it
/// ends. Unlike [`reads`], a letter may follow.
fn reads_prefix(chars: &[char], at: usize, prefix: &str) -> Option<usize> {
    let mut end = at;
    for expected in prefix.chars() {
        let got = chars.get(end)?;
        if !got.to_lowercase().eq(expected.to_lowercase()) {
            return None;
        }
        end += 1;
    }
    Some(end)
}

/// The digits of a number from `at`: the whole part, with any thousands
/// separators taken out, and the decimal part when there is one. A dot or
/// a comma before exactly three digits separates thousands (`120.000`,
/// `120,000`); before any other count it is the decimal point (`1,5`,
/// `1.5`), and so is the other mark after thousands (`1.234,5`).
fn numeral(chars: &[char], at: usize) -> (usize, String, Option<String>) {
    let (mut end, mut whole) = run(chars, at);
    let grouped = whole.len() <= 3;
    let mut thousands: Option<char> = None;
    while let Some(&mark) = chars.get(end).filter(|c| matches!(c, '.' | ',')) {
        let (stop, digits) = run(chars, end + 1);
        if digits.is_empty() {
            break;
        }
        if grouped && digits.len() == 3 && thousands.is_none_or(|used| used == mark) {
            whole.push_str(&digits);
            thousands = Some(mark);
            end = stop;
            continue;
        }
        if thousands.is_none_or(|used| used != mark) {
            return (stop, whole, Some(digits));
        }
        break;
    }
    (end, whole, None)
}

/// The words for `whole`.`fraction` times ten to `scale`: 1.5 at 6 is "một
/// triệu năm trăm nghìn". A fraction longer than the scale has room for is
/// read as a decimal, followed by the scale's name.
fn number(whole: &str, fraction: Option<&str>, scale: usize) -> String {
    let fraction = fraction.unwrap_or("");
    if fraction.len() <= scale {
        let padded = format!("{whole}{fraction:0<scale$}");
        // 0.5tr is half a million, not a code read digit by digit.
        let padded = match padded.trim_start_matches('0') {
            "" => "0",
            trimmed if scale > 0 => trimmed,
            _ => padded.as_str(),
        };
        return integer(padded);
    }
    let name = SCALES[scale / 3];
    let mut words = format!("{} phẩy {}", integer(whole), decimals(fraction));
    if !name.is_empty() {
        words.push(' ');
        words.push_str(name);
    }
    words
}

/// The digits after a decimal point: leading zeros one by one, the rest
/// as a number while it is short, digit by digit when it is not.
fn decimals(digits: &str) -> String {
    let rest = digits.trim_start_matches('0');
    let zeros = digits.len() - rest.len();
    let mut words: Vec<String> = vec![DIGITS[0].to_owned(); zeros];
    if !rest.is_empty() {
        words.push(if rest.len() <= 3 {
            integer(rest)
        } else {
            spelled(rest)
        });
    }
    words.join(" ")
}

/// A whole number in words. A number with a leading zero (`007`) or too
/// long for [`SCALES`] is read digit by digit.
fn integer(digits: &str) -> String {
    if (digits.len() > 1 && digits.starts_with('0')) || digits.len() > SCALES.len() * 3 {
        return spelled(digits);
    }
    let Ok(value) = digits.parse::<u64>() else {
        return spelled(digits);
    };
    if value == 0 {
        return DIGITS[0].to_owned();
    }
    let mut groups = Vec::new();
    let mut rest = value;
    while rest > 0 {
        groups.push((rest % 1000) as u32);
        rest /= 1000;
    }
    let mut words: Vec<String> = Vec::new();
    for (scale, group) in groups.iter().enumerate().rev() {
        if *group == 0 {
            continue;
        }
        words.push(hundreds(*group, !words.is_empty()));
        if !SCALES[scale].is_empty() {
            words.push(SCALES[scale].to_owned());
        }
    }
    words.join(" ")
}

/// A group of three digits. `inner` is a group after the first, where
/// "không trăm" and "linh" are said: 1005 is "một nghìn không trăm linh
/// năm".
fn hundreds(group: u32, inner: bool) -> String {
    let (hundred, ten, unit) = (group / 100, group / 10 % 10, group % 10);
    let mut words: Vec<&str> = Vec::new();
    if hundred > 0 || inner {
        words.push(DIGITS[hundred as usize]);
        words.push("trăm");
    }
    match ten {
        0 => {
            if unit > 0 {
                if hundred > 0 || inner {
                    words.push("linh");
                }
                words.push(DIGITS[unit as usize]);
            }
        }
        1 => {
            words.push("mười");
            if unit > 0 {
                words.push(if unit == 5 {
                    "lăm"
                } else {
                    DIGITS[unit as usize]
                });
            }
        }
        _ => {
            words.push(DIGITS[ten as usize]);
            words.push("mươi");
            if unit > 0 {
                words.push(match unit {
                    1 => "mốt",
                    4 => "tư",
                    5 => "lăm",
                    _ => DIGITS[unit as usize],
                });
            }
        }
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every case the voice must read as a person would, input and words.
    const CASES: &[(&str, &str)] = &[
        // The table in TODO.md, task 2.
        ("199k", "một trăm chín mươi chín nghìn"),
        ("1tr5", "một triệu năm trăm nghìn"),
        ("2tr", "hai triệu"),
        ("120.000đ", "một trăm hai mươi nghìn đồng"),
        ("120,000 VNĐ", "một trăm hai mươi nghìn đồng"),
        ("120000 vnd", "một trăm hai mươi nghìn đồng"),
        ("50%", "năm mươi phần trăm"),
        ("21", "hai mươi mốt"),
        ("15", "mười lăm"),
        ("25", "hai mươi lăm"),
        ("24", "hai mươi tư"),
        ("105", "một trăm linh năm"),
        ("1005", "một nghìn không trăm linh năm"),
        ("0912 345 678", "không chín một hai ba bốn năm sáu bảy tám"),
        ("ngày 21/11", "ngày hai mươi mốt tháng mười một"),
        ("x2", "nhân hai"),
        // What a shop writes besides.
        ("99k", "chín mươi chín nghìn"),
        ("1.5tr", "một triệu năm trăm nghìn"),
        ("1,5tr", "một triệu năm trăm nghìn"),
        ("500k/hộp", "năm trăm nghìn một hộp"),
        ("Freeship", "miễn phí vận chuyển"),
        ("FREE SHIP toàn quốc", "miễn phí vận chuyển toàn quốc"),
        ("-30%", "giảm ba mươi phần trăm"),
        // Not "giảm giảm".
        ("giảm -30%", "giảm ba mươi phần trăm"),
        ("10h", "mười giờ"),
        // The minutes with their unit: it reads the same for 8h05.
        ("8h30", "tám giờ ba mươi phút"),
        ("8h05", "tám giờ năm phút"),
        ("8:30", "tám giờ ba mươi phút"),
        ("10h-22h", "mười giờ đến hai mươi hai giờ"),
        ("2026", "hai nghìn không trăm hai mươi sáu"),
        // A date the text did not put "ngày" in front of gets one.
        (
            "trước 21/11/2026",
            "trước ngày hai mươi mốt tháng mười một năm hai nghìn không trăm hai mươi sáu",
        ),
        ("mùng 4/4", "mùng bốn tháng tư"),
        // Round the clock, not the 24th of July.
        ("hỗ trợ 24/7", "hỗ trợ hai mươi tư trên bảy"),
        ("10-20%", "mười đến hai mươi phần trăm"),
        ("50k/kg", "năm mươi nghìn một ki lô gam"),
        ("500ml", "năm trăm mi li lít"),
        ("1,5", "một phẩy năm"),
        ("0.05", "không phẩy không năm"),
        ("1.500.000đ", "một triệu năm trăm nghìn đồng"),
        ("10", "mười"),
        ("110", "một trăm mười"),
        ("1010", "một nghìn không trăm mười"),
        ("1000000", "một triệu"),
        ("2000500", "hai triệu năm trăm"),
        ("0.5tr", "năm trăm nghìn"),
        ("1.234,5", "một nghìn hai trăm ba mươi tư phẩy năm"),
        ("1Kg", "một ki lô gam"),
        // One letter is a unit only in lower case: 5G is a network.
        ("5G", "năm G"),
        ("3/50", "ba trên năm mươi"),
        // Ambiguous, read the way a shop most often means it: 1/2 is a
        // date (the first of February), and 4K is four thousand đồng, not
        // a screen.
        ("1/2", "ngày một tháng hai"),
        ("4K", "bốn nghìn"),
        ("iPhone15", "iPhone mười lăm"),
        ("-5 độ", "âm năm độ"),
        ("mã 007", "mã không không bảy"),
        // An eleven-digit number, and one past the tenth digit's group.
        (
            "01234 567 890",
            "không một hai ba bốn năm sáu bảy tám chín không",
        ),
        (
            "0912.345.678 2 lần",
            "không chín một hai ba bốn năm sáu bảy tám hai lần",
        ),
    ];

    #[test]
    fn a_shops_numbers_are_read_as_a_person_says_them() {
        for (text, said) in CASES {
            assert_eq!(normalize(text), *said, "{text:?}");
        }
    }

    /// The sentence the voices are tried on, with every kind of number in
    /// it at once.
    #[test]
    fn a_sentence_full_of_numbers_reads_through() {
        assert_eq!(
            normalize("Giá chỉ 199k, giảm 50%, gọi 0912 345 678 trước ngày 21/11"),
            "Giá chỉ một trăm chín mươi chín nghìn, giảm năm mươi phần trăm, gọi không chín \
             một hai ba bốn năm sáu bảy tám trước ngày hai mươi mốt tháng mười một"
        );
        assert_eq!(
            normalize("Combo x2 chỉ 1tr5. Gọi ngay!"),
            "Combo nhân hai chỉ một triệu năm trăm nghìn. Gọi ngay!"
        );
    }

    #[test]
    fn text_without_numbers_or_shop_words_is_left_as_it_is() {
        for text in [
            "Xin chào các bạn, hôm nay mình giới thiệu sản phẩm mới.",
            "Bấm vào giỏ hàng để mua ngay nhé!",
            "Giảm giá sốc - chỉ hôm nay (số lượng có hạn).",
            "",
            "   ",
            "Tặng kèm quà, số lượng có hạn: mua ngay!",
        ] {
            assert_eq!(normalize(text), text);
        }
    }

    #[test]
    fn reading_twice_is_reading_once() {
        for (text, _) in CASES {
            let once = normalize(text);
            assert_eq!(normalize(&once), once, "{text:?}");
            assert!(!once.chars().any(|c| c.is_ascii_digit()), "{once:?}");
        }
    }

    /// A letter typed as its base and its marks (NFD, as some keyboards and
    /// pastes from macOS file names give it) reads as the one letter it is.
    #[test]
    fn decomposed_letters_are_composed_first() {
        let decomposed = "Gia\u{301} chi\u{309} 199k, nga\u{300}y 21/11";
        assert_ne!(decomposed, "Giá chỉ 199k, ngày 21/11");
        assert_eq!(
            normalize(decomposed),
            "Giá chỉ một trăm chín mươi chín nghìn, ngày hai mươi mốt tháng mười một"
        );
        assert_eq!(normalize("Vie\u{323}\u{302}t Nam"), "Việt Nam");
    }

    #[test]
    fn whole_numbers_follow_the_spoken_rules() {
        let said = |n: u64| integer(&n.to_string());
        assert_eq!(said(0), "không");
        assert_eq!(said(1), "một");
        assert_eq!(said(11), "mười một");
        assert_eq!(said(14), "mười bốn");
        assert_eq!(said(31), "ba mươi mốt");
        assert_eq!(said(44), "bốn mươi tư");
        assert_eq!(said(55), "năm mươi lăm");
        assert_eq!(said(101), "một trăm linh một");
        assert_eq!(said(115), "một trăm mười lăm");
        assert_eq!(said(1_000_050), "một triệu không trăm năm mươi");
        assert_eq!(said(3_000_000_000), "ba tỷ");
        // Past what the scales can name, digit by digit.
        assert_eq!(
            integer("1234567890123"),
            "một hai ba bốn năm sáu bảy tám chín không một hai ba"
        );
    }
}

// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Words and their times, from what whisper said, and the short captions
//! made of them.
//!
//! Whisper's tokens are pieces of words, and of the bytes of a letter: a
//! Vietnamese "ạ" is three bytes whisper may cut across two tokens, so a
//! word is put together from its tokens' bytes and only then read as text.
//! A token that starts with a space starts a word; one that is only
//! punctuation goes with the word before it. A token's times are whisper's
//! own, when it was asked for them; without them a line's span is shared
//! among its words by their length.

use serde::{Deserialize, Serialize};

/// One word said, and when, in seconds of the window like its line's.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Word {
    /// When the word starts.
    pub start: f64,
    /// When it ends.
    pub end: f64,
    /// The word, with any punctuation that follows it.
    pub text: String,
}

/// One token as whisper gave it: its bytes, and its span in seconds
/// (`None` when whisper kept no times for it).
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    /// The token's bytes, which may end inside a letter.
    pub bytes: Vec<u8>,
    /// When it starts and ends.
    pub span: Option<(f64, f64)>,
}

/// The words `tokens` make, in order. Special tokens are left out by the
/// caller; an empty token, or one of spaces alone, starts nothing.
pub fn words_from_tokens(tokens: &[Token]) -> Vec<Word> {
    struct Building {
        bytes: Vec<u8>,
        start: Option<f64>,
        end: Option<f64>,
    }
    let mut built: Vec<Building> = Vec::new();
    for token in tokens {
        let bytes = token.bytes.as_slice();
        let trimmed: Vec<u8> = bytes
            .iter()
            .copied()
            .skip_while(|byte| *byte == b' ')
            .collect();
        if trimmed.is_empty() {
            continue;
        }
        let starts_word = bytes.first() == Some(&b' ') || built.is_empty();
        let punctuation = std::str::from_utf8(&trimmed).is_ok_and(|text| {
            text.chars()
                .all(|c| c.is_ascii_punctuation() || "…“”‘’«»".contains(c))
        });
        // Punctuation after a word goes with it, even after a space.
        let joins_previous = punctuation && !built.is_empty();
        if starts_word && !joins_previous {
            built.push(Building {
                bytes: trimmed,
                start: token.span.map(|(start, _)| start),
                end: token.span.map(|(_, end)| end),
            });
        } else if let Some(word) = built.last_mut() {
            // A word's next piece, or punctuation after it: " ," joins
            // as "," so no space is left before it.
            word.bytes.extend_from_slice(&trimmed);
            if let Some((start, end)) = token.span {
                word.start.get_or_insert(start);
                word.end = Some(end);
            }
        }
    }
    let mut words: Vec<Word> = Vec::with_capacity(built.len());
    for word in built {
        let text = String::from_utf8_lossy(&word.bytes).trim().to_owned();
        if text.is_empty() {
            continue;
        }
        let start = word.start.unwrap_or(f64::NAN);
        let end = word.end.unwrap_or(f64::NAN);
        words.push(Word { start, end, text });
    }
    words
}

/// `words` timed inside `[start, end]`: whisper's times where every word
/// has them, kept in order, inside the span and each word at least a
/// sliver long; otherwise the span shared among the words by their
/// length, as [`share_by_length`] does.
pub fn timed(words: Vec<Word>, start: f64, end: f64) -> Vec<Word> {
    let all_timed = !words.is_empty()
        && words
            .iter()
            .all(|word| word.start.is_finite() && word.end.is_finite());
    if !all_timed || end <= start {
        let texts: Vec<String> = words.into_iter().map(|word| word.text).collect();
        return share_by_length(&texts, start, end);
    }
    const SLIVER: f64 = 0.01;
    let mut at = start;
    let count = words.len();
    words
        .into_iter()
        .enumerate()
        .map(|(index, word)| {
            let left = (count - index) as f64;
            let latest = end - (left - 1.0) * SLIVER;
            let from = word.start.clamp(at, (latest - SLIVER).max(at));
            let to = word.end.clamp(from + SLIVER, latest.max(from + SLIVER));
            at = to;
            Word {
                start: from,
                end: to,
                text: word.text,
            }
        })
        .collect()
}

/// `texts` laid end to end over `[start, end]`, each as long as its share
/// of the letters: what a line with no word times becomes.
pub fn share_by_length(texts: &[String], start: f64, end: f64) -> Vec<Word> {
    let weight = |text: &String| text.chars().count().max(1) as f64;
    let total: f64 = texts.iter().map(weight).sum();
    let span = (end - start).max(0.0);
    let mut at = start;
    let count = texts.len();
    texts
        .iter()
        .enumerate()
        .map(|(index, text)| {
            let to = if index + 1 == count {
                end
            } else {
                at + span * weight(text) / total
            };
            let word = Word {
                start: at,
                end: to,
                text: text.clone(),
            };
            at = to;
            word
        })
        .collect()
}

/// `words` cut into short captions, in order: each holds at most
/// `max_words` words and, where it can, at most `max_chars` letters with
/// the spaces between, starting where its first word starts and ending
/// where its last ends. A word longer than `max_chars` is a caption of its
/// own. A sentence's end ends a caption too.
pub fn chunk_words(words: &[Word], max_words: usize, max_chars: usize) -> Vec<Word> {
    chunk_groups(words, max_words, max_chars)
        .iter()
        .filter_map(|group| join(group))
        .collect()
}

/// The words of each short caption [`chunk_words`] makes, in order: what a
/// caption keyed word by word needs, each word with its own time.
pub fn chunk_groups(words: &[Word], max_words: usize, max_chars: usize) -> Vec<Vec<Word>> {
    let max_words = max_words.max(1);
    let mut groups: Vec<Vec<Word>> = Vec::new();
    let mut current: Vec<Word> = Vec::new();
    let length = |run: &[Word]| -> usize {
        run.iter()
            .map(|word| word.text.chars().count())
            .sum::<usize>()
            + run.len().saturating_sub(1)
    };
    let close = |run: &mut Vec<Word>, groups: &mut Vec<Vec<Word>>| {
        if !run.is_empty() {
            groups.push(std::mem::take(run));
        }
    };
    for word in words {
        let mut tried = current.clone();
        tried.push(word.clone());
        if !current.is_empty() && (tried.len() > max_words || length(&tried) > max_chars) {
            close(&mut current, &mut groups);
        }
        current.push(word.clone());
        if word.text.ends_with(['.', '!', '?', '…']) {
            close(&mut current, &mut groups);
        }
    }
    close(&mut current, &mut groups);
    groups
}

/// `group` as one caption: from its first word's start to its last's end,
/// the words with a space between. None for no words.
pub fn join(group: &[Word]) -> Option<Word> {
    let (first, last) = (group.first()?, group.last()?);
    Some(Word {
        start: first.start,
        end: last.end,
        text: group
            .iter()
            .map(|word| word.text.as_str())
            .collect::<Vec<_>>()
            .join(" "),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(text: &str, start: f64, end: f64) -> Token {
        Token {
            bytes: text.as_bytes().to_vec(),
            span: Some((start, end)),
        }
    }

    fn texts(words: &[Word]) -> Vec<&str> {
        words.iter().map(|word| word.text.as_str()).collect()
    }

    #[test]
    fn tokens_make_words_and_punctuation_goes_with_the_word_before() {
        let tokens = [
            token(" Xin", 0.0, 0.3),
            token(" ch", 0.3, 0.4),
            token("ào", 0.4, 0.6),
            token(" các", 0.6, 0.8),
            token(" bạn", 0.8, 1.1),
            token(",", 1.1, 1.15),
        ];
        let words = words_from_tokens(&tokens);
        assert_eq!(texts(&words), ["Xin", "chào", "các", "bạn,"]);
        assert_eq!((words[1].start, words[1].end), (0.3, 0.6));
        assert_eq!(words[3].end, 1.15);
        for word in &words {
            assert!(word.end > word.start, "{word:?}");
        }
        assert!(words.windows(2).all(|pair| pair[0].end <= pair[1].start));
    }

    #[test]
    fn a_letter_cut_across_two_tokens_is_read_whole() {
        // "ạ" is E1 BA A1: whisper may hand its bytes over in two tokens.
        let tokens = [
            token(" D", 0.0, 0.1),
            Token {
                bytes: vec![0xE1, 0xBA],
                span: Some((0.1, 0.2)),
            },
            Token {
                bytes: vec![0xA1],
                span: Some((0.2, 0.3)),
            },
            token(" ơi", 0.3, 0.5),
        ];
        assert_eq!(texts(&words_from_tokens(&tokens)), ["Dạ", "ơi"]);
    }

    #[test]
    fn a_line_with_no_times_is_shared_by_length() {
        let words = timed(
            words_from_tokens(&[
                Token {
                    bytes: b" Mua".to_vec(),
                    span: None,
                },
                Token {
                    bytes: " ngay nh\u{e9}".as_bytes().to_vec(),
                    span: None,
                },
            ]),
            2.0,
            4.0,
        );
        assert_eq!(texts(&words), ["Mua", "ngay nhé"]);
        assert_eq!(words.first().map(|w| w.start), Some(2.0));
        assert_eq!(words.last().map(|w| w.end), Some(4.0));
        assert!(
            words
                .windows(2)
                .all(|pair| (pair[0].end - pair[1].start).abs() < 1e-12)
        );
    }

    #[test]
    fn whisper_times_are_kept_in_order_inside_the_line() {
        let words = vec![
            Word {
                start: 0.9,
                end: 1.4,
                text: "a".into(),
            },
            Word {
                start: 1.2,
                end: 1.3,
                text: "b".into(),
            },
            Word {
                start: 1.5,
                end: 9.0,
                text: "c".into(),
            },
        ];
        let words = timed(words, 1.0, 2.0);
        assert!(words[0].start >= 1.0 && words[2].end <= 2.0, "{words:?}");
        assert!(
            words
                .windows(2)
                .all(|pair| pair[0].end <= pair[1].start + 1e-12)
        );
        assert!(words.iter().all(|word| word.end > word.start));
    }

    #[test]
    fn short_captions_keep_to_their_limits_and_cover_every_word_in_order() {
        let said = "Hôm nay mình giới thiệu sản phẩm mới. Bấm vào giỏ hàng để mua ngay nhé";
        let texts_said: Vec<String> = said.split(' ').map(str::to_owned).collect();
        let words = share_by_length(&texts_said, 0.0, 10.0);
        let chunks = chunk_words(&words, 4, 22);
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.text.split(' ').count() <= 4)
        );
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.text.chars().count() <= 22 || !chunk.text.contains(' '))
        );
        let joined: Vec<&str> = chunks
            .iter()
            .flat_map(|chunk| chunk.text.split(' '))
            .collect();
        assert_eq!(joined, said.split(' ').collect::<Vec<_>>());
        assert!(
            chunks
                .windows(2)
                .all(|pair| pair[0].end <= pair[1].start + 1e-12)
        );
        assert_eq!(chunks.first().map(|c| c.start), Some(0.0));
        assert_eq!(chunks.last().map(|c| c.end), Some(10.0));
        // A sentence's end ends a caption.
        assert!(chunks.iter().any(|chunk| chunk.text.ends_with("mới.")));
    }

    /// Each short caption's words are the ones it was joined from, each
    /// with its own time.
    #[test]
    fn each_short_captions_words_are_kept_with_their_times() {
        let said: Vec<String> = "Mua ngay hôm nay nhé các bạn"
            .split(' ')
            .map(str::to_owned)
            .collect();
        let words = share_by_length(&said, 0.0, 7.0);
        let groups = chunk_groups(&words, 4, 22);
        let chunks = chunk_words(&words, 4, 22);
        assert_eq!(groups.len(), chunks.len());
        for (group, chunk) in groups.iter().zip(&chunks) {
            assert_eq!(join(group).as_ref(), Some(chunk));
        }
        let flat: Vec<&Word> = groups.iter().flatten().collect();
        assert_eq!(flat.len(), words.len());
        assert!(flat.iter().zip(&words).all(|(kept, word)| *kept == word));
    }

    #[test]
    fn a_word_longer_than_the_limit_is_a_caption_of_its_own() {
        let words = share_by_length(
            &[
                "ok".to_owned(),
                "siêuuuuuuuuuudàiiiiiii".to_owned(),
                "nhé".to_owned(),
            ],
            0.0,
            3.0,
        );
        let chunks = chunk_words(&words, 4, 10);
        assert_eq!(texts(&chunks), ["ok", "siêuuuuuuuuuudàiiiiiii", "nhé"]);
    }
}

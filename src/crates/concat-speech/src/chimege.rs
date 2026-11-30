// SPDX-License-Identifier: AGPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Jareer Abdullah and Concat contributors

//! Chimege: a Mongolian company's voice (Chimege Systems, Ulaanbaatar),
//! read on its servers.
//!
//! The one voice that is not on this machine: the text goes to
//! `api.chimege.com` and a WAV comes back, a request a piece of text. It
//! needs the person's own token from console.chimege.com, typed in Settings
//! › Speech and handed here with [`set_token`]; without one the model is
//! shown as not ready. Chimege's terms, not PAO, say what the sound may be
//! used for: they sell it for use, and the settings say to check them.
//!
//! The request is the one Chimege's API takes: `POST /v1.2/synthesize`,
//! the text as the body, the token, the voice and the pace in headers. The
//! token and the text are never logged, only their lengths.

use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::tts::ReadError;

/// The model id, as the settings and a request name it.
pub const MODEL_ID: &str = "chimege-mn";

/// Where a read goes.
pub const ENDPOINT: &str = "https://api.chimege.com/v1.2/synthesize";

/// The rate the reads are asked for.
pub const SAMPLE_RATE: u32 = 22_050;

/// The voices: the speech table's id, its name as the voice list reads it
/// (`m` Mongolian, `f` a woman), and Chimege's own name for it.
pub const VOICES: &[(i32, &str, &str)] = &[(3300, "mf_chimege", "FEMALE2v2")];

/// The most characters sent in one request: whole sentences up to this.
const CHUNK_CHARS: usize = 200;

/// Silence between the pieces of a long read.
const GAP_SECONDS: f32 = 0.15;

/// The most bytes a reply may be: minutes of 22 kHz audio.
const MAX_REPLY: u64 = 64 * 1024 * 1024;

static TOKEN: RwLock<String> = RwLock::new(String::new());

/// The token reads are sent with, as Settings has it; empty takes it away.
pub fn set_token(token: &str) {
    if let Ok(mut held) = TOKEN.write() {
        *held = token.trim().to_owned();
    }
}

/// The token, if one is set.
fn token() -> Option<String> {
    TOKEN
        .read()
        .ok()
        .map(|held| held.clone())
        .filter(|held| !held.is_empty())
}

/// Whether reads can be sent: a token is set.
pub fn has_token() -> bool {
    token().is_some()
}

/// Chimege's name for voice `id`, if it is one of these.
pub fn voice_of(id: i32) -> Option<&'static str> {
    VOICES
        .iter()
        .find(|(voice, _, _)| *voice == id)
        .map(|(_, _, chimege)| *chimege)
}

/// The text in pieces of at most [`CHUNK_CHARS`]: whole sentences where
/// they fit, a long one cut after a comma or a space.
pub fn chunks(text: &str) -> Vec<String> {
    let mut sentences: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\n' || c == '\r' {
            if !current.trim().is_empty() {
                sentences.push(current.trim().to_owned());
            }
            current.clear();
            continue;
        }
        current.push(c);
        let ends = matches!(c, '.' | '!' | '?' | '…');
        if ends && chars.peek().is_none_or(|next| next.is_whitespace()) {
            sentences.push(current.trim().to_owned());
            current.clear();
        }
    }
    if !current.trim().is_empty() {
        sentences.push(current.trim().to_owned());
    }
    let mut pieces: Vec<String> = Vec::new();
    for sentence in sentences {
        let mut rest: Vec<char> = sentence.chars().collect();
        while !rest.is_empty() {
            let cut = if rest.len() <= CHUNK_CHARS {
                rest.len()
            } else {
                let window = &rest[..CHUNK_CHARS];
                window
                    .iter()
                    .rposition(|c| matches!(c, ',' | ';' | ':'))
                    .or_else(|| window.iter().rposition(|c| c.is_whitespace()))
                    .map_or(CHUNK_CHARS, |at| at + 1)
            };
            let part: String = rest.drain(..cut).collect();
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            match pieces.last_mut() {
                Some(last) if last.chars().count() + 1 + part.chars().count() <= CHUNK_CHARS => {
                    last.push(' ');
                    last.push_str(part);
                }
                _ => pieces.push(part.to_owned()),
            }
        }
    }
    pieces
}

/// A WAV's samples, mono, and its rate: 16-bit PCM or 32-bit float, one
/// channel or several (averaged).
pub fn decode_wav(bytes: &[u8]) -> Result<(Vec<f32>, u32), String> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("Chimege sent something other than a WAV".to_owned());
    }
    let mut at = 12;
    let mut format: Option<(u16, u16, u32, u16)> = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]]);
        let body = at + 8;
        // A streamed WAV says 0 or u32::MAX for its data: the rest is data.
        let end = if id == b"data" && (size == 0 || size == u32::MAX) {
            bytes.len()
        } else {
            (body + size as usize).min(bytes.len())
        };
        if id == b"fmt " && end - body >= 16 {
            let f = &bytes[body..end];
            format = Some((
                u16::from_le_bytes([f[0], f[1]]),
                u16::from_le_bytes([f[2], f[3]]),
                u32::from_le_bytes([f[4], f[5], f[6], f[7]]),
                u16::from_le_bytes([f[14], f[15]]),
            ));
        } else if id == b"data" {
            let (tag, channels, rate, bits) =
                format.ok_or("the WAV's data comes before its format")?;
            let channels = usize::from(channels.max(1));
            let data = &bytes[body..end];
            let frames: Vec<f32> = match (tag, bits) {
                (1, 16) | (0xFFFE, 16) => data
                    .chunks_exact(2)
                    .map(|s| f32::from(i16::from_le_bytes([s[0], s[1]])) / 32768.0)
                    .collect(),
                (3, 32) | (0xFFFE, 32) => data
                    .chunks_exact(4)
                    .map(|s| f32::from_le_bytes([s[0], s[1], s[2], s[3]]))
                    .collect(),
                _ => return Err(format!("a WAV Chimege sent is {bits}-bit format {tag}")),
            };
            let mono = frames
                .chunks_exact(channels)
                .map(|frame| frame.iter().sum::<f32>() / channels as f32)
                .collect();
            return Ok((mono, rate));
        }
        at = end + (end - body) % 2;
    }
    Err("the WAV Chimege sent has no sound in it".to_owned())
}

/// One request: `text` read in Chimege's `voice` at `speed`, its WAV's
/// bytes.
fn request(
    endpoint: &str,
    token: &str,
    voice: &str,
    speed: f32,
    text: &str,
) -> Result<Vec<u8>, ReadError> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(90))
        .build();
    let reply = agent
        .post(endpoint)
        .set("Content-Type", "plain/text")
        .set("Token", token)
        .set("Voice-id", voice)
        .set("Speed", &format!("{speed:.2}"))
        .set("Sample-Rate", &SAMPLE_RATE.to_string())
        .send_bytes(text.as_bytes());
    match reply {
        Ok(reply) => {
            use std::io::Read;
            let mut bytes = Vec::new();
            reply
                .into_reader()
                .take(MAX_REPLY)
                .read_to_end(&mut bytes)
                .map_err(|error| {
                    ReadError::Other(format!("Chimege's answer broke off: {error}"))
                })?;
            Ok(bytes)
        }
        Err(ureq::Error::Status(code, reply)) => {
            let said: String = reply
                .into_string()
                .unwrap_or_default()
                .chars()
                .take(200)
                .collect();
            Err(ReadError::Other(match code {
                401 | 403 => {
                    format!("Chimege refused the token ({code}): check it in Settings > Speech")
                }
                402 => format!("Chimege says the account has no reads left ({code}): {said}"),
                429 => {
                    "Chimege is asking for fewer reads at once: try again in a moment".to_owned()
                }
                _ => format!("Chimege could not read it ({code}): {said}"),
            }))
        }
        Err(error) => Err(ReadError::Other(format!(
            "Chimege could not be reached: {error}"
        ))),
    }
}

/// Reads `text` in voice `id` at `speed`, a piece at a time, against
/// `endpoint`: mono samples and their rate. `progress` hears `0..=1` as
/// each piece comes back; `cancel` stops before the next.
pub fn speak_at(
    endpoint: &str,
    text: &str,
    id: i32,
    speed: f32,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<(Vec<f32>, u32), ReadError> {
    let token = token().ok_or_else(|| {
        ReadError::Other(
            "Chimege needs your token: paste it from console.chimege.com in Settings > Speech"
                .to_owned(),
        )
    })?;
    let voice = voice_of(id).ok_or_else(|| format!("voice {id} is not a Chimege voice"))?;
    let pieces = chunks(text);
    if pieces.is_empty() {
        return Err("nothing to say: the text is empty".into());
    }
    let speed = if speed.is_finite() {
        speed.clamp(0.5, 2.0)
    } else {
        1.0
    };
    let started = std::time::Instant::now();
    let mut samples: Vec<f32> = Vec::new();
    let mut rate = SAMPLE_RATE;
    for (index, piece) in pieces.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(ReadError::Cancelled);
        }
        let bytes = request(endpoint, &token, voice, speed, piece)?;
        let (sound, piece_rate) = decode_wav(&bytes).map_err(ReadError::Other)?;
        if index > 0 {
            samples.extend(std::iter::repeat_n(
                0.0f32,
                (GAP_SECONDS * rate as f32) as usize,
            ));
        } else {
            rate = piece_rate;
        }
        if piece_rate != rate {
            return Err(ReadError::Other(format!(
                "Chimege answered at {piece_rate} Hz after {rate} Hz"
            )));
        }
        samples.extend(sound);
        progress((index + 1) as f32 / pieces.len() as f32);
    }
    log::info!(
        "chimege: {} piece(s), {} characters, {:.1}s of speech in {:.1}s",
        pieces.len(),
        text.chars().count(),
        samples.len() as f32 / rate as f32,
        started.elapsed().as_secs_f32()
    );
    Ok((samples, rate))
}

/// [`speak_at`] Chimege's own address.
pub fn speak(
    text: &str,
    id: i32,
    speed: f32,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<(Vec<f32>, u32), ReadError> {
    speak_at(ENDPOINT, text, id, speed, cancel, progress)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::Mutex;

    /// One test at a time touches the token.
    static GATE: Mutex<()> = Mutex::new(());

    fn wav(samples: &[i16], rate: u32) -> Vec<u8> {
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    #[test]
    fn a_wav_is_read_back() {
        let (samples, rate) = decode_wav(&wav(&[0, 16384, -16384], 22_050)).unwrap();
        assert_eq!(rate, 22_050);
        assert_eq!(samples, vec![0.0, 0.5, -0.5]);
        assert!(decode_wav(b"{\"error\":\"bad\"}").is_err());
    }

    #[test]
    fn text_is_sent_in_sentences_that_fit() {
        assert_eq!(
            chunks("Сайн байна уу? Энэ цүнх."),
            vec!["Сайн байна уу? Энэ цүнх."]
        );
        let long = "Энэ цүнх маш хөнгөн, бат бөх. ".repeat(10);
        let pieces = chunks(&long);
        assert!(pieces.len() > 1);
        assert!(
            pieces
                .iter()
                .all(|piece| piece.chars().count() <= CHUNK_CHARS)
        );
        assert_eq!(pieces.join(" "), long.trim());
        assert!(
            chunks(&"үг ".repeat(150))
                .iter()
                .all(|p| p.chars().count() <= CHUNK_CHARS)
        );
        assert!(chunks(" \n ").is_empty());
    }

    /// A stand-in for Chimege: answers each request with a short WAV, or
    /// with `status`, and hands back what each request carried.
    fn stand_in(
        status: u16,
        requests: usize,
    ) -> (String, std::thread::JoinHandle<Vec<(String, String)>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/v1.2/synthesize", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let mut seen = Vec::new();
            for _ in 0..requests {
                let (stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                let mut length = 0usize;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    head.push_str(&line);
                }
                let mut body = vec![0u8; length];
                reader.read_exact(&mut body).unwrap();
                seen.push((head, String::from_utf8(body).unwrap()));
                let mut stream = stream;
                if status == 200 {
                    let sound = wav(&[100; 2205], 22_050);
                    write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: audio/wav\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", sound.len()).unwrap();
                    stream.write_all(&sound).unwrap();
                } else {
                    let said = "token invalid";
                    write!(stream, "HTTP/1.1 {status} No\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{said}", said.len()).unwrap();
                }
            }
            seen
        });
        (address, handle)
    }

    #[test]
    fn a_read_is_sent_as_chimege_takes_it_and_joined() {
        let _gate = GATE.lock().unwrap();
        set_token("  secret-token \n");
        let text = format!(
            "{} Тийм.",
            "Энэ цүнх маш хөнгөн, бат бөх. ".repeat(7).trim()
        );
        let pieces = chunks(&text).len();
        assert!(pieces >= 2);
        let (endpoint, server) = stand_in(200, pieces);
        let cancel = AtomicBool::new(false);
        let mut heard = Vec::new();
        let (samples, rate) = speak_at(&endpoint, &text, 3300, 1.25, &cancel, &mut |done| {
            heard.push(done)
        })
        .unwrap();
        let seen = server.join().unwrap();
        set_token("");
        assert_eq!(rate, 22_050);
        // Each piece's tenth of a second, and a gap between each.
        let expected = pieces * 2205 + (pieces - 1) * (GAP_SECONDS * 22_050.0) as usize;
        assert_eq!(samples.len(), expected);
        assert_eq!(heard.last(), Some(&1.0));
        assert_eq!(seen.len(), pieces);
        for ((head, body), piece) in seen.iter().zip(chunks(&text)) {
            let head = head.to_ascii_lowercase();
            assert!(head.starts_with("post /v1.2/synthesize "), "{head}");
            assert!(head.contains("token: secret-token\r\n"), "{head}");
            assert!(head.contains("voice-id: female2v2\r\n"), "{head}");
            assert!(head.contains("speed: 1.25\r\n"), "{head}");
            assert!(head.contains("sample-rate: 22050\r\n"), "{head}");
            assert_eq!(body, &piece);
        }
    }

    #[test]
    fn a_refused_token_is_said_plainly_and_none_is_asked_for() {
        let _gate = GATE.lock().unwrap();
        set_token("");
        let cancel = AtomicBool::new(false);
        let error = speak_at(
            "http://127.0.0.1:9/",
            "Тийм.",
            3300,
            1.0,
            &cancel,
            &mut |_| {},
        )
        .unwrap_err();
        assert!(error.to_string().contains("needs your token"), "{error}");
        set_token("wrong");
        let (endpoint, server) = stand_in(401, 1);
        let error = speak_at(&endpoint, "Тийм.", 3300, 1.0, &cancel, &mut |_| {}).unwrap_err();
        server.join().unwrap();
        set_token("");
        assert!(error.to_string().contains("refused the token"), "{error}");
        assert!(voice_of(3100).is_none());
    }
}

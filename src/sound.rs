//! Syntetyczny sygnał „pip” przy wzmiance i odpowiedzi do mnie (ADR-0010).
//!
//! Fala generowana w kodzie (bez plików audio w repo). Odtwarzana przez systemowy odtwarzacz
//! w osobnym wątku; gdy go brak albo zawiedzie, wysyłany jest BEL (`\x07`).

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};

use crate::{
    poorchat::decoder::ChatLine,
    model::message::Message,
    ui::layout::is_addressed_to,
};

/// Czy wiadomość na żywo ma pipnąć: wzmianka lub odpowiedź do mnie, albo wiadomość prywatna od kogoś.
/// Własne wiadomości i notice nigdy nie pipają (tak jak w WWW, ADR-0010).
pub fn is_pip_event(line: &ChatLine, my_nick: &str, now: DateTime<Utc>) -> bool {
    if my_nick.is_empty() || line.is_notice {
        return false;
    }
    let m = Message::from_chat_line(line, now);
    if m.nick.eq_ignore_ascii_case(my_nick) {
        return false;
    }
    let private = !line.target.starts_with('#');
    private || is_addressed_to(&m, my_nick)
}

const SAMPLE_RATE: u32 = 44_100;
const FREQ_HZ: f32 = 880.0;
const DURATION_S: f32 = 0.15;
const AMPLITUDE: f32 = 0.3;
/// Minimalny odstęp między dwoma sygnałami, żeby seria wiadomości nie zamieniła się w brzęczenie.
const COOLDOWN: Duration = Duration::from_millis(300);
const WAV_FILE: &str = "pip.wav";

/// Buduje plik WAV (PCM 16-bit, mono) z jednym pipnięciem: sinusoida z liniowym wygaszeniem.
pub fn pip_wav() -> Vec<u8> {
    let samples = (SAMPLE_RATE as f32 * DURATION_S).round() as u32;
    let data_len = samples * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // bajty na sekundę
    out.extend_from_slice(&2u16.to_le_bytes()); // bajty na próbkę
    out.extend_from_slice(&16u16.to_le_bytes()); // bity na próbkę
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..samples {
        let t = i as f32 / SAMPLE_RATE as f32;
        let envelope = 1.0 - i as f32 / samples as f32;
        let value = (std::f32::consts::TAU * FREQ_HZ * t).sin() * AMPLITUDE * envelope;
        out.extend_from_slice(&((value * i16::MAX as f32).round() as i16).to_le_bytes());
    }
    out
}

/// Stan dźwięku: ścieżka do pliku WAV i czas ostatniego sygnału.
pub struct Pip {
    wav_path: Option<PathBuf>,
    last: Option<Instant>,
}

impl Pip {
    /// Zapisuje WAV do `dir`. Gdy zapis się nie uda, sygnał i tak działa, ale tylko jako BEL.
    pub fn new(dir: &Path) -> Self {
        let wav_path = dir.join(WAV_FILE);
        let written = fs::create_dir_all(dir).and_then(|()| fs::write(&wav_path, pip_wav()));
        Self { wav_path: written.is_ok().then_some(wav_path), last: None }
    }

    /// Odtwarza pipnięcie, o ile od poprzedniego minęło co najmniej `COOLDOWN`.
    pub fn ring(&mut self, now: Instant) {
        if !cooldown_elapsed(self.last, now) {
            return;
        }
        self.last = Some(now);
        let wav_path = self.wav_path.clone();
        thread::spawn(move || {
            if !wav_path.is_some_and(|p| play_file(&p)) {
                let mut out = io::stdout();
                let _ = out.write_all(b"\x07");
                let _ = out.flush();
            }
        });
    }
}

/// Czy od ostatniego sygnału minął cooldown (albo sygnału jeszcze nie było).
fn cooldown_elapsed(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|t| now.duration_since(t) >= COOLDOWN)
}

/// Próbuje kolejnych systemowych odtwarzaczy; `true`, gdy któryś zagrał.
#[cfg(not(windows))]
fn play_file(path: &Path) -> bool {
    let arg = path.as_os_str();
    let candidates: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("afplay", &[])]
    } else {
        // pw-play: PipeWire (domyślny na nowoczesnej Fedorze); paplay/aplay jako zapas.
        &[("pw-play", &[]), ("paplay", &[]), ("aplay", &["-q"])]
    };
    candidates.iter().any(|(program, args)| {
        Command::new(program)
            .args(*args)
            .arg(arg)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    })
}

/// Windows: `System.Media.SoundPlayer` z PowerShell 5.1 (jest w każdym Windows 10/11).
/// Ścieżka idzie przez zmienną środowiskową, więc nie trzeba jej cytować w poleceniu.
#[cfg(windows)]
fn play_file(path: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    /// Flaga `CREATE_NO_WINDOW`: brak migającego okna konsoli przy każdym pipnięciu.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(New-Object System.Media.SoundPlayer $env:POORTERM_PIP).PlaySync()",
        ])
        .env("POORTERM_PIP", path)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_matches_sample_count() {
        let wav = pip_wav();
        let samples = (SAMPLE_RATE as f32 * DURATION_S).round() as usize;
        assert_eq!(wav.len(), 44 + samples * 2);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        let data_len = u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize;
        assert_eq!(data_len, samples * 2);
    }

    #[test]
    fn samples_stay_within_amplitude_and_fade_out() {
        let wav = pip_wav();
        let (pairs, _) = wav[44..].as_chunks::<2>();
        let samples: Vec<i16> = pairs.iter().map(|b| i16::from_le_bytes(*b)).collect();
        let limit = (AMPLITUDE * i16::MAX as f32).ceil() as i32 + 1;
        assert!(samples.iter().all(|&s| (s as i32).abs() <= limit));
        assert_eq!(samples[0], 0);
        let tail_peak = samples[samples.len() - 100..].iter().map(|s| (*s as i32).abs()).max().unwrap();
        let head_peak = samples[..100].iter().map(|s| (*s as i32).abs()).max().unwrap();
        assert!(tail_peak < head_peak);
    }

    fn chat(target: &str, nick: &str, text: &str) -> ChatLine {
        ChatLine {
            target: target.into(),
            msgid: Some("id".into()),
            label: None,
            nick: nick.into(),
            user_id: None,
            color: None,
            subscription: None,
            gifter: None,
            reply_to: None,
            reply: None,
            attachments: vec![],
            text: text.into(),
            is_notice: false,
        }
    }

    #[test]
    fn pip_for_mention_and_private_but_not_own_or_plain() {
        let now = Utc::now();
        let me = "Wotan91";
        assert!(is_pip_event(&chat("#pancernik", "ktos", "hej @wotan91, patrz"), me, now));
        assert!(is_pip_event(&chat("ktos", "ktos", "cześć"), me, now), "PM od kogoś");
        assert!(!is_pip_event(&chat("#pancernik", "ktos", "zwykła wiadomość"), me, now));
        assert!(!is_pip_event(&chat("#pancernik", me, "@Wotan91 sam do siebie"), me, now));
        assert!(!is_pip_event(&chat("ktos", me, "moja PW"), me, now), "echo własnej PW");
        let mut notice = chat("#pancernik", "ktos", "@Wotan91 ogłoszenie");
        notice.is_notice = true;
        assert!(!is_pip_event(&notice, me, now));
        assert!(!is_pip_event(&chat("#pancernik", "ktos", "@Wotan91"), "", now), "brak nicka");
    }

    #[test]
    fn cooldown_blocks_only_within_window() {
        let t0 = Instant::now();
        assert!(cooldown_elapsed(None, t0));
        assert!(!cooldown_elapsed(Some(t0), t0 + Duration::from_millis(100)));
        assert!(cooldown_elapsed(Some(t0), t0 + COOLDOWN));
    }
}

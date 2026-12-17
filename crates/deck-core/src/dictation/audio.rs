//! Ton des Diktats: 16 kHz, Mono, 16 Bit, wie die Anleitung von Connect es empfiehlt.
//! Lange Diktate werden an Sprechpausen geteilt; die fertigen Abschnitte gehen schon
//! während des Sprechens raus, damit nach dem Stopp nur noch der letzte fehlt.

pub const SAMPLE_RATE: u32 = 16_000;

/// Fensterlänge der Pausenerkennung (20 ms).
const FRAME: usize = SAMPLE_RATE as usize / 50;

/// Erst ab dieser Länge wird an einer Pause geteilt: kurze Stücke kosten Zusammenhang.
const MIN_PART: usize = 12 * SAMPLE_RATE as usize;

/// So lange muss es still sein (600 ms).
const PAUSE_FRAMES: usize = 30;

/// Leiser als dieser Teil der bisherigen Sprache gilt als Pause.
const PAUSE_RATIO: f32 = 0.12;

/// Unterhalb davon (Anteil am Vollausschlag) war im ganzen Diktat nichts zu hören.
const SILENCE: f32 = 0.002;

fn rms(frame: &[i16]) -> f32 {
    if frame.is_empty() {
        return 0.0;
    }
    let sum: f64 = frame.iter().map(|s| f64::from(*s).powi(2)).sum();
    ((sum / frame.len() as f64).sqrt() / f64::from(i16::MAX)) as f32
}

/// Pegel für die Anzeige, 0 bis 1 (logarithmisch, −50 dB bis −10 dB).
pub fn meter(chunk: &[i16]) -> f32 {
    let db = 20.0 * rms(chunk).max(1e-6).log10();
    ((db + 50.0) / 40.0).clamp(0.0, 1.0)
}

/// Ist darin überhaupt etwas zu hören? Stummes Mikro und leerer Druck gehen nicht raus.
pub fn has_sound(pcm: &[i16]) -> bool {
    pcm.chunks(FRAME).any(|f| rms(f) > SILENCE)
}

/// Teilt laufenden Ton an Sprechpausen.
#[derive(Debug, Default)]
pub struct Splitter {
    buf: Vec<i16>,
    /// Bis hier ist `buf` ausgewertet.
    seen: usize,
    quiet: usize,
    loud: f32,
}

impl Splitter {
    /// Ton anhängen; ein fertiger Abschnitt kommt zurück, geschnitten in der Pausenmitte.
    pub fn push(&mut self, chunk: &[i16]) -> Option<Vec<i16>> {
        self.buf.extend_from_slice(chunk);
        while self.seen + FRAME <= self.buf.len() {
            let level = rms(&self.buf[self.seen..self.seen + FRAME]);
            self.seen += FRAME;
            self.loud = self.loud.max(level);
            self.quiet = if level < self.loud * PAUSE_RATIO { self.quiet + 1 } else { 0 };
            if self.seen >= MIN_PART && self.quiet >= PAUSE_FRAMES {
                let cut = self.seen - self.quiet * FRAME / 2;
                let rest = self.buf.split_off(cut);
                let part = std::mem::replace(&mut self.buf, rest);
                self.seen -= cut;
                self.quiet = 0;
                return Some(part);
            }
        }
        None
    }

    /// Der Rest nach dem Stopp.
    pub fn finish(self) -> Vec<i16> {
        self.buf
    }
}

/// Als WAV-Datei im Speicher.
pub fn wav(pcm: &[i16]) -> Vec<u8> {
    let data = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for s in pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f32) -> Vec<i16> {
        (0..(seconds * SAMPLE_RATE as f32) as usize).map(|i| ((i as f32 * 0.2).sin() * 8000.0) as i16).collect()
    }

    fn quiet(seconds: f32) -> Vec<i16> {
        (0..(seconds * SAMPLE_RATE as f32) as usize).map(|i| (i % 7) as i16 * 5).collect()
    }

    fn feed(s: &mut Splitter, pcm: &[i16]) -> Vec<Vec<i16>> {
        pcm.chunks(800).filter_map(|c| s.push(c)).collect()
    }

    #[test]
    fn a_long_dictation_is_cut_in_the_pause_and_no_sample_is_lost() {
        let mut s = Splitter::default();
        let pcm = [tone(13.0), quiet(1.0), tone(3.0)].concat();
        let parts = feed(&mut s, &pcm);
        assert_eq!(parts.len(), 1);
        let cut = parts[0].len() as f32 / SAMPLE_RATE as f32;
        assert!((13.0..14.0).contains(&cut), "Schnitt bei {cut} s");
        assert_eq!([parts[0].clone(), s.finish()].concat(), pcm);
    }

    #[test]
    fn short_dictations_and_short_breaths_stay_whole() {
        let mut s = Splitter::default();
        assert!(feed(&mut s, &[tone(4.0), quiet(1.0), tone(4.0)].concat()).is_empty());
        let mut s = Splitter::default();
        assert!(feed(&mut s, &[tone(14.0), quiet(0.3), tone(2.0)].concat()).is_empty());
    }

    #[test]
    fn a_muted_microphone_has_no_sound() {
        assert!(!has_sound(&vec![0; 16_000]));
        assert!(!has_sound(&quiet(1.0)));
        assert!(has_sound(&tone(0.5)));
        assert!(meter(&quiet(0.1)) < 0.1 && meter(&tone(0.1)) > 0.8);
    }

    #[test]
    fn the_wav_header_matches_the_data() {
        let w = wav(&[1, -2, 3]);
        assert_eq!((&w[..4], &w[8..12], w.len()), (&b"RIFF"[..], &b"WAVE"[..], 50));
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()), 42);
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 16_000);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 6);
        assert_eq!(&w[46..48], &(-2i16).to_le_bytes());
    }
}

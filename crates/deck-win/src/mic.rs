//! Aufnahme vom Windows-Standardmikrofon über `waveIn`: 16 kHz, Mono, 16 Bit; das
//! Umrechnen vom Gerätetakt macht Windows. Offen ist das Mikro nur während einer Aufnahme.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    CALLBACK_EVENT, HWAVEIN, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE, waveInAddBuffer, waveInClose,
    waveInOpen, waveInPrepareHeader, waveInReset, waveInStart, waveInUnprepareHeader,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use crate::guard;
use crate::types::{Error, Result};

const RATE: u32 = 16_000;
/// 50 ms je Puffer: so oft kommt auch ein neuer Pegel.
const BUFFER: usize = RATE as usize / 20;
const BUFFERS: usize = 8;

/// Eine laufende Aufnahme. Die Stücke kommen über den Kanal, er endet mit der Aufnahme.
pub struct Recording {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Recording {
    /// Mikro öffnen und aufnehmen. Der Fehler nennt den Code von `waveIn` (2 = kein Gerät).
    pub fn start() -> Result<(Recording, Receiver<Vec<i16>>)> {
        guard::check("microphone")?;
        let stop = Arc::new(AtomicBool::new(false));
        let (chunks, chunks_rx) = channel();
        let (ready, ready_rx) = channel();
        let flag = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("mikrofon".into())
            .spawn(move || {
                // SAFETY: alle Handles und Puffer leben in diesem Thread bis nach `waveInClose`.
                let result = unsafe { capture(&flag, &ready, |c| chunks.send(c).is_ok()) };
                if let Err(e) = result {
                    let _ = ready.send(Err(e));
                }
            })
            .map_err(|e| Error::Helper(e.to_string()))?;
        ready_rx.recv().map_err(|e| Error::Helper(e.to_string()))??;
        Ok((Recording { stop, thread: Some(thread) }, chunks_rx))
    }

    /// Beenden; der Rest liegt danach im Kanal.
    pub fn stop(mut self) {
        self.end();
    }

    fn end(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.end();
    }
}

fn check(call: &str, code: u32) -> Result<()> {
    if code == 0 { Ok(()) } else { Err(Error::Helper(format!("{call}: MMSYSERR {code}"))) }
}

struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: eigenes Handle, genau einmal geschlossen.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

unsafe fn capture(stop: &AtomicBool, ready: &std::sync::mpsc::Sender<Result<()>>, mut deliver: impl FnMut(Vec<i16>) -> bool) -> Result<()> {
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 1,
        nSamplesPerSec: RATE,
        nAvgBytesPerSec: RATE * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let head = size_of::<WAVEHDR>() as u32;
    // SAFETY: Puffer und Köpfe liegen fest (Box/Vec ohne Umzug) und werden erst nach
    // `waveInReset` + `waveInClose` freigegeben.
    unsafe {
        let event = Event(CreateEventW(None, false, false, None).map_err(|e| Error::win("CreateEventW", e))?);
        let mut mic = HWAVEIN::default();
        check("waveInOpen", waveInOpen(Some(&mut mic), WAVE_MAPPER, &format, Some(event.0.0 as usize), None, CALLBACK_EVENT))?;
        let mut data = vec![[0i16; BUFFER]; BUFFERS];
        let mut heads: Vec<WAVEHDR> = data
            .iter_mut()
            .map(|d| WAVEHDR { lpData: windows::core::PSTR(d.as_mut_ptr().cast()), dwBufferLength: (BUFFER * 2) as u32, ..Default::default() })
            .collect();
        let mut started = Ok(());
        for h in &mut heads {
            started = started
                .and_then(|()| check("waveInPrepareHeader", waveInPrepareHeader(mic, h, head)))
                .and_then(|()| check("waveInAddBuffer", waveInAddBuffer(mic, h, head)));
        }
        started = started.and_then(|()| check("waveInStart", waveInStart(mic)));
        let running = started.is_ok();
        if running {
            let _ = ready.send(Ok(()));
        }
        let mut next = 0;
        while running && !stop.load(Ordering::Relaxed) {
            WaitForSingleObject(event.0, 100);
            while heads[next].dwFlags & WHDR_DONE != 0 {
                let n = heads[next].dwBytesRecorded as usize / 2;
                let open = deliver(data[next][..n].to_vec());
                waveInAddBuffer(mic, &mut heads[next], head);
                next = (next + 1) % BUFFERS;
                if !open {
                    stop.store(true, Ordering::Relaxed);
                }
            }
        }
        // Gibt auch den angefangenen Puffer zurück, sonst fehlte das letzte Wort.
        waveInReset(mic);
        for i in 0..BUFFERS {
            let at = (next + i) % BUFFERS;
            let n = heads[at].dwBytesRecorded as usize / 2;
            if running && n > 0 && heads[at].dwFlags & WHDR_DONE != 0 {
                deliver(data[at][..n].to_vec());
            }
            waveInUnprepareHeader(mic, &mut heads[at], head);
        }
        waveInClose(mic);
        started
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_microphone_stays_closed_in_tests() {
        assert_eq!(Recording::start().err(), Some(Error::Forbidden("microphone")));
    }
}

//! Pitch detection for the tuner: the McLeod pitch method (normalised square
//! difference), which copes well with the strong overtones of plucked strings
//! and picks the fundamental instead of an octave above it.

/// Lowest pitch looked for: a little under low B on a 5-string bass (30.9 Hz).
pub const MIN_HZ: f32 = 28.0;
/// Highest: above the 24th fret of a high E string (1319 Hz).
pub const MAX_HZ: f32 = 1500.0;
/// Peaks this close to the highest one count as candidates (McLeod's k).
const PEAK_RATIO: f32 = 0.9;
/// Below this clarity the sound isn't a clear note (noise, chords, silence).
pub const MIN_CLARITY: f32 = 0.8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pitch {
    pub hz: f32,
    /// How periodic the sound is, 0–1. Clean single notes are above 0.9.
    pub clarity: f32,
}

/// The pitch of `samples` (mono), or None if there's no clear note. Needs at
/// least two periods of the lowest note: about 4096 samples at 48 kHz.
pub fn detect(samples: &[f32], sample_rate: f32) -> Option<Pitch> {
    let n = samples.len();
    let min_lag = (sample_rate / MAX_HZ).floor().max(2.0) as usize;
    let max_lag = ((sample_rate / MIN_HZ).ceil() as usize).min(n / 2);
    if max_lag <= min_lag + 2 {
        return None;
    }
    // Remove any DC offset (cheap interfaces and mics have some).
    let mean = samples.iter().sum::<f32>() / n as f32;
    let x: Vec<f32> = samples.iter().map(|s| s - mean).collect();
    let energy: f32 = x.iter().map(|s| s * s).sum();
    if energy / (n as f32) < 1e-8 {
        return None;
    }

    // NSDF: n(t) = 2·Σ x[j]x[j+t] / Σ (x[j]² + x[j+t]²), for t up to max_lag.
    let mut nsdf = vec![0.0f32; max_lag + 2];
    let mut sq: Vec<f32> = Vec::with_capacity(n + 1);
    sq.push(0.0);
    for s in &x {
        let last = *sq.last().unwrap();
        sq.push(last + s * s);
    }
    for (t, out) in nsdf.iter_mut().enumerate().take(max_lag + 2).skip(1) {
        if t >= n {
            break;
        }
        let mut acf = 0.0f32;
        for j in 0..n - t {
            acf += x[j] * x[j + t];
        }
        // Σ x[j]² for j < n-t, plus Σ x[j]² for j ≥ t.
        let m = sq[n - t] + (sq[n] - sq[t]);
        *out = if m > 0.0 { 2.0 * acf / m } else { 0.0 };
    }
    nsdf[0] = 1.0;

    // Key maxima: the highest point between each positive zero crossing and the next negative one.
    let mut peaks: Vec<usize> = Vec::new();
    let mut t = 1;
    while t <= max_lag && nsdf[t] > 0.0 {
        t += 1; // skip the first lobe (lag 0)
    }
    while t <= max_lag {
        while t <= max_lag && nsdf[t] <= 0.0 {
            t += 1;
        }
        let mut best: Option<usize> = None;
        while t <= max_lag && nsdf[t] > 0.0 {
            if t >= min_lag && best.is_none_or(|b| nsdf[t] > nsdf[b]) {
                best = Some(t);
            }
            t += 1;
        }
        if let Some(b) = best {
            peaks.push(b);
        }
    }
    let highest = peaks.iter().map(|&p| nsdf[p]).fold(0.0f32, f32::max);
    if highest < MIN_CLARITY {
        return None;
    }
    // The first peak close to the highest: the fundamental, not a multiple of the period.
    let p = *peaks.iter().find(|&&p| nsdf[p] >= PEAK_RATIO * highest)?;

    // Parabolic interpolation around the peak for sub-sample accuracy.
    let (a, b, c) = (nsdf[p - 1], nsdf[p], nsdf[p + 1]);
    let denom = a - 2.0 * b + c;
    let shift = if denom.abs() > 1e-12 { 0.5 * (a - c) / denom } else { 0.0 };
    let lag = p as f32 + shift.clamp(-1.0, 1.0);
    let clarity = (b - 0.25 * (a - c) * shift).min(1.0);
    let hz = sample_rate / lag;
    (MIN_HZ..=MAX_HZ).contains(&hz).then_some(Pitch { hz, clarity })
}

/// MIDI note number (69 = A4) for a frequency, as a real number.
pub fn midi_of(hz: f32, a4: f32) -> f32 {
    69.0 + 12.0 * (hz / a4).log2()
}

/// Frequency of a MIDI note.
pub fn hz_of(midi: f32, a4: f32) -> f32 {
    a4 * 2f32.powf((midi - 69.0) / 12.0)
}

/// How far `hz` is from `midi`, in cents (+ = sharp).
pub fn cents_off(hz: f32, midi: f32, a4: f32) -> f32 {
    (midi_of(hz, a4) - midi) * 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// A plucked-string-like tone: fundamental plus strong overtones, decaying.
    fn string(hz: f32, len: usize, harmonics: &[f32]) -> Vec<f32> {
        (0..len)
            .map(|i| {
                let t = i as f32 / SR;
                let decay = (-t * 1.5).exp();
                harmonics.iter().enumerate().map(|(k, a)| a * (2.0 * std::f32::consts::PI * hz * (k + 1) as f32 * t).sin()).sum::<f32>() * decay * 0.3
            })
            .collect()
    }

    fn check(hz: f32, harmonics: &[f32]) {
        let got = detect(&string(hz, 4096, harmonics), SR).unwrap_or_else(|| panic!("no pitch for {hz} Hz"));
        let cents = 1200.0 * (got.hz / hz).log2();
        assert!(cents.abs() < 2.0, "{hz} Hz detected as {} ({cents:.2} cents)", got.hz);
        assert!(got.clarity > 0.9, "clarity {}", got.clarity);
    }

    #[test]
    fn guitar_strings_within_two_cents() {
        // Standard tuning, with overtones louder than the fundamental on the low strings.
        for (hz, h) in [
            (82.41, &[0.6, 1.0, 0.8, 0.5, 0.3][..]),
            (110.0, &[0.8, 1.0, 0.6, 0.3][..]),
            (146.83, &[1.0, 0.7, 0.4][..]),
            (196.0, &[1.0, 0.5, 0.3][..]),
            (246.94, &[1.0, 0.4, 0.2][..]),
            (329.63, &[1.0, 0.3, 0.1][..]),
        ] {
            check(hz, h);
        }
    }

    #[test]
    fn bass_down_to_low_b_and_high_frets() {
        check(30.87, &[0.5, 1.0, 0.7, 0.4]); // B0, 5-string bass
        check(41.2, &[0.7, 1.0, 0.5]); // E1
        check(1318.5, &[1.0, 0.2]); // E6, 24th fret
    }

    #[test]
    fn slightly_out_of_tune_is_measured() {
        let a = 110.0 * 2f32.powf(15.0 / 1200.0); // 15 cents sharp
        let got = detect(&string(a, 4096, &[1.0, 0.6, 0.3]), SR).unwrap();
        let cents = cents_off(got.hz, 45.0, 440.0);
        assert!((cents - 15.0).abs() < 1.5, "{cents}");
    }

    #[test]
    fn silence_and_noise_give_nothing() {
        assert_eq!(detect(&vec![0.0; 4096], SR), None);
        // Deterministic pseudo-random noise.
        let mut s = 12345u32;
        let noise: Vec<f32> = (0..4096)
            .map(|_| {
                s = s.wrapping_mul(1_103_515_245).wrapping_add(12345);
                ((s >> 16) as f32 / 32768.0 - 1.0) * 0.3
            })
            .collect();
        assert_eq!(detect(&noise, SR), None);
    }

    #[test]
    fn note_maths() {
        assert!((midi_of(440.0, 440.0) - 69.0).abs() < 1e-4);
        assert!((hz_of(40.0, 440.0) - 82.41).abs() < 0.01);
        assert!((cents_off(442.0, 69.0, 440.0) - 7.85).abs() < 0.05);
    }
}

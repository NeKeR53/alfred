//! Conversion de taux de la voix d'Alfred, morceau par morceau et sans saut aux jonctions (sinus cardinal fenêtré), et
//! lecture de l'enregistrement à cloner.

use std::path::Path;

/// Passages par zéro du sinus cardinal de chaque côté.
const ZEROS: usize = 24;

/// Convertit `from` vers `to` au fil de l'eau.
pub struct Upsampler {
    from: u64,
    to: u64,
    half: usize,
    /// Un filtre de `2 * half` coefficients par position entre deux échantillons.
    filters: Vec<Vec<f32>>,
    /// Échantillons encore utiles, précédés de silence au début.
    buffer: Vec<f32>,
    /// Prochain échantillon de sortie, en pas de `1 / to` depuis le début de `buffer`.
    position: u64,
}

impl Upsampler {
    pub fn new(from: u32, to: u32) -> Self {
        let divisor = gcd(from, to).max(1);
        let (from, to) = (u64::from(from / divisor), u64::from(to / divisor));
        // Vers un taux plus bas, la coupure descend avec lui.
        let cutoff = (to as f64 / from as f64).min(1.0) * 0.94;
        let half = (ZEROS as f64 / cutoff).ceil() as usize;
        let filters = (0..to)
            .map(|phase| {
                let offset = phase as f64 / to as f64;
                let raw: Vec<f64> = (0..2 * half)
                    .map(|tap| {
                        let x = tap as f64 - (half as f64 - 1.0) - offset;
                        let sinc = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * cutoff * x).sin() / (std::f64::consts::PI * cutoff * x) };
                        let window = 0.5 + 0.5 * (std::f64::consts::PI * (x / half as f64).clamp(-1.0, 1.0)).cos();
                        sinc * window
                    })
                    .collect();
                let sum: f64 = raw.iter().sum();
                raw.iter().map(|value| (value / sum) as f32).collect()
            })
            .collect();
        let mut upsampler = Self { from, to, half, filters, buffer: Vec::new(), position: 0 };
        upsampler.reset();
        upsampler
    }

    /// Oublie le son en cours.
    pub fn reset(&mut self) {
        self.buffer.clear();
        self.buffer.resize(self.half - 1, 0.0);
        self.position = 0;
    }

    pub fn process(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        if self.from == self.to {
            out.extend_from_slice(samples);
            return;
        }
        self.buffer.extend_from_slice(samples);
        loop {
            let start = (self.position / self.to) as usize;
            let Some(window) = self.buffer.get(start..start + 2 * self.half) else { break };
            let filter = &self.filters[(self.position % self.to) as usize];
            out.push(window.iter().zip(filter).map(|(sample, weight)| sample * weight).sum());
            self.position += self.from;
        }
        let used = ((self.position / self.to) as usize).min(self.buffer.len());
        self.buffer.drain(..used);
        self.position -= used as u64 * self.to;
    }

    /// Fin de phrase : rend ce que le filtre gardait en réserve.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        if self.from != self.to {
            self.process(&vec![0.0; self.half], out);
        }
        self.reset();
    }
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// Un fichier WAV (PCM ou flottant, tout taux, toutes voies), en mono à `rate`.
pub fn read_wav(path: &Path, rate: u32) -> Result<Vec<f32>, String> {
    let failed = |error: hound::Error| crate::kernel::i18n::fr(format!("l'enregistrement à cloner n'est pas un fichier WAV lisible ({error})"));
    let mut reader = hound::WavReader::open(path).map_err(failed)?;
    let spec = reader.spec();
    // Un taux nul ferait tourner le calcul sans fin, en prenant toute la mémoire.
    if !(1_000..=768_000).contains(&spec.sample_rate) {
        return Err(failed(hound::Error::FormatError("taux d'échantillonnage")));
    }
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>().map_err(failed)?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1i64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            reader.samples::<i32>().map(|sample| sample.map(|sample| sample as f32 * scale)).collect::<Result<_, _>>().map_err(failed)?
        }
    };
    let channels = usize::from(spec.channels).max(1);
    let mono: Vec<f32> = samples.chunks(channels).map(|frame| frame.iter().sum::<f32>() / channels as f32).collect();
    let mut resampler = Upsampler::new(spec.sample_rate, rate);
    let mut out = Vec::new();
    resampler.process(&mono, &mut out);
    resampler.finish(&mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frequency: f64, rate: u32, count: usize) -> Vec<f32> {
        (0..count).map(|n| (2.0 * std::f64::consts::PI * frequency * n as f64 / f64::from(rate)).sin() as f32).collect()
    }

    /// La voix garde sa hauteur et son niveau, quels que soient les morceaux : le même son qu'en une fois.
    #[test]
    fn chunks_give_the_same_sound_as_one_piece() {
        for to in [48_000, 44_100, 16_000, 24_000] {
            let input = sine(1_000.0, 24_000, 24_000);
            let mut whole = Vec::new();
            let mut one = Upsampler::new(24_000, to);
            one.process(&input, &mut whole);
            one.finish(&mut whole);
            let mut pieces = Vec::new();
            let mut many = Upsampler::new(24_000, to);
            for chunk in input.chunks(777) {
                many.process(chunk, &mut pieces);
            }
            many.finish(&mut pieces);
            assert_eq!(whole, pieces, "{to}");
            assert!((whole.len() as i64 - i64::from(to)).abs() <= 2, "{to} : {}", whole.len());
            let expected = sine(1_000.0, to, whole.len());
            let middle = whole.len() / 4..whole.len() * 3 / 4;
            let worst = middle.map(|n| (whole[n] - expected[n]).abs()).fold(0.0, f32::max);
            assert!(worst < 0.005, "{to} : écart {worst}");
        }
    }

    #[test]
    fn a_stereo_recording_is_read_in_mono_at_the_wanted_rate() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("voix.wav");
        let spec = hound::WavSpec { channels: 2, sample_rate: 48_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for _ in 0..48_000 {
            writer.write_sample(16_384i16).unwrap();
            writer.write_sample(0i16).unwrap();
        }
        writer.finalize().unwrap();
        let samples = read_wav(&path, 24_000).unwrap();
        assert!((samples.len() as i64 - 24_000).abs() <= 2);
        assert!((samples[12_000] - 0.25).abs() < 0.001);
        std::fs::write(&path, b"pas un WAV").unwrap();
        assert!(read_wav(&path, 24_000).unwrap_err().contains("WAV"));
    }

    #[test]
    fn a_recording_with_a_zero_rate_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("voix.wav");
        let spec = hound::WavSpec { channels: 1, sample_rate: 24_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        (0..2_000).for_each(|_| writer.write_sample(1_000i16).unwrap());
        writer.finalize().unwrap();
        assert!(read_wav(&path, 24_000).is_ok());
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[24..28].fill(0);
        std::fs::write(&path, bytes).unwrap();
        assert!(read_wav(&path, 24_000).unwrap_err().contains("WAV"));
    }
}

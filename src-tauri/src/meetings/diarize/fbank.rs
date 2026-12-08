//! Banc de filtres de Kaldi (`compute-fbank-feats`), tel que WeSpeaker et pyannote le calculent avant l’empreinte de
//! voix : 80 bandes mel, trames de 25 ms tous les 10 ms, fenêtre de Hamming, pré-accentuation 0,97, sans tremblement
//! (dither 0), son à l’échelle des entiers 16 bits, puis moyenne de chaque bande retirée sur l’extrait.

use std::sync::Arc;

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};

pub const MEL_BINS: usize = 80;
const FRAME_LENGTH: usize = 400;
const FRAME_SHIFT: usize = 160;
const FFT_SIZE: usize = 512;
const PREEMPHASIS: f32 = 0.97;
const LOW_FREQ: f32 = 20.0;
const HIGH_FREQ: f32 = 8_000.0;

pub struct Fbank {
    window: Vec<f32>,
    /// Pour chaque bande : premier coefficient du spectre, et poids.
    filters: Vec<(usize, Vec<f32>)>,
    fft: Arc<dyn Fft<f32>>,
}

fn mel(frequency: f32) -> f32 {
    1127.0 * (1.0 + frequency / 700.0).ln()
}

impl Default for Fbank {
    fn default() -> Self {
        Self::new()
    }
}

impl Fbank {
    pub fn new() -> Self {
        let window = (0..FRAME_LENGTH)
            .map(|i| 0.54 - 0.46 * (2.0 * std::f32::consts::PI * i as f32 / (FRAME_LENGTH - 1) as f32).cos())
            .collect();
        // Filtres triangulaires réguliers sur l’échelle mel, comme `MelBanks` de Kaldi.
        let (low, high) = (mel(LOW_FREQ), mel(HIGH_FREQ));
        let delta = (high - low) / (MEL_BINS + 1) as f32;
        let bin_width = 16_000.0 / FFT_SIZE as f32;
        let filters = (0..MEL_BINS)
            .map(|bin| {
                let (left, center, right) = (low + bin as f32 * delta, low + (bin + 1) as f32 * delta, low + (bin + 2) as f32 * delta);
                let mut first = None;
                let mut weights = Vec::new();
                for k in 0..FFT_SIZE / 2 {
                    let m = mel(bin_width * k as f32);
                    if m > left && m < right {
                        let weight = if m <= center { (m - left) / (center - left) } else { (right - m) / (right - center) };
                        first.get_or_insert(k);
                        weights.push(weight);
                    } else if first.is_some() {
                        break;
                    }
                }
                (first.unwrap_or(0), weights)
            })
            .collect();
        let fft = FftPlanner::new().plan_fft_forward(FFT_SIZE);
        Self { window, filters, fft }
    }

    /// Caractéristiques de `samples` (16 kHz, entre -1 et 1) : `frames × 80`, à plat. Rend aussi le nombre de trames.
    pub fn compute(&self, samples: &[f32]) -> (Vec<f32>, usize) {
        if samples.len() < FRAME_LENGTH {
            return (Vec::new(), 0);
        }
        let frames = 1 + (samples.len() - FRAME_LENGTH) / FRAME_SHIFT;
        let mut out = Vec::with_capacity(frames * MEL_BINS);
        let mut frame = [0f32; FRAME_LENGTH];
        let mut buffer = vec![Complex32::new(0.0, 0.0); FFT_SIZE];
        for f in 0..frames {
            let start = f * FRAME_SHIFT;
            for (slot, sample) in frame.iter_mut().zip(&samples[start..start + FRAME_LENGTH]) {
                *slot = sample * 32_768.0;
            }
            let mean = frame.iter().sum::<f32>() / FRAME_LENGTH as f32;
            frame.iter_mut().for_each(|s| *s -= mean);
            for i in (1..FRAME_LENGTH).rev() {
                frame[i] -= PREEMPHASIS * frame[i - 1];
            }
            frame[0] -= PREEMPHASIS * frame[0];
            for (i, slot) in buffer.iter_mut().enumerate() {
                *slot = Complex32::new(if i < FRAME_LENGTH { frame[i] * self.window[i] } else { 0.0 }, 0.0);
            }
            self.fft.process(&mut buffer);
            for (first, weights) in &self.filters {
                let energy: f32 = weights.iter().enumerate().map(|(j, w)| w * buffer[first + j].norm_sqr()).sum();
                out.push(energy.max(f32::EPSILON).ln());
            }
        }
        // Moyenne de chaque bande retirée (normalisation de WeSpeaker).
        for bin in 0..MEL_BINS {
            let mean = (0..frames).map(|f| out[f * MEL_BINS + bin]).sum::<f32>() / frames as f32;
            (0..frames).for_each(|f| out[f * MEL_BINS + bin] -= mean);
        }
        (out, frames)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_follow_kaldi_and_a_tone_lands_in_its_band() {
        let fbank = Fbank::new();
        let tone: Vec<f32> = (0..16_000).map(|i| 0.3 * (2.0 * std::f32::consts::PI * 1_000.0 * i as f32 / 16_000.0).sin()).collect();
        let (features, frames) = fbank.compute(&tone);
        assert_eq!(frames, 98);
        assert_eq!(features.len(), 98 * MEL_BINS);
        // Après retrait de la moyenne, chaque bande est centrée.
        let column: f32 = (0..frames).map(|f| features[f * MEL_BINS + 10]).sum();
        assert!(column.abs() < 1e-2);
        // La bande la plus forte est celle de 1 kHz, avant la normalisation : on la retrouve sur un son mêlé de silence.
        let mut mixed = vec![0.0; 16_000];
        mixed.extend(&tone);
        let (features, frames) = fbank.compute(&mixed);
        let last = &features[(frames - 1) * MEL_BINS..];
        let loudest = (0..MEL_BINS).max_by(|&a, &b| last[a].total_cmp(&last[b])).unwrap();
        let center = |bin: usize| {
            let (low, high) = (mel(LOW_FREQ), mel(HIGH_FREQ));
            let m = low + (bin + 1) as f32 * (high - low) / (MEL_BINS + 1) as f32;
            700.0 * ((m / 1127.0).exp() - 1.0)
        };
        assert!((center(loudest) - 1_000.0).abs() < 80.0, "{}", center(loudest));
        assert_eq!(fbank.compute(&[0.0; 100]).1, 0);
    }
}

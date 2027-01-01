//! Dictée et voix par un service compatible OpenAI (`ai_providers`) : le service de l’utilisateur ou le service IA
//! d’Alfred. Aucun modèle local n’est chargé.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::audio::{self, SAMPLE_RATE};
use super::speech_worker::{Player, Speakers};
use super::stt::{BoxFuture, Transcriber};
use super::voicing::Speaker;
use super::VoiceError;
use crate::ai::api::{wav_bytes, Audio, Inference, RemoteProvider};

/// La dictée par un service : l’enregistrement part en WAV 16 kHz, le texte revient.
pub struct ServiceTranscriber {
    service: Arc<dyn Inference>,
    remote: RemoteProvider,
    language: String,
}

impl ServiceTranscriber {
    pub fn new(service: Arc<dyn Inference>, remote: RemoteProvider, language: &str) -> Self {
        Self { service, remote, language: language.to_string() }
    }
}

impl Transcriber for ServiceTranscriber {
    fn transcribe(&self, samples: Vec<f32>) -> BoxFuture<'_, Result<String, VoiceError>> {
        Box::pin(async move {
            let wav = wav_bytes(&audio::pad_short(&samples), SAMPLE_RATE);
            let language = Some(self.language.as_str()).filter(|language| !language.is_empty());
            let transcript = self.service.transcribe(&self.remote, wav, language)
                .await
                .map_err(|error| VoiceError::Transcription(error.message))?;
            Ok(super::dictation::clean_transcript(&transcript.text))
        })
    }
}

/// Fréquence que joue la sortie (`Speakers`).
const PLAYER_RATE: u32 = 24_000;

/// La voix par un service : chaque phrase revient en audio, jouée par le haut-parleur du système. Lâcher le futur
/// d’une phrase coupe le son (barge-in).
pub struct ServiceSpeaker {
    service: Arc<dyn Inference>,
    remote: RemoteProvider,
    speakers: Arc<Mutex<Speakers>>,
}

impl ServiceSpeaker {
    pub fn new(service: Arc<dyn Inference>, remote: RemoteProvider) -> Self {
        Self { service, remote, speakers: Arc::default() }
    }
}

/// Ramène l’audio à 24 kHz, par interpolation linéaire (le service rend presque toujours du 24 kHz).
fn to_player_rate(audio: Audio) -> Vec<f32> {
    if audio.sample_rate == PLAYER_RATE || audio.samples.is_empty() {
        return audio.samples;
    }
    let ratio = f64::from(audio.sample_rate) / f64::from(PLAYER_RATE);
    let count = (audio.samples.len() as f64 / ratio) as usize;
    (0..count)
        .map(|index| {
            let position = index as f64 * ratio;
            let left = position.floor() as usize;
            let right = (left + 1).min(audio.samples.len() - 1);
            let weight = (position - left as f64) as f32;
            audio.samples[left] * (1.0 - weight) + audio.samples[right] * weight
        })
        .collect()
}

/// Coupe le son si la phrase est lâchée avant la fin.
struct CutOnDrop(Arc<AtomicBool>);

impl Drop for CutOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Speaker for ServiceSpeaker {
    fn speak(&self, text: String) -> BoxFuture<'static, Result<(), VoiceError>> {
        let (service, remote, speakers) = (self.service.clone(), self.remote.clone(), Arc::clone(&self.speakers));
        Box::pin(async move {
            let audio = service.speak(&remote, &text).await.map_err(|error| VoiceError::Speech(error.message))?;
            let samples = to_player_rate(audio);
            let cut = Arc::new(AtomicBool::new(false));
            let _guard = CutOnDrop(Arc::clone(&cut));
            // Le haut-parleur se nourrit et s’attend dans un fil bloquant ; la coupure y est vue toutes les 50 ms.
            tokio::task::spawn_blocking(move || -> Result<(), VoiceError> {
                let mut player = speakers.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                player.clear();
                player.feed(&samples).map_err(VoiceError::Speech)?;
                player.finish();
                while !player.drained(Duration::from_millis(50)) {
                    if cut.load(Ordering::SeqCst) {
                        player.clear();
                        return Ok(());
                    }
                }
                Ok(())
            })
            .await
            .map_err(|_| VoiceError::Speech("lecture interrompue".into()))?
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_is_brought_to_the_player_rate() {
        let audio = Audio { sample_rate: 12_000, samples: vec![0.0, 1.0, 0.0, 1.0] };
        assert_eq!(to_player_rate(audio).len(), 8);
        let same = Audio { sample_rate: 24_000, samples: vec![0.5] };
        assert_eq!(to_player_rate(same), vec![0.5]);
    }
}

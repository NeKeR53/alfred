//! Réglages vocaux d'Alfred, gardés en JSON dans les réglages de l'application (clé `voice`).

use crate::voice::VoiceError;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// En dessous, les requêtes partielles se marchent dessus sans rien apporter.
const MIN_PARTIAL_INTERVAL_MS: u64 = 100;

/// Synthèse : la voix d'Alfred (Qwen3-TTS en local, voix clonée), la voix du système (`say` sur
/// macOS, SAPI sous Windows) ou Kokoro en local.
pub const TTS_QWEN: &str = "qwen";
pub const TTS_SYSTEM: &str = "system";
pub const TTS_KOKORO: &str = "kokoro";

/// Ce que dit l'échantillon de la voix d'Alfred (`alfred-majordome.wav`).
pub const ALFRED_REFERENCE_TEXT: &str = "Bonsoir, Monsieur. J'ai rangé vos rendez-vous de demain et préparé le résumé de vos messages. Souhaitez-vous que je vous en fasse la lecture ?";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VoiceConfig {
    /// Modèle de dictée téléchargé par Alfred (`parakeet-ultra`, `small`…). Absent : le fichier `whisper_model`.
    pub whisper_level: Option<String>,
    /// Modèle (GGUF, ou ggml de Whisper) indiqué à la main, pour qui l'a déjà ; vide tant que la voix n'est pas configurée.
    /// `~/` est développé. Avec un niveau choisi, c'est le fichier du niveau (calculé, jamais enregistré).
    pub whisper_model: PathBuf,
    /// Le niveau choisi n'est pas téléchargé (calculé, jamais enregistré).
    #[serde(skip)]
    pub whisper_missing: Option<String>,
    pub language: String,
    /// Voix de la synthèse du système (vide : celle par défaut).
    pub voice: String,
    /// Débit de la voix du système, en mots par minute (0 : celui de la voix).
    pub rate: u32,
    pub tts_backend: String,
    pub kokoro_python: Option<PathBuf>,
    pub kokoro_model: Option<PathBuf>,
    pub kokoro_voices: Option<PathBuf>,
    pub kokoro_voice: String,
    /// Modèle de la voix d'Alfred et son codec, s'ils sont téléchargés (calculés, jamais enregistrés).
    #[serde(skip)]
    pub qwen_talker: Option<PathBuf>,
    #[serde(skip)]
    pub qwen_codec: Option<PathBuf>,
    /// Échantillon de la voix à cloner ; absent : la voix d'Alfred, fournie avec l'application.
    pub qwen_reference: Option<PathBuf>,
    /// L'enregistrement de l'utilisateur, gardé quand Alfred reprend sa voix : il se retrouve en un clic.
    pub qwen_own_reference: Option<PathBuf>,
    /// Texte exact de l'échantillon.
    pub qwen_reference_text: String,
    /// La bibliothèque de voix (AP-169), écrite par ses seules commandes.
    pub voices: Vec<LibraryVoice>,
    /// La voix principale, avec Qwen ; absente : Alfred.
    pub main_voice: Option<String>,
    /// L’échantillon d’avant la bibliothèque y a été repris (`library::migrate`).
    pub library_migrated: bool,
    pub partial_interval_ms: u64,
    /// Lire à voix haute la réponse de l'agent à une demande dictée.
    pub read_replies: bool,
    /// Lire aussi la réponse à une demande tapée dans la pastille (AP-11) ; éteint : seule une demande dite est lue.
    pub read_pill_typed: bool,
    /// La voix est active : dictée, lecture et voix d'Alfred préchargée au démarrage. Coupée, rien ne
    /// tourne et la mémoire du modèle est rendue.
    pub enabled: bool,
    /// La dictée est permise. Bloquée, le micro ne s'ouvre pour personne (page Agent ou page de l'espace),
    /// même si l'on parle ; la lecture à voix haute reste possible.
    pub dictation: bool,
    /// Dictée dans la page Agent : un silence de cette durée après avoir parlé termine la dictée et envoie
    /// le message, comme un clic sur le bouton. 0 : jamais, la dictée se termine au clic.
    pub pause_send_ms: u64,
}

/// Une voix de la bibliothèque : son son est `voices/<id>.wav`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryVoice {
    pub id: String,
    pub name: String,
    /// Ce que dit son enregistrement, mot pour mot.
    pub text: String,
    pub seconds: f32,
    pub created_at: i64,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            whisper_level: None,
            whisper_model: PathBuf::new(),
            whisper_missing: None,
            language: "fr".into(),
            voice: default_voice().into(),
            rate: DEFAULT_RATE,
            tts_backend: TTS_QWEN.into(),
            kokoro_python: None,
            kokoro_model: None,
            kokoro_voices: None,
            kokoro_voice: "ff_siwis".into(),
            qwen_talker: None,
            qwen_codec: None,
            qwen_reference: None,
            qwen_own_reference: None,
            qwen_reference_text: ALFRED_REFERENCE_TEXT.into(),
            voices: Vec::new(),
            main_voice: None,
            library_migrated: false,
            partial_interval_ms: 700,
            read_replies: true,
            read_pill_typed: false,
            enabled: true,
            dictation: true,
            pause_send_ms: 2000,
        }
    }
}

/// Alfred a une voix d'homme, grave et un peu âgée : sur macOS, « Grandpa » en français de France.
pub fn default_voice() -> &'static str {
    if cfg!(target_os = "macos") {
        "Grandpa (Français (France))"
    } else {
        ""
    }
}

/// Un peu plus lent que la normale (≈ 180 mots par minute) : une diction posée.
pub const DEFAULT_RATE: u32 = 165;

impl VoiceConfig {
    /// Les chemins avec `~/` développé.
    pub fn expanded(mut self) -> Self {
        self.whisper_model = expand_home(&self.whisper_model);
        self.kokoro_python = self.kokoro_python.map(|p| expand_home(&p));
        self.kokoro_model = self.kokoro_model.map(|p| expand_home(&p));
        self.kokoro_voices = self.kokoro_voices.map(|p| expand_home(&p));
        self.qwen_reference = self.qwen_reference.map(|p| expand_home(&p));
        self
    }

    /// La transcription est réglée : un modèle Whisper est indiqué.
    pub fn configured(&self) -> bool {
        !self.whisper_model.as_os_str().is_empty()
    }

    /// Vérifie la dictée sans rien lancer : le modèle existe, la cadence est
    /// raisonnable. 
    pub fn check(&self) -> Result<(), VoiceError> {
        if let Some(level) = &self.whisper_missing {
            return Err(VoiceError::Config(crate::i18n::fr(format!(
                "le modèle {level} n'est pas téléchargé (Réglages › Modèles › Voir, entendre, chercher)"
            ))));
        }
        if !self.configured() {
            return Err(VoiceError::Config(
                crate::i18n::fr("aucun modèle de dictée n'est choisi (Réglages › Modèles › Voir, entendre, chercher)").into(),
            ));
        }
        if !self.whisper_model.is_file() {
            return Err(VoiceError::ModelMissing(self.whisper_model.clone()));
        }
        if self.partial_interval_ms < MIN_PARTIAL_INTERVAL_MS {
            return Err(VoiceError::Config(crate::i18n::fr(format!(
                "la cadence des transcriptions partielles doit valoir au moins {MIN_PARTIAL_INTERVAL_MS} ms"
            ))));
        }
        if self.language.trim().is_empty() {
            return Err(VoiceError::Config(crate::i18n::fr("la langue ne peut pas être vide").into()));
        }
        Ok(())
    }

    /// Vérifie la seule synthèse : elle marche sans Whisper.
    pub fn check_speech(&self) -> Result<(), VoiceError> {
        match self.tts_backend.as_str() {
            TTS_SYSTEM => Ok(()),
            TTS_QWEN => {
                if !qwentts_sys::available() {
                    return Err(VoiceError::Config(crate::i18n::fr("la voix d'Alfred n'existe pas pour cet ordinateur").into()));
                }
                if ![&self.qwen_talker, &self.qwen_codec].iter().all(|path| path.as_ref().is_some_and(|p| p.is_file())) {
                    return Err(VoiceError::Config(
                        crate::i18n::fr("la voix d'Alfred n'est pas installée (Réglages › Voix › Alfred parle)")
                            .into(),
                    ));
                }
                if !self.qwen_reference.as_ref().is_some_and(|p| p.is_file()) {
                    return Err(VoiceError::Config(
                        crate::i18n::fr("l'échantillon de la voix à cloner est introuvable").into(),
                    ));
                }
                if self.qwen_reference_text.trim().is_empty() {
                    return Err(VoiceError::Config(
                        crate::i18n::fr("le texte de l'échantillon est obligatoire").into(),
                    ));
                }
                Ok(())
            }
            TTS_KOKORO => {
                for (name, path) in [
                    (crate::i18n::fr("le Python de Kokoro"), &self.kokoro_python),
                    (crate::i18n::fr("le modèle Kokoro"), &self.kokoro_model),
                    (crate::i18n::fr("le fichier des voix Kokoro"), &self.kokoro_voices),
                ] {
                    if !path.as_ref().is_some_and(|p| p.is_file()) {
                        return Err(VoiceError::Config(crate::i18n::fr(format!(
                            "{name} est absent ou introuvable"
                        ))));
                    }
                }
                if self.kokoro_voice.trim().is_empty() {
                    return Err(VoiceError::Config(crate::i18n::fr("la voix Kokoro est obligatoire").into()));
                }
                Ok(())
            }
            other => Err(VoiceError::Config(crate::i18n::fr(format!(
                "synthèse inconnue : {other} (qwen, system ou kokoro)"
            )))),
        }
    }

    pub fn partial_interval(&self) -> Duration {
        Duration::from_millis(self.partial_interval_ms.max(MIN_PARTIAL_INTERVAL_MS))
    }
}

pub(crate) fn expand_home(path: &Path) -> PathBuf {
    match (
        path.strip_prefix("~"),
        std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")),
    ) {
        (Ok(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => path.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un réglage enregistré avant le retrait de « Lire les notifications » se lit encore, sans rien perdre.
    #[test]
    fn settings_saved_with_the_removed_notification_switch_keep_the_other_values() {
        let config: VoiceConfig = serde_json::from_value(serde_json::json!({
            "language": "en",
            "readReplies": false,
            "readPillTyped": true,
            "readNotifications": true,
            "enabled": false,
            "dictation": false,
            "pauseSendMs": 4000,
        }))
        .unwrap();
        assert_eq!(
            config,
            VoiceConfig {
                language: "en".into(),
                read_replies: false,
                read_pill_typed: true,
                enabled: false,
                dictation: false,
                pause_send_ms: 4000,
                ..VoiceConfig::default()
            }
        );
    }

    #[test]
    fn the_check_explains_what_is_missing() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = VoiceConfig {
            tts_backend: TTS_SYSTEM.into(),
            ..VoiceConfig::default()
        };
        assert!(config
            .check()
            .unwrap_err()
            .to_string()
            .contains("modèle de dictée"));
        assert!(
            config.check_speech().is_ok(),
            "la voix du système suffit pour parler"
        );
        config.whisper_model = dir.path().join("absent.bin");
        assert!(matches!(config.check(), Err(VoiceError::ModelMissing(_))));
        std::fs::write(dir.path().join("model.bin"), b"ggml").unwrap();
        config.whisper_model = dir.path().join("model.bin");
        assert!(config.check().is_ok());
        config.tts_backend = TTS_KOKORO.into();
        assert!(config
            .check_speech()
            .unwrap_err()
            .to_string()
            .contains("Python de Kokoro"));
        config.tts_backend = TTS_QWEN.into();
        assert!(config
            .check_speech()
            .unwrap_err()
            .to_string()
            .contains(if qwentts_sys::available() { "pas installée" } else { "n'existe pas" }));
        config.qwen_talker = Some(dir.path().join("model.bin"));
        config.qwen_codec = Some(dir.path().join("model.bin"));
        config.qwen_reference = Some(dir.path().join("model.bin"));
        assert_eq!(config.check_speech().is_ok(), qwentts_sys::available());
        config.tts_backend = TTS_SYSTEM.into();
        config.partial_interval_ms = 10;
        assert!(matches!(config.check(), Err(VoiceError::Config(_))));
    }

    #[test]
    fn a_chosen_level_not_yet_downloaded_is_named() {
        let config = VoiceConfig {
            whisper_level: Some("small".into()),
            whisper_missing: Some("small".into()),
            ..VoiceConfig::default()
        };
        let message = config.check().unwrap_err().to_string();
        assert!(message.contains("modèle small n'est pas téléchargé"), "{message}");
        // Le niveau est enregistré, pas ce qui est calculé au lancement.
        let stored = serde_json::to_value(&config).unwrap();
        assert_eq!(stored["whisperLevel"], "small");
        assert!(stored.get("whisperMissing").is_none() && stored.get("qwenTalker").is_none());
        let back: VoiceConfig = serde_json::from_value(stored).unwrap();
        assert_eq!(back.whisper_missing, None);
    }

    #[test]
    fn the_home_prefix_is_expanded() {
        let home = std::env::var("HOME").unwrap();
        assert_eq!(
            expand_home(Path::new("~/models/x.bin")),
            PathBuf::from(home).join("models/x.bin")
        );
        assert_eq!(
            expand_home(Path::new("/abs/x.bin")),
            PathBuf::from("/abs/x.bin")
        );
    }
}

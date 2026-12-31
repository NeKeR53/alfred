//! Les fichiers de la voix sur le disque.

use std::io;
use std::path::Path;

/// Le modèle, l’enregistrement ou le programme est-il là ?
pub fn installed(path: &Path) -> bool {
    path.is_file()
}

/// Sa taille en octets ; `None` s’il ne se lit pas.
pub fn size_of(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|meta| meta.len())
}

pub fn make_folder(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)
}

/// Écrit l’échantillon fourni avec l’application, dans son dossier.
pub fn write_sample(dir: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    std::fs::create_dir_all(dir).and_then(|_| std::fs::write(path, bytes))
}

/// Un brouillon devient l’enregistrement d’une voix.
pub fn keep_as(draft: &Path, voice: &Path) -> io::Result<()> {
    std::fs::rename(draft, voice)
}

/// Un WAV ouvert : son format, puis ses échantillons.
pub struct Wav(hound::WavReader<std::io::BufReader<std::fs::File>>);

pub fn open_wav(path: &Path) -> Result<Wav, hound::Error> {
    hound::WavReader::open(path).map(Wav)
}

impl Wav {
    pub fn spec(&self) -> hound::WavSpec {
        self.0.spec()
    }

    /// Entrelacés, entre -1 et 1.
    pub fn samples(mut self) -> Result<Vec<f32>, hound::Error> {
        let spec = self.0.spec();
        match spec.sample_format {
            hound::SampleFormat::Float => self.0.samples::<f32>().collect(),
            hound::SampleFormat::Int => {
                let scale = 1.0 / (1i64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
                self.0.samples::<i32>().map(|sample| sample.map(|sample| sample as f32 * scale)).collect()
            }
        }
    }
}

/// Jette un fichier de travail ; un échec va au journal.
pub fn discard(path: &Path) {
    crate::kernel::adapters::best_effort::remove_file(path);
}

/// Retire les fichiers de `dir` dont le nom commence par `prefix`.
pub fn sweep(dir: &Path, prefix: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(prefix) {
            crate::kernel::adapters::best_effort::remove_file(&entry.path());
        }
    }
}

/// Un enregistrement de voix s’ouvre-t-il ?
pub fn readable_sound(path: &Path) -> bool {
    hound::WavReader::open(path).is_ok()
}

/// Les échantillons `[start, end)` d’un WAV mono 16 bits écrit par Alfred.
pub fn read_slice(path: &Path, start: u64, end: u64) -> Result<Vec<f32>, String> {
    crate::platform::wav::read_range(path, start, end)
}

/// Pourquoi un WAV n’a pas été écrit.
pub enum WriteFault {
    Folder(io::Error),
    Wav(hound::Error),
}

/// Écrit un WAV mono 16 bits.
pub fn write_wav(path: &Path, rate: u32, samples: &[f32]) -> Result<(), WriteFault> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(WriteFault::Folder)?;
    }
    let spec = hound::WavSpec { channels: 1, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut writer = hound::WavWriter::create(path, spec).map_err(WriteFault::Wav)?;
    for sample in samples {
        writer.write_sample(crate::voice::api::audio::to_i16(*sample)).map_err(WriteFault::Wav)?;
    }
    writer.finalize().map_err(WriteFault::Wav)
}

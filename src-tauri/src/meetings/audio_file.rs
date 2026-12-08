//! Le son d’une réunion sur le disque : un WAV 16 kHz mono en entiers 16 bits, écrit au fil de l’eau et relu par
//! morceaux ; l’import d’un fichier audio ou vidéo (wav, mp3, m4a, mp4, flac, ogg) par symphonia.

use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom};
use std::path::Path;

use crate::voice::audio::{downmix, Resampler, SAMPLE_RATE};

/// Taille de l’en-tête écrit par hound pour du PCM 16 bits (sans bloc d’extension).
const HEADER: u64 = 44;

pub type Writer = hound::WavWriter<BufWriter<File>>;

pub fn spec(channels: u16) -> hound::WavSpec {
    hound::WavSpec { channels, sample_rate: SAMPLE_RATE, bits_per_sample: 16, sample_format: hound::SampleFormat::Int }
}

pub fn create(path: &Path, channels: u16) -> Result<Writer, String> {
    hound::WavWriter::create(path, spec(channels)).map_err(|error| format!("écriture du son impossible : {error}"))
}

pub fn to_i16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * 32_767.0) as i16
}

/// Lit les échantillons `[start, end)` d’un WAV mono 16 bits écrit par Alfred (même en cours d’écriture).
pub fn read_range(path: &Path, start: u64, end: u64) -> Result<Vec<f32>, String> {
    let mut file = File::open(path).map_err(|error| format!("lecture du son impossible : {error}"))?;
    let available = file.metadata().map(|meta| meta.len().saturating_sub(HEADER) / 2).unwrap_or(0);
    let end = end.min(available);
    if end <= start {
        return Ok(Vec::new());
    }
    file.seek(SeekFrom::Start(HEADER + start * 2)).map_err(|error| error.to_string())?;
    let mut bytes = vec![0u8; ((end - start) * 2) as usize];
    file.read_exact(&mut bytes).map_err(|error| format!("lecture du son impossible : {error}"))?;
    Ok(bytes.chunks_exact(2).map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0).collect())
}

/// Nombre d’échantillons d’un WAV d’Alfred.
pub fn samples(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len().saturating_sub(HEADER) / 2).unwrap_or(0)
}

/// Décode `input` (audio ou vidéo) vers `output`, WAV 16 kHz mono. `progress` reçoit les secondes décodées ; il rend
/// `false` pour arrêter. Rend la durée en échantillons.
pub fn import(input: &Path, output: &Path, mut each: impl FnMut(&[f32]) -> bool) -> Result<u64, String> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
    use symphonia::core::errors::Error;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let file = File::open(input).map_err(|error| format!("fichier illisible : {error}"))?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = input.extension().and_then(|e| e.to_str()) {
        hint.with_extension(&extension.to_lowercase());
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|error| format!("format non reconnu ({error}) : wav, mp3, m4a, mp4, flac ou ogg"))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|track| track.codec_params.codec != CODEC_TYPE_NULL && track.codec_params.sample_rate.is_some())
        .ok_or("aucune piste audio dans ce fichier")?;
    let track_id = track.id;
    let rate = track.codec_params.sample_rate.unwrap_or(SAMPLE_RATE);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|error| format!("codec non pris en charge : {error}"))?;
    let mut writer = create(output, 1)?;
    let mut resampler = Resampler::new(rate);
    let (mut mono, mut resampled) = (Vec::new(), Vec::new());
    let mut buffer: Option<SampleBuffer<f32>> = None;
    let mut total = 0u64;
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(error) => return Err(format!("lecture interrompue : {error}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // Un paquet abîmé est sauté, comme le ferait un lecteur.
            Err(Error::DecodeError(_)) => continue,
            Err(error) => return Err(format!("décodage impossible : {error}")),
        };
        let channels = decoded.spec().channels.count();
        let buffer = buffer.get_or_insert_with(|| SampleBuffer::new(decoded.capacity() as u64, *decoded.spec()));
        if (buffer.capacity()) < decoded.capacity() * channels {
            *buffer = SampleBuffer::new(decoded.capacity() as u64, *decoded.spec());
        }
        buffer.copy_interleaved_ref(decoded);
        mono.clear();
        downmix(buffer.samples(), channels, &mut mono);
        resampled.clear();
        resampler.process(&mono, &mut resampled);
        for &sample in &resampled {
            writer.write_sample(to_i16(sample)).map_err(|error| error.to_string())?;
        }
        total += resampled.len() as u64;
        if !each(&resampled) {
            return Err("import annulé".into());
        }
    }
    writer.finalize().map_err(|error| error.to_string())?;
    if total == 0 {
        return Err("le fichier ne contient pas de son".into());
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_imported_wav_is_resampled_and_read_back_by_range() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.wav");
        let spec = hound::WavSpec { channels: 2, sample_rate: 48_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut writer = hound::WavWriter::create(&source, spec).unwrap();
        for i in 0..48_000 * 2 {
            let value = ((i as f32 * 0.01).sin() * 10_000.0) as i16;
            writer.write_sample(value).unwrap();
            writer.write_sample(value).unwrap();
        }
        writer.finalize().unwrap();
        let output = dir.path().join("out.wav");
        let mut seen = 0;
        let total = import(&source, &output, |chunk| {
            seen += chunk.len();
            true
        })
        .unwrap();
        assert!((31_900..=32_000).contains(&total), "{total}");
        assert_eq!(seen as u64, total);
        assert_eq!(samples(&output), total);
        let middle = read_range(&output, 16_000, 16_100).unwrap();
        assert_eq!(middle.len(), 100);
        assert!(middle.iter().any(|s| s.abs() > 0.1));
        assert!(read_range(&output, total, total + 10).unwrap().is_empty());
    }

    #[test]
    fn a_file_without_sound_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("texte.mp3");
        std::fs::write(&source, b"pas du son").unwrap();
        assert!(import(&source, &dir.path().join("out.wav"), |_| true).is_err());
    }
}

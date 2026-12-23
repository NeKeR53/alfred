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
    hound::WavWriter::create(path, spec(channels)).map_err(|error| crate::i18n::fr(format!("écriture du son impossible : {error}")))
}

pub fn to_i16(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * 32_767.0) as i16
}

/// Lit les échantillons `[start, end)` d’un WAV mono 16 bits écrit par Alfred (même en cours d’écriture).
pub fn read_range(path: &Path, start: u64, end: u64) -> Result<Vec<f32>, String> {
    let mut file = File::open(path).map_err(|error| crate::i18n::fr(format!("lecture du son impossible : {error}")))?;
    let available = file.metadata().map(|meta| meta.len().saturating_sub(HEADER) / 2).unwrap_or(0);
    let end = end.min(available);
    if end <= start {
        return Ok(Vec::new());
    }
    file.seek(SeekFrom::Start(HEADER + start * 2)).map_err(|error| error.to_string())?;
    let mut bytes = vec![0u8; ((end - start) * 2) as usize];
    file.read_exact(&mut bytes).map_err(|error| crate::i18n::fr(format!("lecture du son impossible : {error}")))?;
    Ok(bytes.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0).collect())
}

/// Lit les échantillons `[start, end)` d’une piste (`channel` 0 : micro, 1 : son du système) des pistes d’un
/// enregistrement (`tracks.wav` : stéréo 16 bits, en-tête de 44 octets), même en cours d’écriture.
pub fn read_channel(path: &Path, channel: usize, start: u64, end: u64) -> Result<Vec<f32>, String> {
    let mut file = File::open(path).map_err(|error| crate::i18n::fr(format!("lecture du son impossible : {error}")))?;
    let end = end.min(track_samples(path));
    if end <= start {
        return Ok(Vec::new());
    }
    file.seek(SeekFrom::Start(HEADER + start * 4)).map_err(|error| error.to_string())?;
    let mut bytes = vec![0u8; ((end - start) * 4) as usize];
    file.read_exact(&mut bytes).map_err(|error| crate::i18n::fr(format!("lecture du son impossible : {error}")))?;
    let at = channel.min(1) * 2;
    Ok(bytes.as_chunks::<4>().0.iter().map(|b| f32::from(i16::from_le_bytes([b[at], b[at + 1]])) / 32_768.0).collect())
}

/// Nombre d’échantillons de chaque piste des pistes d’un enregistrement (`tracks.wav`) ; 0 sans fichier.
pub fn track_samples(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len().saturating_sub(HEADER) / 4).unwrap_or(0)
}

/// L’énergie (moyenne des carrés) du micro et du son du système, par images de `frame` échantillons, dans les pistes
/// d’un enregistrement (`tracks.wav` : stéréo 16 bits, micro à gauche, son du système à droite, en-tête de 44 octets),
/// à partir de l’image `first`. Seules les images complètes déjà écrites : le fichier peut être en cours d’écriture.
/// Sans fichier (réunion importée), rien.
pub fn read_energies(path: &Path, first: u64, frame: usize) -> Result<Vec<(f32, f32)>, String> {
    let Ok(mut file) = File::open(path) else { return Ok(Vec::new()) };
    let frame_bytes = frame as u64 * 4;
    let available = file.metadata().map(|meta| meta.len().saturating_sub(HEADER) / frame_bytes).unwrap_or(0);
    if available <= first {
        return Ok(Vec::new());
    }
    file.seek(SeekFrom::Start(HEADER + first * frame_bytes)).map_err(|error| error.to_string())?;
    let mut out = Vec::with_capacity((available - first) as usize);
    // Par blocs de 4 096 images (4,4 Mo) : une longue réunion ne se charge pas en mémoire d’un coup.
    let mut left = available - first;
    let mut bytes = Vec::new();
    while left > 0 {
        let take = left.min(4_096);
        bytes.resize((take * frame_bytes) as usize, 0);
        file.read_exact(&mut bytes).map_err(|error| crate::i18n::fr(format!("lecture du son impossible : {error}")))?;
        for image in bytes.chunks_exact(frame_bytes as usize) {
            let (mut mic, mut system) = (0f32, 0f32);
            for pair in image.as_chunks::<4>().0 {
                let left = f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32_768.0;
                let right = f32::from(i16::from_le_bytes([pair[2], pair[3]])) / 32_768.0;
                mic += left * left;
                system += right * right;
            }
            out.push((mic / frame as f32, system / frame as f32));
        }
        left -= take;
    }
    Ok(out)
}

/// Refait le son des voix (`voices.wav`) d’une réunion enregistrée avant lui, depuis ses pistes (`tracks.wav`), avec
/// la porte d’écho de l’enregistrement ([`super::capture::EchoGate`]). Lu et écrit par morceaux d’une seconde : la
/// mémoire reste bornée. Écrit d’abord à côté, puis renommé : un échec ne laisse jamais de `voices.wav` à moitié.
/// Rend le nombre de blocs de 10 ms et celui des blocs où l’écho a été retiré.
pub fn rebuild_voices(tracks: &Path, output: &Path) -> Result<(u64, u64), String> {
    let mut file = File::open(tracks).map_err(|error| format!("pistes illisibles : {error}"))?;
    let frames = file.metadata().map(|meta| meta.len().saturating_sub(HEADER) / 4).unwrap_or(0);
    file.seek(SeekFrom::Start(HEADER)).map_err(|error| error.to_string())?;
    let partial = output.with_extension("wav.partiel");
    let mut writer = create(&partial, 1)?;
    let mut gate = super::capture::EchoGate::default();
    let (mut mic, mut system, mut out, mut bytes) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut left = frames;
    let result = (|| -> Result<(), String> {
        let mut write = |out: &[f32]| out.iter().try_for_each(|sample| writer.write_sample(to_i16(*sample))).map_err(|error| error.to_string());
        while left > 0 {
            let take = left.min(SAMPLE_RATE as u64);
            bytes.resize((take * 4) as usize, 0);
            file.read_exact(&mut bytes).map_err(|error| format!("pistes illisibles : {error}"))?;
            mic.clear();
            system.clear();
            for pair in bytes.as_chunks::<4>().0 {
                mic.push(f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32_768.0);
                system.push(f32::from(i16::from_le_bytes([pair[2], pair[3]])) / 32_768.0);
            }
            left -= take;
            out.clear();
            gate.push(&mic, &system, &super::capture::mix(&mic, &system), &mut out);
            write(&out)?;
        }
        out.clear();
        gate.finish(&mut out);
        write(&out)
    })();
    let finalized = result.and_then(|()| writer.finalize().map_err(|error| error.to_string()));
    match finalized.and_then(|()| std::fs::rename(&partial, output).map_err(|error| error.to_string())) {
        Ok(()) => Ok((gate.blocks, gate.gated)),
        Err(error) => {
            crate::best_effort::remove_file(&partial);
            Err(crate::i18n::fr(format!("son des voix non refait : {error}")))
        }
    }
}

/// Nombre d’échantillons d’un WAV d’Alfred.
pub fn samples(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len().saturating_sub(HEADER) / 2).unwrap_or(0)
}

/// Option de ligne de commande : le processus décode son premier argument vers le second et écrit les échantillons
/// (`f32`) sur sa sortie.
pub const DECODE_FLAG: &str = "--alfred-decoder-son";

/// Point d’entrée du processus de décodage : rend le code de sortie.
pub fn decode_main() -> i32 {
    use crate::isolated;
    use std::io::Write;
    isolated::end_on_panic();
    let paths: Vec<_> = std::env::args_os().skip(2).collect();
    let [input, output] = &paths[..] else { return 2 };
    let mut out = std::io::stdout();
    let decoded = decode(Path::new(input), Path::new(output), |samples| {
        let bytes: Vec<u8> = samples.iter().flat_map(|sample| sample.to_le_bytes()).collect();
        // Personne ne lit plus : import annulé, ou Alfred fermé.
        out.write_all(&bytes).is_ok()
    });
    isolated::answer(decoded.map(|_| Vec::new()).map_err(crate::error::AppError::new))
}

/// Décode `input` (audio ou vidéo) vers `output`, WAV 16 kHz mono. `each` reçoit les échantillons décodés ; il rend
/// `false` pour arrêter. Rend la durée en échantillons. Le décodage se fait dans un processus à part : un en-tête
/// abîmé (taux de 0) fait paniquer symphonia, ce qui fermait Alfred.
#[cfg(not(test))]
pub fn import(input: &Path, output: &Path, mut each: impl FnMut(&[f32]) -> bool) -> Result<u64, String> {
    use crate::isolated::{stream, Failure};
    let (mut total, mut pending) = (0u64, Vec::new());
    let done = stream(&[DECODE_FLAG.as_ref(), input.as_os_str(), output.as_os_str()], |bytes| {
        pending.extend_from_slice(bytes);
        let (whole, rest) = pending.as_chunks::<4>();
        let samples: Vec<f32> = whole.iter().map(|sample| f32::from_le_bytes(*sample)).collect();
        pending = rest.to_vec();
        total += samples.len() as u64;
        each(&samples)
    });
    match done {
        Ok(true) => Ok(total),
        Ok(false) => Err(crate::i18n::fr("import annulé").into()),
        Err(Failure::Told(message)) => Err(message),
        Err(Failure::Crashed | Failure::TooLong) => Err(crate::i18n::fr("ce fichier est abîmé").into()),
    }
}

#[cfg(test)]
pub fn import(input: &Path, output: &Path, each: impl FnMut(&[f32]) -> bool) -> Result<u64, String> {
    decode(input, output, each)
}

fn decode(input: &Path, output: &Path, mut each: impl FnMut(&[f32]) -> bool) -> Result<u64, String> {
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
        .map_err(|error| crate::i18n::fr(format!("format non reconnu ({error}) : wav, mp3, m4a, mp4, flac ou ogg")))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|track| track.codec_params.codec != CODEC_TYPE_NULL && track.codec_params.sample_rate.is_some())
        .ok_or(crate::i18n::fr("aucune piste audio dans ce fichier"))?;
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
            Err(error) => return Err(crate::i18n::fr(format!("décodage impossible : {error}"))),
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
            return Err(crate::i18n::fr("import annulé").into());
        }
    }
    writer.finalize().map_err(|error| error.to_string())?;
    if total == 0 {
        return Err(crate::i18n::fr("le fichier ne contient pas de son").into());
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
    fn the_energy_of_each_track_is_read_by_frame_from_an_offset() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tracks.wav");
        let mut writer = create(&path, 2).unwrap();
        // 3 images de 270 : micro seul, son du système seul, silence ; puis une image incomplète.
        for i in 0..270 * 3 + 100 {
            let (mic, system) = match i / 270 {
                0 => (0.5, 0.0),
                1 => (0.0, 0.25),
                _ => (0.0, 0.0),
            };
            writer.write_sample(to_i16(mic)).unwrap();
            writer.write_sample(to_i16(system)).unwrap();
        }
        writer.flush().unwrap();
        let energies = read_energies(&path, 0, 270).unwrap();
        assert_eq!(energies.len(), 3);
        assert!((energies[0].0 - 0.25).abs() < 1e-3 && energies[0].1 == 0.0, "{energies:?}");
        assert!(energies[1].0 == 0.0 && (energies[1].1 - 0.0625).abs() < 1e-3, "{energies:?}");
        assert_eq!(read_energies(&path, 1, 270).unwrap(), energies[1..].to_vec());
        assert!(read_energies(&path, 3, 270).unwrap().is_empty());
        assert!(read_energies(&dir.path().join("absent.wav"), 0, 270).unwrap().is_empty());
        // Chaque piste se lit seule, échantillon par échantillon, même en cours d’écriture.
        assert_eq!(track_samples(&path), 270 * 3 + 100);
        let mic = read_channel(&path, 0, 260, 280).unwrap();
        let system = read_channel(&path, 1, 260, 280).unwrap();
        assert_eq!((mic.len(), system.len()), (20, 20));
        assert!(mic[..10].iter().all(|v| (v - 0.5).abs() < 1e-3) && mic[10..].iter().all(|v| *v == 0.0), "{mic:?}");
        assert!(system[..10].iter().all(|v| *v == 0.0) && system[10..].iter().all(|v| (v - 0.25).abs() < 1e-3), "{system:?}");
        assert_eq!(read_channel(&path, 1, 900, 2_000).unwrap().len(), 10);
        writer.finalize().unwrap();
    }

    /// Une réunion enregistrée avant `voices.wav` : refait depuis ses pistes, il prend les mêmes décisions que la porte
    /// d’écho pendant l’enregistrement, quelle que soit la taille des morceaux reçus alors.
    #[test]
    fn voices_rebuilt_from_the_tracks_match_the_ones_written_while_recording() {
        use crate::meetings::capture::{mix, EchoGate};
        let dir = tempfile::tempdir().unwrap();
        // 3 s : l’utilisateur seul, puis la visio et son écho dans le micro, puis les deux à la fois.
        let quantize = |v: f32| f32::from(to_i16(v)) / 32_768.0;
        let (mut mic, mut system) = (Vec::new(), Vec::new());
        for i in 0..48_000 {
            let t = i as f32;
            let remote = 0.2 * (t * 0.05).sin();
            let (m, s) = match i / 16_000 {
                0 => (0.3 * (t * 0.03).sin(), 0.0),
                1 => (0.4 * remote, remote),
                _ => (0.6 * (t * 0.03).sin(), remote),
            };
            mic.push(m);
            system.push(s);
        }
        // Pendant l’enregistrement : des morceaux d’environ 100 ms, de tailles inégales.
        let mut live = EchoGate::default();
        let mut expected = Vec::new();
        let mut tracks = create(&dir.path().join("tracks.wav"), 2).unwrap();
        let mut at = 0;
        for (k, size) in [1_601usize, 1_599, 1_700, 1_480].iter().cycle().enumerate() {
            if at >= mic.len() {
                break;
            }
            let end = (at + size + k % 3).min(mic.len());
            let (m, s) = (&mic[at..end], &system[at..end]);
            live.push(m, s, &mix(m, s), &mut expected);
            for i in 0..m.len() {
                tracks.write_sample(to_i16(m[i])).unwrap();
                tracks.write_sample(to_i16(s[i])).unwrap();
            }
            at = end;
        }
        live.finish(&mut expected);
        tracks.finalize().unwrap();
        let voices = dir.path().join("voices.wav");
        let (blocks, gated) = rebuild_voices(&dir.path().join("tracks.wav"), &voices).unwrap();
        assert_eq!((blocks, gated), (live.blocks, live.gated));
        assert_eq!(blocks, 300);
        assert_eq!(gated, 100, "l’écho seul est retiré, rien d’autre");
        // Les pistes gardent des entiers de 16 bits : le son refait ne s’écarte que de quelques pas de quantification.
        let rebuilt = read_range(&voices, 0, 48_000).unwrap();
        assert_eq!(rebuilt.len(), expected.len());
        let gap = rebuilt.iter().zip(&expected).map(|(a, b)| (a - quantize(*b)).abs()).fold(0f32, f32::max);
        assert!(gap <= 3.0 / 32_768.0, "écart {gap}");
        assert!(!dir.path().join("voices.wav.partiel").exists());
        // Pas de pistes : rien n’est écrit.
        assert!(rebuild_voices(&dir.path().join("absent.wav"), &dir.path().join("autre.wav")).is_err());
        assert!(!dir.path().join("autre.wav").exists());
    }

    #[test]
    fn a_file_without_sound_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("texte.mp3");
        std::fs::write(&source, b"pas du son").unwrap();
        assert!(import(&source, &dir.path().join("out.wav"), |_| true).is_err());
    }
}

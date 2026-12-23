//! Fichiers abîmés qui font paniquer leur bibliothèque de lecture. En production, une panique ferme le processus : chaque
//! lecture a donc le sien (`isolated.rs`), qui s’arrête avec le code 101, sans SIGABRT ni rapport de plantage.

use std::io::Write;
use std::process::{Command, Stdio};

fn read(args: &[&str], input: &[u8]) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_alfred"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(input);
    child.wait_with_output().unwrap()
}

/// Un .xls dont le flux `Workbook` contient `records`, dans le plus petit conteneur OLE2 possible.
fn xls(records: &[(u16, &[u8])]) -> Vec<u8> {
    let mut stream = Vec::new();
    for (kind, data) in records {
        stream.extend(kind.to_le_bytes());
        stream.extend((data.len() as u16).to_le_bytes());
        stream.extend(*data);
    }
    // Sous 4096 octets, un flux irait dans la petite table.
    stream.resize(4096, 0);
    let sectors = stream.len() / 512;
    let mut file = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    file.extend([0; 16]);
    for value in [0x3E_u16, 3, 0xFFFE, 9, 6] {
        file.extend(value.to_le_bytes());
    }
    file.extend([0; 6]);
    // Aucun secteur de dossier compté (version 3), une table d’allocation, dossier au secteur 1.
    for value in [0_u32, 1, 1, 0, 4096, 0xFFFF_FFFE, 0, 0xFFFF_FFFE, 0, 0] {
        file.extend(value.to_le_bytes());
    }
    file.resize(512, 0xFF);
    let mut table = vec![0xFFFF_FFFD_u32, 0xFFFF_FFFE];
    table.extend((0..sectors as u32).map(|index| if index + 1 == sectors as u32 { 0xFFFF_FFFE } else { index + 3 }));
    table.resize(128, 0xFFFF_FFFF);
    file.extend(table.iter().flat_map(|value| value.to_le_bytes()));
    for (name, kind, child, start, size) in [("Root Entry", 5_u8, 1_u32, 0xFFFF_FFFE_u32, 0_u32), ("Workbook", 2, 0xFFFF_FFFF, 2, 4096)] {
        let mut entry: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        entry.resize(64, 0);
        entry.extend(((name.len() as u16 + 1) * 2).to_le_bytes());
        entry.extend([kind, 1]);
        for value in [0xFFFF_FFFF, 0xFFFF_FFFF, child] {
            entry.extend(value.to_le_bytes());
        }
        entry.resize(116, 0);
        entry.extend(start.to_le_bytes());
        entry.extend(size.to_le_bytes());
        entry.resize(128, 0);
        file.extend(entry);
    }
    file.resize(512 * 3, 0);
    file.extend(stream);
    file
}

#[test]
fn a_damaged_workbook_stops_its_reader_only() {
    // Début du classeur, une feuille à l’octet 41, puis des cellules fusionnées sans leur compteur.
    let globals: &[u8] = &[0, 6, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut sheet = 41_u32.to_le_bytes().to_vec();
    sheet.extend([0, 0, 1, 0, b'A']);
    let book = xls(&[(0x0809, globals), (0x0085, &sheet), (0x000A, &[]), (0, &[]), (0x0809, globals), (0x00E5, &[]), (0x000A, &[])]);
    let read = read(&["--alfred-lire-classeur"], &book);
    let told = String::from_utf8_lossy(&read.stderr);
    assert_eq!(read.status.code(), Some(101), "{told}");
    assert!(told.contains("calamine"), "{told}");
}

#[test]
fn a_damaged_recording_stops_its_decoder_only() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("taux-nul.wav");
    let mut wav = b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    // Taux 0, puis débit, bloc et 16 bits.
    wav.extend([0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 16, 0]);
    wav.extend(b"data\x04\0\0\0\0\0\0\0");
    std::fs::write(&source, wav).unwrap();
    let read = read(&["--alfred-decoder-son", source.to_str().unwrap(), dir.path().join("sortie.wav").to_str().unwrap()], b"");
    let told = String::from_utf8_lossy(&read.stderr);
    assert_eq!(read.status.code(), Some(101), "{told}");
}

/// Le chemin normal, par le vrai processus.
#[test]
fn a_sound_reaches_alfred_from_its_decoder() {
    let dir = tempfile::tempdir().unwrap();
    let (source, output) = (dir.path().join("été.wav"), dir.path().join("sortie.wav"));
    let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    wav.extend(16_000_u32.to_le_bytes());
    wav.extend(32_000_u32.to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend(32_000_u32.to_le_bytes());
    wav.extend([0, 0x20].repeat(16_000));
    let size = wav.len() as u32 - 8;
    wav[4..8].copy_from_slice(&size.to_le_bytes());
    std::fs::write(&source, wav).unwrap();
    let read = read(&["--alfred-decoder-son", source.to_str().unwrap(), output.to_str().unwrap()], b"");
    assert_eq!(read.status.code(), Some(0), "{}", String::from_utf8_lossy(&read.stderr));
    assert!(read.stdout.len() >= 15_900 * 4 && read.stdout.len() % 4 == 0, "{}", read.stdout.len());
    assert_eq!(f32::from_le_bytes(read.stdout[4_000..4_004].try_into().unwrap()), 0.25);
    assert!(output.is_file());
}

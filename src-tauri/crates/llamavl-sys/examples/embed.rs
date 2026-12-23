//! Essai à la main des empreintes : `cargo run --release --example embed -- <modèle.gguf> <textes> [cpu]`.
//! Le fichier : un texte par ligne. Écrit sur la sortie standard un vecteur par ligne.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let texts: Vec<String> = std::fs::read_to_string(&args[1]).expect("textes").lines().map(str::to_string).collect();
    let cpu_only = args.get(2).is_some_and(|flag| flag == "cpu");
    let start = std::time::Instant::now();
    let mut encoder = llamavl_sys::Encoder::load(args[0].as_ref(), llamavl_sys::ReaderOptions { cpu_only, threads: 6, context: 2048 }).expect("chargement");
    eprintln!("chargé en {:?} sur {}", start.elapsed(), encoder.device());
    let start = std::time::Instant::now();
    let vectors = encoder.embed(&texts).expect("empreintes");
    eprintln!("{} textes en {:?}", texts.len(), start.elapsed());
    for vector in vectors {
        println!("{}", vector.iter().map(f32::to_string).collect::<Vec<_>>().join(" "));
    }
}

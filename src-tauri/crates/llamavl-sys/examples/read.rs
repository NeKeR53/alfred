//! Essai à la main du lecteur : `cargo run --release --example read -- <modèle.gguf> <couches,…> <fichier de jetons> [cpu]`.
//! Le fichier de jetons : un jeton par ligne. Écrit sur la sortie standard, en JSON, les sorties des couches.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let layers: Vec<i32> = args[1].split(',').map(|layer| layer.parse().expect("couche")).collect();
    let tokens: Vec<i32> = std::fs::read_to_string(&args[2]).expect("jetons").lines().filter(|line| !line.is_empty()).map(|line| line.trim().parse().expect("jeton")).collect();
    let cpu_only = args.get(3).is_some_and(|flag| flag == "cpu");
    let start = std::time::Instant::now();
    let options = llamavl_sys::ReaderOptions { cpu_only, threads: 6, context: 2048 };
    let mut reader = llamavl_sys::Reader::load(args[0].as_ref(), options).expect("chargement");
    eprintln!("chargé en {:?} sur {} ({} couches, largeur {})", start.elapsed(), reader.device(), reader.layers(), reader.width());
    let mut out = Vec::new();
    for round in 0..3 {
        let start = std::time::Instant::now();
        out = reader.read(&tokens, &layers).expect("lecture");
        eprintln!("lecture {round} : {:?}", start.elapsed());
    }
    if let Some(text) = args.get(4) {
        eprintln!("jetons de {text:?} : {:?}", reader.tokenize(text).expect("jetons"));
    }
    println!("{}", serde_json_like(&out));
}

fn serde_json_like(values: &[f32]) -> String {
    let items: Vec<String> = values.iter().map(|value| format!("{value}")).collect();
    format!("[{}]", items.join(","))
}

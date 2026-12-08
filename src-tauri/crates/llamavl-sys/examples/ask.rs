//! Essai à la main : `cargo run --release --example ask -- <modèle.gguf> <mmproj.gguf> <image> [question] [cpu]`.
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let image = image::open(&args[2]).expect("image").to_rgb8();
    let question = args.get(3).map_or("Décris cette image en détail, en français.", String::as_str);
    let cpu_only = args.get(4).is_some_and(|flag| flag == "cpu");
    let start = std::time::Instant::now();
    let options = llamavl_sys::Options { cpu_only, threads: 6, context: 4096, image_max_tokens: 1024 };
    let mut vision = llamavl_sys::Vision::load(args[0].as_ref(), args[1].as_ref(), options).expect("chargement");
    println!("chargé en {:?} sur {}", start.elapsed(), vision.device());
    let start = std::time::Instant::now();
    let answer = vision.ask(image.as_raw(), image.width(), image.height(), None, question, 400).expect("réponse");
    println!("{:?} ({} jetons d'image, {} de réponse)\n{}", start.elapsed(), answer.image_tokens, answer.answer_tokens, answer.text);
}

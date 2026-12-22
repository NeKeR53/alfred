#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Extraction du texte d’un PDF, isolée dans son propre processus : voir `documents::pdf_pages`.
    if std::env::args_os().nth(1).is_some_and(|flag| flag == alfred_lib::EXTRACT_PDF_FLAG) {
        std::process::exit(alfred_lib::extract_pdf_from_stdin());
    }
    // CLI des agents : le script `alfred` placé dans le PATH des harnais relance l’exécutable ainsi.
    if std::env::args_os().nth(1).is_some_and(|flag| flag == alfred_lib::CLI_FLAG) {
        std::process::exit(alfred_lib::cli_main(std::env::args().skip(2).collect()));
    }
    // Moteur de dictée, isolé : une panne du pilote graphique ne ferme pas Alfred.
    if std::env::args_os().nth(1).is_some_and(|flag| flag == alfred_lib::STT_WORKER_FLAG) {
        std::process::exit(alfred_lib::stt_worker_main(std::env::args_os().skip(2).collect()));
    }
    // Voix d’Alfred, isolée de même.
    if std::env::args_os().nth(1).is_some_and(|flag| flag == alfred_lib::SPEECH_WORKER_FLAG) {
        std::process::exit(alfred_lib::speech_worker_main(std::env::args_os().skip(2).collect()));
    }
    // Décisions locales sur la carte graphique, isolées de même.
    if std::env::args_os().nth(1).is_some_and(|flag| flag == alfred_lib::DECIDE_WORKER_FLAG) {
        std::process::exit(alfred_lib::decide_worker_main(std::env::args_os().skip(2).collect()));
    }
    // Décisions apprises (lecteur et moteur de Laya 0.5), isolées de même.
    if std::env::args_os().nth(1).is_some_and(|flag| flag == alfred_lib::LEARNED_WORKER_FLAG) {
        std::process::exit(alfred_lib::learned_worker_main(std::env::args_os().skip(2).collect()));
    }
    // Recherche par le sens, isolée de même.
    if std::env::args_os().nth(1).is_some_and(|flag| flag == alfred_lib::EMBED_WORKER_FLAG) {
        std::process::exit(alfred_lib::embed_worker_main(std::env::args_os().skip(2).collect()));
    }
    // Lecture des images (OCR), isolée de même : une image piégée ne ferme pas Alfred.
    if std::env::args_os().nth(1).is_some_and(|flag| flag == alfred_lib::OCR_WORKER_FLAG) {
        std::process::exit(alfred_lib::ocr_worker_main(std::env::args_os().skip(2).collect()));
    }
    // Compréhension des images, isolée de même.
    if std::env::args_os().nth(1).is_some_and(|flag| flag == alfred_lib::VISION_WORKER_FLAG) {
        std::process::exit(alfred_lib::vision_worker_main(std::env::args_os().skip(2).collect()));
    }
    // Séparation des voix des réunions, isolée de même.
    if std::env::args_os().nth(1).is_some_and(|flag| flag == alfred_lib::DIARIZE_WORKER_FLAG) {
        std::process::exit(alfred_lib::diarize_worker_main(std::env::args_os().skip(2).collect()));
    }
    alfred_lib::run();
}

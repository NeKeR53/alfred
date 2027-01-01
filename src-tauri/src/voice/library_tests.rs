use std::f32::consts::TAU;

use super::*;

/// Une « parole » : un son de 200 Hz à ce niveau.
fn tone(seconds: f32, level: f32) -> Vec<f32> {
    (0..(seconds * RATE as f32) as usize).map(|at| (at as f32 * TAU * 200.0 / RATE as f32).sin() * level).collect()
}

fn quiet(seconds: f32) -> Vec<f32> {
    tone(seconds, 0.0005)
}

fn joined(parts: &[Vec<f32>]) -> Vec<f32> {
    parts.concat()
}

#[test]
fn a_recording_is_judged_by_codes() {
    let good = check(&joined(&[quiet(1.0), tone(12.0, 0.3), quiet(1.0)]));
    assert_eq!((good.quality, good.warnings.len()), ("good", 0));
    assert!((good.seconds - 12.0).abs() < 0.1);
    assert_eq!(check(&joined(&[quiet(1.0), tone(7.0, 0.3)])).quality, "short");
    assert_eq!(check(&joined(&[quiet(1.0), tone(3.0, 0.3)])).quality, "tooShort");
    assert_eq!(check(&joined(&[quiet(1.0), tone(12.0, 0.01), quiet(1.0)])).warnings, ["low"]);
    assert_eq!(check(&joined(&[quiet(1.0), tone(12.0, 1.0), quiet(1.0)])).warnings, ["clipped"]);
    assert_eq!(check(&joined(&[tone(1.0, 0.1), tone(12.0, 0.3), tone(1.0, 0.1)])).warnings, ["noisy"]);
}

#[test]
fn silences_are_cut_and_the_level_is_set() {
    let kept = process(&joined(&[quiet(2.0), tone(6.0, 0.02), quiet(2.0)]));
    assert!((kept.len() as f32 / RATE as f32 - 6.4).abs() < 0.1);
    let level = rms(&kept[MARGIN * 2..kept.len() - MARGIN * 2]);
    assert!((level - 0.1).abs() < 0.01, "{level}");
    // Un pic fort limite le gain : rien ne sature.
    let loud = process(&joined(&[tone(6.0, 0.02), tone(0.1, 0.9)]));
    assert!(loud.iter().all(|sample| sample.abs() <= 0.981));
}

#[test]
fn a_long_sound_keeps_its_best_passage_cut_in_silences() {
    let sound = joined(&[tone(8.0, 0.3), quiet(1.0), tone(12.0, 0.3), quiet(1.0), tone(6.0, 0.3), quiet(1.0), tone(9.0, 0.3)]);
    let kept = best_passage(&sound);
    let at = |sample: usize| sample as f32 / RATE as f32;
    assert!(at(kept.len()) <= LONGEST);
    // Du milieu du premier silence au milieu du troisième.
    assert!((at(kept.start) - 8.5).abs() < 0.1 && (at(kept.end) - 28.5).abs() < 0.1, "{:?}", (at(kept.start), at(kept.end)));
    assert!(at(best_passage(&tone(40.0, 0.3)).len()) <= LONGEST);
}

#[test]
fn the_text_to_read_stays_when_it_was_read() {
    let expected = "Aujourd’hui, qu’est-ce qui a changé ? Presque tout !";
    assert_eq!(settled_text(Some(expected), Some("aujourd'hui qu'est ce qui a change presque tout")), (expected.into(), false));
    assert_eq!(settled_text(Some(expected), Some("Presque tout.")), ("Presque tout.".into(), true));
    assert_eq!(settled_text(Some(expected), None), (expected.into(), false));
    assert_eq!(settled_text(None, Some(" Bonjour. ")), ("Bonjour.".into(), false));
}

fn voice(id: &str, name: &str) -> LibraryVoice {
    LibraryVoice { id: id.into(), name: name.into(), text: "Bonjour.".into(), seconds: 12.0, created_at: 0 }
}

#[test]
fn a_voice_is_found_by_its_name_however_it_is_said() {
    let voices = [voice("v1", "Ma voix"), voice("v2", "Camille")];
    for said in ["Ma voix", "ma voix", "avec ma voix", "« MA VOIX »", "with my voice"] {
        assert_eq!(named(&voices, said).as_deref(), Some("v1"), "{said}");
    }
    assert_eq!(named(&voices, "la voix de Camille").as_deref(), Some("v2"));
    assert_eq!(named(&voices, "Alfred").as_deref(), Some("alfred"));
    assert_eq!(named(&voices, "Paul"), None);
    assert_eq!(free_name(&voices, "ma voix", None), "ma voix 2");
}

#[test]
fn the_old_sample_becomes_my_voice_once() {
    let (state, folder) = crate::accounts::clients::testing::test_state();
    let source = folder.path().join("ancien.wav");
    write_wav(&source, &tone(8.0, 0.3)).unwrap();
    let old = VoiceConfig { qwen_reference: Some(source.clone()), qwen_reference_text: "Bonjour à tous.".into(), ..Default::default() };
    super::super::stored::save_config(&state, &old).unwrap();

    let config = super::super::settings::load_config(&state).unwrap();
    let [mine] = config.voices.as_slice() else { panic!("{:?}", config.voices) };
    assert_eq!((mine.name.as_str(), mine.text.as_str()), ("Ma voix", "Bonjour à tous."));
    assert_eq!(config.main_voice.as_ref(), Some(&mine.id));
    assert!(source.is_file() && file_of(&state, &mine.id).is_file());
    assert_eq!(super::super::settings::load_config(&state).unwrap().voices.len(), 1);

    // Des réglages enregistrés sans la bibliothèque ne l’effacent pas.
    keeping_library(&state, old.clone()).unwrap();
    assert_eq!(super::super::settings::load_config(&state).unwrap().voices.len(), 1);

    // La supprimer rend Alfred principal, et retire son fichier.
    let file = file_of(&state, &mine.id);
    let listed = remove(&state, &mine.id).unwrap();
    assert_eq!(listed["voices"], json!([]));
    assert_eq!(super::super::settings::load_config(&state).unwrap().main_voice, None);
    assert!(!file.exists());
}

#[test]
fn a_missing_old_sample_blocks_nothing() {
    let (state, folder) = crate::accounts::clients::testing::test_state();
    let old = VoiceConfig { qwen_reference: Some(folder.path().join("parti.wav")), qwen_reference_text: "Bonjour.".into(), ..Default::default() };
    super::super::stored::save_config(&state, &old).unwrap();
    let config = super::super::settings::load_config(&state).unwrap();
    assert!(config.voices.is_empty() && !config.library_migrated);
}

#[test]
fn a_draft_is_added_or_removed() {
    let (state, _folder) = crate::accounts::clients::testing::test_state();
    let drafts = dir(&state);
    let first = keep_draft(&drafts, &tone(12.0, 0.3)).unwrap();
    let second = keep_draft(&drafts, &tone(12.0, 0.3)).unwrap();
    // Un seul brouillon à la fois.
    assert!(draft_file(&state, first["draft"].as_str().unwrap()).is_err());
    assert!(draft_file(&state, "../ailleurs").is_err());
    let listed = add(&state, second["draft"].as_str().unwrap(), "Camille", "Bonjour à tous.", None).unwrap();
    assert_eq!(listed["voices"][0]["name"], json!("Camille"));

    let short = keep_draft(&drafts, &tone(3.0, 0.3)).unwrap();
    assert!(add(&state, short["draft"].as_str().unwrap(), "Paul", "Bonjour.", None).is_err());
    disk::sweep(&drafts, DRAFT);
    assert_eq!(std::fs::read_dir(&drafts).unwrap().count(), 1);
}

/// Ajoute une voix à la bibliothèque ; rend son identifiant.
pub(crate) fn add_voice(state: &AppState, name: &str) -> String {
    let draft = keep_draft(&dir(state), &tone(12.0, 0.3)).unwrap();
    add(state, draft["draft"].as_str().unwrap(), name, "Bonjour.", None).unwrap();
    super::super::settings::load_config(state).unwrap().voices.last().unwrap().id.clone()
}

/// Une voix demandée qui ne peut pas servir se dit à l’agent ; jamais une erreur.
#[test]
fn a_voice_that_cannot_serve_is_told_to_the_agent() {
    let (state, _folder) = crate::accounts::clients::testing::test_state();
    let id = add_voice(&state, "Ma voix");
    let hint = |state: &AppState| {
        let wanted = wanted(state, "ma voix");
        assert_eq!(wanted.id.as_ref(), Some(&id));
        wanted.hint.unwrap_or_default()
    };
    edit(&state, |config| {
        (config.enabled, config.read_replies) = (true, false);
        Ok(())
    })
    .unwrap();
    assert!(hint(&state).contains("coupée"));
    edit(&state, |config| {
        config.read_replies = true;
        Ok(())
    })
    .unwrap();
    // Le poste d’essai a ou n’a pas le modèle : sans lui, la réponse le dit déjà.
    let model = super::super::speech_model::paths().is_some() && qwentts_sys::available();
    if model {
        assert_eq!(hint(&state), "");
        told_with(&id, false);
        assert!(failed(&id) && hint(&state).contains("dernière fois"));
        told_with(&id, true);
        assert_eq!(hint(&state), "");
        std::fs::write(file_of(&state, &id), "abîmé").unwrap();
    }
    assert!(hint(&state).contains(if model { "enregistrement" } else { "modèle" }));

    // Son fichier a disparu : la principale parle, et cela se sait.
    std::fs::remove_file(file_of(&state, &id)).unwrap();
    assert_eq!(voicing(&state, Some(&id)), Voicing::Usual);
    assert!(failed(&id));
}

#[test]
fn a_meeting_never_takes_a_library_voice() {
    let (state, _folder) = crate::accounts::clients::testing::test_state();
    let id = add_voice(&state, "Ma voix");
    edit(&state, |config| {
        config.main_voice = Some(id.clone());
        Ok(())
    })
    .unwrap();
    crate::ai::ai_local::write_wanted(&state, crate::ai::ai_providers::Capability::Speech, Some(config::TTS_QWEN)).unwrap();
    assert!(matches!(voicing(&state, None), Voicing::Clone(_)));
    assert_eq!(voicing(&state, Some(USUAL)), Voicing::Usual);
    assert_eq!(voicing(&state, Some(ALFRED)), Voicing::Alfred);
    assert!(session_line(&state).unwrap().starts_with("Voix : « Ma voix »."));
}

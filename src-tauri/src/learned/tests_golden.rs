//! Le portage comparé au paquet Python (vegaml 0.20.8, laya 0.6.0) : `golden.json`, écrit par ce paquet.
//!
//! - La tête et la calibration, sur des données tirées d’un générateur simple refait ici : toujours lancés.
//! - Le lecteur et le moteur sur trois demandes : il leur faut le modèle (`ALFRED_LAYA_GGUF`, le fichier GGUF du
//!   lecteur ; `ALFRED_LAYA_ENGINE`, le dossier de vega-U), lancés à la main (`--ignored`).
//! - Le banc de l’annexe A (`docs/analyse-decision-rapide.md`) : apprentissage sur 72 exemples, mesure sur 54 demandes.

use serde_json::Value;

use super::*;

fn golden() -> Value {
    serde_json::from_str(include_str!("golden.json")).unwrap()
}

/// Le générateur des données de référence (`golden.py`).
fn lcg(seed: &mut u64, n: usize) -> Vec<f64> {
    (0..n)
        .map(|_| {
            *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (*seed >> 33) as f64 / (1u64 << 31) as f64 - 0.5
        })
        .collect()
}

#[test]
fn the_head_predicts_like_vegaml() {
    let golden = golden();
    let labels: Vec<String> = ["a", "b", "c"].iter().map(|label| label.to_string()).collect();
    let mut seed = 7;
    let mut x = Vec::new();
    let mut y = Vec::new();
    for i in 0..48 {
        let row = lcg(&mut seed, 96);
        x.push(row.iter().enumerate().map(|(j, v)| (v + if j / 32 == i % 3 { 1.0 } else { 0.0 }) as f32).collect::<Vec<f32>>());
        y.push(i % 3);
    }
    let head = head::Head::fit(&labels, &x, &y, &vec![1.0; x.len()]).unwrap();
    assert_eq!(head.axes as u64, golden["head"]["axes"].as_u64().unwrap());
    for i in 0..6 {
        let row = lcg(&mut seed, 96);
        let probe: Vec<f32> = row.iter().enumerate().map(|(j, v)| (0.5 * v + if j / 32 == i % 3 { 1.0 } else { 0.0 }) as f32).collect();
        let probs = head.predict(&probe).unwrap();
        for (k, want) in golden["head"]["probabilities"][i].as_array().unwrap().iter().enumerate() {
            let want = want.as_f64().unwrap();
            assert!((probs[k] - want).abs() < 2e-3, "sonde {i}, option {k} : {} au lieu de {want}", probs[k]);
        }
    }
}

#[test]
fn the_calibration_matches_vegaml() {
    let golden = &golden()["calibration"];
    let mut seed = 11;
    let rows: Vec<(Vec<f64>, usize)> = (0..40)
        .map(|i| {
            let raw = lcg(&mut seed, 4);
            let gold = i % 4;
            let mut logits: Vec<f64> = raw.iter().map(|v| 3.0 * v).collect();
            logits[gold] += if i % 5 != 0 { 1.5 } else { -0.5 };
            let peak = logits.iter().copied().fold(f64::MIN, f64::max);
            let z: Vec<f64> = logits.iter().map(|l| (l - peak).exp()).collect();
            let sum: f64 = z.iter().sum();
            (z.iter().map(|v| v / sum).collect(), gold)
        })
        .collect();
    let labels: Vec<String> = ["w", "x", "y", "z"].iter().map(|label| label.to_string()).collect();
    let calibration = calibrate::calibrate(&labels, &rows).unwrap();
    assert_eq!(calibration.temperature, golden["temperature"].as_f64().unwrap());
    let close = |got: f64, key: &str| assert!((got - golden[key].as_f64().unwrap()).abs() < 1e-5, "{key} : {got} au lieu de {}", golden[key]);
    close(calibration.qhat, "qhat");
    close(calibration.ece_before, "ece_before");
    close(calibration.ece_after, "ece_after");
    close(calibration.band.threshold, "threshold");
    assert_eq!(calibration.band.reachable, golden["reachable"].as_bool().unwrap());
}

fn laya() -> Option<model::Laya> {
    let gguf = std::env::var("ALFRED_LAYA_GGUF").ok()?;
    let engine = std::env::var("ALFRED_LAYA_ENGINE").ok()?;
    Some(model::Laya::load(gguf.as_ref(), engine.as_ref(), std::env::var("ALFRED_LAYA_CPU").is_ok()).unwrap())
}

fn question(golden: &Value) -> vega::Question {
    let options: Vec<(String, String)> = ["mails", "agenda", "tickets", "code", "famille", "maison", "documents", "alfred"]
        .iter()
        .map(|id| (id.to_string(), golden["criteria"][id].as_str().unwrap().to_string()))
        .collect();
    vega::Question::choice(golden["instructions"].as_str().unwrap(), &options)
}

/// Le lecteur (jetons, traits) et le moteur rendent ce que rend le paquet Python. En BF16, les traits sont identiques
/// au millième ; en Q8_0, à quelques pour cent.
#[test]
#[ignore]
fn the_reader_and_the_engine_match_vegaml() {
    let Some(mut laya) = laya() else { panic!("ALFRED_LAYA_GGUF et ALFRED_LAYA_ENGINE") };
    let golden = golden();
    let question = question(&golden);
    for sample in golden["samples"].as_array().unwrap() {
        let text = sample["text"].as_str().unwrap();
        let read = laya.read(text, &question).unwrap();
        assert_eq!(read.tokens, sample["ids"].as_array().unwrap().len(), "jetons de « {text} »");
        for (block, want) in sample["item_norms"].as_array().unwrap().iter().enumerate() {
            let got = read.features[block * 1024..(block + 1) * 1024].iter().map(|v| f64::from(*v).powi(2)).sum::<f64>().sqrt();
            let want = want.as_f64().unwrap();
            assert!((got - want).abs() / want < 0.03, "« {text} », bloc {block} : norme {got:.3} au lieu de {want:.3}");
        }
        let labels = ["mails", "agenda", "tickets", "code", "famille", "maison", "documents", "alfred"];
        let diff = labels.iter().enumerate().map(|(i, label)| (read.engine.probs[i] - sample["engine"]["probs"][label].as_f64().unwrap()).abs()).fold(0.0, f64::max);
        println!("« {text} » : {} jetons, écart du moteur {diff:.4}, {} ms", read.tokens, read.ms);
        assert!(diff < 0.05, "« {text} » : écart du moteur {diff}");
        assert_eq!(read.engine.abstain, sample["engine"]["abstain"].as_bool().unwrap());
    }
}

/// Banc de l’annexe A : 7 agents, 72 exemples d’apprentissage, 54 demandes routables et 12 d’affichage. Rend la
/// précision, la part routée seule, les erreurs, les temps et le mode ombre.
#[test]
#[ignore]
fn bench_annex_a() {
    let cold = std::time::Instant::now();
    let Some(mut laya) = laya() else { panic!("ALFRED_LAYA_GGUF et ALFRED_LAYA_ENGINE") };
    let loaded = cold.elapsed().as_millis();
    let warm_question = vega::Question::choice("Is this a greeting?", &[("yes".into(), String::new()), ("no".into(), String::new())]);
    laya.read("Bonjour", &warm_question).unwrap();
    println!("froid : modèle chargé en {loaded} ms, première lecture faite à {} ms ({})", cold.elapsed().as_millis(), laya.device());
    let fixture: Value = serde_json::from_str(include_str!("essai_aiguilleur.json")).unwrap();
    let mut choices: Vec<(String, String)> = fixture["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|agent| {
            let skills: Vec<String> = agent["skills"].as_array().unwrap().iter().map(|skill| skill.as_str().unwrap().to_string()).collect();
            (agent["id"].as_str().unwrap().to_string(), pastille::option_text(agent["name"].as_str().unwrap(), agent["mission"].as_str().unwrap(), &skills))
        })
        .collect();
    choices.push(("alfred".into(), "Alfred : une petite question, une demande floue, une demande pour plusieurs agents, ou créer un agent.".into()));
    let question = vega::Question::choice("Quel agent doit traiter cette demande ? Réponds alfred si aucun agent ne la couvre, si elle concerne plusieurs agents ou si elle est floue.", &choices);
    let labels = question.labels.clone();
    let index = |label: &str| labels.iter().position(|known| known == label).unwrap();
    let rows = |key: &str| -> Vec<(String, String)> {
        fixture[key].as_array().unwrap().iter().map(|row| (row[0].as_str().unwrap().to_string(), row[1].as_str().unwrap().to_string())).collect()
    };
    let train = rows("train");
    let test = rows("test");

    // Apprentissage, comme `fit` : lectures, partage, tête, validation croisée, calibration.
    let started = std::time::Instant::now();
    let reads: Vec<model::Read> = train.iter().map(|(text, _)| laya.read(text, &question).unwrap()).collect();
    let read_ms = started.elapsed().as_millis();
    let x: Vec<Vec<f32>> = reads.iter().map(|read| read.features.clone()).collect();
    let y: Vec<usize> = train.iter().map(|(_, label)| index(label)).collect();
    let started = std::time::Instant::now();
    let (fit_rows, cal_rows) = calibrate::split(&y);
    let fx: Vec<Vec<f32>> = fit_rows.iter().map(|i| x[*i].clone()).collect();
    let fy: Vec<usize> = fit_rows.iter().map(|i| y[*i]).collect();
    let head = head::Head::fit(&labels, &fx, &fy, &vec![1.0; fx.len()]).unwrap();
    let cv = head::cross_validate(&labels, &fx, &fy, &vec![1.0; fx.len()], 5).unwrap().map(|(accuracy, _)| accuracy);
    let engine_accuracy = fit_rows.iter().filter(|i| vega::argmax(&reads[**i].engine.probs) == y[**i]).count() as f64 / fit_rows.len() as f64;
    let calibration_rows: Vec<(Vec<f64>, usize)> = cal_rows.iter().map(|i| (head.predict(&x[*i]).unwrap(), y[*i])).collect();
    let calibration = calibrate::calibrate(&labels, &calibration_rows).unwrap();
    println!(
        "apprentissage : {} lectures en {read_ms} ms ; tête et calibration en {} ms ; {} / {} lignes ; validation croisée {:?} ; moteur seul {:.3} ; température {} ; ligne {:.4} ({})",
        train.len(),
        started.elapsed().as_millis(),
        fit_rows.len(),
        cal_rows.len(),
        cv,
        engine_accuracy,
        calibration.temperature,
        calibration.band.threshold,
        if calibration.band.reachable { "atteinte" } else { "hors d’atteinte" }
    );

    // Mode ombre : la même tête, sous le minimum, sur les 40 premiers exemples.
    let shadow = head::Head::fit(&labels, &x[..40], &y[..40], &vec![1.0; 40]).unwrap();

    let mut times = Vec::new();
    let (mut correct, mut auto, mut auto_wrong, mut shadow_correct, mut zero_shot) = (0, 0, 0, 0, 0);
    let mut errors = Vec::new();
    for (text, want) in &test {
        let read = laya.read(text, &question).unwrap();
        times.push(read.ms);
        let answer = calibrate::route(head.predict(&read.features).unwrap(), None, None, Some(&calibration));
        let choice = &labels[answer.choice];
        correct += usize::from(choice == want);
        zero_shot += usize::from(labels[vega::argmax(&read.engine.probs)] == *want);
        shadow_correct += usize::from(labels[vega::argmax(&shadow.predict(&read.features).unwrap())] == *want);
        if answer.auto {
            auto += 1;
            if choice != want {
                auto_wrong += 1;
                errors.push(format!("SEUL ET FAUX « {text} » → {choice} (attendu {want}, {:.2})", answer.confidence));
            }
        } else if choice != want {
            errors.push(format!("« {text} » → {choice} (attendu {want}, à revoir)"));
        }
    }
    times.sort_unstable();
    let display: Vec<String> = fixture["display"].as_array().unwrap().iter().map(|row| row[0].as_str().unwrap().to_string()).collect();
    let mut display_auto = 0;
    for text in &display {
        let read = laya.read(text, &question).unwrap();
        display_auto += usize::from(calibrate::route(head.predict(&read.features).unwrap(), None, None, Some(&calibration)).auto);
    }
    println!(
        "essai : {correct}/{} justes ; {auto} routées seules ({auto_wrong} fausses) ; sans apprentissage {zero_shot}/{} ; mode ombre (40 exemples) {shadow_correct}/{} ; lecture médiane {} ms, max {} ms ; actions d’affichage routées seules {display_auto}/{}",
        test.len(),
        test.len(),
        test.len(),
        times[times.len() / 2],
        times[times.len() - 1],
        display.len()
    );
    for error in errors {
        println!("  {error}");
    }
}

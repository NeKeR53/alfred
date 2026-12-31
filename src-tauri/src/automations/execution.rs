//! L’exécution d’un passage, de son départ à son compte rendu.

use super::*;

/// Ce qui a lancé un passage.
#[derive(Debug, Clone)]
pub enum Origin {
    Cron,
    Http,
    /// Le demandeur : `module/fonction` ou `module/page`.
    Script(String),
    /// L’état partagé qui a changé : « module/etat ».
    State(String),
    /// Le passage d’avant vient de finir.
    Continuous,
    /// L’heure dite d’un « une fois ».
    Once,
    /// Un rendez-vous de la source d’agenda.
    Calendar,
    /// Une heure de planning passée pendant la veille (A-40). `missed` : à l’heure locale.
    CatchUp { missed: NaiveDateTime, today: NaiveDate },
    Manual,
}

impl Origin {
    pub(super) fn label(&self) -> String {
        match self {
            Self::Cron => crate::kernel::i18n::fr("planning").into(),
            Self::Http => crate::kernel::i18n::fr("appel HTTP").into(),
            Self::Script(by) => crate::kernel::i18n::fr(format!("script {by}")),
            Self::State(name) => crate::kernel::i18n::fr(format!("état {name}")),
            Self::Continuous => crate::kernel::i18n::fr("en continu").into(),
            Self::Once => crate::kernel::i18n::fr("heure dite").into(),
            Self::Calendar => crate::kernel::i18n::fr("agenda").into(),
            Self::CatchUp { missed, today } => catch_up::label(*missed, *today),
            Self::Manual => crate::kernel::i18n::fr("exécution manuelle").into(),
        }
    }
}

/// Un passage en cours, et de quoi l’arrêter (AP-66).
pub(super) struct Passage {
    /// Début, à l’horloge du mur : « depuis quand », pour l’utilisateur.
    pub(super) since: String,
    /// En temps d’éveil (AP-185) : dernier progrès, et échéance.
    pub(super) beat: Mutex<(Duration, Duration)>,
    /// Libéré par le filet : sa place est à un autre, il n’écrit plus rien.
    pub(super) dead: std::sync::atomic::AtomicBool,
    /// Arrête les programmes qu’il a lancés.
    pub(super) halt: Arc<std::sync::atomic::AtomicBool>,
    /// Conversation de l’agent qui y travaille, si une est lancée.
    pub(super) conversation: Mutex<Option<String>>,
    /// L’utilisateur a demandé l’arrêt.
    pub(super) stopped: std::sync::atomic::AtomicBool,
    /// Coupe le passage là où il en est.
    pub(super) cut: tokio::sync::Notify,
}

impl Default for Passage {
    fn default() -> Self {
        let now = crate::kernel::awake::now();
        Self {
            since: crate::kernel::app_db::now(),
            beat: Mutex::new((now, now + net::MARGIN)),
            dead: Default::default(),
            halt: Default::default(),
            conversation: Default::default(),
            stopped: Default::default(),
            cut: Default::default(),
        }
    }
}

impl Passage {
    /// Il entreprend quelque chose qui dure `limit` au plus : son échéance recule d’autant.
    pub(super) fn expect(&self, limit: Duration) {
        let now = crate::kernel::awake::now();
        if let Ok(mut beat) = self.beat.lock() {
            *beat = (now, now + limit + net::MARGIN);
        }
    }

    pub(super) fn beat(&self) -> Duration {
        self.beat.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0
    }

    pub(super) fn due(&self) -> Duration {
        self.beat.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1
    }

    pub(super) fn is_dead(&self) -> bool {
        self.dead.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(super) fn is_stopped(&self) -> bool {
        self.stopped.load(std::sync::atomic::Ordering::SeqCst)
    }
}

pub(super) fn running() -> &'static Mutex<HashMap<String, Arc<Passage>>> {
    static RUNNING: OnceLock<Mutex<HashMap<String, Arc<Passage>>>> = OnceLock::new();
    RUNNING.get_or_init(Default::default)
}

pub(super) fn passage_key(space: &str, id: &str) -> String {
    format!("{space}\u{0}{id}")
}

pub(super) fn passage(space: &str, id: &str) -> Option<Arc<Passage>> {
    running().lock().ok()?.get(&passage_key(space, id)).cloned()
}

/// L’agent de ce passage travaille dans cette conversation : « Arrêter » sait laquelle couper.
pub(super) fn note_conversation(space: &Space, id: &str, conversation: &str) {
    // Le sien d’abord : un passage libéré qui se réveille n’écrit pas dans le suivant.
    if let Some(mut known) = net::current().or_else(|| passage(&space.key(), id)).as_ref().and_then(|passage| passage.conversation.lock().ok()) {
        *known = Some(conversation.to_string());
    }
}

/// Conversations dont l’utilisateur a arrêté le tour pendant un passage : le passage est arrêté, il n’a pas échoué.
pub(super) fn halted() -> &'static Mutex<HashSet<String>> {
    static HALTED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    HALTED.get_or_init(Default::default)
}

/// Nom de l’automatisation dont le passage parle à l’utilisateur (AP-66) ; rien si elle n’existe plus.
pub fn name_of(state: &AppState, id: &str) -> Option<String> {
    let space = state.try_space()?;
    let db = lock_db(state).ok()?;
    existing(&db, &space.key(), id).ok().map(|automation| automation.name)
}

/// Ce que la coquille écoute pour arrêter l’agent d’un passage.
pub(super) const STOP_EVENT: &str = "automation:stop";
/// Attente au plus que l’agent d’un passage arrêté rende la main ; au-delà, le passage est coupé sans lui.
pub(super) const STOP_GRACE: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 8 });

/// « Arrêter » un passage en cours (AP-66). L’agent qui y travaille est arrêté par la coquille, puis le passage finit
/// comme arrêté : ni échec, ni alerte, ni reprise par son responsable. Une fonction déjà partie peut finir ; aucune
/// étape ne part après elle. Rend `false` si rien ne tournait.
/// `aimed` : la conversation montrée à l’utilisateur ; celle d’une revue n’arrête pas le passage du moment.
pub(super) async fn stop_passage(state: &Arc<AppState>, space: &str, id: &str, aimed: Option<&str>) -> bool {
    let Some(passage) = passage(space, id) else { return false };
    let conversation = passage.conversation.lock().ok().and_then(|known| known.clone());
    if aimed.is_some() && aimed != conversation.as_deref() {
        return false;
    }
    passage.stopped.store(true, std::sync::atomic::Ordering::SeqCst);
    let ended = || running().lock().is_ok_and(|running| !running.get(&passage_key(space, id)).is_some_and(|now| Arc::ptr_eq(now, &passage)));
    let wait = |limit: Duration| async move {
        let started = Instant::now();
        while !ended() && started.elapsed() < limit {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    if let Some(conversation) = conversation {
        state.emit(STOP_EVENT, json!({ "automation": id, "conversation": conversation }));
        wait(STOP_GRACE).await;
    }
    if !ended() {
        passage.cut.notify_one();
        wait(STOP_GRACE).await;
    }
    // Ce que ce passage demandait n’a plus d’objet (AP-158).
    state.port::<dyn crate::kernel::contracts::user::Attention>().withdraw(state, crate::kernel::contracts::user::Gone::Automation(id));
    true
}

/// Place d’une automatisation en cours : une même automatisation ne tourne jamais deux fois à la fois.
pub(super) struct Slot(pub(super) String, pub(super) Arc<Passage>, Arc<dyn crate::kernel::contracts::user::Activity>);

impl Slot {
    pub(super) fn take(state: &AppState, space: &str, id: &str) -> Option<Self> {
        let activity = state.port::<dyn crate::kernel::contracts::user::Activity>();
        let key = passage_key(space, id);
        let mut running = running().lock().ok()?;
        if running.contains_key(&key) {
            return None;
        }
        let passage = Arc::new(Passage::default());
        running.insert(key.clone(), passage.clone());
        net::taken(&key);
        Some(Self(key, passage, activity))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        // Libéré par le filet : la place est peut-être déjà à un autre.
        if self.1.is_dead() {
            return;
        }
        // Avant de rendre la place : le passage suivant fait sa propre nouvelle. Sans attendre la pastille (AP-185).
        self.2.passage_ended(self.0.split('\u{0}').next_back().unwrap_or_default());
        if let Ok(mut running) = running().lock() {
            if running.get(&self.0).is_some_and(|held| Arc::ptr_eq(held, &self.1)) {
                running.remove(&self.0);
            }
        }
    }
}

/// Automatisations de l’espace en cours, pour le redémarrage du gardien (AP-185). Sans verrou de la pastille ni base.
pub fn running_ids() -> Vec<String> {
    running()
        .lock()
        .map(|running| running.keys().filter_map(|key| key.split_once('\u{0}')).map(|(_, id)| id.to_string()).filter(|id| !id.ends_with(":superviser")).collect())
        .unwrap_or_default()
}

pub(super) fn is_running(space: &str, id: &str) -> bool {
    passage(space, id).is_some()
}

/// Sortie gardée au Journal : entière si elle est courte, sinon son début.
pub(super) fn kept_output(output: &Value) -> Value {
    let text = output.to_string();
    if text.chars().count() <= OUTPUT_KEPT {
        output.clone()
    } else {
        json!({ "truncated": true, "preview": text.chars().take(OUTPUT_KEPT).collect::<String>() })
    }
}

/// Refus d’un passage : noté au Journal, pour que l’utilisateur comprenne pourquoi rien ne s’est passé.
pub(super) fn refuse(state: &AppState, id: &str, origin: &Origin, reason: &str) -> AppError {
    log_line(state, "automation", id, false, None, &crate::kernel::i18n::fr(format!("{} refusé : {reason}", origin.label())), None);
    AppError::new(format!("Automatisation non lancée : {reason}."))
}

/// Entrée d’une fonction : l’entrée fixe (références remplacées), le compte, puis les données du déclencheur.
pub(super) fn input_for(context: &Context, input: &Value, instance: Option<&String>) -> Value {
    let mut object: Map<String, Value> = substitute(context, input).as_object().cloned().unwrap_or_default();
    if let Some(instance) = instance {
        object.insert("instance".into(), json!(instance));
    }
    if !context.event.is_null() {
        object.insert(EVENT_KEY.into(), context.event.clone());
    }
    Value::Object(object)
}

/// Ce qu’un passage laisse pour son compte rendu (A-28) : chaque étape, le contexte final (lu par la condition
/// d’exception), et l’arrêt faute de réponse à une question (A-30).
#[derive(Debug, Default)]
pub(super) struct Trace {
    pub(super) steps: Vec<Value>,
    pub(super) context: Context,
    /// Une question est restée sans réponse : le passage s’est arrêté là, sans échec.
    pub(super) unanswered: bool,
    /// L’utilisateur a arrêté le passage (AP-66) : ni réussi, ni en échec.
    pub(super) stopped: bool,
    /// La dernière étape a tourné (ni passée, ni coupée avant) : le passage « agit » (A-32).
    pub(super) acted: bool,
    /// Passage vide d’une écoute (A-35) : il n’a rien reçu et n’a rien fait.
    pub(super) idle: bool,
    /// Sortie de la dernière étape lancée, si c’est une fonction ou un script : la seule où `launch` se lit (A-36),
    /// avec son rang.
    pub(super) decider: Option<(usize, Value)>,
    /// A-24 : un module secret dont une fonction a tourné ; ses données ne vont qu’à un modèle secret.
    pub(super) secret: Option<String>,
    /// Le cas que dit le script (`why`), et l’agent que le passage lance.
    pub(super) why: Option<String>,
    pub(super) launching: Option<String>,
    /// La phrase du passage : agent lancé ou non, et pourquoi.
    pub(super) said: Option<String>,
}

/// Action déterministe : chaque étape au Journal, puis la sortie de la dernière étape lancée.
pub(super) async fn run_steps(
    state: &Arc<AppState>,
    space: &Space,
    automation: &Automation,
    steps: &[Step],
    event: Value,
    trace: &mut Trace,
) -> AppResult<Value> {
    let id = automation.id.as_str();
    let total = steps.len();
    // Une seule étape : la ligne du passage suffit au Journal.
    let journal = |ok: bool, duration: Option<u64>, summary: &str, detail: Option<&Value>| {
        if total > 1 {
            log_line(state, "automation", id, ok, duration, summary, detail);
        }
    };
    trace.context = Context { event, ..Context::default() };
    for (index, step) in steps.iter().enumerate() {
        let n = index + 1;
        let head = crate::kernel::i18n::fr(format!("étape {n}/{total} {}", step.label()));
        let mut record = json!({ "step": n, "label": step.label() });
        if let Some(when) = &step.when {
            let condition = parse_condition(when, index)?;
            if !holds(&condition, &trace.context) {
                journal(true, Some(0), &crate::kernel::i18n::fr(format!("{head} : passée (« {when} » est faux)")), None);
                record["status"] = json!("skipped");
                record["why"] = json!(format!("« {when} » est faux"));
                trace.steps.push(record);
                trace.context.steps.push(Value::Null);
                continue;
            }
        }
        if let Some((rank, _)) = trace.decider.as_ref().filter(|(_, output)| launch::wants(output)) {
            return Err(AppError::new(format!(
                "Étape {rank} : `launch` se lit seulement dans la dernière étape lancée. Mettez cette étape en dernier, ou rendez `launch` depuis la dernière."
            )));
        }
        trace.decider = None;
        if net::dead() {
            break;
        }
        net::expect(net::step_limit(space, step));
        let started = Instant::now();
        let result = if let Some(ask) = &step.ask {
            match ask_user(state, automation, ask, &trace.context).await {
                Ok(Some(answer)) => Ok(answer),
                Ok(None) => {
                    let summary = crate::kernel::i18n::fr(format!("{head} : sans réponse après {} min, passage arrêté", ask.max_minutes));
                    // Une seule étape : la ligne du passage le dit aussi.
                    log_line(state, "automation", id, true, Some(started.elapsed().as_millis() as u64), &summary, None);
                    record["status"] = json!("unanswered");
                    trace.steps.push(record);
                    trace.unanswered = true;
                    return Ok(trace.context.prev.clone());
                }
                Err(error) => Err(error),
            }
        } else if let Some(capability) = &step.capability {
            call_capability(state, automation, capability, substitute(&trace.context, &step.input), trace.secret.as_deref()).await
        } else {
            let input = input_for(&trace.context, &step.input, step.instance.as_ref());
            let (result, modules) = call_step(state, space, automation, &step.function, input).await;
            if trace.secret.is_none() {
                let secrecy = state.port::<dyn crate::ai::api::Secrecy>();
                trace.secret = crate::kernel::blocking::run(|| modules.into_iter().find(|module| secrecy.module_secret(state, module)));
            }
            result.and_then(|output| match unreadable(automation, index, &output) {
                Some(problem) => Err(AppError::new(problem)),
                None => Ok(output),
            })
        };
        let duration = Some(started.elapsed().as_millis() as u64);
        match result {
            Ok(output) => {
                let detail = json!({ "step": n, "output": kept_output(&output) });
                journal(true, duration, &crate::kernel::i18n::fr(format!("{head} : réussie")), Some(&detail));
                // Une écoute qui n’a rien reçu : les étapes d’après n’ont rien à traiter (A-35).
                let idle = automation.trigger == Trigger::Continuous && listening::is_idle(&output);
                trace.idle = idle && !launch::wants(&output) && !trace.steps.iter().any(|step| step["status"] == "ok");
                if !step.function.is_empty() {
                    trace.decider = Some((n, output.clone()));
                }
                record["status"] = json!("ok");
                record["output"] = output.clone();
                trace.steps.push(record);
                trace.context.steps.push(output.clone());
                trace.context.prev = output;
                if idle {
                    break;
                }
            }
            Err(error) => {
                let detail = json!({ "step": n, "error": error.message });
                journal(false, duration, &crate::kernel::i18n::fr(format!("{head} : échec")), Some(&detail));
                record["status"] = json!("error");
                record["error"] = json!(error.message);
                trace.steps.push(record);
                if step.on_error == OnError::Stop {
                    return Err(AppError::new(format!("Étape {n} ({}) : {}", step.label(), error.message)));
                }
                let failed = json!({ "error": error.message });
                trace.context.steps.push(failed.clone());
                trace.context.prev = failed;
            }
        }
        trace.acted = n == total;
        if let Some(stop) = &step.stop_if {
            let condition = parse_condition(stop, index + 1)?;
            if holds(&condition, &trace.context) {
                journal(true, Some(0), &crate::kernel::i18n::fr(format!("arrêt après l’étape {n} (« {stop} » est vrai)")), None);
                if let Some(last) = trace.steps.last_mut() {
                    last["stopped"] = json!(format!("« {stop} » est vrai"));
                }
                break;
            }
        }
    }
    Ok(trace.context.prev.clone())
}

/// Lance la fonction d’une étape, ou le script gardé d’un agent (AP-97), avec les droits de cet agent. Rend aussi les
/// modules lus : ceux d’un script ne se connaissent qu’après lui.
pub(super) async fn call_step(state: &Arc<AppState>, space: &Space, automation: &Automation, reference: &str, input: Value) -> (AppResult<Value>, Vec<String>) {
    if crate::agents::api::parse(reference).is_some() {
        let runs = state.port::<dyn crate::agents::api::Runs>();
        return runs.run_script(state, space, reference, space_scope(space, &automation.id), input).await;
    }
    let module = reference.split('/').next().unwrap_or_default().to_string();
    (state.port::<dyn crate::functions::api::Functions>().call(state, reference, input, "automatisation", false).await, vec![module])
}

/// Un script gardé a rendu un texte ou rien, alors que l’automatisation lit un champ de sa sortie (« $prev.total ») :
/// la condition serait fausse sans le dire. `index` : l’étape qui vient de tourner.
pub(super) fn unreadable(automation: &Automation, index: usize, output: &Value) -> Option<String> {
    let reference = match &automation.action {
        Action::Steps { steps } => &steps.get(index)?.function,
        Action::Script { function, .. } => function,
        Action::Agent { .. } | Action::Unreadable => return None,
    };
    crate::agents::api::parse(reference)?;
    if output.is_object() || output.is_array() {
        return None;
    }
    let mut read: Vec<String> = Vec::new();
    let condition = |text: &Option<String>| text.as_deref().and_then(|text| text.split_whitespace().next()).map(str::to_string);
    let own = format!("$steps.{}.", index + 1);
    if let Action::Steps { steps } = &automation.action {
        read.extend(condition(&steps[index].stop_if));
        for (rank, step) in steps.iter().enumerate().skip(index + 1) {
            let mut found: Vec<String> = condition(&step.when).into_iter().collect();
            references(&step.input, &mut found);
            if let Some(ask) = &step.ask {
                references(&json!([ask.question, ask.show]), &mut found);
            }
            // `$prev` ne vaut cette sortie que pour l’étape suivante, sauf si celle-ci est passée : seule la suivante est sûre.
            read.extend(found.into_iter().filter(|text| rank == index + 1 || text.starts_with(&own)));
        }
    }
    let last = !matches!(&automation.action, Action::Steps { steps } if index + 1 < steps.len());
    read.extend(condition(&automation.supervision.exception_if).filter(|text| last || text.starts_with(&own)));
    let field = read.into_iter().find(|text| text.starts_with("$prev.") || text.starts_with(&own))?;
    Some(if output.is_null() {
        crate::kernel::i18n::fr(format!("Le script n’a rien rendu : « {field} » est illisible. Finissez-le par « return {{ … }} » avec ce champ."))
    } else {
        crate::kernel::i18n::fr(format!("Le script a rendu un texte ou une valeur seule, pas un objet JSON : « {field} » est illisible. Finissez-le par « return {{ … }} » avec ce champ."))
    })
}

/// Étape « Demander à l’utilisateur » (A-30) : la carte d’AP-3 entre dans la file de la pastille, par le même
/// chemin que `ask_user` (vérifications de `questions::parse`, file, réponse au clic, aux touches ou à la voix) ;
/// la réponse revient ici au lieu de partir vers un agent. Rend `{ answer, choice }`, ou rien sans réponse.
pub(super) async fn ask_user(state: &Arc<AppState>, automation: &Automation, ask: &StepAsk, context: &Context) -> AppResult<Option<Value>> {
    let read = |text: &str| -> String {
        let text = text.trim();
        if is_reference(text) {
            as_text(&resolve(context, text)).unwrap_or_default()
        } else {
            text.to_string()
        }
    };
    let question = read(&ask.question);
    let mut args = json!({ "question": question });
    // Le nom de l’automatisation suit celui d’Alfred dans la carte, s’il y tient.
    if automation.name.chars().count() <= crate::automations::api::MAX_CONTEXT {
        args["context"] = json!(automation.name);
    }
    match &ask.show {
        Some(show) => {
            args["items"] = json!([{ "id": "contenu", "title": read(&show.label), "show": { "label": read(&show.label), "body": read(&show.body) } }]);
            args["actions"] = json!(ask.choices.iter().map(|choice| choice.trim()).collect::<Vec<_>>());
        }
        None => args["choices"] = json!(ask.choices.iter().map(|choice| choice.trim()).collect::<Vec<_>>()),
    }
    let wait = if cfg!(test) { Duration::from_millis(300) * ask.max_minutes } else { Duration::from_secs(60) * ask.max_minutes };
    let attention = state.port::<dyn crate::kernel::contracts::user::Attention>();
    let Some(answer) = attention.ask_for_automation(state, &automation.id, &args, wait).await? else { return Ok(None) };
    let choice = ask.choices.iter().position(|choice| choice.trim() == answer).map(|rank| rank + 1);
    Ok(Some(json!({ "answer": answer, "choice": choice })))
}

/// Attente de la notification d’une étape (comme `alfred notify`) et d’un appel unique au modèle (deux essais de
/// 3 minutes, et le modèle de l’agent en relais).
pub(super) const NOTIFY_WAIT: Duration = Duration::from_secs(10);
pub(super) const ONE_SHOT_WAIT: Duration = Duration::from_secs(10 * 60);

/// Texte d’une valeur lue par référence : une chaîne telle quelle, le reste en JSON.
pub(super) fn as_text(value: &Value) -> Option<String> {
    match value {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        other => Some(other.to_string()),
    }
}

/// Étape capacité (A-22) : le service du cœur que le SDK appelle déjà, avec les seuls champs de la capacité. Après
/// une fonction d’un module secret (`secret`), la décision et l’appel unique suivent la règle de ce module : un modèle
/// secret seulement, comme quand le module les appelle lui-même (A-24).
pub(super) async fn call_capability(
    state: &Arc<AppState>,
    automation: &Automation,
    capability: &str,
    input: Value,
    secret: Option<&str>,
) -> AppResult<Value> {
    let Some((_, allowed, required)) = CAPABILITIES.iter().find(|(id, _, _)| *id == capability) else {
        return Err(AppError::new(format!("Capacité inconnue : « {capability} ».")));
    };
    let mut args: Map<String, Value> = input
        .as_object()
        .map(|fields| fields.iter().filter(|(name, _)| allowed.contains(&name.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    if let Some(missing) = required.iter().find(|name| args.get(**name).is_none_or(|value| value.is_null() || value == "")) {
        return Err(AppError::new(format!("{capability} : « {missing} » est vide (une référence sans valeur ?).")));
    }
    match capability {
        "ai.decide" => {
            // Une référence peut apporter un objet : la décision lit un texte.
            if let Some(text) = args.get("text").filter(|text| !text.is_string()).and_then(as_text) {
                args.insert("text".into(), json!(text));
            }
            if let Some(module) = secret {
                let subject = Subject {
                    kind: "function".into(),
                    module: module.to_string(),
                    reference: format!("{module}/automatisation"),
                    instance: None,
                    accounts: Default::default(),
                    examples: false,
                };
                args.insert("subject".into(), serde_json::to_value(subject)?);
            }
            state.port::<dyn crate::ai::api::Decisions>().decide(state, &Value::Object(args)).await
        }
        // L’appel unique vit dans la coquille (`oneShot`, comme pour une page ou une fonction) : même modèle des
        // pages, même relais, même journal.
        "ai.oneShot" => {
            let payload = json!({ "automation": automation.id, "name": automation.name, "request": args, "module": secret });
            state.ask_ui("automation:oneShot", payload, ONE_SHOT_WAIT).await
        }
        // Comme `alfred notify` (AP-14) : la fenêtre principale la montre, et le système si Alfred est caché.
        "shell.notify" => {
            let title: String = args.get("title").and_then(as_text).unwrap_or_default().trim().chars().take(120).collect();
            let body: Option<String> = args.get("description").and_then(as_text);
            let tone = args.get("tone").and_then(Value::as_str).unwrap_or("info").to_string();
            if !["info", "success", "warning", "error"].contains(&tone.as_str()) {
                return Err(AppError::new("Ton inconnu : info, success, warning ou error."));
            }
            // AP-51 : la nouvelle d’une automatisation, Alfred la montre, au nom de son responsable, sans voix (AP-134).
            let owner = supervision::owner_of(automation, &supervision::trigger_owners(state));
            let shows = args.get("show").is_some_and(|show| !show.is_null());
            let target = format!("{}{owner}", crate::kernel::contracts::user::AGENT_TARGET);
            let show = if shows { Some(state.port::<dyn crate::kernel::contracts::user::Showing>().prepare(state, &target, &automation.name, &title, &Value::Object(args.clone()), None)?) } else { None };
            let attention = state.port::<dyn crate::kernel::contracts::user::Attention>();
            let content = attention.tell(
                state,
                crate::kernel::contracts::user::News { show, agent: &owner, title: &title, body: body.as_deref(), say: None, run: Some(&automation.id), ..Default::default() },
            );
            let payload = json!({ "title": title, "body": body, "tone": tone, "source": automation.name, "told": true, "content": content, "news": attention.news_of(&target) });
            let shown = state.ask_ui("agent:notify", payload, NOTIFY_WAIT).await?;
            let mut result = json!({ "shown": true, "system": shown["system"].as_bool().unwrap_or(false) });
            if let Some(error) = shown["systemError"].as_str() {
                result["systemError"] = json!(error);
            }
            Ok(result)
        }
        _ => Err(AppError::new(format!("Capacité inconnue : « {capability} »."))),
    }
}

/// Lance un passage. `event` : ce qu’apporte le déclencheur, passé à chaque fonction dans `input.event`, et à
/// l’agent comme contexte.
pub async fn run(
    state: &Arc<AppState>,
    space: &str,
    automation: &Automation,
    origin: Origin,
    event: Option<Value>,
) -> AppResult<Value> {
    let id = automation.id.as_str();
    // Illisible, ou d’une ancienne forme (A-36) : aucun déclencheur ne la lance, « Lancer » non plus.
    if let Some(reason) = launch::stop_reason(automation) {
        return Err(refuse(state, id, &origin, reason.trim_end_matches('.')));
    }
    if !automation.enabled && !matches!(origin, Origin::Manual) {
        return Err(refuse(state, id, &origin, crate::kernel::i18n::fr("elle est en pause")));
    }
    let Some(slot) = Slot::take(&state, space, id) else {
        if !matches!(origin, Origin::Manual) {
            net::refused(state, space, automation);
        }
        return Err(refuse(state, id, &origin, crate::kernel::i18n::fr("le passage précédent n’est pas fini")));
    };
    run_held(state, space, automation, origin, event, slot, None).await
}

/// Le passage, sa place déjà prise. `secret` : un module secret dont viennent les données du déclencheur (A-24).
pub(super) async fn run_held(
    state: &Arc<AppState>,
    space: &str,
    automation: &Automation,
    origin: Origin,
    event: Option<Value>,
    slot: Slot,
    secret: Option<String>,
) -> AppResult<Value> {
    let id = automation.id.as_str();
    let opened = state.space()?;
    record_run(state, space, id, "running", None, Some(&origin.label()));
    state.emit("automations:changed", Value::Null);
    let ended = perform(state, &opened, automation, event.unwrap_or(Value::Null), &slot.1, secret).await;
    // Libéré pendant ce temps : sa fin est déjà écrite, et un autre passage a pu partir.
    if slot.1.is_dead() {
        return Err(AppError::new("Passage interrompu : il n’avançait plus."));
    }
    let report = write_end(state, space, &opened, automation, &origin, &ended);
    drop(slot);
    state.emit("automations:changed", Value::Null);
    // Alertes (A-32) et réveil de l’agent sur exception (A-28), après le passage : il n’attend ni l’un ni l’autre.
    if let Some(report) = report {
        supervision::after_run(state, &opened, automation, &ended.result, &ended.trace, report);
    }
    ended.result
}

/// Un passage fini, pas encore écrit.
pub(super) struct Ended {
    pub(super) result: AppResult<Value>,
    /// Conversation de l’agent qui y a travaillé.
    pub(super) conversation: Option<String>,
    pub(super) trace: Trace,
    pub(super) duration: Option<u64>,
}

/// Fait le travail d’un passage, sans rien écrire de son issue.
pub(super) async fn perform(state: &Arc<AppState>, opened: &Space, automation: &Automation, event: Value, passage: &Arc<Passage>, secret: Option<String>) -> Ended {
    let started = Instant::now();
    let mut trace = Trace { secret, ..Trace::default() };
    // Un passage tient Alfred éveillé (AP-148). Une écoute « En continu » passe la journée à attendre : elle ne le tient
    // que le temps de ce qu’elle demande à la page (`ask_ui`), pas pendant qu’un programme attend seul.
    let _busy = (automation.trigger != Trigger::Continuous).then(crate::kernel::busy::hold);
    let work = async {
        let result = match &automation.action {
            Action::Steps { steps } => run_steps(state, opened, automation, steps, event, &mut trace).await,
            Action::Script { function, input } => {
                net::expect(net::function_limit(opened, function));
                let context = Context { event, ..Context::default() };
                let (result, modules) = call_step(state, opened, automation, function, input_for(&context, input, None)).await;
                let result = result.and_then(|output| match unreadable(automation, 0, &output) {
                    Some(problem) => Err(AppError::new(problem)),
                    None => Ok(output),
                });
                let secrecy = state.port::<dyn crate::ai::api::Secrecy>();
                trace.secret = trace.secret.take().or_else(|| crate::kernel::blocking::run(|| modules.into_iter().find(|module| secrecy.module_secret(state, module))));
                trace.context = context;
                if let Ok(output) = &result {
                    trace.idle = automation.trigger == Trigger::Continuous && listening::is_idle(output) && !launch::wants(output);
                    // `$prev` et `$steps.1` pour la condition d’exception.
                    trace.context.prev = output.clone();
                    trace.context.steps = vec![output.clone()];
                    trace.decider = Some((1, output.clone()));
                }
                result
            }
            // Ancienne forme : `run` l’a déjà refusée.
            Action::Agent { .. } | Action::Unreadable => Err(AppError::new(launch::stop_reason(automation).unwrap_or_default())),
        };
        // La fin s’écrit : il ne lui reste que la marge, sauf s’il lance un agent.
        net::expect(Duration::ZERO);
        let Ok(output) = result else { return (result, None) };
        let Some((_, decided)) = trace.decider.clone() else { return (Ok(output), None) };
        trace.why = launch::why_of(&decided);
        // « Arrêter » pendant le script : aucun agent ne part.
        if passage.is_stopped() {
            return (Ok(output), None);
        }
        match launch::read(&decided) {
            Ok(None) => (Ok(output), None),
            Ok(Some(wanted)) => hand_over(state, opened, automation, wanted, &mut trace).await,
            Err(error) => (Err(error), None),
        }
    };
    let work = net::within(passage.clone(), work);
    // Un passage d’écoute a déjà son signal d’arrêt ; les autres reçoivent le leur, pour le filet (AP-185).
    let work = async {
        match crate::kernel::listening_pass::current() {
            Some(_) => work.await,
            None => crate::kernel::script_stop::with_stop(passage.halt.clone(), work).await,
        }
    };
    // « Arrêter » coupe le passage là où il en est, si son agent n’a pas rendu la main (AP-66).
    let done = tokio::select! {
        biased;
        done = work => Some(done),
        () = passage.cut.notified() => None,
    };
    let noted = passage.conversation.lock().ok().and_then(|known| known.clone());
    let (mut result, conversation) = done.unwrap_or_else(|| {
        if let Some(conversation) = &noted {
            state.port::<dyn crate::agents::api::Delegations>().passage_ended(state, conversation);
        }
        (Ok(Value::Null), noted.clone())
    });
    let halted = conversation.as_ref().is_some_and(|id| halted().lock().is_ok_and(|mut halted| halted.remove(id)));
    if passage.is_stopped() || (halted && result.is_err()) {
        trace.stopped = true;
        result = Ok(Value::Null);
    }
    // La demande a été faite à la coquille : l’agent est parti.
    let launched = trace.launching.clone().filter(|_| noted.is_some());
    if !trace.idle {
        trace.said = Some(launch::line(trace.why.as_deref(), launched.as_deref()));
    }
    // Une action d’une seule pièce (script) agit quand elle réussit. Un cas dit sans lancer d’agent : rien n’a agi.
    if !matches!(automation.action, Action::Steps { .. }) {
        trace.acted = result.is_ok();
    }
    if launched.is_some() {
        trace.acted = result.is_ok();
    } else if trace.why.is_some() {
        trace.acted = false;
    }
    if trace.stopped {
        trace.acted = false;
    }
    let duration = Some(started.elapsed().as_millis() as u64);
    Ended { result, conversation, trace, duration }
}

/// Écrit l’issue d’un passage : l’état de l’automatisation, son compte rendu et sa ligne au Journal.
pub(super) fn write_end(state: &AppState, space: &str, opened: &Space, automation: &Automation, origin: &Origin, ended: &Ended) -> Option<supervision::Report> {
    let id = automation.id.as_str();
    let Ended { result, conversation, trace, duration } = ended;
    let duration = *duration;
    // À la lecture, chaque côté de « → » se traduit (`i18n`).
    let summary = if trace.stopped {
        crate::kernel::i18n::fr(format!("{} → {} : arrêté par l’utilisateur", origin.label(), automation.action.label()))
    } else {
        format!("{} → {}", origin.label(), automation.action.label())
    };
    let mut detail = json!({ "trigger": origin.label() });
    // A-36 : chaque passage dit si un agent est parti, et pourquoi.
    let summary = match &trace.said {
        Some(said) => {
            detail["agent"] = json!(said);
            crate::kernel::i18n::fr(format!("{summary} — {said}"))
        }
        None => summary,
    };
    if let Some(conversation) = conversation {
        detail["conversation"] = json!(conversation);
    }
    // A-28 : le compte rendu du passage, déposé chez l’agent responsable, sans lancer de tour.
    let report = supervision::report(state, opened, automation, &origin.label(), result, trace, conversation.as_deref(), duration);
    if let Some(report) = &report {
        detail["report"] = json!(report.id);
    }
    match result {
        Ok(output) => {
            record_run(state, space, id, if trace.stopped { "stopped" } else { "ok" }, None, None);
            detail["output"] = kept_output(output);
            if trace.stopped {
                detail["stopped"] = json!(true);
            }
            if trace.unanswered {
                detail["unanswered"] = json!(true);
            }
            log_line(state, "automation", id, true, duration, &summary, Some(&detail));
        }
        Err(error) => {
            record_run(state, space, id, "error", Some(&error.message), None);
            detail["error"] = json!(error.message);
            log_line(state, "automation", id, false, duration, &summary, Some(&detail));
        }
    }
    report
}

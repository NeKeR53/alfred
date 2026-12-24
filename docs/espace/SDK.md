# Référence du pont `@alfred/sdk`

Une page, un panneau ou une fonction n’a ni réseau ni disque. Tout ce qui sort du cadre passe par `@alfred/sdk` : la base du module, ses fichiers, les clients, les fonctions, l’IA et la coquille. La place de chaque chose (menu, onglets, panneau, fenêtres, messages) relève de `PLACEMENT.md`, l’apparence de `DESIGN.md`, la marche à suivre de `AGENTS.md`. Ce document dit seulement comment appeler le pont.

Chaque appel est asynchrone. Un échec rejette la promesse avec une `AlfredSdkError` (`message` en français, `detail` facultatif) : montre `error.message` à l’utilisateur.

## 1. Le cadre isolé

| À ne pas faire | Pourquoi | À la place |
|---|---|---|
| `fetch`, `XMLHttpRequest`, `WebSocket` | aucune connexion sortante | une fonction du connecteur (`functions.call`) ; `client(id)` dans les fonctions seulement |
| `localStorage`, `sessionStorage`, `indexedDB` | le cadre n’a pas d’origine : l’accès lève une erreur | une table du module |
| `<a href>`, `window.open`, `location` | ni navigation ni fenêtre | `shell.navigate`, `shell.openExternal` |
| `alert`, `confirm`, `prompt` | bloqués | Une `Action` `danger` ou `confirm`, `useConfirm()` (une confirmation), `useOpenForm()` (une saisie), `Modal` (un contenu) de `socle-ui` |
| `<img src="https://…">` | images extérieures bloquées | un lien `shell.openExternal` ; une image du module : `files.dataUrl` |
| `<input type="file">` | pas de disque | `files.pick` |
| `onDrop`, `onDropFiles` (glisser un fichier sur la page) | Alfred capte le dépôt du système : le cadre ne voit aucun glisser | `useFileDrop` (section 9) : Alfred copie les fichiers déposés et les remet à la page |
| `dangerouslySetInnerHTML`, `innerHTML` (le HTML d’un courriel) | du HTML venu de l’extérieur peut exécuter du code avec les droits de la page | `HtmlContent` de `socle-ui` (DESIGN.md, section 8) |
| un paquet npm non installé, un `.css`, un `.json` | imports limités (AGENTS.md, section 3) | `set_libraries` pour le paquet (`module-json.md`), du code dans `lib/` sinon |

Le cadre d’une page est recréé quand l’utilisateur change d’onglet et chaque fois que l’espace de travail change : un état React ne dure pas. Ce qui doit durer va en base.

## 2. Contrat d’une page et d’une fonction

Une page (`pages/<id>.tsx`) exporte par défaut un composant sans props, qui rend `Page` à la racine. Une erreur de compilation la remplace par « Cette page ne compile pas », une exception au rendu par « Cette page a rencontré une erreur » ; l’agent les retrouve dans `check`, comme une promesse rejetée que personne n’attrape : erreur de compilation avec son message, erreur d’exécution par son emplacement ; le message, la pile et toute la console de la page (`console.log`…) sont dans l’outil `page_logs`.

Une fonction (`functions/<id>.ts`) exporte par défaut une fonction asynchrone qui reçoit l’entrée et renvoie une valeur sérialisable en JSON (`undefined` devient `null`). Une exception devient une erreur pour l’appelant, avec son message.

```ts
export default async function (input: { texte?: string }) {
  const texte = (input.texte ?? "").trim();
  if (!texte) throw new Error("Le texte est vide.");
  return { mots: texte.split(/\s+/).length };
}
```

Une fonction utilise le même pont qu’une page (`db`, `commands`, `documents`, `events`, `history`, `jobs`, `search`, `semantic`, `files` sauf `pick`, `export` et `open`, `client`, `functions`, `ai`, `voice.speak`, `voice.transcribe`, `shell.notify`, `badge`, `menu`), sans les hooks React ni le micro. Elle répond en moins de 120 secondes (au-delà, une tâche de fond : section 11), ne tourne que pendant qu’Alfred est ouvert, et au-delà de 40 appels simultanés les suivants sont refusés.

### Fonction en script (bash, PowerShell, Python)

Déclarée avec `runtime` (`bash`, `pwsh` ou `python`), la fonction est un fichier `functions/<id>.sh`, `.ps1` ou `.py` qu’Alfred lance comme un processus, avec les droits de l’utilisateur. Elle s’appelle exactement comme une autre (`functions.call`, outil d’agent, webhook, planification) et garde ses schémas `input` et `output`.

- **Entrée** : le JSON de l’entrée sur stdin.
- **Sortie** : stdout. S’il contient du JSON, c’est la valeur rendue ; sinon, le texte sans ses blancs finaux ; vide, `null`. Au plus 1 Mo.
- **Erreur** : un code de sortie non nul. Le message est la fin de stderr (ou le code de sortie) ; stderr entier va au journal.
- **Cadre** : dossier courant = dossier du module ; environnement réduit (PATH, dossier de l’utilisateur, langue) plus `ALFRED_MODULE`, `ALFRED_FUNCTION`, `ALFRED_CALLER`, `ALFRED_SPACE`, et le pont du SDK (`ALFRED_SDK_URL`, `ALFRED_SDK_TOKEN`, ci-dessous). Jamais de secret : un service passe par `clients.request`. 120 secondes au plus, après quoi le script et tout ce qu’il a lancé sont arrêtés ; 40 appels simultanés au plus.
- **Pont du SDK** : `POST $ALFRED_SDK_URL/<méthode>` avec l’en-tête `Authorization: Bearer $ALFRED_SDK_TOKEN` et les paramètres en JSON (ceux de la méthode TypeScript, nommés : `{"sql": …, "params": […]}`). Réponse `{"ok": valeur}` (statut 200) ou `{"error": {"message": …}}` (400). Méthodes : `db.query`, `db.execute`, `files.save`, `files.list`, `files.get`, `files.read`, `files.readText`, `files.remove`, `documents.pdf`, `documents.csv`, `documents.xlsx`, `documents.docx`, `documents.pptx`, `documents.extractText`, `documents.ocr`, `vision.describe` (`id`), `vision.ask` (`id`, `question`), `vision.status`, `meetings.list`, `meetings.get` (`id`), `meetings.search` (`text`, `limit`), `meetings.recording`, `meetings.start` (`title`, `participants`, `people`), `meetings.stop`, `meetings.import` (`file`, `title`), `meetings.rename`, `meetings.remove`, `meetings.diarize`, `meetings.setParticipants` (`id`, `count`), `meetings.setPeople` (`id`, `people`), `meetings.nameSpeaker` (`id`, `speaker`, `name`, `remember`), `meetings.voices`, `meetings.audio` (`id`, `startMs`, `endMs`), `meetings.voiceSample` (`id`, `speaker`), `meetings.forgetVoice` (`voice`), `meetings.knownVoiceSample` (`voice`), `meetings.renameVoice` (`voice`, `name`), `meetings.setSummary` (`id`, `summary`), `meetings.export` (`id`, `format`), `meetings.models`, `meetings.watch` (`after`, `wait`), `search.query`, `semantic.search`, `semantic.status`, `ai.decide`, `history.list`, `history.revert`, `events.publish`, `memory.note` (`title`, `text`, `kind`, `people`, `project`, `raw`), `memory.addFile` (`name`, `text` ou `file`, `title`, `people`, `project`), `jobs.start`, `jobs.get`, `jobs.list`, `jobs.cancel`, `jobs.resume`, `automations.trigger` (`id`, `event`), `clients.request` (`client`, `path`…), `clients.instances`, `clients.clearCache`, `channels.open` (`name`), `channels.publish` (`channel`, `text` ou `data`), `channels.close`, `notify` (`title`, `description`, `tone`), `log` (`level`, `message`, `data`), `functions.call` (`function`, `input`). Mêmes règles que pour une fonction TypeScript du module (ses tables, ses fichiers, accords). Le jeton ne vaut que pendant cet appel du script.
- **Interpréteur** : pour `python`, celui de l’environnement du module s’il déclare des paquets (ci-dessous) ; sinon, cherché dans le PATH du shell de connexion. `bash` (sous Windows, Git Bash, jamais le bash de WSL) ; `pwsh` (sous Windows, à défaut `powershell.exe`, lancé avec `-NoProfile -ExecutionPolicy Bypass`) ; `python3`, puis `python` (sous Windows, à défaut `py -3`). Absent, l’appel échoue et `check` le signale.

```bash
# functions/saluer.sh
nom=$(python3 -c 'import json,sys; print(json.load(sys.stdin)["nom"])')
printf '{"message": "Bonjour %s"}\n' "$nom"
```

```powershell
# functions/doubler.ps1
$entree = [Console]::In.ReadToEnd() | ConvertFrom-Json
@{ double = $entree.valeur * 2 } | ConvertTo-Json -Compress
```

```python
# functions/somme.py
import json, sys
entree = json.load(sys.stdin)
if not entree.get("nombres"):
    sys.exit("Aucun nombre fourni.")  # message d’erreur, code 1
print(json.dumps({"somme": sum(entree["nombres"])}))
```

Une fonction Python passe par le SDK Python (`import alfred`, ci-dessous) plutôt que par le pont à la main.

```bash
# Le même pont en bash, avec curl.
alfred() { curl -s -X POST "$ALFRED_SDK_URL/$1" -H "Authorization: Bearer $ALFRED_SDK_TOKEN" -H 'Content-Type: application/json' -d "$2"; }
alfred db.query '{"sql":"SELECT count(*) AS n FROM compta_lignes"}'
```

#### Paquets Python d’un module

Un module déclare ses paquets dans `module.json` ; Alfred les installe avec [uv](https://docs.astral.sh/uv/) dans un environnement propre au module ; toutes ses fonctions `python` et son noyau (§ 19) tournent avec lui.

```json
{
  "id": "analyse",
  "name": "Analyse",
  "version": "0.1.0",
  "python": { "requirements": ["pandas>=2.2"], "version": "3.12" },
  "functions": [{ "id": "resumer", "description": "Total et moyenne par catégorie.", "runtime": "python" }]
}
```

```python
# functions/resumer.py : total et moyenne par catégorie, avec pandas.
import json, sys
import pandas as pd

entree = json.load(sys.stdin)  # {"lignes": [{"categorie": "Énergie", "montant": 120.5}, …]}
tableau = pd.DataFrame(entree["lignes"])
resume = tableau.groupby("categorie")["montant"].agg(["sum", "mean"]).reset_index()
print(resume.rename(columns={"sum": "total", "mean": "moyenne"}).to_json(orient="records", force_ascii=False))
```

- **`python.requirements`** : une spécification pip par ligne (`"pandas"`, `"pandas>=2.2"`, `"requests[socks]"`, `"numpy; python_version>='3.10'"`, `"paquet @ https://…"`). Pas d’option pip (`-e`, `-r`, `--index-url`), pas de chemin local, au plus 100 paquets.
- **`python.version`** (facultatif) : `"3.12"` ou `"3.12.4"`. uv la prend sur le poste, ou la télécharge. Sans version, l’environnement part du `python3` du PATH.
- **Où et quand** : `.alfred/python/<module>/` de l’espace (ignoré par git, jamais publié). Créé au premier appel d’une fonction Python du module ; refait quand `requirements` ou `version` changent ; deux appels en même temps attendent la même installation. Le premier appel peut prendre une minute ; ensuite, il est immédiat et marche hors ligne.
- **Noyau** : après un changement de `requirements`, un noyau déjà lancé garde les anciens paquets jusqu’à son prochain démarrage (`python.restart`, ou un fichier `.py` modifié) ; ses objets sont alors perdus.
- **Échecs** : uv absent, pas de réseau, certificat refusé, paquet introuvable ou incompatible : l’appel échoue avec un message qui dit quoi faire. L’appel suivant recommence l’installation ; il refait aussi un environnement abîmé (paquet effacé, Python changé). Journal complet : `.alfred/python/<module>.log`. `check` signale une déclaration invalide, un champ inconnu dans `python` et l’absence de uv.
- **Réseau d’entreprise** : uv lit sa configuration (`~/.config/uv/uv.toml`, variables `UV_*`). Alfred lui donne en plus les certificats du système, le proxy, et l’index de pip (`PIP_INDEX_URL`) quand uv n’en a pas.
- Un module sans `python` garde le `python3` du PATH : bibliothèque standard et `import alfred` seulement. `import alfred` marche aussi dans un environnement à paquets.

Sans `jq` ni Python, un script bash peut lire un champ simple avec `sed`. Sous Windows PowerShell 5.1, écrire d’abord `[Console]::InputEncoding = [Console]::OutputEncoding = [Text.Encoding]::UTF8` pour les accents.

### SDK Python : `import alfred`

Le code Python d’un module importe `alfred` sans rien installer : Alfred met le paquet sur le `PYTHONPATH` de chaque fonction en `runtime: "python"` (et du noyau Python du module). Bibliothèque standard seulement, Python 3.8 ou plus. Le code a les mêmes accès que le code TypeScript de son module, ni plus ni moins : ses tables, ses fichiers, ses comptes, ses accords. Tout appel est synchrone ; un échec lève `alfred.AlfredError` (`message` en français, `status`, `method`, `detail`).

| API | Ce qu’elle fait |
| --- | --- |
| `alfred.db.query(sql, params=[])` | Lignes de la base de l’espace, en dictionnaires. Tables du module seulement (`<module>_…`). |
| `alfred.db.execute(sql, params=[])` | Écriture ; rend `{"changes", "lastInsertId"}`. |
| `alfred.client("jira", instance=None)` | Compte d’un service déclaré dans `uses.clients` de la fonction. `.get(path, query)`, `.post(path, body)`, `.put`, `.patch`, `.delete`, `.request(method, path, query=, headers=, body=, form=, multipart=, file=, response_type=, cache=, sealed=)` rendent un `alfred.Response` (`status`, `ok`, `headers`, `body`, `raise_for_status()`). Aussi `.fetch(path, query)` (les octets d’un petit binaire, 5 Mo au plus ; `Response.content` rend aussi les octets d’une réponse `response_type="base64"`), `.download(path, name=, temporary=, max_size=)` (section 6, « Fichiers, flux et WebSocket »), `.download_to(path, cible, max_size=)` (télécharge vers un chemin du disque par un fichier temporaire ; rend `{status, ok, headers, path, size, sha256}`, `path` à `None` en échec), `.stream(path)`, `.instances()`, `.params()`, `.clear_cache()`. Alfred ajoute l’authentification : le code ne voit jamais le secret. Un script ne joint jamais le réseau lui-même (`urllib`, `requests`, `curl`) : `check` le refuse. |
| `alfred.secrets` | `is_ref(valeur)`, `PREFIX`. Un champ secret arrive en référence opaque ; `reveal` et `write_env_file` lèvent toujours une erreur : c’est la page qui les appelle. |
| `alfred.files` | `save(name, text=… ou data=b"…", mime=)`, `list(prefix, limit)`, `get(id)`, `read(id)` (octets), `read_text(id)`, `remove(id)`. |
| `alfred.notify(title, description=None, tone="info")` | Notification dans Alfred (et au système quand Alfred est en arrière-plan). `tone` : `info`, `success`, `warning`, `error`. |
| `alfred.events.publish(event, payload, occurrence=None)` | Événement du module (section 13). |
| `alfred.channels.open(name=None)` | Canal de progression vers la page : `canal.publish({...})` ou `canal.publish("texte")`, `canal.close()` (ou `with`). Avec `name`, l’identifiant est connu d’avance : `"<module>:<name>"`. La page le lit avec `useChannel("<module>:<name>")`, même avant son ouverture ; chaque événement `data` porte le texte publié (du JSON pour un dictionnaire). `publish` rend `False` quand plus personne ne lit. |
| `alfred.log(msg, **données)`, `alfred.log.info`, `.warning`, `.error` | Ligne au journal de l’espace (page Activité, type « Message ») et sur stderr. Le jeton du pont en est effacé ; n’y mets pas de secret. |
| `alfred.functions.call(nom, input)`, `alfred.jobs.start/get/list/cancel` | Autres fonctions et tâches de fond du module. |
| `alfred.automations.trigger(id, data=None)` | Lance une automatisation de l’utilisateur qui se déclenche « par un script » (validée et active) et rend la sortie de sa fonction. |
| `alfred.call("méthode", **paramètres)` | Toute autre méthode du pont (liste ci-dessus). |
| `alfred.module`, `alfred.examples` | Le module appelant ; vrai en mode données d’exemple. |

Exemple : une fonction Python qui lit des tickets Jira et les écrit dans la base du module. `module.json` déclare la fonction avec `"runtime": "python"` et `"uses": { "clients": ["jira"] }` ; la migration crée `suivi_tickets (cle TEXT PRIMARY KEY, titre TEXT, etat TEXT)`.

```python
# functions/synchroniser.py
import json, sys
import alfred

entree = json.load(sys.stdin)
jira = alfred.client("jira")
reponse = jira.get("/rest/api/3/search", {"jql": entree.get("jql", "assignee = currentUser()"), "maxResults": 100})
reponse.raise_for_status()
tickets = reponse.body["issues"]

with alfred.channels.open("synchro") as canal:  # la page lit useChannel("suivi:synchro")
    for rang, ticket in enumerate(tickets, start=1):
        alfred.db.execute(
            "INSERT INTO suivi_tickets (cle, titre, etat) VALUES (?, ?, ?) "
            "ON CONFLICT (cle) DO UPDATE SET titre = excluded.titre, etat = excluded.etat",
            [ticket["key"], ticket["fields"]["summary"], ticket["fields"]["status"]["name"]],
        )
        canal.publish({"fait": rang, "total": len(tickets)})

alfred.log.info("Synchronisation Jira finie", tickets=len(tickets))
alfred.notify("Tickets à jour", f"{len(tickets)} tickets lus dans Jira.", tone="success")
print(json.dumps({"tickets": len(tickets)}))
```

Une erreur non rattrapée (`AlfredError` comprise) termine le script avec un code non nul : son message devient l’erreur de la fonction. Pour un cas attendu, rattrape-la : `except alfred.AlfredError as erreur: sys.exit(erreur.message)`.

**Sécurité du pont.** Le pont n’écoute que sur 127.0.0.1. Chaque processus reçoit son propre jeton (`ALFRED_SDK_TOKEN`), lié à un seul module et qui cesse de valoir à la fin du processus ; une demande sans jeton, avec un jeton expiré, avec le jeton d’un autre module (`X-Alfred-Module`) ou venue d’un navigateur (en-tête `Origin`) est refusée. N’écris jamais le jeton ni l’environnement dans un fichier, la sortie ou le journal.

## 3. Charger des données : `useAsync`, `useAlfredState` et les gabarits

Ordre de priorité de chaque choix (`AGENTS.md`) : (1) l’interface s’affiche tout de suite ; (2) la donnée affichée est juste, ou son âge est visible ; (3) les appels au service sont les plus légers possible. Une donnée d’un service vient donc d’un état partagé (`useAlfredState`) ; `useAsync` sert à la base du module, aux fichiers et à la recherche.

Une page lit sa base avec `useAsync` et passe le résultat au gabarit de `socle-ui` (`ListPage`, `Drawer`, `Page`), qui affiche chargement, erreur et absence :

```tsx
import { Pencil, Plus } from "lucide-react";
import { db, notifyActionError, useAsync } from "@alfred/sdk";
import { ListPage, useOpenForm } from "socle-ui";

interface Note {
  id: string;
  texte: string;
  creee: string;
}

export default function NotesPage() {
  const notes = useAsync(
    () => db.query<Note>("SELECT CAST(id AS TEXT) AS id, texte, creee FROM carnet_notes ORDER BY id DESC LIMIT 200"),
    [],
  );
  const openForm = useOpenForm();
  const saisir = (note?: Note) =>
    openForm({
      title: note ? "Modifier la note" : "Nouvelle note",
      fields: [{ type: "textarea", name: "texte", label: "Texte", isRequired: true }],
      initialValues: note,
      submitLabel: note ? "Enregistrer" : "Créer",
      onSubmit: async (v) => {
        await (note
          ? db.execute("UPDATE carnet_notes SET texte = ? WHERE id = ?", [v.texte as string, note.id])
          : db.execute("INSERT INTO carnet_notes (texte) VALUES (?)", [v.texte as string]));
        notes.reload();
      },
    });
  return (
    <ListPage
      title="Notes"
      rows={notes.data}
      columns={[
        { id: "texte", label: "Note" },
        { id: "creee", label: "Créée", type: "relative" },
      ]}
      empty={{ title: "Aucune note", description: "Les notes ajoutées ici restent dans l’espace." }}
      search={{ label: "les notes" }}
      actions={[{ id: "nouvelle", label: "Nouvelle note", icon: <Plus size={16} />, primary: true, onPress: () => saisir() }]}
      rowActions={(note) => [{ id: "modifier", label: "Modifier", icon: <Pencil size={16} />, onPress: () => saisir(note) }]}
      isLoading={notes.refreshing}
      hasError={Boolean(notes.error)}
      onRetry={notes.reload}
      onActionError={notifyActionError}
    />
  );
}
```

```ts
function useAsync<Data>(load: () => Promise<Data>, deps: ReadonlyArray<unknown>): {
  data: Data | undefined;
  error: Error | undefined;   // dernier chargement en échec ; `data` garde les données précédentes
  loading: boolean;           // rien à montrer : premier chargement, ou `deps` changées
  refreshing: boolean;        // chargement en cours, relecture en arrière-plan comprise
  reload: () => void;
};
```

`load` s’exécute au montage, à chaque changement de `deps` et à chaque `reload()`. `data` reste `undefined` jusqu’au premier succès, puis garde sa valeur pendant un rechargement. Une relecture des mêmes données (`reload()`, `announceChange()`, données changées ailleurs) se fait en arrière-plan : `loading` reste faux, la page reste affichée, sans écran de chargement. Une page quittée reste ouverte en arrière-plan : y revenir la montre telle qu’on l’a laissée, sans rien relire. Trois états à couvrir : erreur, premier chargement, données (liste vide comprise). Après une écriture, appelle `reload()`. `useAsync` se relance aussi seul quand l’autre cadre de la page appelle `announceChange()`, et quand les données du module changent ailleurs. Exemples complets : DESIGN.md, section 14.

### L’interface d’abord (règle obligatoire)

**Une page ne remplace jamais toute son interface par un chargement.** Sa barre d’outils, ses actions, ses filtres, ses onglets et ses titres s’affichent tout de suite. Seul le bloc qui attend une donnée montre son attente, et seulement s’il n’a encore **aucune** valeur. `check` refuse :

- un retour anticipé pendant un chargement : `if (tickets.loading) return <Page state="loading" />`, `if (!data) return <Skeleton />`, `if (loading) return null` ;
- un retour conditionnel sur un chargement : `return loading ? <Spinner /> : <ListPage … />` ;
- une erreur cachée dès qu’une donnée est là : `hasError={Boolean(x.error) && !x.data}` (la donnée gardée n’est plus juste : son bloc doit le dire) ;
- `<Page state="loading">` (tous les blocs deviennent des squelettes, titres compris) : l’état va sur chaque `PageSection` ;
- un `state` tiré d’une relecture (`state={x.refreshing ? "loading" : …}`) ;
- une fonction lancée au montage : `useEffect(() => { functions.call("relever-support") }, [])` ou `useAsync(() => functions.call(…), [])`, même par une fonction de `lib/`. Une donnée à montrer est un état ; une écriture est un geste (`onPress` d’une `Action`) ; une tâche qui tourne seule est une planification ou une automatisation.

Ces règles suivent les fichiers que la page importe du module (`../lib/…`), comme le refus d’une lecture par `functions.call`.

Où va chaque champ :

| Champ | Sens | Où le passer |
|---|---|---|
| `data` | la valeur, ou la dernière connue | `rows` de `ListPage`, contenu des blocs : toujours rendu |
| `loading` | aucune valeur encore, jamais | `state="loading"` de la `PageSection` qui montre cette donnée ; `DetailPage` d’un élément jamais vu |
| `refreshing` | une lecture tourne, `data` reste à l’écran | `isLoading` de `ListPage`, `Table`, `List` ou `Drawer` : squelettes sans données, **barre fine de 2 px** avec données (socle-ui D-084) ; `isRefreshing` de `PageSection`, `Page` ou `DetailPage` (D-426) |
| `error` | la dernière lecture a échoué | `hasError={Boolean(x.error)}` et `updatedAt={x.checkedAt}` : `ListPage` (ou `Table`, `List`) garde ses lignes et dit « Résultats non mis à jour … Dernière mise à jour il y a 12 minutes. » (socle-ui D-434) (jamais `&& !x.data`, que `check` refuse) ; `state="error"` d’une `PageSection` seulement sans `data`, sinon l’âge en `footer` |
| `checkedAt` | dernière lecture réussie (`useAlfredState`) | l’âge des données : `updatedAt` de `ListPage`, `Table`, `List` (dit en cas d’échec, D-434) ; `footer` de la `Page` (« mis à jour il y a 30 s »), ou de la `PageSection` gardée après un échec, avec `<FormattedValue type="relative" value={x.checkedAt} />` |

**Indicateur de mise à jour.** Une relecture se voit dans le bloc qui la subit, jamais en bandeau ni dans la barre du haut (D-253) : la barre fine de `ListPage`, `Table`, `List` et `Drawer` (`isLoading={x.refreshing}`), et l’attente du bouton « Actualiser » (`onPress: tickets.refresh` : la promesse court jusqu’à la fin de la lecture, socle-ui D-116). `PageSection`, `Page` et `DetailPage` ont la même barre : `isRefreshing={x.refreshing}` (socle-ui 1.27.0, D-426).

```tsx
// Refusé : toute la page attend.
if (meteo.loading) return <Page state="loading" />;

// Écrit : la page et ses titres tout de suite ; seul le bloc sans valeur attend.
<Page actions={[{ id: "actualiser", label: "Actualiser", icon: <RefreshCw size={16} />, onPress: meteo.refresh }]}>
  <PageSection title="Ciel" state={meteo.error && !meteo.data ? "error" : meteo.loading ? "loading" : "ready"} onRetry={meteo.refresh}
    footer={meteo.error && meteo.data ? <Text size="meta" tone="warning">Non relu depuis <FormattedValue type="relative" value={meteo.checkedAt} /></Text> : undefined}>
    …
  </PageSection>
</Page>
```

### Les données d’un service : les états partagés

**Règle obligatoire : une page s’abonne à un état, elle n’appelle pas une fonction pour afficher une donnée.** L’état est la seule source de vérité : l’interface le suit, et un changement met à jour toutes les pages au même moment. Toute lecture d’un service alimente un état nommé. `check` refuse une page qui lit une fonction de lecture par `functions.call` (`sharedReads`), et une lecture d’un service qui n’alimente aucun état.

**Le contrat, déclaré par le module qui détient le client** (`module.json`) :

```json
{
  "entities": [
    { "id": "ticket", "key": "cle", "version": 1, "description": "Un ticket Jira.", "schema": { "type": "object", "properties": { "cle": { "type": "string" }, "titre": { "type": "string" }, "etat": { "type": "string" } } } }
  ],
  "states": [
    { "id": "mes-tickets", "entity": "ticket", "items": "issues", "description": "Les tickets qui me sont attribués.",
      "maxAge": 900, "refresh": { "function": "rafraichir-mes-tickets", "every": 300, "incremental": true } },
    { "id": "tickets-du-filtre", "entity": "ticket", "description": "Les tickets d’un filtre JQL.",
      "params": [{ "id": "jql", "description": "Filtre JQL des tickets", "example": "assignee = currentUser() AND resolution = Unresolved" }],
      "maxAge": 900, "refresh": { "function": "rafraichir-filtre", "every": 300, "incremental": true } },
    { "id": "ci", "maxAge": 60, "params": [{ "id": "job", "description": "Nom du job Jenkins", "example": "alfred-main" }], "description": "État d’un job Jenkins, par job.", "schema": { "type": "object" } }
  ]
}
```

- **Entité** (`entities`) : un type d’objet du service (ticket, mail, job CI), avec son champ identifiant (`key`, `id` par défaut), sa forme (`schema`) et la `version` du contrat (à monter quand la forme change de façon incompatible). Chaque objet est rangé **une seule fois**, sous sa clé d’entité (`jira/ticket` + `ALF-12`), dans la portée de son compte.
- **État** (`states`) : une donnée nommée (`jira/mes-tickets`, `jenkins/ci`). Un état de liste (`entity`) garde seulement les identifiants ; la page reçoit la liste avec ses objets. `items` : le champ de la liste quand la fonction rend un objet (`{ "issues": [...] }`). Sans `entity`, l’état garde sa valeur telle quelle.
- `client` (facultatif, sur une entité ou un état) : le besoin dont le compte entre dans la portée, quand le module en a plusieurs.
- `params` (facultatif) : les paramètres de l’état, **chacun décrit** : `{ "id": "jql", "description": "Filtre JQL des tickets", "example": "assignee = currentUser()" }`. Chaque jeu de valeurs est un état à part ; deux abonnés avec les mêmes paramètres (dans n’importe quel ordre) partagent le même état et un seul rafraîchissement. La description et l’exemple sont ce que lit un module consommateur pour savoir quoi passer : `check` refuse un paramètre sans description.
- `refresh` (facultatif) : la politique du **fournisseur**, voir plus bas.
- `maxAge` (obligatoire, en secondes, 10 au moins ; `check` refuse un état sans lui) : l’âge maximal d’une valeur, choisi selon le métier (des tickets Jira changent peu : 900 ; un job CI change vite : 60). Voir « La fraîcheur » plus bas.
- `version` (facultatif, sur un état) : à monter quand la forme de la valeur change ; une valeur gardée d’une autre version est oubliée et relue. `persist: false` : la valeur n’est jamais gardée sur le disque (donnée sensible).
- Le nom et la forme d’un état ou d’une entité sont **un contrat entre modules** : ne les change pas sans monter la `version`.

**L’alimentation : la sortie d’une lecture suffit.** Une fonction de lecture déclare (`declare_function`) ce qu’elle alimente :

- `state: "mes-tickets"` : sa sortie devient la valeur de l’état ; pour une liste d’entités, chaque objet met à jour son entité ;
- `entity: "ticket"` et `param: "cle"` : la lecture d’un seul objet (son identifiant dans l’entrée `cle`) met à jour l’entité, donc **chaque liste qui le montre**, quel que soit son module ;
- pour un état à paramètres, la fonction reçoit ces paramètres dans son entrée (`{ jql }`) : c’est eux qui choisissent l’état alimenté.

Une écriture dit ce qu’elle change : `entity` si elle rend l’objet modifié (l’entité se met à jour, rien d’autre ne se relit), ou `touches: ["mes-tickets"]` (seuls ces états se relisent ; `touches: []` : aucun). Sans l’un ni l’autre, elle ferait relire tous les états suivis du module à chaque appel : `check` le refuse dans un module qui déclare des états. Une écriture qui ne crée ou ne modifie qu’un brouillon, sans rien envoyer, porte `draft: true` avec `effect: "write"` : un agent qui a la permission `brouillon` l’appelle sans carte d’accord ; toute autre écriture attend l’accord. Un script, une fonction ou une page du module déclarant peut aussi publier : `states.publish("ci", { etat: "vert" }, { key: job })` (Python : `alfred.states.publish(...)`).

**Le fournisseur.** Le module qui déclare un état en est le fournisseur : c’est lui qui le tient à jour, avec le moins de requêtes. Il le dit par sa politique, `refresh` sur l’état :

- `function` : la fonction de lecture du module qui rafraîchit l’état. Elle reçoit les paramètres de l’état et `instance` (le compte).
- `every` : la période, en secondes (10 au moins). Choisis la plus longue qui suffit : 30 à 300 s pour un service, jamais moins sans raison.
- `incremental: true` : la fonction reçoit aussi `current` (la valeur courante) et `since` (fin de la dernière lecture réussie, en ms, `null` la première fois). Elle ne demande que ce qui a changé depuis (`updated >= since` pour Jira) et rend les changements : une liste d’objets, ou `{ "changed": [...], "removed": ["ALF-1"] }`. Alfred les fusionne : un objet nouveau va en tête, un objet modifié est mis à jour partout, un identifiant retiré sort de la liste. La première lecture (`since` nul) rend toute la liste.
- `mode` : `"subscribed"` (par défaut) tant qu’il y a un abonné ; `"always"` toujours, dès que le module est là (état sans paramètres seulement).

**La fraîcheur, plutôt qu’une période aveugle.** Chaque valeur est gardée sur le disque de l’espace (`.alfred/etats.sqlite`), avec l’heure de son dernier changement (`updatedAt`) et de sa dernière lecture réussie (`checkedAt`). À l’abonnement, à l’ouverture d’une page et au retour sur une page, Alfred relit l’état **seulement si sa valeur est plus vieille que son âge maximal** : `maxAge` de l’état, sinon `refresh.every`, sinon 10 minutes. Une valeur de 2 minutes s’affiche telle quelle, sans requête ; une valeur d’une demi-heure s’affiche aussi tout de suite, puis se relit en arrière-plan. L’utilisateur peut changer l’âge maximal de chaque état sur la page Activité ; la valeur du fournisseur reste le défaut. `refresh()` relit toujours, une seule fois pour tous les abonnés. Jamais gardé : une réponse scellée (référence de secret), un état `persist: false`. Oublié : une autre `version` de l’état ou de l’entité, un compte supprimé, un module retiré.

Le rafraîchissement tourne **dans le cœur d’Alfred**, même sans page affichée, tant qu’Alfred est ouvert : **un seul par état et par jeu de paramètres**, quel que soit le nombre d’abonnés. Il s’arrête quand le dernier abonné part. Garde-fous : période minimale, quatre lectures à la fois au plus, un écart entre deux départs, un recul progressif après un échec (période × 2, × 4… jusqu’à 30 minutes). L’heure du dernier passage et son erreur arrivent aux abonnés avec la valeur (`status` de `useAlfredState`) ; la page Activité montre ce qui tourne et l’âge maximal de chaque état. Alfred fermé, rien ne tourne ; au lancement suivant, la période reprend depuis la dernière lecture réussie. Un état sans `refresh` est lu à l’abonnement s’il est vide ou périmé, puis il change seulement quand quelqu’un le lit. `check` refuse un état à rafraîchissement sans sa fonction de lecture, une période ou un `maxAge` sous 10 s.

**Les abonnés** : une page (`useAlfredState`), une fonction ou un script (`states.subscribe`), une automatisation déclenchée par un état. Ils ne joignent jamais le service eux-mêmes pour ces données.

**La chaîne, du besoin à l’abonnement.** « Montre-moi mes tickets Jira non résolus » dans un tableau de bord :

1. `space_overview` liste `states` : pour chaque état, son fournisseur (`jira`), sa description (« Les tickets d’un filtre JQL. »), ses paramètres décrits (`jql` : « Filtre JQL des tickets »), son entité (`jira/ticket`), sa politique, et l’appel à écrire (`subscribe` : `useAlfredState("jira/tickets-du-filtre", { params: { jql: "…" } })`). Il liste aussi `entities`.
2. L’agent choisit l’état par sa description, et la valeur des paramètres d’après la description et l’exemple (ici une requête JQL : `assignee = currentUser() AND resolution = Unresolved`).
3. Le module consommateur déclare `requires: [{ "module": "jira" }]`, puis la page écrit l’appel. Aucun état ne convient : l’agent l’ajoute au module fournisseur (état, paramètres décrits, fonction, politique), jamais dans le consommateur.

**L’abonnement.**

```tsx
import { RefreshCw } from "lucide-react";
import { useAlfredState } from "@alfred/sdk";
import { ListPage } from "socle-ui";

interface Ticket { id: string; cle: string; titre: string }

// Module « sprint », avec `"requires": [{ "module": "jira" }]`.
export default function MesTickets() {
  const tickets = useAlfredState<Ticket[]>("jira/mes-tickets");
  return (
    <ListPage
      title="Mes tickets"
      rows={tickets.data}
      columns={[{ id: "cle", label: "Clé" }, { id: "titre", label: "Titre" }]}
      empty={{ title: "Aucun ticket" }}
      actions={[{ id: "actualiser", label: "Actualiser", icon: <RefreshCw size={16} />, onPress: tickets.refresh }]}
      isLoading={tickets.refreshing}
      hasError={Boolean(tickets.error)}
      onRetry={() => void tickets.refresh()}
    />
  );
}
```

Autres abonnements. Comme tout hook, ils s’écrivent en tête du composant, jamais en dehors :

```tsx
// Seulement le nombre de non-lus : la page ne se redessine que si ce nombre change.
const nonLus = useAlfredState<Mail[], number>("mail/boite-de-reception", {
  select: (boite) => boite.filter((mail) => !mail.lu).length,
});
// Un état à paramètres, un état à un seul paramètre, et un objet seul :
const filtre = useAlfredState<Ticket[]>("jira/tickets-du-filtre", { params: { jql } });
const ci = useAlfredState("jenkins/ci", { key: job });
const ticket = useAlfredState<Ticket>("jira/ticket", { key: "ALF-12" });
```

```ts
function useAlfredState<Value, Selected = Value>(
  name: string | null | undefined, // « etat » du module, « module/etat » d’une dépendance ; null : rien n’est suivi
  options?: {
    params?: Record<string, unknown>; // paramètres de l’état ; mêmes paramètres, même état
    key?: string | number;          // identifiant de l’entité, ou valeur du seul paramètre de l’état
    instance?: string;              // compte ; omis : celui de la page pour ce besoin, sinon celui par défaut
    select?: (value: Value) => Selected; // partie montrée : redessin seulement si elle change (comparaison structurelle)
  },
): {
  data: Selected | undefined;  // valeur courante, ou la dernière connue (gardée sur le disque) ; undefined si vide
  loading: boolean;            // aucune valeur encore, jamais : la toute première lecture est en cours
  refreshing: boolean;         // une lecture est en cours, `data` reste affichée (→ `isLoading` de ListPage)
  error: Error | undefined;    // la dernière lecture a échoué (la valeur précédente reste)
  updatedAt: Date | undefined; // dernier changement de la valeur
  checkedAt: Date | undefined; // dernière lecture réussie chez le service : l’âge de la valeur
  status: { lastRunAt?: Date; lastError?: string; nextAt?: Date; failures: number } | undefined; // dernier rafraîchissement
  refresh: () => Promise<void>; // relit maintenant, une fois pour toutes les pages abonnées ; résolue à la fin de la lecture
};
states.get(name, { params?, key?, instance? }): Promise<{ value, empty, updatedAt, refresh }>; // une fois
states.subscribe(name, { params?, key?, instance?, seconds? }): Promise<{ id, key }>; // fonction, script : pour un temps
states.unsubscribe(id): Promise<{ removed }>;
states.publish(name, value, { params?, key?, instance? }): Promise<{ changed: number }>; // module déclarant seulement
```

Ce qu’Alfred fait :

- La page reçoit la valeur courante tout de suite, même après un redémarrage d’Alfred (la dernière connue, gardée sur le disque), puis chaque changement, d’où qu’il vienne : une autre page, une action, une automatisation, une autre fenêtre. Aucune requête ne part pour cela ; une valeur périmée se relit en arrière-plan.
- Le fournisseur tient l’état à jour (sa politique), une seule fois pour tous les abonnés ; un état sans politique est lu à l’abonnement s’il est vide ou plus vieux que son âge maximal.
- **Sans lecture, un état ne change pas.** Sans politique de rafraîchissement, il change quand quelqu’un le lit (`refresh`, une action, une automatisation, un webhook du service). Les fenêtres ne relisent jamais elles-mêmes.
- Comptes séparés, données d’exemple séparées. Un module voit les états de son module et de ses dépendances (`requires`) seulement ; seul le module déclarant les publie.
- Une fonction (TypeScript, Python, bash, PowerShell) s’abonne par le bus d’événements : `events.subscribes` avec `"event": "jira/etat.mes-tickets"` (ou `"jira/entite.ticket"`) ; elle reçoit `{ state, params, instance, examples }` et lit la valeur avec `states.get`. Pour que le fournisseur rafraîchisse l’état pendant ce temps (sans page ouverte), elle s’y abonne : `states.subscribe("jira/tickets-du-filtre", { params: { jql }, seconds: 3600 })` (Python : `alfred.states.subscribe(...)`). Une automatisation peut aussi partir quand un état change : déclencheur `{ "kind": "state", "state": "jira/tickets-du-filtre", "params": { "jql": "…" } }` ; active, elle compte comme abonnée.

Règles :

- **Un module de service est fournisseur** : il déclare ses états, leurs paramètres et une politique de rafraîchissement optimisée (incrémentale dès que le service sait filtrer par date de modification ; la période la plus longue qui suffit). Un module consommateur s’abonne seulement, par `requires` : il n’écrit pas sa propre lecture.
- Une liste et le détail d’un objet partagent l’entité : déclare `entity` sur la lecture du détail, avec `param`.
- `useAsync` reste pour ce qui n’est pas un service : `db.query`, `files`, `search`, `history`.
- Ouvrir un canal (journal, console) est une action : la fonction est déclarée `effect: "write"`, et la page l’appelle avec `functions.call`.

## 4. Base de données : `db`

```ts
type SqlValue = string | number | boolean | null;
db.query<Row = Record<string, SqlValue>>(sql: string, params?: SqlValue[]): Promise<Row[]>;
db.execute(sql: string, params?: SqlValue[]): Promise<{ changes: number; lastInsertId: number }>;
```

- `query` lit ; `execute` écrit (`INSERT`, `UPDATE`, `DELETE`). Une écriture passée à `query` est refusée (« utiliser `db.execute` »).
- Une instruction par appel, paramètres positionnels (`?` ou `?1`, `?2`…). Ne colle jamais une valeur dans le texte SQL.
- Un booléen devient `0` ou `1`, un `BLOB` revient en base64. Plus de 5 000 lignes lues : erreur ; filtre ou ajoute `LIMIT`.
- Seules les tables du module sont accessibles (sinon « Requête refusée… ») : leur nom commence par l’identifiant du module, tirets remplacés par des soulignés, suivi de `_`. Un module `x-ajouts` lit aussi celles de `x` (et pas celles d’un autre module `x-…`), sans y écrire ; l’écran d’installation l’annonce comme un accès. Les clés étrangères sont actives, et ne visent que des tables du module. Le catalogue (`sqlite_master`) n’est pas lisible : la structure se lit avec `db_schema`.
- Ni `CREATE`, `ALTER`, `DROP`, `PRAGMA`, `ATTACH` ni vue hors migration. Chaque appel est indépendant : aucune transaction ne couvre deux appels.

Sauvegardes : la base et les fichiers des modules sont hors de l’historique git. Alfred les copie chaque jour et juste avant d’appliquer une migration d’un module qui a déjà des tables ; l’utilisateur restaure tout l’espace ou un seul module, et exporte ou importe les données d’un module (JSON), dans Réglages › Sauvegardes et sur la page du module. Une migration qui transforme des données n’a donc pas besoin de garder elle-même une copie des anciennes tables.

Migrations (`modules/<module>/migrations/NNNN_nom.sql`) : appliquées dans l’ordre des noms, dès qu’elles apparaissent et à chaque `check`. Un fichier est une transaction ouverte et close par Alfred : `BEGIN`, `COMMIT` ou `ROLLBACK` y sont refusés. Une clé étrangère vers la table d’un autre module est refusée. Une erreur annule le fichier et bloque les suivants du module. Un fichier appliqué ne repasse jamais.

```sql
CREATE TABLE carnet_notes (
  id INTEGER PRIMARY KEY,
  texte TEXT NOT NULL,
  cree_le TEXT NOT NULL DEFAULT (datetime('now'))
);
CREATE INDEX carnet_notes_cree_le ON carnet_notes (cree_le);
```

## 5. Fonctions : `functions.call`

```ts
functions.call<Output = unknown>(reference: string, input?: unknown): Promise<Output>;
```

`reference` vaut `"fonction"` dans le même module, `"module/fonction"` sinon. La première fois qu’une page appelle la fonction d’un autre module, l’utilisateur doit l’accepter, sauf si ce module figure dans `requires` du `module.json` (`donnees.md`) : la fonction d’une dépendance est accordée d’office. Rejets possibles : fonction non déclarée ou « pas encore écrite », accès refusé, pas de réponse en 120 s, exception levée par la fonction (son message).

`functions/compter.ts`, puis son appel depuis une page du module :

```ts
import { db } from "@alfred/sdk";

export default async function (input: { depuis?: string }) {
  const lignes = await db.query<{ total: number }>("SELECT count(*) AS total FROM carnet_notes WHERE cree_le >= ?", [
    input.depuis ?? "1970-01-01",
  ]);
  return { total: lignes[0]?.total ?? 0 };
}
```

```tsx
import { functions, shell } from "@alfred/sdk";

export async function compter() {
  try {
    const { total } = await functions.call<{ total: number }>("compter", { depuis: "2026-01-01" });
    void shell.notify({ title: `${total} notes depuis janvier`, tone: "info" });
  } catch (error) {
    void shell.notify({ title: "Le comptage a échoué", description: (error as Error).message, tone: "error" });
  }
}
```

### Passer par le connecteur d’un service

Une page ou une fonction qui a besoin d’un service externe appelle les fonctions du **connecteur** de ce service (le module qui détient son client, déclaré dans `requires` s’il en est un autre), jamais `client()` directement. **Une page ne peut pas appeler un client** : Alfred refuse la requête, même accordée, et `check` signale l’import de `client` dans une page. Le connecteur renvoie des données déjà mises en forme (`{ tickets: [{ cle, titre, statut }] }`), décrites par son schéma `output` : la page n’a pas à connaître l’API.

```tsx
import { useAlfredState } from "@alfred/sdk";

// Module « sprint », avec `"requires": [{ "module": "jira" }]` : il s’abonne à l’état que le connecteur alimente
// (section 3, « Les données d’un service »).
const tickets = useAlfredState<Ticket[]>("jira/mes-tickets");
```

Seules les fonctions du connecteur écrivent `client("jira")`. Un module qui utilise plusieurs services déclare plusieurs clients dans `clients`, chacun avec ses fonctions. **Une fonction, une responsabilité** : chacune touche un seul service et y fait une seule opération (`lister-tickets`, `lire-ticket`, `commenter-ticket`), et son entrée en porte les données (`projet`, `ticket`, `texte`). Jamais de fonction relais qui reçoit un chemin, une méthode ou une adresse et transmet n’importe quel appel (`requete({ path, method })`) : `check` la signale. Une opération qui manque (commenter, changer d’état) s’ajoute au connecteur, avec `effect`, ses tests (`fonction.md`, « Tests d’une fonction ») et ses données d’exemple, puis la page l’appelle.

**Données d’exemple.** Chaque fonction du connecteur déclare, dès son écriture, deux ou trois `examples` (`name`, `input`, `output`) : des sorties réalistes, au format exact du service, cohérentes d’une fonction à l’autre (mêmes identifiants, pour qu’une liste et son détail s’enchaînent). Quand l’utilisateur règle le module en mode « données d’exemple » (page d’attente ou fiche du module), `functions.call` vers une fonction de connecteur rend l’exemple dont l’`input` correspond le mieux à l’appel (entrée identique, sinon le plus de champs fournis égaux, sinon le premier), sans lancer la fonction ; sans exemple, la promesse est rejetée (« Cette fonction n’a pas encore de données d’exemple »). La page n’a rien à faire de particulier : elle reçoit la même forme de données. Une fonction sans service s’exécute normalement, et ses propres appels de fonctions restent en mode exemple ; `client(id)` y est rejeté (aucune requête ne part vers un service), dépendances comprises. `db` reste réelle : ce que la page enregistre dans la base du module y reste. Une fonction en script reçoit `ALFRED_EXAMPLES=1` dans ce mode. Détails : `fonction.md`, « Données d’exemple ».

Appelée par un webhook, une fonction reçoit `{ method, query, headers, body }` (corps JSON décodé, sinon texte ; en-têtes d’authentification retirés). Sa valeur de retour part en JSON à l’émetteur si elle arrive en moins de 25 secondes ; sinon l’émetteur reçoit `202` et la fonction continue. Planifiée, elle reçoit le `input` de sa planification ; à intervalle (`everyMinutes` ou `everySeconds`), elle peut rendre `{ nextInSeconds: n }` (de 5 secondes à un jour) pour fixer son prochain passage, une fois : 3 secondes pendant une exécution suivie, plusieurs minutes au repos. Sans ce champ, l’intervalle déclaré reprend. Webhooks et planifications se déclarent avec les outils `declare_webhook` et `declare_schedule` (`fonction.md`).

## 6. Clients : `client(id)`

`client()` s’écrit **uniquement dans les fonctions** du module connecteur du service (voir § 5) : une requête venue d’une page ou d’un panneau est refusée. Les pages, et les autres modules, s’abonnent aux états que ces fonctions alimentent (`useAlfredState`, section 3). Deux `GET` ou `HEAD` identiques en cours n’en font qu’un, quelles que soient les fonctions qui les demandent. Une écriture fait relire les états qu’elle déclare changer (`touches`, section 3). Déclare toujours `effect` : `check` refuse une fonction de connecteur sans lui.

```ts
client(id: string, options?: { instance?: string }): {
  request<Body>(options: ClientRequest): Promise<ClientResponse<Body>>;
  get<Body>(path: string, query?: Record<string, string | number | boolean>, options?: { cache?: number }): Promise<ClientResponse<Body>>;
  post<Body>(path: string, body?: unknown): Promise<ClientResponse<Body>>;
  put<Body>(path: string, body?: unknown): Promise<ClientResponse<Body>>;
  patch<Body>(path: string, body?: unknown): Promise<ClientResponse<Body>>;
  delete<Body>(path: string): Promise<ClientResponse<Body>>;
  download(path: string, options?: ClientTransferRequest & { name?: string }): Promise<ClientDownload>;
  stream(path: string, options?: ClientTransferRequest & { format?: "auto" | "lines" | "sse" | "docker" | "raw" }): Promise<ClientChannel>;
  socket(path: string, options?: { query?: ClientRequest["query"]; headers?: Record<string, string> }): Promise<ClientChannel>;
  instances(): Promise<{ id: string; label: string; default: boolean }[]>;
  params(): Promise<{ instance: string; params: Record<string, string> }>;
  clearCache(): Promise<{ cleared: number }>;
};
interface ClientRequest {
  method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD";
  path: string;
  query?: Record<string, string | number | boolean>;
  headers?: Record<string, string>;
  body?: unknown;                         // un seul de body, form, multipart et file
  form?: Record<string, string | number | boolean>;
  multipart?: Array<{ name: string; value: string | number | boolean } | { name: string; file: string; filename?: string; mime?: string }>;
  file?: string;                          // identifiant d’un fichier du module, envoyé tel quel
  responseType?: "auto" | "text" | "base64";
  cache?: number; // secondes : voir « Cache des lectures »
  sealed?: boolean; // remplacer les références de secret du corps : voir « Secrets scellés »
}
interface ClientResponse<Body> { status: number; ok: boolean; headers: Record<string, string>; body: Body; cached?: boolean; cacheAge?: number }
```

Alfred exécute la requête et ajoute l’authentification : la page ne voit jamais le secret. `path` commence par `/` et reste sous l’adresse de base (ni adresse complète, ni `//`, `..` ou `@`). Un `body` objet part en JSON, une chaîne telle quelle. `Authorization`, `Cookie`, `Host`, `Range`, `If-Range` et l’en-tête de la clé sont fixés par Alfred. `body` est décodé si la réponse est du JSON, sinon c’est le texte (`responseType` pour un binaire, voir « Fichiers, flux et WebSocket ») ; 20 Mo et 60 secondes au plus.

**Un statut HTTP d’erreur ne rejette pas la promesse** : teste `ok` ou `status`. Le rejet signifie que la requête n’a pas abouti : client inconnu ou à valider, secret manquant, accès refusé, chemin refusé, erreur réseau. La première requête d’une page vers un client (et, séparément, de son panneau, ou des fonctions d’un module) demande l’accord de l’utilisateur.

**Cache des lectures** : `cache: 300` (secondes, un jour au plus) sur un `GET` ou un `HEAD` fait garder la réponse réussie (statut 2xx) et la resservir sans rappeler le service, avec `cached: true` et `cacheAge`. Pour tout le module, donne `cache` au besoin dans `module.json` (`"clients": [{ "id": "jira", "label": "Jira", "cache": 300 }]`) ; la requête peut le changer (`cache: 0` pour relire). Le cache est propre au module et à la requête exacte (chemin, paramètres, en-têtes, instance) ; une modification du client le rend caduc ; `clearCache()` l’oublie après une écriture. Réserve-le aux lectures qui changent peu (projets, profils, référentiels) pour ménager les quotas du service, jamais à une donnée que l’utilisateur attend à jour. Ce cache, durable et propre au module, est distinct des états partagés (`useAlfredState`, section 3), la donnée que les pages montrent.

Un client peut avoir **plusieurs instances** : plusieurs comptes ou installations du même service (deux sites Jira, deux boîtes mail), chacune avec son adresse, sa méthode d’authentification et son secret. `client("jira", { instance: "acme" })` appelle l’instance `acme` ; sans `instance`, c’est l’instance par défaut (la première). `client("jira").instances()` liste les instances (identifiant, nom, `default`) pour proposer un choix à l’utilisateur : ni adresse ni secret. L’accord de l’utilisateur vaut pour le client et toutes ses instances. Rejet si l’instance nommée n’existe pas, ou si le client n’en a aucune.

Le menu appartient à l’utilisateur : il fait ses pages et leurs onglets à partir des pages déclarées par le module (les modèles), et choisit pour chacun le compte de chaque besoin (`page.md`, « Modèles de pages et pages de l’utilisateur »). Le même fichier de page sert à toutes ses copies. La page lit ses comptes dans `usePageContext()` : `accounts` (`{ jira: "acme" }`, un compte par besoin) et `instance` (le compte du besoin qu’elle suit par `perInstance`, ou son seul compte), et les passe aux fonctions dans leur `input` (`functions.call("commenter-ticket", { instance, cle, texte })`) ; la fonction appelle `client(id, { instance: input.instance })`. Une fonction appelée par la page vise aussi d’office les comptes de la page : `client("jira")`, sans instance, y appelle le compte choisi pour `jira` (puis, à défaut, celui par défaut) ; pour une fonction d’un module dont la page dépend, le compte choisi pour `dépendance/besoin`. Le compte d’un autre service du même type, que l’utilisateur a repris pour la page, s’écrit `client/instance` (« bitbucket/equipe ») : passe-le tel quel, `client(id, { instance })` l’accepte et joint ce service-là. Une fonction en script (bash, PowerShell, Python) ne reçoit que son `input`. Une page ne suppose pas qu’une autre page du module existe pour le même compte. Elle peut lister les instances (`client(id).instances()`, ni adresse ni secret) pour proposer un choix.

`client("crm/hubspot")` désigne le client du besoin `hubspot` déclaré par le module `crm`, dont ce module dépend (`requires`) : il suit la liaison choisie pour `crm`, sans besoin à déclarer ni accord à demander. Rejet si le module ne dépend pas de `crm`, ou si `crm` ne déclare pas ce besoin.

```tsx
// functions/lister-tickets.ts : une opération, une fonction.
import { client } from "@alfred/sdk";

export default async function listerTickets({ projet, instance }: { projet: string; instance?: string }) {
  const reponse = await client("jira", { instance }).get<{ issues: { key: string }[] }>("/rest/api/3/search", {
    jql: `project = ${projet} AND statusCategory != Done`,
    maxResults: 50,
  });
  if (!reponse.ok) throw new Error(`Jira a répondu ${reponse.status}.`);
  return { tickets: reponse.body.issues.map((issue) => ({ cle: issue.key })) };
}
```

Un client se déclare avec l’outil `declare_client`, qui écrit `clients/jira.json` sans aucun secret. Pour un service à une seule adresse, son argument `client` a la forme du fichier :

```json
{
  "id": "jira",
  "label": "Jira",
  "baseUrl": "https://exemple.atlassian.net",
  "auth": { "type": "basic" },
  "headers": { "Accept": "application/json" },
  "testPath": "/rest/api/3/myself"
}
```

- `baseUrl` : `https://` (`http://` admis vers `localhost` et `127.0.0.1`), sans identifiants, paramètres ni ancre ; son chemin préfixe toutes les requêtes.
- `auth.type` : `none` ; `bearer` ; `basic` ; `apiKey` avec `header` (et `prefix` facultatif) **ou** `queryParam` ; `oauth2` avec `authorizationUrl`, `tokenUrl`, `scopes` ; `clientCredentials` avec `tokenUrl`, `scopes` ; `session` avec `login` et `apply` (identifiant et mot de passe échangés par Alfred contre un jeton, voir plus bas) ; `secretUrl` (toute l’adresse est secrète).
- `auth.secret` : l’entrée du coffre renvoyée par `vault_store` ; omis, `declare_client` garde celle déjà reliée. `headers` : en-têtes fixes, jamais d’authentification.
- `testPath` : chemin que lit le bouton Tester des Réglages (`GET`), pour chaque instance. Choisis une lecture légère qui demande l’authentification (`/me`, `/labels`…) : beaucoup d’API n’ont rien à la racine, qui est lue sans lui.
- `redirectHosts` : hôtes vers lesquels Alfred suit une redirection du service (`"media.exemple.com"`, ou `"*.cdn.exemple.com"` pour tous ses sous-domaines). Sans lui, seule une redirection vers la même origine est suivie ; une autre revient telle quelle (`status` 302, `headers.location`). La redirection n’est suivie que pour une lecture (`GET`, `HEAD`), en HTTPS, et la requête suivante part **nue** : ni authentification, ni en-têtes du client ou de la fonction. Une adresse qui contient le secret n’est jamais suivie. Exemple : un flux de podcast dont le son passe par un CDN (`"redirectHosts": ["*.acast.com"]`). Les hôtes font partie de ce que l’utilisateur valide.

Pour un service à plusieurs instances, `methods` remplace `auth` : la liste des façons de s’authentifier, et `instances` les comptes (adresse libre, méthode, entrée du coffre). `declare_client` crée ou met à jour les instances qu’il reçoit et garde les autres ; l’utilisateur peut aussi en ajouter dans Réglages › Comptes.

```json
{
  "id": "jira",
  "label": "Jira",
  "methods": [
    { "id": "cloud", "label": "Jira Cloud (jeton d’API)", "type": "basic" },
    { "id": "pat", "label": "Data Center (jeton personnel)", "type": "bearer" },
    { "id": "oauth", "label": "OAuth", "type": "oauth2", "authorizationUrl": "{url}/rest/oauth2/latest/authorize", "tokenUrl": "{url}/rest/oauth2/latest/token", "scopes": ["WRITE"] }
  ],
  "instances": [
    { "id": "acme", "label": "Acme", "url": "https://acme.atlassian.net", "method": "cloud", "secret": "jira-acme" },
    { "id": "interne", "label": "Interne", "url": "https://jira.interne.exemple", "method": "pat", "secret": "jira-interne" }
  ],
  "headers": { "Accept": "application/json" }
}
```

- `methods[].id` et `label` : identifiant et nom montré à l’utilisateur ; les autres champs sont ceux de `auth`, sans `secret`. `{url}` au début de `authorizationUrl` ou `tokenUrl` devient l’adresse de l’instance.
- Aide du parcours de configuration, propre à chaque méthode et toute facultative (jamais lue pour une requête) :
  - `urlExample` : adresse d’exemple montrée dans le champ de l’adresse (`"https://acme.atlassian.net"`) ;
  - `help` : consigne de trois lignes au plus (« Dans Jira : votre avatar, Profil, Jetons d’accès personnels, Créer. ») ;
  - `tokenPage` : page du service où l’utilisateur crée son jeton ou sa clé, ouverte par le bouton « Créer mon jeton » ; `{url}` y devient l’adresse du compte (`"{url}/secure/ViewProfile.jspa?selectedTab=com.atlassian.pats.pats-plugin:jira-user-personal-access-tokens"`). En https://. À ne pas confondre avec `tokenUrl`, le serveur de jetons d’OAuth ;
  - `clientId` (`oauth2` seulement) : identifiant public de l’application que le module a déclarée chez le service. Avec lui, le parcours propose « Se connecter avec … » dans le navigateur, sans rien faire saisir (PKCE) ; sans lui, l’utilisateur doit saisir l’identifiant d’une application qu’il a créée.
- `instances[]` : `id` (celui que les pages passent à `client(id, { instance })`), `label`, `url` (omise : `baseUrl`), `method`, `secret` (omis : l’entrée déjà reliée est gardée). La première est celle par défaut.
- `baseUrl` (facultatif) : adresse proposée aux instances qui n’ont pas la leur.
- `methods[].params` (facultatif) : paramètres **non secrets** que l’utilisateur saisit avec chaque compte : royaume Keycloak, montage et rôle OpenBao, endpoint Portainer. `{ "id": "realm", "label": "Royaume", "example": "equipe", "help": "…", "default": "master", "optional": false }` ; `id` en lettres, chiffres et `_` (`url`, `username` et `password` sont réservés). Les valeurs vont dans `instances[].params` (`{ "realm": "equipe" }`), dans le fichier du client, versionnées : **jamais de secret dans un paramètre**. `{realm}` se remplace, encodé comme un segment, dans `authorizationUrl`, `tokenUrl`, la connexion `session`, les règles `sealed` et le `path` d’une requête (`client("keycloak").get("/admin/realms/{realm}/users")`). Une fonction les lit par `client(id, { instance }).params()` ; un paramètre obligatoire manquant rend le compte invalide (« Saisir « Royaume » pour ce compte »), et les modifier remet le compte « à vérifier ».

#### Comptes d’un service qui ne parle pas HTTP : `schemes`

Un broker MQTT (ou tout service joint par un outil en ligne de commande du module, pas par des requêtes web) se déclare comme un client à plusieurs comptes, avec `"schemes"` : les schémas permis pour l’adresse de ses comptes.

```json
{ "id": "broker", "label": "Broker MQTT", "schemes": ["mqtt", "mqtts", "ws", "wss"],
  "methods": [
    { "id": "identifiant", "label": "Identifiant et mot de passe", "type": "basic", "urlExample": "mqtt://broker.exemple.fr:1883" },
    { "id": "anonyme", "label": "Sans identifiant", "type": "none" }
  ] }
```

- L’adresse d’un compte est alors `mqtt://hote:1883` (ou `mqtts://`, `ws://`, `wss://hote:8084/mqtt`) : un schéma de la liste et aucun autre (ni `https`), un hôte, sans identifiants, paramètres ni ancre. Sans port, celui du schéma (1883, 8883, 8083, 8084). `http` et `https` ne s’y déclarent pas.
- Méthodes : `none` ou `basic` (identifiant et mot de passe, au coffre). Aucune requête web ne part vers un tel compte : `client("broker").get(…)` est refusé. L’outil du module le joint avec ses identifiants par `cli.<outil>.account` (section 16).
- « Tester » ouvre une vraie connexion : pour `mqtt`, `mqtts`, `ws` et `wss`, un CONNECT MQTT 3.1.1 avec l’identifiant et le mot de passe du compte, puis la réponse du broker (« Le broker accepte la connexion », ou « refuse l’identifiant ou le mot de passe ») ; pour un autre schéma, l’hôte et le port répondent. Le certificat d’un compte réglé « certificat accepté sans vérification » n’est pas vérifié.
- Le parcours de configuration vérifie l’adresse saisie de la même façon (l’hôte et le port répondent) avant d’enregistrer le compte.

#### Connexion par identifiant : la méthode `session`

Un service qui rend un jeton contre un identifiant et un mot de passe (Portainer `/api/auth`, OpenBao userpass ou LDAP) se déclare en `session` : **Alfred fait la requête de connexion**, range le jeton dans le trousseau du système avec le compte, le pose sur chaque requête et le redemande à l’échéance ou sur un refus (401). Aucune fonction ne voit le mot de passe, la réponse de connexion ni le jeton ; n’écris jamais de fonction qui poste un identifiant. L’entrée du coffre est de type `basic` (`username`, `password`).

```json
{ "id": "motdepasse", "label": "Identifiant et mot de passe", "type": "session",
  "login": { "path": "/api/auth", "body": { "username": "{username}", "password": "{password}" }, "token": "jwt" },
  "params": [{ "id": "endpoint", "label": "Environnement", "example": "1" }] }
```

- `login.path` : chemin sous l’adresse du compte ; `{username}` et les paramètres y sont encodés (`/v1/auth/userpass/login/{username}`), `{password}` jamais.
- `login.body` : corps JSON modèle (`form: true` pour un formulaire) ; `{username}`, `{password}` et les paramètres y sont remplacés, et seulement là. `method` : `POST` par défaut.
- `login.token` : chemin pointé du jeton dans la réponse (`jwt`, `auth.client_token`) ou `header:<nom>` ; `login.expiresIn` : chemin pointé de sa durée de vie en secondes (`auth.lease_duration`), sans lui le jeton vaut jusqu’au premier refus.
- `apply` : en-tête qui porte le jeton, `{ "header": "X-Vault-Token" }` ; à défaut `Authorization: Bearer <jeton>`.

OpenBao userpass : `"login": { "path": "/v1/auth/userpass/login/{username}", "body": { "password": "{password}" }, "token": "auth.client_token", "expiresIn": "auth.lease_duration" }, "apply": { "header": "X-Vault-Token" }`.

`secretUrl` : toute l’adresse du compte est secrète (agenda publié dont l’adresse porte un jeton). L’entrée du coffre est de type `token` et sa valeur est l’adresse complète ; le client n’a pas de `baseUrl`. `path` reste sous cette adresse et ses paramètres sont gardés ; l’adresse et ses morceaux sont masqués partout.

`downloadPrefixes` (dans la méthode, ou dans `auth`) : un service qui sert ses fichiers sous un préfixe placé **devant** l’adresse secrète, sur le même hôte. Telegram répond sous `/bot<clé>/…` et sert ses fichiers sous `/file/bot<clé>/…` : `"downloadPrefixes": ["/file"]`, puis `client("telegram").download("/voice/file_1.oga", { prefix: "/file" })`. Seul `download` s’en sert, jamais une requête ordinaire. Un préfixe est fait de segments simples (`/file`, `/v2/media`). Sous un préfixe, une redirection vers un autre hôte n’est jamais suivie. Le préfixe fait partie de ce que l’utilisateur valide ; l’ajouter à un compte déjà validé ne coupe pas ses requêtes : seul le téléchargement attend `validate_client`.

#### Secrets scellés : `sealed`, `secrets`

Un service qui **rend** des secrets (valeurs d’un coffre OpenBao, secret d’un client Keycloak) déclare les champs à sceller dans son client :

```json
"sealed": [{ "path": "/v1/{mount}/data/**", "fields": ["data.data.*"] }]
```

- `path` : `*` vaut un segment, `**` la suite du chemin, `{param}` la valeur du paramètre du compte (un segment quelconque s’il n’en a pas). `methods` : méthodes concernées (toutes à défaut). `fields` : chemins pointés avec `*` ; sans champ, toute la réponse.
- Dans la réponse, chaque champ est remplacé par une **référence** `alfred-secret-ref:v1:…`, valable **cinq minutes, pour ce module et ce service**. Le reste de la réponse est lisible ; une valeur scellée répétée ailleurs (autre champ, en-tête) y est masquée. Une réponse scellée n’est jamais mise en cache ; un chemin scellé ne se lit ni par `download`, ni par `stream`, ni par `socket`, ni en `responseType: "base64"`.
- Les règles `sealed` font partie de ce que l’utilisateur valide : les retirer remet le client « à valider ».

La fonction rend les références à la page telles quelles. La page **ne reçoit jamais la valeur** :

```ts
import { secrets } from "@alfred/sdk";

secrets.isRef(value): boolean;
// Boîte de la coquille « Afficher » / « Copier » ; rend { shown }, jamais la valeur. Page ou panneau seulement.
secrets.reveal(ref, { label: "DB_PASSWORD" }): Promise<{ shown: boolean }>;
// L’utilisateur choisit où enregistrer ; chaque ligne vient d’une référence (`ref`) ou d’une valeur ordinaire.
secrets.writeEnvFile({ name: ".env", entries: [{ name: "DB_PASSWORD", ref }, { name: "PORT", value: 5432 }] }): Promise<{ saved: boolean; written?: number }>;
```

Affiche une référence comme un secret masqué (« •••• ») avec un bouton « Afficher » qui appelle `secrets.reveal` ; ne la montre pas en clair. L’affichage et l’enregistrement sont notés au journal, sans la valeur. Une fonction ne peut ni afficher ni écrire un secret.

**Recopier une valeur vers un autre compte du même service** (coffre de prod vers recette) : une requête `sealed: true` vers un chemin scellé de ce service ; Alfred remplace en natif les références du corps (`body` ou `form`) par leurs valeurs.

```ts
await client("openbao", { instance: "recette" }).request({
  method: "POST", path: "/v1/{mount}/data/app", body: { data: { DB_PASSWORD: ref } }, sealed: true,
});
```

Partout ailleurs une référence est **refusée**, jamais remplacée en silence : dans le chemin, les paramètres ou les en-têtes, dans le corps d’une requête sans `sealed: true`, vers un chemin non scellé, vers un autre service, ou venue d’un autre module. Une référence expirée est refusée aussi : relis la valeur.

Un client déclaré ou modifié par l’agent est « à valider » : l’agent range son secret avec `vault_store`, le relie (`auth.secret`, ou le `secret` de chaque instance), le valide avec `validate_client`, puis accorde l’accès à la page avec `grant_access` (`service.md`). Chaque instance se valide séparément : modifier une méthode ne remet « à valider » que les instances qui l’utilisent.

### Fichiers, flux et WebSocket

Tout ce qui suit s’écrit, comme `request`, dans une fonction du connecteur : même adresse bornée, même authentification posée par Alfred, même accord, même journal. Ce qui revient du service est débarrassé des secrets du compte, même dans un binaire.

**Envoyer un fichier.** Le fichier est d’abord dans les fichiers du module (`files.save`, `files.pick` depuis la page, un téléchargement) ; la fonction le désigne par son identifiant, jamais par un chemin, et un module n’envoie que les siens (2 Go au plus).

- `multipart: [{ name: "comment", value: "…" }, { name: "file", file: "<id>", filename?, mime? }]` : formulaire `multipart/form-data` (pièce jointe Jira ou GitLab) ; la frontière et `Content-Type` sont posés par Alfred.
- `file: "<id>"` : le contenu tel quel, avec sa longueur et son type (dépôt d’un artefact par `PUT` dans Artifactory ou Nexus).
- `form: { … }` : formulaire `application/x-www-form-urlencoded`.

Un seul corps par requête : `body`, `form`, `multipart` ou `file`.

**Recevoir un binaire.** `responseType: "base64"` rend `body` en base64 (une image, une icône : 5 Mo au plus) ; `"text"` force le texte. Au-delà, ou pour un fichier à garder, `download` :

```ts
interface ClientDownload {
  status: number; ok: boolean; headers: Record<string, string>;
  file: FileInfo | null;                                                                  // fichier du module
  temporary?: { path: string; name: string; mime: string; size: number; sha256: string } | null; // avec temporary: true
  body?: unknown;                                                                         // réponse du service en échec
}
```

`client(id).download(path, { name, query, temporary, maxSize, prefix, … })` écrit la réponse en flux dans les fichiers du module (2 Go au plus), avec son SHA-256, sans passer par la mémoire de la fonction ; le fichier n’apparaît qu’une fois complet. `name` omis : le nom donné par le service (`Content-Disposition`), sinon le dernier segment du chemin. Un statut d’erreur ne laisse aucun fichier : `file` vaut `null` et `body` porte la réponse. Une transmission muette plus de deux minutes est abandonnée. La fonction rend `file.id` à la page, qui l’affiche (`DocumentViewer`), l’ouvre (`files.open`) ou l’enregistre (`files.export`).

- `temporary: true` : les octets vont dans un fichier temporaire de l’espace, pas dans les fichiers du module. `temporary.path` est son chemin absolu : un script le déplace où il en a besoin (un dossier de travail). Un fichier temporaire non déplacé est retiré après un jour.
- `maxSize` : taille maximale en octets. Au-delà, le téléchargement échoue (« Fichier trop gros ») et ne laisse aucun fichier.
- `prefix` : compte à adresse secrète (`secretUrl`), préfixe déclaré par `downloadPrefixes` (section 6).
- Une redirection vers un hôte de `redirectHosts` du client est suivie, sans l’authentification (section 6). Un fichier servi par un **autre hôte** que le service (images sur un stockage, son sur un CDN) se joint par un client sans compte de cet hôte (`"auth": { "type": "none" }`), jamais par le réseau du script.

```ts
// functions/telecharger-artefact.ts
import { client } from "@alfred/sdk";

export default async function ({ chemin, instance }: { chemin: string; instance?: string }) {
  const reponse = await client("artifactory", { instance }).download(`/artifactory/${chemin}`);
  if (!reponse.ok || !reponse.file) throw new Error(`Artifactory a répondu ${reponse.status}.`);
  return { fichier: reponse.file.id, nom: reponse.file.name, taille: reponse.file.size, sha256: reponse.file.sha256 };
}
```

**Flux et WebSocket : les canaux.** Une réponse qui ne finit pas (journal suivi, SSE, `docker logs --follow`) ou une console WebSocket ne tient pas dans une réponse de fonction. La fonction ouvre un **canal** et rend son identifiant ; la page du module le lit et l’écrit, sans jamais joindre le compte.

```ts
interface ClientChannel { status: number; ok: boolean; headers: Record<string, string>; channel: string | null; body?: unknown; format?: string; protocol?: string | null }

channels.read(channel: string, options?: { after?: number; wait?: number }): Promise<{
  events: Array<{ seq: number; type: "data" | "close" | "error"; data?: string; base64?: boolean; event?: string; id?: string; stream?: "stdout" | "stderr" }>;
  next: number; closed: boolean; reason: string | null; dropped: number; kind: "stream" | "socket";
}>;
channels.write(channel: string, message: string | { data: string }): Promise<void>; // WebSocket ; data en base64 ; 64 Kio
channels.close(channel: string): Promise<void>;
useChannel(channel: string | null, options?: { keep?: number }): { events; closed; reason; error; write; close };
```

- `client(id).stream(path, { query, format })` : `format` `"auto"` (d’après le type de la réponse : `text/event-stream` en SSE, `application/vnd.docker.multiplexed-stream` en journaux Docker, le reste en lignes), `"lines"` (une ligne par événement), `"sse"` (`data`, `event`, `id`), `"docker"` (une ligne par événement avec `stream` : `stdout` ou `stderr` ; un conteneur avec TTY est lu en lignes) ou `"raw"` (morceaux en base64).
- `client(id).socket(path, { query, headers })` : WebSocket (`wss://` pour une adresse `https://`) ; `headers` peut porter `Sec-WebSocket-Protocol`. Les messages texte arrivent en `data`, les binaires en base64 (`base64: true`).
- Un statut d’erreur (ou un service qui ne passe pas au WebSocket) n’ouvre pas de canal : `channel` vaut `null` et `body` porte la réponse.
- `channels.read` rend les événements après `after` ; avec `wait` (25 s au plus), il attend qu’il en arrive : lire en boucle avec `after = next`. La fin arrive en dernier événement (`close`, ou `error` avec la raison) et `closed` passe à vrai. Au-delà de 5 000 événements ou 4 Mo non lus, les plus anciens sont oubliés (`dropped`).
- `useChannel(id)` fait cette boucle pour une page : il rend les événements `data` reçus (les 2 000 derniers, `keep` pour changer), `closed`, `reason`, et `write` et `close`.
- Un canal appartient au module qui l’a ouvert : une autre page de ce module peut le lire, un autre module jamais. Il se ferme quand la page (ou le panneau) qui le lisait disparaît, après 10 minutes sans lecture, ou deux minutes s’il n’a jamais été lu ; 16 canaux ouverts au plus par module.

```ts
// functions/suivre-journal.ts : ouvre le journal d’un conteneur et rend le canal.
import { client } from "@alfred/sdk";

export default async function ({ conteneur, environnement }: { conteneur: string; environnement: number }) {
  const reponse = await client("portainer").stream(`/api/endpoints/${environnement}/docker/containers/${conteneur}/logs`, {
    query: { follow: true, stdout: true, stderr: true, tail: 200 },
  });
  if (!reponse.ok || !reponse.channel) throw new Error(`Portainer a répondu ${reponse.status}.`);
  return { canal: reponse.channel };
}
```

```tsx
// pages/journal.tsx
import { functions, useAsync, useChannel } from "@alfred/sdk";

export default function Journal() {
  // Ouvrir un canal est une action (`effect: "write"`) : chaque page qui s’ouvre reçoit son canal.
  const ouvert = useAsync(() => functions.call<{ canal: string }>("suivre-journal", { conteneur: "web", environnement: 1 }), []);
  const journal = useChannel(ouvert.data?.canal);
  return <pre>{journal.events.map((ligne) => `${ligne.stream === "stderr" ? "! " : ""}${ligne.data}`).join("\n")}</pre>;
}
```

Une console (`client("portainer").socket("/api/websocket/exec", { query: { id, endpointId } })`) se lit de même, et la page écrit ce que tape l’utilisateur par `journal.write(texte)`.

**Afficher un canal.** Une page ne dessine ni journal ni console elle-même : `LogViewer` et `Terminal` de `socle-ui` (DESIGN.md, section 8).

```tsx
// pages/journal.tsx : 100 000 lignes et plus, couleurs ANSI, suivi de la fin, recherche.
const journal = useChannel(ouvert.data?.canal, { keep: 5000 }); // un lot entier, jusqu’à 5 000 événements
return (
  <Page fill>
    <LogViewer label="Journal du conteneur web" lines={journal.events.map((event) => event.data ?? "")} live={!journal.closed} fill />
  </Page>
);

// pages/console.tsx : saisie, copier-coller, taille envoyée au service.
const console = useTerminalConnection(ouverte.data?.canal);
return (
  <Page fill>
    <Terminal
      key={ouverte.data?.canal}
      label="Console du conteneur web"
      engine={loadTerminal}
      {...console}
      onResize={({ cols, rows }) => functions.call("redimensionner-console", { exec: ouverte.data?.exec, cols, rows })}
      fill
    />
  </Page>
);
```

`useTerminalConnection(canal)` rend `{ connection, state, reason }` : ce que le programme écrit s’affiche (texte ou base64), ce que tape l’utilisateur part par `channels.write`. `loadTerminal` charge xterm.js à la première ouverture. Quand le protocole du service encadre ses messages (Kubernetes : un octet de canal en tête ; ttyd : un préfixe), la page écrit sa propre paire, mémorisée avec `useMemo` : `connection={{ send(texte), subscribe(ecrire) }}`. `send` encadre la saisie et l’écrit par `channels.write` ; `subscribe` reçoit la fonction qui écrit à l’écran (texte ou `Uint8Array`) et rend le désabonnement.

## 7. IA

`ai.oneShot` et `ai.startAgent` utilisent le modèle que l’utilisateur a réglé pour le module (page du module, dans Réglages › Modules), sinon celui réglé pour les pages dans Réglages › Modèles › Répondre, « Pour vos modules » (harnais, modèle et raisonnement) ; par défaut, « Comme l’agent », celui des conversations. Si ce harnais n’est plus installé, ou si `ai.oneShot` n’obtient pas de réponse de ce modèle, Alfred se sert de celui de l’agent et le note au journal des appels IA (`read_journal`), qui dit pour chaque appel quel harnais et quel modèle ont répondu. `ai.decide`, la recherche par le sens, l’OCR et la voix suivent eux leur réglage dans Réglages › Modèles › Voir, entendre, chercher : sur l’ordinateur, sur le service IA fourni avec Alfred, ou sur le service de l’utilisateur (voir `docs/capacites-ia.md`).

### `ai.oneShot` : une réponse structurée

```ts
ai.oneShot<Output>(options: { instruction: string; context?: unknown; schema: Record<string, unknown> }): Promise<Output>;
```

Un tour, sans outil, avec le modèle réglé pour les pages ; `context` (objet ou texte, 120 000 caractères au plus) accompagne la consigne. Alfred valide la réponse contre `schema` et relance une fois avec les écarts ; si elle reste invalide, rejet (« La réponse du modèle ne respecte pas le schéma demandé. », écarts dans `detail`). L’appel prend plusieurs secondes : affiche un état en cours.

Schéma bien formé : un objet à la racine, toutes ses propriétés dans `required`, `additionalProperties: false`, et seulement `type`, `properties`, `required`, `items`, `enum`. Une valeur facultative s’écrit `type: ["string", "null"]`.

```tsx
import { ai } from "@alfred/sdk";

export function analyser(ticket: { titre: string; description: string }) {
  return ai.oneShot<{ resume: string; priorite: "basse" | "normale" | "haute"; actions: string[] }>({
    instruction: "Résume ce ticket en deux phrases, estime sa priorité et propose au plus trois actions.",
    context: ticket,
    schema: {
      type: "object",
      properties: {
        resume: { type: "string" },
        priorite: { type: "string", enum: ["basse", "normale", "haute"] },
        actions: { type: "array", items: { type: "string" } },
      },
      required: ["resume", "priorite", "actions"],
      additionalProperties: false,
    },
  });
}
```

### `ai` de `module.json` : les modèles d’IA dont le module a besoin

```json
"ai": [{ "capability": "ocr", "required": true, "help": "Pour lire les factures scannées." }]
```

`capability` : `embeddings`, `transcription`, `speech`, `diarization`, `ocr`, `vision`, `llm` ou `decisions`. La configuration du module montre une étape par capacité qui ne tourne pas encore : télécharger le modèle local, ou choisir un service. Quand le service IA d’Alfred la couvre, l’étape n’apparaît pas. Tant qu’une capacité requise manque, `documents.ocr` ou `ai.decide` rejettent avec `detail.code = "ai-setup"` : propose alors à l’utilisateur d’ouvrir la configuration du module. `default: { baseUrl, model, auth: "none" }` propose le service de l’éditeur (un proxy sans clé), utilisé en dernier recours ; une clé dans `module.json` (`auth: "publisher-key"`) se lit par toute personne qui installe le module. `recommended: { mode: "remote", baseUrl, model, auth: "none" }` (ou `{ mode: "local", model? }`) recommande un modèle : il passe avant le réglage de la fonctionnalité, et l’utilisateur peut le remplacer dans Réglages › Modèles › Voir, entendre, chercher. `check` rejette une recommandation mal formée. Voir docs/capacites-ia.md.

### `confidentiality` de `module.json` : un module aux données secrètes

```json
"confidentiality": "secret"
```

Les données du module ne passent alors que par des modèles estampillés secrets par l’utilisateur (Réglages › Modèles › Répondre) ou par le modèle local. La règle voyage avec le module partagé, et le cœur la tient partout : une capacité de `ai` écarte les services publics (sinon `detail.code = "ai-secret"`) ; `ai.oneShot`, `ai.startAgent` et les pages agent refusent un harnais ou un modèle public ; un agent sur un modèle public, même celui de l’utilisateur, n’appelle aucune fonction du module et ne lit ni sa base ni ses états ; la recherche par le sens n’envoie pas ses lignes à une API publique. Sur `ai-secret`, propose à l’utilisateur d’ouvrir les réglages du module pour choisir un modèle secret. `public` (par défaut) : aucune contrainte. Voir docs/capacites-ia.md.

### `ai.watch` : relancer un agent sur un événement

```ts
ai.watch(options: { conversationId: string; event: string; match?: Record<string, unknown>; timeoutMinutes?: number; label?: string }):
  Promise<{ id: string; status: "waiting"; deadline: number }>;
ai.cancelWatch(id: string): Promise<void>;
```

Relance une conversation lancée par ce module quand l’événement de module `event` (« module/evenement », comme la fin d’une CI) arrive, ou à l’échéance (`timeoutMinutes`, 60 par défaut, de 1 minute à 7 jours). `match` filtre le contenu : chaque clé doit y valoir la même chose (`{ pipeline: 42 }`). Alfred dépose alors un message dans la conversation, avec le contenu de l’événement en JSON (ou « n’est pas arrivé avant l’échéance »), et l’agent reprend ; une seule relance par suivi. Le suivi est gardé dans la base de l’espace : il survit à une fermeture d’Alfred, et un événement publié pendant la fermeture est vu au retour. Archiver la conversation arrête ses suivis ; la ligne « Relance à la fin de … · au plus tard … » au-dessus de la saisie montre chacun, avec sa croix. Vingt suivis en attente au plus par conversation. L’agent pose lui-même un suivi avec l’outil `wait_for_event` (et l’annule avec `cancel_wait`). Pour « une fois par occurrence observée », publie avec `events.publish(event, payload, { occurrence })`.

### `ai.decide` : une décision locale, rapide et gratuite

```ts
ai.decide(options: { text: string | object | unknown[]; question: string; choices: Choice[] | Record<string, string> }):
  Promise<{ choice: string; confidence: number; probabilities: Record<string, number>; truncated: boolean }>;
ai.decide(options: { text: string | object | unknown[]; questions?: Record<string, DecisionQuestion>; preset?: DecisionPreset }):
  Promise<{ answers: Record<string, DecisionAnswer>; truncated: boolean }>;
// Choice : "libellé" ou { label, description? } ; un objet { libellé: description } garde l’ordre de ses clés.
// DecisionQuestion : { type?: "choice"; question; choices } | { type: "score"; question; choices: niveaux }
//                  | { type: "yesno"; question; choices?: { yes?, no? } }
```

Un modèle de décision (Laya multilingue) lit `text` et répond à une question fermée : un choix parmi des options, un niveau sur une échelle (`score`), ou oui ou non (`yesno`). Il ne rédige rien ; il rend la réponse et sa probabilité. Le calcul se fait sur l’ordinateur de l’utilisateur, sans service ni coût : moins d’un dixième de seconde par question pour un texte court, environ une seconde pour un texte long (sur un Mac, la carte graphique s’en charge : quelques centièmes de seconde, une demi-seconde pour un texte long). Le modèle se charge dès qu’une page qui l’utilise s’ouvre, puis reste en mémoire. Les appels simultanés passent l’un après l’autre sans rien bloquer : une page peut lancer une décision par ligne avec `Promise.all`.

- **Réponses.** `choice` rend `choice`, `confidence` (la probabilité du choix retenu, entre 0 et 1) et `probabilities` (celle de chaque choix). `score` rend `score` (le niveau espéré, 0 pour le premier), `level` (le plus probable), `confidence` et `probabilities` (une par niveau). `yesno` rend `answer`, `probability` (celle du oui) et `confidence`. Avec `question` et `choices`, la promesse rend directement la réponse ; avec `questions` (plusieurs questions, chacune sous son identifiant) ou `preset`, elle rend `answers`.
- **Présets.** `preset` pose un jeu de questions tout prêt, en anglais (le texte peut être en français) : `triage` (ticket de support : `intent`, `is_urgent`, `frustration`, `refund_requested`, `churn_risk`), `email` (courriel entrant : `category`, `is_spam`, `is_phishing`, `urgency`, `needs_reply`), `guard` (consigne envoyée à une IA : `jailbreak`, `prompt_injection`, `sensitive_data`, `harm_severity`, `topic`), `moderation` (message publié : `toxic`, `harassment`, `threat`, `spam`, `severity`), `router` (demande à confier à un modèle : `difficulty`, `domain`, `needs_tools`, `is_sensitive`).
- **Bien poser la question.** Une question courte et fermée, des choix qui s’excluent, chacun avec une description quand le libellé seul est ambigu (« facturation : factures, paiements, remboursements »). Moins de 20 choix ; prévoir un choix « autre ». Un objet en `text` est lu champ par champ (`{ objet, corps }`) ; une liste est lue comme une conversation.
- **Limites.** Le modèle lit environ 1 000 jetons (à peu près 4 000 caractères), question et choix compris : au-delà, le texte est coupé (la fin, ou le début d’une conversation) et `truncated` vaut `true` ; pour un long document, passe-lui l’extrait utile. Plus de 100 langues, le français et l’anglais en tête ; il est plus faible sur les langues rares et sur les échelles (`score`). Ses probabilités ne sont pas calibrées : il est souvent trop sûr de lui. `confidence` sert à ordonner et à écarter les cas douteux (par exemple, sous 0,8, demander à l’utilisateur), pas à prouver qu’une réponse est juste.
- **Modèle à installer.** Tant que l’utilisateur n’a pas téléchargé le modèle (Réglages › Modèles › Voir, entendre, chercher, 647 Mo une seule fois, depuis Hugging Face ou le miroir de l’entreprise réglé par « Changer la source des modèles… »), la promesse est rejetée (« Les décisions locales ne sont pas encore installées… ») : attrape ce rejet et dis-lui où l’installer, au lieu d’afficher l’erreur brute. Une fonction en script l’appelle par le pont (`ai.decide`, mêmes champs).

```tsx
import { ai } from "@alfred/sdk";

// Trier un ticket de support vers la bonne équipe.
export async function router(ticket: { titre: string; description: string }) {
  const { choice, confidence } = await ai.decide({
    text: ticket,
    question: "Quelle équipe doit traiter ce ticket ?",
    choices: {
      facturation: "factures, paiements, remboursements",
      technique: "pannes, bogues, intégrations",
      commercial: "tarifs, devis, nouveaux achats",
      autre: "rien de tout cela",
    },
  });
  return confidence >= 0.8 ? choice : "à trier"; // sous 0,8, un humain tranche
}

// Lire un courriel entrant avec le préset `email`.
export async function lireCourriel(corps: string) {
  const { answers } = await ai.decide({ text: corps, preset: "email" });
  const phishing = answers.is_phishing.type === "yesno" && answers.is_phishing.probability > 0.5;
  return { categorie: answers.category.type === "choice" ? answers.category.choice : null, phishing };
}
```

### `ai.startAgent` : une conversation d’agent

```ts
ai.startAgent<Result>(options: {
  instruction: string;
  context?: unknown;
  title?: string;
  functions?: Array<string | { name: string; input: Record<string, unknown> }>;
  folder?: { id: string; path?: string };          // dossier accordé au module (`folders`), sous-dossier facultatif
  mode?: "espace-de-travail" | "complet";          // "espace-de-travail" par défaut
  provider?: "claude" | "codex" | "opencode";      // absent : « Pour vos modules »
  model?: string;                                  // demande `provider`
  effort?: string;                                 // demande `provider`
  coordinator?: boolean;                           // la conversation répartit le travail entre d’autres agents
  resultSchema?: Record<string, unknown>;
}): Promise<{ conversationId: string; message: string; result?: Result }>;
ai.sendToAgent(conversationId: string, message: string): Promise<void>;
```

Lance une vraie conversation, affichée dans le panneau de droite de la page (lancée par une fonction, elle n’apparaît que dans la page Agent) ; l’utilisateur la suit et peut répondre. La première fois, l’utilisateur accorde à la page (ou aux fonctions du module) le droit de lancer un agent ; un refus rejette la promesse. La promesse se résout à la fin du premier tour avec le dernier message ; avec `resultSchema`, l’agent finit par un bloc JSON validé, rendu dans `result` (sinon rejet). Pour une simple réponse structurée, préfère `ai.oneShot` ; pour un choix fermé, `ai.decide`.

- **Dossier.** `folder` désigne un dossier que l’utilisateur a accordé au module (`folders.pick`), et `path` un sous-dossier : l’agent y démarre et y travaille. Un dossier non accordé, absent ou qui sort du dossier accordé rejette la promesse, avant toute demande. Sans `folder`, l’agent travaille dans le dossier du module (`modules/<module>`).
- **Mode, deux seulement.** `"espace-de-travail"` (par défaut) : l’agent lit, écrit et lance ses commandes dans son dossier de travail, sans aucune demande ; tout ce qui en sortirait est refusé, jamais proposé (bac à sable de Codex sans `/tmp`, bac à sable des commandes de Claude Code, `external_directory` refusé chez OpenCode). `"complet"` : l’agent fait ce qu’il veut, sans aucune demande d’autorisation ni accord préalable. Tout autre mode rejette la promesse. Le mode est visible, et modifiable par l’utilisateur, sous la saisie de la conversation.
- **Modèle.** `provider`, `model` et `effort` choisissent le harnais ; sans eux, celui réglé « Pour vos modules ». Un nom inconnu, ou un `model` sans `provider`, rejette la promesse avant toute demande. Un harnais pas installé laisse la place à « Pour vos modules », et le journal l’explique. Ce choix ne change ni l’accord, ni le périmètre, ni le mode. Pour laisser l’utilisateur choisir et parler lui-même, prends une **page agent** (`guides/page.md`) plutôt qu’un chat dessiné dans le cadre.
- **Commandes.** L’agent n’agit que sur le module, par la CLI `alfred` : `check`, `db_schema`, `db_query`, `wait_for_event` et `cancel_wait` sur ce module, rien qui change la structure de l’espace de travail. Il lit les fonctions de lecture du module en Code Mode (`alfred run`). Les `functions` offertes s’y ajoutent, écritures comprises : `"fonction"`, `"module/fonction"`, ou `{ name, input }`, dont les entrées sont **imposées** — elles disparaissent du schéma que voit le modèle et remplacent toujours ce qu’il envoie (`{ name: "lire-produit", input: { produit: "alpha" } }` : l’agent ne lit que « alpha »). Une fonction d’un autre module demande l’accord de l’utilisateur, comme `functions.call`. Ce sont les fonctions d’Alfred, appelées par `api.module.fonction(entrée)` dans `alfred run`.
- **Coordinatrice.** Avec `coordinator: true`, la conversation reçoit les outils de délégation (voir « Délégation entre agents » dans `conversations.md`) ; ses délégués ne dépassent pas son mode et gardent son périmètre.
- `ai.sendToAgent` envoie un message à une conversation que **ce module** a lancée ; elle reprend si elle était au repos, sinon le message rejoint sa file. Une autre conversation est refusée.

```tsx
import { ai } from "@alfred/sdk";

export async function trier(ticket: { id: number; titre: string }) {
  const { result } = await ai.startAgent<{ categorie: string }>({
    instruction: "Classe ce ticket avec l’outil de classement, puis donne la catégorie retenue.",
    context: ticket,
    title: `Tri du ticket ${ticket.id}`,
    functions: ["classer-ticket"],
    resultSchema: {
      type: "object",
      properties: { categorie: { type: "string" } },
      required: ["categorie"],
      additionalProperties: false,
    },
  });
  return result?.categorie;
}
```

### `agents` : conversations d’agent placées dans une page

```ts
agents.create(spec: AgentSpec, { document?: { id, title } }): Promise<{ id: string }>; // vide, agent figé
agents.list({ document?: string }): Promise<PageConversation[]>; // de cette page (de ce document) : id, state, started, dates, document
agents.open(id: string): Promise<void>;                    // dans la page Agent
useAgentConversations(): { data?: PageConversation[]; error?: string };
useDocumentConversation(document?: { id, title }, spec: AgentSpec):
  { conversation?: string; conversations?: PageConversation[]; start(): Promise<void>; open(id, document?): void; error?: string };

<AgentConversation conversation={id} height="normal" | "fill" onOpen={(id) => …} />
<AgentConversation agent={spec} document={{ id, title }} onOpenDocument={(id) => …} />  // tenue par Alfred
<AgentConversationList selected={id} document={documentId} onOpen={(id, document) => …} onCreate={() => …} />
```

Conversations par document : une page qui ouvre des documents (notes, contrats, rapports) lie chaque conversation au document sur lequel l’utilisateur travaille. Le plus simple : `AgentConversation` avec `agent` et `document`, Alfred tient tout (nouvelle conversation, historique de la page rangé par document, `onOpenDocument` quand l’utilisateur reprend une conversation d’un autre document). Pour le faire soi-même, `useDocumentConversation` rend la conversation du document ouvert : celle utilisée en dernier, sinon une nouvelle, vide. Changer de document change de conversation ; y revenir rend la sienne. `start()` en commence une autre pour ce document, `open(id)` en reprend une ancienne. `AgentConversationList` avec `document` liste celles du document ; sans `document`, toutes, rangées sous leur document, et `onOpen` rend le document avec la conversation pour que la page le rouvre. Le document (identifiant de la page, 200 caractères au plus, et titre) est enregistré avec la conversation.

`AgentSpec` : `instruction`, `functions`, `folder`, `provider`, `model`, `effort`, `mode` (`"accord"` par défaut, `"espace-de-travail"`), `suggestions` (4 au plus). Exemple et placements : `guides/page.md`.

Alfred pose la vue au-dessus du cadre : la page ne la dessine pas, ne lit pas la saisie, ne donne aucun accord. Une page ne voit que ses conversations. `ai.sendToAgent` et `ai.watch` refusent ces conversations : l’utilisateur seul y parle. `onOpen` de `AgentConversation` reçoit l’autre conversation à montrer : née de « Repartir d’ici » ou de « Nouvelle conversation » (même agent, même document), ou reprise dans « Conversations de la page », l’historique rangé par document que la vue offre toujours ; `onOpenDocument` reçoit alors le document à rouvrir. Huit emplacements par page au plus. Pas depuis une fonction.

### Vues de conversation : `useConversationView`, `conversation.send`

```ts
useConversationView<T>(): { conversation: string | null; data: T | null | undefined };
conversation.send(text: string): Promise<void>; // vue de conversation, sur un geste de l’utilisateur
```

Une page placée `{ "kind": "conversation" }` est une **vue de conversation** : pas d’entrée du menu ni d’onglet de la barre du haut. L’agent l’ouvre à droite d’une conversation d’Alfred, avec des données que le module définit : `alfred view open <module>/<vue> --data '{"fichier": "f_…"}' --key <élément> --title "<nom>"` (100 Ko au plus ; passe un identifiant de fichier, pas son contenu). Chaque élément montré a son onglet dans le panneau de droite, après « Détails » (le suivi de la conversation) : `--key` l’identifie, par défaut la vue ; `--title` est le texte de l’onglet. Plusieurs éléments : un `view open` chacun, jamais une liste dans `data`. La vue montre un seul élément et ne dessine jamais ses propres onglets. Rouvrir la même clé met son onglet à jour et le rend actif ; une autre clé ajoute un onglet (20 au plus, le plus ancien part). `alfred view close --key <élément>` ferme un onglet, sans clé tous. Dans un message de l’agent, `[<nom>](<vue:<module>/<vue>#<élément> {"fichier":"f_…"}>)` est un lien : un clic de l’utilisateur ouvre le même onglet avec ces données (`view open` rend ce lien dans `link`). La vue est un cadre isolé comme un panneau : elle se dessine dans un `Drawer`, lit `data` avec `useConversationView()` (à jour à chaque nouvel envoi de l’agent pour son élément) et `usePageContext().conversation` (`{ id }`). Les éléments sont enregistrés avec la conversation et reviennent quand l’utilisateur la rouvre ; il ferme un onglet lui-même, et ferme ou rouvre le panneau avec son bouton.

Ses actions font un geste local (`files.open`, `files.export`), appellent une fonction du module (`functions.call`), ou parlent à l’agent : `conversation.send(text)` envoie `text` au nom de l’utilisateur, comme s’il l’avait tapé, marqué « Depuis la vue … » ; refusé hors d’une vue de conversation. Une conversation liée à un module (choisi sous la saisie) n’ouvre que les vues de ce module. Marche à suivre et exemple complet (PowerPoint) : `alfred guide vue`.

### `voice` : lire à voix haute, dicter et transcrire un fichier

```ts
voice.speak(text: string): Promise<{ interrupted: boolean }>; // lit avec la voix d’Alfred, se résout à la fin
voice.stopSpeaking(): Promise<void>;                          // coupe la lecture en cours
voice.startListening(): Promise<void>;                        // page ou panneau : ouvre le micro
voice.stopListening(): Promise<{ text: string }>;             // ferme le micro, rend la transcription
voice.cancelListening(): Promise<void>;                       // ferme le micro sans transcrire
voice.transcribe(id: string): Promise<{ text: string; durationMs: number }>; // un fichier audio du module devient du texte
voice.cancelTranscription(id?: string): Promise<{ cancelled: number }>;      // l’arrête ; sans `id`, toutes celles de l’appelant
```

Tout tourne sur l’ordinateur : la transcription par un modèle local (Parakeet, Whisper…), la lecture par la voix d’Alfred (un majordome âgé, Qwen3-TTS), la voix du système ou Kokoro, réglées dans Réglages › Voix. La voix d’Alfred commence à parler en moins d’une seconde. L’utilisateur peut couper la voix : chaque appel est alors rejeté (« La voix est désactivée »), à montrer tel quel. Une seule lecture à la fois : `speak` coupe la précédente (`interrupted: true` pour celle-ci), comme l’ouverture du micro. Pendant un appel, ou quand une autre application joue du son, rien n’est lu ou la lecture s’arrête (`interrupted: true`) : garde le texte visible. 20 000 caractères lus au plus ; donne du texte, pas du Markdown.

Le micro est unique et réservé aux pages et panneaux. La première fois, l’utilisateur l’accorde à la page. `startListening` se résout quand l’écoute a commencé : au premier usage, après le chargement du modèle (quelques secondes), donc affiche un état en cours. Rejet si la dictée n’est pas réglée, si l’utilisateur refuse ou si le micro sert déjà ailleurs (la page Agent, une autre page) : montre `error.message`. Une transcription vide signifie que rien de net n’a été entendu. Le micro se ferme seul quand le cadre disparaît.

`voice.transcribe(id)` transcrit un fichier du module (`FileInfo.id`, rendu par `files.save` ou par `client(id).download`) : un vocal reçu, un mémo. Formats : ogg et opus (vocaux de Telegram), mp3, m4a, mp4, wav, flac. Tout se passe sur cet ordinateur, avec le modèle de transcription choisi dans Réglages › Modèles, même si la dictée passe par un service. Rien n’est gardé : le module supprime son fichier quand il n’en a plus besoin. Un fichier à la fois : les autres attendent, et une dictée en cours passe devant. `text` est vide si le son ne dit rien. Rejet si aucun modèle n’est téléchargé (le message dit où le télécharger) ou si le fichier n’est pas un son lisible. Une fonction a deux minutes : pour un long enregistrement, `meetings.import` transcrit en arrière-plan. Un Alfred d’avant cette fonction n’a pas `voice.transcribe` : teste `typeof voice.transcribe === "function"` si le module doit aussi marcher avec lui.

```ts
// functions/lire-vocal.ts : un vocal reçu du service devient du texte.
import { client, files, voice } from "@alfred/sdk";

export default async function lireVocal({ chemin }: { chemin: string }) {
  const recu = await client("telegram").download(chemin, { prefix: "/file", name: "vocal.ogg", maxSize: 10_000_000 });
  if (!recu.file) throw new Error("Le service n’a pas rendu le vocal.");
  try {
    return await voice.transcribe(recu.file.id);
  } finally {
    await files.remove(recu.file.id);
  }
}
```

```tsx
import { voice } from "@alfred/sdk";
import { Text } from "@alfred/kit";
import { Alert, Page, PageSection } from "socle-ui";
import { useState } from "react";

export default function Dicter() {
  const [etat, setEtat] = useState<"pret" | "ouverture" | "ecoute" | "transcription">("pret");
  const [texte, setTexte] = useState("");
  const [erreur, setErreur] = useState<string>();

  const basculer = async () => {
    setErreur(undefined);
    try {
      if (etat === "pret") {
        setEtat("ouverture");
        await voice.startListening();
        setEtat("ecoute");
      } else if (etat === "ecoute") {
        setEtat("transcription");
        const { text } = await voice.stopListening();
        setTexte(text);
        setEtat("pret");
        if (text) await voice.speak(`Vous avez dit : ${text}`);
      }
    } catch (error) {
      setErreur((error as Error).message);
      setEtat("pret");
    }
  };

  return (
    <Page width="text">
      <PageSection
        title="Dictée"
        actions={[{
          id: "dicter",
          label: etat === "ecoute" ? "Terminer" : "Dicter",
          primary: true,
          isDisabled: etat === "ouverture" || etat === "transcription",
          onPress: basculer,
        }]}
      >
        {erreur ? <Alert tone="danger">{erreur}</Alert> : <Text>{texte}</Text>}
      </PageSection>
    </Page>
  );
}
```

## 8. Coquille : `shell`, `views`, `usePageContext`, `useSelection`, `usePageState`, `useTopBarActions`, `badge`, `menu`

```ts
shell.notify(options: NotifyOptions): Promise<void>;   // section « Notifications » ci-dessous : actions, persistante
shell.navigate(reference: string): Promise<void>;       // ouvre la page « module/page » (« module/page@suffixe » pour l’une de ses copies), même hors du menu
shell.openWindow(reference?: string, options?: { params?: object; key?: string; title?: string }): Promise<void>;
// ouvre la page (sans argument : celle-ci) seule dans sa fenêtre ; avec `params`, sur un élément précis
views.open(options: { id: string; label: string; params?: object; page?: string }): Promise<void>;
// onglet fermable sur un élément, après les onglets de la section (section « Onglet sur un élément » ci-dessous)
views.close(id?: string, options?: { page?: string }): Promise<boolean>; // sans id : l’onglet que montre la page
shell.setPanelVisible(visible: boolean): Promise<void>; // panneau de droite de la page
shell.publish(selection: unknown): Promise<void>;       // sélection transmise au panneau
shell.send(message: unknown): Promise<void>;            // page vers panneau, ou panneau vers page
shell.openExternal(url: string): Promise<void>;         // http(s), navigateur du système, hôte accordé par l’utilisateur
usePageContext(): PageContext | undefined;              // undefined le temps de la première réponse
usePeerMessage(handler: (message: unknown) => void): void;
useSelection<T>(): T | null | undefined;              // panneau : la sélection publiée par sa page
announceChange(): Promise<void>;                        // prévient l’autre cadre : ses useAsync se relancent
usePageState<T>(key: string, initial: T): [T, setter];  // comme useState, retenu quand on quitte la page
notifyActionError(action: { label: string }, error?: unknown): void; // `onActionError` des gabarits

interface PageContext {
  reference: string; // « module/page »
  module: string;
  page: string;
  kind: "page" | "panel";
  surface: "section" | "settings"; // « settings » : page placée dans les Réglages, qui prend leur style (DESIGN.md)
  theme: "light" | "dark"; // appliqué par Alfred, rien à faire
  selection: unknown; // panneau : dernière valeur publiée par sa page ; sinon null
  instance: string | null; // compte du besoin que suit la page (`perInstance`), ou son seul compte ; sinon null
  accounts: Record<string, string>; // compte choisi par l’utilisateur pour chaque besoin de la page : { jira: "acme" }
  entry: { id: string; label: string; section?: string } | null; // entrée du menu ouverte dans la page (`menu`), ou celle de sa page pour un panneau ; `section` : sa section créée (`menu.addSection`)
  params: Record<string, unknown> | null; // paramètres de la fenêtre ouverte sur un élément (`shell.openWindow`), sinon null
  view: { id: string; label: string; params: Record<string, unknown> | null } | null; // onglet ouvert sur un élément (`views.open`), sinon null
}
```

Page et panneau : la page publie la ligne choisie dans `onSelect` de `ListPage` (`shell.publish(row?.id ?? null)`) ; le panneau la lit avec `useSelection()`, s’abonne à l’objet (`useAlfredState` pour un service, `useAsync` pour la base) et le décrit dans un `Drawer`. Quand l’élément choisi n’est plus dans les lignes (supprimé, données remplacées), la page vide sa sélection et publie `null` : le panneau disparaît, jamais « Élément introuvable ». Après une écriture, chaque côté appelle `announceChange()` : les `useAsync` de l’autre cadre se relancent (DESIGN.md, sections 5 et 6). `shell.setPanelVisible(true)` ouvre le panneau ; `shell.send(message)` et `usePeerMessage(handler)` portent un autre message. La largeur du panneau est réglée par l’utilisateur ; les sections du `Drawer` mémorisent leur repli par leur `id`.

Quitter une page ne la ferme pas : Alfred garde ouvertes les dernières pages affichées, la liste d’une page et l’onglet d’un de ses éléments compris. Y revenir la montre telle qu’on l’a laissée (état React, défilement, données chargées), sans rien écrire dans la page. `usePageState(clé, initial)` retient en plus une petite valeur JSON (vue, onglet, élément ouvert) pour une page qu’Alfred a dû fermer (au-delà des dernières pages, ou rechargée parce que son code a changé), et la rend au retour, tant qu’Alfred est ouvert.

Un lien vers le web s’ouvre par `shell.openExternal(url)` (une `Action`, ou une valeur de type `url` ou `email`, qui le fait seule). La première ouverture vers un hôte demande l’accord de l’utilisateur (mémorisé pour la page) ; l’adresse fait au plus 2 048 caractères et ne contient pas d’identifiants. Ouvre un lien sur un clic, jamais au chargement.

### Recherche : celle de `ListPage`, ou `matchesSearch`

La barre du haut n’a pas de recherche. Une collection cherche avec `search` de `ListPage` (sans casse ni accents, chaque mot exigé). Une `Page` composée qui filtre elle-même pose un `SearchInput` dans sa `toolbar`, en bandeau (`toolbarAppearance="band"`, socle-ui D-532 : le bandeau gris de la page, sous la barre du haut), et filtre avec la même règle :

```ts
searchTerms(query: string): string[];
matchesSearch(search: string | string[], fields: unknown[]): boolean;
```

```tsx
const [texte, setTexte] = useState("");
const visibles = (tickets.data ?? []).filter((ticket) => matchesSearch(texte, [ticket.titre, ticket.client, ticket.numero]));
<Page toolbarAppearance="band" toolbar={<SearchInput label="les tickets" onChange={({ text }) => setTexte(text)} />}>…</Page>
```

Pour chercher dans toute une table (milliers de lignes, texte long), passer le texte à `search.query` (section 12) dans un `useAsync`, ou `remote` de `ListPage`.

### Actions de la barre du haut : `useTopBarActions`

`useTopBarActions(actions)` place des `Action` de `socle-ui` (`{ id, label, icon: <Download size={16} />, onPress, primary, danger, confirm }`) dans la barre du haut d’Alfred. La coquille les dessine (icônes, « … », action principale) ; un clic revient à la page, qui confirme une action `danger` ou `confirm` (`confirm: false` : aucune confirmation, pour une action qui s’annule d’un geste), montre l’attente et notifie l’échec. Une seule série par page ; réservé à une page. **Avec `Page` et `ListPage`, passe les `actions` au gabarit, sans ce hook** (socle-ui 1.67.0, D-561, D-575). Actualiser (`kind: "refresh"`) monte seul dans la barre du haut. Les actions du contenu (« Nouvelle réunion », exporter, tout replier) restent à droite du bandeau gris de la page ; la recherche, les filtres et la période à gauche (`toolbar`). Ce bandeau est celui du socle : rien à dessiner. `ListPage` n’a pas d’en-tête : son titre est celui de la barre du haut. Ne mélange pas le hook et des `actions` de gabarit dans une même page : la dernière série déclarée gagne. Le hook sert à une page sans ces gabarits. `DetailPage` garde ses actions dans son en-tête ; un panneau garde les siennes. Des vues ne sont pas des actions : ce sont des onglets fixes de la section (PLACEMENT.md, section 5).

Actions normées de `socle-ui` (D-499) : `kind: "refresh"` (Actualiser), `"copy"` (Copier), `"openFolder"` (Ouvrir le dossier), `"openEditor"` (Ouvrir dans l’éditeur). L’icône et le raccourci viennent du socle ; ne les donne pas. `refresh` montre l’attente pendant `isRefreshing`. `copy` copie `copyValue` (texte, ou fonction qui le donne au clic), puis appelle `onPress` s’il est donné ; dans la barre du haut, la copie se fait dans le cadre et Alfred notifie « Copié » (ou `success`).

### F5 : actualiser la page

F5 actualise la page affichée, où que soit le focus (coquille, page, panneau), sans recharger la fenêtre. Mod+R (Cmd+R sur Mac, Ctrl+R ailleurs) fait de même, comme dans le socle. La page n’a rien à écrire. Alfred lance, dans cet ordre :

1. son action « Actualiser » : celle de `kind: "refresh"` ou qui porte `shortcut: "F5"` (affiché dans l’info-bulle), sinon celle dont le libellé est « Actualiser » ou finit par « (F5) ». Désactivée, ou sous une modale, elle ne part pas, et rien d’autre non plus ;
2. l’action de `kind: "refresh"` ou de même libellé placée par `useTopBarActions` ;
3. sans cette action, une relecture des données que la page suit (`useAsync`, `useAlfredState`).

Une page qui n’a rien de cela ne fait rien et garde son état. Une page qui traite F5 elle-même (`keydown` puis `preventDefault()`, un terminal) garde la main tant que le focus est dans son cadre.

```tsx
{ id: "actualiser", label: "Actualiser", kind: "refresh", isRefreshing: tickets.loading, onPress: tickets.refresh }
```

### Résumé de la barre du haut : `useTopBarSummary` (retiré)

La barre du haut n’a plus de résumé (socle-ui 0.4.0, D-253). `useTopBarSummary` reste exporté pour les pages anciennes et ne fait rien. Un chiffre clé va dans l’en-tête du gabarit, dans le libellé d’un onglet (« En retard (3) ») ou dans le contenu de la page.

### Entrées du menu de gauche : `menu`, `useMenuEntryAction`

```ts
menu.setZone(options: { title?: string; order?: "page" | "user"; visible?: number }, target?: { page?: string }): Promise<void>;
menu.setEntries(entries: MenuEntry[], target?: { page?: string }): Promise<void>;   // remplace toute la zone (200 au plus)
menu.updateEntry(id: string, patch: Partial<MenuEntry>, target?: { page?: string }): Promise<void>; // null efface un champ
menu.removeEntry(id: string, target?: { page?: string }): Promise<void>;
menu.clear(target?: { page?: string }): Promise<void>;                               // retire la zone
useMenuEntryAction(handler: (event: { entry: string; action: string; value?: string }) => void): void;

interface MenuEntry {
  id: string;                 // propre à la zone : identifiant du produit, de la ligne…
  label: string;              // une ligne, 120 caractères au plus
  icon?: string;              // nom Lucide ; sans icône, la pastille d’état tient lieu de glyphe
  color?: "steel" | "blue" | "violet" | "pink" | "red" | "orange" | "green" | "teal";
  status?: "ok" | "warning" | "error" | "running" | "waiting"; // pastille : bon, à surveiller, en échec, au travail, réponse attendue
  badge?: number;             // compteur en pastille, comme `badge`
  page?: string;              // autre page du module ouverte au clic (« vue »), sinon la page de la zone
  actions?: Array<{ id: string; label: string; icon: string; function?: string }>; // 3 au plus, au survol
}
```

Quand choisir des entrées, une section du menu ou un onglet : PLACEMENT.md, section 4.

Une page peut, en plus de ses onglets, faire apparaître des **entrées** dans le menu de gauche : une par produit, par client, par tableau suivi. Elles forment **sa zone**, sous l’entrée de sa section, après un petit séparateur, avec un titre facultatif (« Produits ») qui la replie. Un clic sur une entrée ouvre la page (ou la page `page` du module) **avec cette entrée** : la page la lit dans `usePageContext()?.entry` et montre l’objet choisi ; son panneau reçoit la même entrée. L’entrée de la section, elle, ouvre la page sans entrée (`entry` vaut `null`) : la page montre alors sa vue d’ensemble.

- La zone est conservée d’un lancement à l’autre, comme le compteur. La page la recalcule depuis sa source (table, fichier, service) à son chargement et après chaque écriture ; une fonction planifiée ou abonnée à un événement la tient à jour quand la page est fermée, en nommant la page : `menu.setEntries(entrees, { page: "produits" })`.
- `menu.setEntries` remplace toute la liste : c’est le moyen simple de la régénérer depuis une requête. `menu.updateEntry` change l’état ou le compteur d’une seule entrée.
- `order: "page"` (défaut) garde l’ordre donné ; `order: "user"` laisse l’utilisateur déplacer les entrées (Alt+↑, Alt+↓), Alfred retient son ordre et range les nouvelles à la fin. `visible: 5` montre cinq entrées puis « Afficher plus » ; l’entrée ouverte reste toujours visible.
- `page` (dans `target`) nomme une autre page du même module, jamais celle d’un autre module ; une copie de page (« liste@recette ») a sa propre zone. Masquer la page masque sa zone.
- Les **actions** s’affichent en icônes au survol ou au focus de la ligne. Sans `function`, la page les reçoit par `useMenuEntryAction` : Alfred l’ouvre avec l’entrée puis lui remet l’action (même si elle n’était pas affichée). Avec `function`, la fonction du module est appelée avec `{ entry, action, page }`, sans ouvrir la page. L’action `rename` ouvre la saisie du libellé dans la ligne (F2 aussi) et remet `value`, le nouveau libellé : la page l’enregistre dans sa source puis met l’entrée à jour.
- Une entrée invalide (état ou couleur hors liste, libellé vide, identifiant en double) fait refuser tout l’appel, sans rien changer.

```tsx
// pages/produits.tsx : une entrée par produit, avec son état ; l’entrée ouverte montre son produit.
import { db, menu, useAsync, useMenuEntryAction, usePageContext } from "@alfred/sdk";

async function publierMenu() {
  const produits = await db.query<{ id: string; nom: string; etat: string; alertes: number }>(
    "SELECT id, nom, etat, alertes FROM produits_liste ORDER BY nom",
  );
  await menu.setZone({ title: "Produits", order: "user", visible: 8 });
  await menu.setEntries(produits.map((produit) => ({
    id: produit.id,
    label: produit.nom,
    icon: "box",
    status: produit.etat === "ko" ? "error" : "ok",
    badge: produit.alertes,
    actions: [{ id: "rename", label: "Renommer", icon: "pencil" }, { id: "archive", label: "Archiver", icon: "archive" }],
  })));
}

export default function Produits() {
  const entry = usePageContext()?.entry ?? null;
  const produits = useAsync(async () => { await publierMenu(); return db.query("SELECT * FROM produits_liste"); }, []);
  useMenuEntryAction(async ({ entry, action, value }) => {
    if (action === "rename" && value) await db.execute("UPDATE produits_liste SET nom = ? WHERE id = ?", [value, entry]);
    if (action === "archive") await db.execute("UPDATE produits_liste SET archive = 1 WHERE id = ?", [entry]);
    await publierMenu();
    produits.reload();
  });
  // entry === null : vue d’ensemble ; sinon le produit choisi dans le menu.
  …
}
```

### Sections du menu : `menu.addSection`

```ts
menu.addSection(section: { id: string; title: string; page?: string }): Promise<boolean>; // vrai si nouvelle
menu.removeSection(id: string): Promise<boolean>;     // faux si elle n’était plus au menu
menu.listSections(): Promise<Array<{ id: string; title: string; page: string }>>;
menu.setEntries(entries, { section: "atlas" });       // ses entrées : mêmes formes que la zone
usePageContext()?.entry;                               // { id, label, section: "atlas" } pour une entrée d’une section
```

Quand le module ajoute au menu de gauche des entrées pour une notion de l’utilisateur (un projet, un client suivi, un chantier), elles vont dans **une section** : un titre repliable (« Atlas »), avec les entrées dessous, une par ligne, chacune avec son icône. C’est l’usage qui la crée, pas le `module.json`.

- `id` est propre au module (minuscules, chiffres, tirets : « atlas »). `addSection` avec un `id` qui existe déjà change son titre, sans doublon : appelle-la quand la notion est créée ou renommée.
- `page` : la page du module qu’ouvre une entrée qui ne nomme pas la sienne. Par défaut, la page qui crée la section ; une fonction la nomme toujours.
- **Entrées** : `menu.setZone`, `setEntries`, `updateEntry`, `removeEntry` et `clear` avec `{ section: "atlas" }`, aux mêmes règles que la zone (état, compteur, deux actions au survol, `visible` pour « Afficher plus »). Donne une `icon` Lucide à chaque entrée ; sans icône, un point. Un clic ouvre la page de la section (ou `page` de l’entrée) avec l’entrée : la page la lit dans `usePageContext()?.entry`, avec `section`. Une section sans entrée ne s’affiche pas.
- **Place** : sous les entrées du menu, avec les autres sections, dans l’ordre de création. L’utilisateur la replie ; Alfred s’en souvient.
- **Retrait** : par la page ou une fonction, `menu.removeSection(id)` ; ses entrées partent avec elle, les données du module restent.
- **Enregistrement** : dans l’espace (`alfred.json`, `createdSections`, avec le module d’origine) ; chaque création, renommage ou retrait fait un commit dans l’historique de l’espace (« Section « Atlas » créée par le module projets »), annulable comme les autres. Les entrées restent sur le poste, comme une zone. Le module désinstallé emporte ses sections.
- 50 sections au plus par module. Une fonction en script (bash, Python) n’a pas `menu` ; une fonction TypeScript, si.

```tsx
// pages/liste.tsx (module projets) : « Nouveau projet » crée la notion, sa section et ses lots.
const creer = async (nom: string) => {
  const id = nom.toLowerCase().normalize("NFD").replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
  await db.execute("INSERT INTO projets_projets (id, nom) VALUES (?, ?)", [id, nom]);
  await menu.addSection({ id, title: nom, page: "projet" });
  await menu.setEntries([{ id: "lot-1", label: "Lot 1", icon: "package", status: "running" }], { section: id });
};

// pages/projet.tsx : un clic sur un lot ouvre cette page avec le lot et son projet.
const entry = usePageContext()?.entry; // { id: "lot-1", label: "Lot 1", section: "atlas" }
// Le projet supprimé : sa section s’en va.
const supprimer = async (projet: string) => {
  await db.execute("DELETE FROM projets_projets WHERE id = ?", [projet]);
  await menu.removeSection(projet);
};
```

### Onglet sur un élément : `views.open`, `views.close`

Ouvrir un élément (un ticket, un client, un document) ajoute un **onglet fermable** dans la barre du haut, après les onglets fixes de la section (D-021). L’onglet rouvre la même page, ou une autre page du module (`page`), **sur cet élément** : la page le lit dans `usePageContext()?.view` ; son panneau reçoit le même. Dans un onglet fixe, `view` vaut `null` : la page montre sa vue d’ensemble.

- `id` identifie l’élément : rouvrir le même `id` (sur la même page) active l’onglet déjà ouvert, sans doublon ; son libellé et ses `params` suivent la dernière ouverture.
- `label` est le nom de l’élément (« PROJ-42 Paiement refusé ») : une ligne, coupée à 120 caractères. `params` : un objet JSON de 16 Kio au plus ; un identifiant suffit, la page recharge le reste.
- L’onglet ouvert devient l’onglet actif. Sa croix le ferme (clic du milieu, Suppr aussi) ; fermer l’onglet actif affiche celui de gauche. Les onglets fixes n’ont pas de croix.
- Dix onglets ouverts au plus par section : au-delà, le plus ancien se ferme. Trop d’onglets pour la largeur : la rangée défile et un chevron les liste tous (D-027).
- Les onglets ouverts et l’onglet actif sont mémorisés par section d’un lancement à l’autre, sur ce poste (pas dans l’espace, pas dans Git).
- `views.close(id)` ferme l’onglet de cet élément ouvert par le module dans la section ; `views.close()`, celui que montre la page (après une suppression, par exemple). Rend `false` si rien n’était ouvert.
- Une page ou son panneau seulement : une fonction n’ouvre pas d’onglet, ni une page placée dans les Réglages. « Ouvrir dans une nouvelle fenêtre » emporte l’onglet affiché dans sa fenêtre.
- Onglet ou fenêtre ? Un élément qu’on consulte dans le fil du travail : un onglet. Un élément qu’on garde à côté (journal, console) : `shell.openWindow`. Une entrée du menu (`menu.setEntries`) : un objet qu’on suit en permanence.

```tsx
// pages/tickets.tsx (module jira) : la liste ouvre chaque ticket dans un onglet ; l’onglet montre le ticket.
import { ListPage } from "socle-ui";
import { functions, useAlfredState, usePageContext, views } from "@alfred/sdk";

export default function Tickets() {
  const view = usePageContext()?.view ?? null;
  return view ? <Ticket cle={String(view.params?.key ?? view.id)} /> : <Liste />;
}

function Liste() {
  const tickets = useAlfredState<{ id: string; key: string; summary: string }[]>("mes-tickets");
  return (
    <ListPage
      title="Mes tickets"
      rows={tickets.data}
      columns={[{ id: "key", label: "Clé" }, { id: "summary", label: "Résumé" }]}
      empty={{ title: "Aucun ticket" }}
      // Double-clic ou Entrée : un onglet par ticket (ListPage : « l’ouverture ajoute une vue fermable »).
      onOpen={(ticket) => void views.open({ id: ticket.key, label: `${ticket.key} ${ticket.summary}`, params: { key: ticket.key } })}
    />
  );
}

function Ticket({ cle }: { cle: string }) {
  const ticket = useAlfredState("ticket", { key: cle });
  // Le ticket supprimé : son onglet se ferme, la liste revient (ses états affichés se relisent : `supprimer` est une écriture).
  const supprimer = async () => { await functions.call("supprimer", { key: cle }); await views.close(); };
  …
}
```

### Fenêtre sur un élément précis : `shell.openWindow(page, { params, key, title })`

Une page ouvre une autre page du module seule dans sa fenêtre, sur un élément précis : le journal d’une exécution, la console d’un conteneur, une spécification. La page de la fenêtre lit `usePageContext()?.params` (son panneau aussi) ; ailleurs, `params` vaut `null`.

- `params` est un objet JSON de 16 Kio au plus : un identifiant suffit, la page recharge le reste.
- `key` : la même clé ramène au premier plan la fenêtre déjà ouverte, une autre clé en ouvre une autre. Sans `key`, la clé est celle des paramètres ; sans paramètres, une fenêtre par page.
- `title` précède le titre de la page dans la barre de la fenêtre : « Build #42 — Journal ».
- « Ouvrir dans une fenêtre » d’une entrée du menu (action `window`) ouvre sa page sur cette entrée, une fenêtre par entrée : la page y lit `usePageContext()?.entry` comme dans la fenêtre principale.
- La page Agent ne s’ouvre pas encore seule dans sa fenêtre.

```ts
await shell.openWindow("journal", { params: { build: 42 }, key: `build-42`, title: "Build #42" });
// pages/journal.tsx
const build = usePageContext()?.params?.build;
```

### Notifications et compteur : `shell.notify`, `badge`

```ts
shell.notify(options: {
  title: string;
  description?: string;
  tone?: "info" | "success" | "warning" | "error";
  persistent?: boolean; // reste à l’écran jusqu’à ce qu’on la ferme ou qu’on choisisse une action
  actions?: Array<{     // deux au plus ; une seule cible par action
    label: string;
    navigate?: string;  // page ouverte (« executions », ou « module/page »), avec `entry` : sur une entrée de sa zone du menu
    entry?: string;
    window?: { page: string; params?: object; key?: string; title?: string }; // fenêtre sur un élément précis
    function?: { id: string; input?: unknown };                              // fonction du module
  }>;
}): Promise<void>;
badge.set(count: number, options?: { page?: string }): Promise<{ count: number }>;      // 0 efface la pastille
badge.increment(by?: number, options?: { page?: string }): Promise<{ count: number }>; // 1 par défaut, négatif pour retirer
badge.clear(options?: { page?: string }): Promise<{ count: number }>;                  // remise à zéro
```

`shell.notify` affiche toujours la notification dans Alfred : une surimpression en bas à droite, puis le centre de notifications (la cloche). Quand aucune fenêtre d’Alfred n’est au premier plan, elle part aussi au centre de notifications du système (titre et description, sans `tone`), si l’utilisateur l’a permis au système. Si l’utilisateur l’a choisi (Réglages › Voix), le titre et la description sont aussi lus à voix haute : écris-les comme une phrase courte qui se comprend à l’oral. Notifie ce qui demande son attention (un message reçu, une tâche planifiée terminée ou en échec) ; jamais pour confirmer une action qu’il vient de faire à l’écran (le changement visible suffit), jamais en boucle.

`badge` règle le compteur de la page : une pastille avec ce nombre apparaît sur l’entrée de sa section dans le menu de gauche (la somme des onglets de la section) et sur son onglet, tant qu’il est supérieur à zéro. Le compteur dit combien d’éléments attendent l’utilisateur : messages non lus, demandes à traiter. Il est conservé d’un lancement à l’autre, et Alfred ne le remet jamais à zéro de lui-même : c’est la page qui le fait, quand l’utilisateur a vu ou traité les éléments.

- Sans `page`, le compteur est celui de la page qui appelle ; un panneau règle celui de sa page.
- `page` nomme une autre page du même module (« boite », ou « boite@suffixe » pour l’une de ses copies) ; jamais celle d’un autre module. Depuis une copie (« liste@recette »), une page nommée sans suffixe est sa copie de même suffixe, si elle existe.
- Une fonction (planifiée, webhook) nomme toujours la page : c’est ainsi qu’un relevé fait en arrière-plan prévient l’utilisateur alors que la page est fermée.
- Les **actions** d’une notification sont des boutons. La surimpression montre la première ; la cloche garde les deux, une fois chacune : « Journal » ouvre la fenêtre de l’exécution, « Relancer » appelle une fonction du module. Elles sont vérifiées au moment de la notification (page de l’espace, fonction du même module, deux au plus) : une action mal formée fait refuser la notification. Une notification du système (Alfred en arrière-plan) n’a pas de boutons. `persistent` est réservé à ce qui attend l’utilisateur (un échec à examiner) ; une fin d’exécution ordinaire disparaît seule.
- Pour un nombre que la page sait recompter, préfère `badge.set` (le total exact) à `badge.increment`.

```ts
// functions/relever.ts : planifiée toutes les 10 minutes.
import { badge, client, db, shell } from "@alfred/sdk";

export default async function () {
  const { body } = await client("messagerie").get<{ id: string; sujet: string }[]>("/messages", { nonLus: true });
  const connus = await db.query<{ id: string }>("SELECT id FROM courrier_messages");
  const nouveaux = body.filter((message) => !connus.some((ligne) => ligne.id === message.id));
  for (const message of nouveaux)
    await db.execute("INSERT INTO courrier_messages (id, sujet, lu) VALUES (?, ?, 0)", [message.id, message.sujet]);
  const [{ total }] = await db.query<{ total: number }>("SELECT COUNT(*) AS total FROM courrier_messages WHERE lu = 0");
  await badge.set(total, { page: "boite" });
  if (nouveaux.length > 0)
    await shell.notify({ title: `${nouveaux.length} nouveau${nouveaux.length > 1 ? "x" : ""} message${nouveaux.length > 1 ? "s" : ""}`, description: nouveaux[0].sujet });
  return { nouveaux: nouveaux.length };
}
```

```tsx
// pages/boite.tsx : ouvrir un message le marque lu et recompte.
import { badge, db } from "@alfred/sdk";

export async function marquerLu(id: string) {
  await db.execute("UPDATE courrier_messages SET lu = 1 WHERE id = ?", [id]);
  const [{ total }] = await db.query<{ total: number }>("SELECT COUNT(*) AS total FROM courrier_messages WHERE lu = 0");
  await badge.set(total);
}
```

## 9. Fichiers : `files`

```ts
interface FileInfo { id: string; name: string; mime: string; size: number; sha256: string; createdAt: string }
files.save(options: { name: string; data?: string; text?: string; mime?: string }): Promise<FileInfo>; // data : base64
files.list(options?: { prefix?: string; limit?: number }): Promise<FileInfo[]>; // plus récent d’abord, 500 par défaut
files.get(id: string): Promise<FileInfo>;
files.read(id: string): Promise<{ info: FileInfo; data: string }>; // data : base64
files.readText(id: string): Promise<string>;
files.remove(id: string): Promise<void>;
files.dataUrl(id: string): Promise<string>;  // image de 5 Mo au plus, pour <Image src>
// Page ou panneau seulement (un geste de l’utilisateur) :
files.pick(options?: { accept?: string[]; multiple?: boolean }): Promise<FileInfo[]>; // accept : ["pdf", "png"] ; [] s’il annule
files.export(id: string): Promise<boolean>; // « Enregistrer sous… » ; false s’il annule
files.open(id: string): Promise<void>;      // application du système
// Page ou panneau : fichiers glissés depuis le Finder n’importe où sur la page (ci-dessous)
useFileDrop(options: { accept?: string[]; onFiles: (files: FileInfo[]) => void; enabled?: boolean }): {
  isDraggingFiles: boolean; // à passer au gabarit : cadre de dépôt
  isImporting: boolean;     // copie en cours
};
```

Alfred range les fichiers du module hors de l’espace versionné (`.alfred/files/<module>/`), les copie avec les sauvegardes et les supprime avec le module. Chaque module ne voit que les siens. 50 Mo par fichier ; `mime` se déduit de l’extension du nom. Garde l’`id` dans une table du module pour relier le fichier à une ligne (une facture, un ticket). `files.open` montre dans le Finder, au lieu de l’ouvrir, un fichier qui s’exécuterait (script, application).

Pour afficher un fichier du module (PDF, image, document Word, présentation PowerPoint, classeur .xlsx ou .ods), `DocumentViewer` de `socle-ui` reçoit ses octets : `const { info, data } = await files.read(id)`, puis `<DocumentViewer label={info.name} data={Uint8Array.from(atob(data), (c) => c.charCodeAt(0))} name={info.name} type={info.mime} loadPdf={loadPdf} loadOffice={loadOffice} onDownload={() => files.export(id)} />` (`loadPdf` et `loadOffice` de `@alfred/sdk` ; DESIGN.md, section 8). Un texte Markdown s’affiche avec `Markdown` de `socle-ui/markdown`.

```tsx
import { db, files, shell } from "@alfred/sdk";

export async function joindreFacture(ticket: number) {
  const [fichier] = await files.pick({ accept: ["pdf"] });
  if (!fichier) return;
  await db.execute("INSERT INTO support_pieces (ticket, fichier, nom) VALUES (?, ?, ?)", [ticket, fichier.id, fichier.name]);
  void shell.notify({ title: "Facture jointe", description: fichier.name, tone: "success" });
}
```

### Fichiers déposés sur la page : `useFileDrop`

Un fichier glissé depuis le Finder (ou l’Explorateur) n’importe où sur la page s’ajoute comme par `files.pick`. Alfred capte le dépôt, copie chaque fichier dans ceux du module (50 Mo au plus, types de `accept`), puis appelle `onFiles` avec leurs `FileInfo`. Un fichier refusé (autre type, trop gros, dossier) n’est pas copié : Alfred dit à l’utilisateur pourquoi. Passe `isDraggingFiles` au gabarit (`ListPage`, `Page` ou `ChatPage`) : il montre le cadre « Déposez… » sur toute la page pendant le survol, et `dropLabel` dit ce qui se passe. `isImporting` est vrai pendant la copie (`isLoading` d’une `ListPage`). N’écris jamais `onDropFiles` : le cadre de la page ne voit pas le dépôt.

Le dépôt complète l’action, il ne la remplace pas : garde l’action « Ajouter… » (`files.pick`) du gabarit, pour le clavier et pour qui ne glisse pas. Une page ou un panneau ; dans un cadre, la déclaration la plus récente reçoit les fichiers. Une conversation d’agent ouverte dans le panneau de droite garde les fichiers déposés sur elle. `enabled: false` rend le dépôt (pendant un envoi, ou dans un état où l’ajout n’a pas de sens).

```tsx
import { db, files, notifyActionError, useAsync, useFileDrop, type FileInfo } from "@alfred/sdk";
import { Upload } from "lucide-react";
import { ListPage } from "socle-ui";

interface Document { id: string; nom: string; etat: string; ajout: string }
const COLONNES = [{ id: "nom", label: "Nom" }, { id: "etat", label: "État" }, { id: "ajout", label: "Ajouté", type: "date" }] as const;

export default function Documents() {
  const documents = useAsync(() => db.query<Document>("SELECT id, nom, etat, ajout FROM docs_documents ORDER BY ajout DESC"), []);
  const ajouter = async (fichiers: FileInfo[]) => {
    for (const fichier of fichiers)
      await db.execute("INSERT INTO docs_documents (id, fichier, nom, etat, ajout) VALUES (?, ?, ?, 'attente', ?)", [
        crypto.randomUUID(), fichier.id, fichier.name, new Date().toISOString(),
      ]);
    documents.reload();
  };
  const depot = useFileDrop({ accept: ["pdf"], onFiles: (fichiers) => void ajouter(fichiers) });
  return (
    <ListPage
      title="Documents"
      rows={documents.data}
      columns={COLONNES}
      empty={{ title: "Aucun document", description: "Ajoutez des PDF, ou déposez-les sur la page." }}
      actions={[{ id: "ajouter", label: "Ajouter des PDF", icon: <Upload size={16} />, primary: true,
        onPress: async () => ajouter(await files.pick({ accept: ["pdf"], multiple: true })) }]}
      isDraggingFiles={depot.isDraggingFiles}
      dropLabel="Déposez les PDF pour les ajouter"
      isLoading={documents.refreshing || depot.isImporting}
      onActionError={notifyActionError}
    />
  );
}
```

## 10. Documents : `documents`

```ts
type CellValue = string | number | boolean | null;
type DocumentBlock =
  | { type: "heading"; text: string; level?: 1 | 2 | 3 }
  | { type: "paragraph"; text: string }           // "\n" force un retour à la ligne
  | { type: "list"; items: string[]; ordered?: boolean }
  | { type: "table"; columns: string[]; rows: CellValue[][]; widths?: number[] } // widths : relatives
  | { type: "pageBreak" };
documents.pdf(options: { name: string; title?: string; blocks: DocumentBlock[] }): Promise<FileInfo>;
documents.csv(options: { name: string; columns?: string[]; rows: CellValue[][]; separator?: string }): Promise<FileInfo>;
documents.xlsx(options: { name: string; sheets: { name?: string; columns?: string[]; rows: CellValue[][] }[] }): Promise<FileInfo>;
documents.docx(options: { name: string; title?: string; blocks: DocumentBlock[] }): Promise<FileInfo>;
type DocumentSlide = {
  title?: string;
  text?: string;          // texte sans puce sous le titre ; "\n" sépare les paragraphes
  bullets?: string[];
  table?: { columns?: string[]; rows: CellValue[][] };
  notes?: string;         // notes de l’orateur
};
documents.pptx(options: { name: string; title?: string; slides: DocumentSlide[] }): Promise<FileInfo>;
documents.extractText(id: string): Promise<{
  text: string;
  pages: number | null;   // pages d’un PDF, diapositives d’une présentation
  truncated: boolean;
  ocrPages?: number[];    // pages (dès 1) lues par l’OCR
  unreadPages?: number[]; // pages scannées restées sans texte : modèle d’OCR pas installé
  sheets?: string[];      // feuilles d’un classeur
  description?: string;   // image presque sans texte : sa description (aussi ajoutée à text)
  descriptionError?: string; // la description a échoué : text n’a que l’OCR
}>;
documents.ocr(id: string): Promise<{
  text: string;
  pages: number | null;
  lines: { text: string; confidence: number; box: [number, number, number, number] }[] | null; // image seulement
}>;
```

- Chaque document produit devient un fichier du module (section 9) : propose ensuite `files.open(id)` ou `files.export(id)` à l’utilisateur. L’extension est ajoutée au nom si elle manque.
- PDF : A4, police Helvetica, pages numérotées dès la deuxième, en-tête d’un tableau répété sur chaque page. Pas d’image ni de couleur. Les caractères hors de l’alphabet latin (emoji, idéogrammes) deviennent « ? ». Formate toi-même les nombres et les dates (`toLocaleString("fr-FR")`) : une cellule s’imprime telle qu’elle est donnée.
- CSV : UTF-8 avec BOM, `;` par défaut (Excel en français) ; `separator: ","` pour un autre outil.
- Excel : un nombre ou un booléen reste une valeur de cellule, le reste est du texte ; en-têtes en gras et figés, colonnes ajustées.
- Word : A4, mêmes blocs que le PDF, avec les styles de Word (Titre, Titre 1 à 3, listes, tableau à en-tête répété) : l’utilisateur peut le retoucher dans Word. Police Calibri, tous les caractères passent.
- PowerPoint : 16:9, thème sobre. `title` ajoute une diapositive de titre en tête (et `text` sert alors de sous-titre). Une diapositive porte un titre, un texte, des puces et un tableau, chacun facultatif ; avec un tableau, garde peu de puces. Pas d’image.
- `extractText` lit un PDF (pages séparées par `\f`, `pages` leur nombre), un Word `.docx` (pas l’ancien `.doc`), une présentation `.pptx` (diapositives séparées par `\f`, avec leurs notes après « Notes : » ; pas l’ancien `.ppt`), un classeur `.xlsx`, `.xls`, `.xlsb` ou `.ods` (feuilles séparées par `\f`, chacune `# Nom` puis une ligne par rangée, cellules séparées par une tabulation, dates en jour/mois/année), une image ou un fichier texte. Au-delà de 2 millions de caractères, le texte est coupé (`truncated`). Pour un résumé ou une extraction de champs, passe ce texte à `ai.oneShot`.
- OCR : une image, et toute page de PDF presque sans texte (un PDF scanné), sont lues par l’OCR local d’Alfred (PP-OCRv6 de PaddleOCR, 50 langues dont le français, sur l’ordinateur, rien n’est envoyé). Son modèle (30 Mo) se télécharge une fois, avec l’accord de l’utilisateur, dans Réglages › Modèles › Voir, entendre, chercher. Sans lui, `extractText` refuse une image (le message dit où l’installer) et liste dans `unreadPages` les pages scannées restées vides : dis-le à l’utilisateur au lieu de traiter le document comme vide. Compte environ 0,3 s par image ou par page scannée : un gros PDF scanné se lit dans une tâche de fond (section 11), pas dans une fonction de 120 secondes.
- `documents.ocr` force l’OCR : sur une image, il rend aussi chaque ligne avec sa certitude et son cadre en pixels ; sur un PDF, il lit toutes les pages en images, même celles qui ont du texte.
- Image presque sans texte (photo de visite, schéma sans légende) : si la compréhension des images est réglée, `extractText` ajoute sa description à `text` (« Description de l’image : … », avec des mots-clés) et la rend dans `description`. Range ce texte dans une colonne indexée (`search`, `semantic` du `module.json`) : l’image se retrouve par ce qu’elle montre. Compte quelques secondes de plus par image la première fois ; une image déjà décrite ne l’est pas deux fois. `descriptionError` dit un échec : ne le prends pas pour une image vide.

**Compréhension des images** (`vision`) : décrire une photo, un schéma, un graphique ou une capture d’écran, ou répondre à une question dessus. Le calcul se fait sur l’ordinateur (modèle Qwen-VL téléchargé dans Réglages › Modèles › Voir, entendre, chercher) ou par le service d’IA choisi par l’utilisateur ; sans l’un ni l’autre, l’appel échoue avec `error.detail.code === "ai-setup"` (le module le dit à l’utilisateur, qui configure la capacité « Compréhension des images »).

```ts
vision.describe(id: string): Promise<{ text: string; model: string; seconds: number; cached: boolean }>;
vision.ask(id: string, question: string): Promise<{ text: string; model: string; seconds: number }>;
vision.status(): Promise<{ ready: boolean; where: "local" | "remote" | null; model: string | null }>;
```

- `id` : une image du module (PNG, JPEG, WebP, GIF). La réponse est en français. `describe` finit par une ligne « Mots-clés : ».
- Quelques secondes par image sur la carte graphique ; sur le processeur seul, jusqu’à une minute : une série d’images passe par une tâche de fond (section 11).
- Lire du texte exact (montants, numéros) : `documents.extractText` (OCR) est plus rapide et plus sûr. `vision.ask` sert à comprendre : « que montre ce graphique ? », « combien de pièces sur ce plan ? ».

```ts
import { db, documents, files } from "@alfred/sdk";

export async function exporterFactures() {
  const lignes = await db.query<{ client: string; montant: number }>("SELECT client, montant FROM compta_factures");
  const pdf = await documents.pdf({
    name: "Factures",
    title: "Factures de novembre",
    blocks: [
      { type: "paragraph", text: `${lignes.length} factures.` },
      {
        type: "table",
        columns: ["Client", "Montant"],
        rows: lignes.map((l) => [l.client, l.montant.toLocaleString("fr-FR", { style: "currency", currency: "EUR" })]),
        widths: [3, 1],
      },
    ],
  });
  await files.export(pdf.id);
}
```

## 11. Tâches de fond : `jobs`

Pour un travail plus long que les 120 secondes d’une fonction (importer des milliers de lignes, relever tout un service page par page), découpe-le en **étapes** : Alfred rappelle la fonction du module tant qu’elle ne rend pas `done: true`, en lui passant l’état que l’étape précédente a rendu. L’état est gardé : si Alfred se ferme, la tâche reprend à la même étape à la réouverture. L’utilisateur la suit, l’annule ou la reprend sur la page Activité, et il est notifié quand elle se termine ou échoue.

```ts
jobs.start(fonction: string, input?: unknown, options?: { title?: string }): Promise<Job>; // fonction du module
jobs.get(id: string): Promise<Job>;
jobs.list(options?: { status?: JobStatus; limit?: number }): Promise<Job[]>; // tâches du module, plus récentes d’abord
jobs.cancel(id: string): Promise<Job>;  // tout de suite si elle attend, après l’étape en cours sinon
jobs.resume(id: string): Promise<Job>;  // une tâche en échec ou annulée repart de son étape
type JobStatus = "queued" | "running" | "done" | "failed" | "cancelled";
interface Job { id; title; status: JobStatus; step: number; progress: number | null; message: string | null; result: unknown; error: string | null; createdAt; finishedAt; … }

// Chaque étape, la fonction reçoit :
interface JobStep<Input, State> { input: Input; state: State | null; step: number; job: { id: string; title: string } }
// et rend :
{ state?: unknown; progress?: number /* 0 à 1 */; message?: string; done?: boolean; result?: unknown }
```

- Une étape qui rend un `state` (sans `done: true`) ou `done: false` est suivie d’une autre ; sinon la tâche est terminée, avec `result` (ou la sortie entière si la fonction ne rend aucun de ces champs).
- Une étape tient en moins de 120 secondes : traite un lot (une page d’API, 500 lignes) et rends où tu en es. Une étape qui échoue est retentée deux fois ; au troisième échec, la tâche passe en échec avec le message de l’erreur.
- Une seule tâche avance à la fois par module (trois en tout) ; les autres attendent. Une étape doit pouvoir être rejouée sans dégât (après une fermeture d’Alfred, la dernière peut repasser) : écris avec `INSERT OR REPLACE` ou vérifie avant d’insérer.
- La fonction se déclare comme toute autre (`declare_function`) ; elle peut être en script. `read_journal` (`kind: "job"`) montre les fins et les échecs.

```ts
// functions/importer-contacts.ts
import { client, db, type JobStep } from "@alfred/sdk";

export default async function ({ state }: JobStep<{}, { page: number }>) {
  const page = state?.page ?? 1;
  const { body } = await client("crm").get<{ contacts: { id: string; nom: string }[]; pages: number }>("/contacts", { page });
  for (const contact of body.contacts)
    await db.execute("INSERT OR REPLACE INTO annuaire_contacts (id, nom) VALUES (?, ?)", [contact.id, contact.nom]);
  if (page >= body.pages) return { done: true, result: { pages: body.pages } };
  return { state: { page: page + 1 }, progress: page / body.pages, message: `Page ${page} sur ${body.pages}` };
}
```

```tsx
// Dans une page : lancer, puis suivre (rien ne se recharge seul : relis avec `reload()`, par exemple chaque seconde).
const tache = await jobs.start("importer-contacts", {}, { title: "Import des contacts du CRM" });
const suivi = useAsync(() => jobs.get(tache.id), [tache.id]);
useEffect(() => {
  const minuterie = setInterval(suivi.reload, 1000);
  return () => clearInterval(minuterie);
}, [suivi.reload]);
```

### Lancer une automatisation : `automations`

L’utilisateur crée ses automatisations dans Réglages › Automatisations (ou les demande à Alfred, qui les crée actives par `create_automation`). Une automatisation qui se déclenche « par un script » se lance depuis une page, une fonction TypeScript ou un script :

```ts
automations.trigger<Sortie>(id: string, data?: unknown): Promise<Sortie>; // rend la sortie de sa fonction
```

- Elle doit être validée et active ; sinon l’appel échoue, avec la raison, notée au Journal.
- Sa fonction reçoit son `input`, plus `event: { from: "module/fonction", data }`.
- Un seul passage à la fois : relancer pendant qu’elle tourne échoue (« le passage précédent n’est pas fini »).
- Bash ou PowerShell : `POST $ALFRED_SDK_URL/automations.trigger` avec `{"id": …, "event": …}` ; Python : `alfred.automations.trigger(id, data)`.

## 12. Recherche plein texte : `search`

Déclare l’index dans `module.json`, sur une table du module : Alfred crée l’index, le tient à jour à chaque écriture (pages, fonctions, migrations) et le reconstruit quand la déclaration ou la table change. Pas de table FTS ni de déclencheur à écrire dans une migration.

```json
"search": [{ "id": "notes", "table": "carnet_notes", "key": "id", "columns": ["titre", "texte"] }]
```

```ts
search.query(index: string, text: string, options?: { limit?: number; offset?: number; prefix?: boolean; raw?: boolean }):
  Promise<{ total: number; results: { key: string | number; score: number; snippet: string; parts: { text: string; match: boolean }[] }[] }>;
```

- `key` (`id` par défaut) : colonne rendue avec chaque résultat, pour relire la ligne avec `db.query`. `columns` : colonnes de texte cherchées. La table ne doit pas être `WITHOUT ROWID`.
- Sans accents ni casse (« ete » trouve « Été ») ; chaque mot doit apparaître, dans n’importe quel ordre, et peut n’être qu’un début de mot (« budg ete » trouve « budget de l’été » ; `prefix: false` pour exiger des mots entiers). La ponctuation saisie est ignorée.
- `raw: true` : le texte est une requête FTS5 (`"expression exacte"`, `OR`, `NOT`, `NEAR(a b)`, `titre: mot`) ; une erreur de syntaxe rejette la promesse (« Recherche mal formée… »).
- Résultats du plus pertinent au moins pertinent (`score`, plus grand = meilleur), `total` pour paginer avec `offset`. `parts` découpe l’extrait pour mettre les mots trouvés en gras.
- Une déclaration fausse (table ou colonne absente) apparaît dans `check` (`migrations`, fichier « module.json (search …) »).
- **Texte des fichiers** : `files` nomme les colonnes qui portent l’identifiant d’un fichier du module (`files.save`, section 9), ou une liste JSON d’identifiants. Le texte du fichier compte alors avec la ligne : PDF, Word, PowerPoint, classeur, texte, et les images et pages scannées lues par l’OCR local. Exemple : `{ "id": "pieces", "table": "compta_pieces", "key": "id", "columns": ["libelle"], "files": ["fichier"] }`. Le même champ vaut pour `semantic` (section 15).
  - Alfred lit les fichiers en arrière-plan, un à la fois : une ligne écrite est trouvée tout de suite par ses colonnes, puis par le texte de ses fichiers quand il est lu (environ 0,3 s par image ou page scannée, bien plus vite pour un fichier qui a déjà du texte). Un même contenu n’est lu qu’une fois par module.
  - Sans modèle d’OCR, les images et les pages scannées attendent ; elles sont lues dès que l’utilisateur l’installe (Réglages › Modèles › Voir, entendre, chercher). Un fichier qui ne se lit pas (zip, audio) ne compte pas. `semantic.status(index).files` donne ces comptes.
  - Un fichier retiré (`files.remove`) quitte les index. Chaque module n’indexe que ses propres fichiers.

```tsx
import { search, useAsync } from "@alfred/sdk";
import { List, Page, SearchInput } from "socle-ui";
import { useState } from "react";

export default function Recherche() {
  const [texte, setTexte] = useState("");
  const trouves = useAsync(() => search.query<number>("notes", texte, { limit: 20 }), [texte]);
  return (
    <Page toolbarAppearance="band" toolbar={<SearchInput label="les notes" onChange={({ text }) => setTexte(text)} />}>
      <List
        label="Notes trouvées"
        selectionMode="none"
        searchTerms={texte ? texte.split(/\s+/) : undefined}
        items={(trouves.data?.results ?? []).map((resultat) => ({ id: String(resultat.key), title: resultat.snippet }))}
      />
    </Page>
  );
}
```

## 13. Événements entre modules : `events`

Un module signale ce qui lui arrive (« un ticket est créé ») ; d’autres modules y réagissent avec une de leurs fonctions. Celui qui publie ne connaît pas ses abonnés : préfère un événement à l’appel direct de la fonction d’un autre module dès que plusieurs modules peuvent être intéressés, ou que le module qui publie ne doit pas dépendre d’eux.

```json
// modules/support/module.json
"events": { "publishes": [{ "id": "ticket-cree", "description": "Un ticket vient d’être créé.",
  "schema": { "type": "object", "properties": { "id": { "type": "integer" }, "titre": { "type": "string" } } } }] }

// modules/taches/module.json
"requires": [{ "module": "support" }],
"events": { "subscribes": [{ "event": "support/ticket-cree", "function": "creer-tache" }] }
```

```ts
events.publish(event: string, payload?: unknown, options?: { occurrence?: string }):
  Promise<{ event: string; subscribers: number; duplicate?: boolean }>;
// La fonction abonnée reçoit :
interface ModuleEvent<Payload> { event: string; from: string; payload: Payload; publishedAt: string }
```

- `publish` n’accepte que les événements déclarés dans `events.publishes` du module ; `id` en minuscules et tirets ; `schema` (facultatif) décrit le contenu pour les abonnés. Le contenu fait 256 Ko au plus : envoie un identifiant et l’essentiel, pas un fichier.
- `subscribes[].event` : « module/événement » (« événement » seul pour un événement du module lui-même) ; `function` : fonction du module abonné, sans préfixe.
- `occurrence` (1 à 200 caractères) : une occurrence déjà publiée pour cet événement ne l’est pas une seconde fois (`duplicate: true`, aucun abonné) — la règle « une fois par occurrence observée » d’une sonde qui revoit le même état.
- Un événement publié relance aussi les conversations d’agent qui l’attendent (`ai.watch`, `wait_for_event`).
- Livraison après coup, dans l’ordre de publication pour chaque abonné, même si Alfred a été fermé entre-temps ; `publish` n’attend pas les abonnés. Une fonction qui échoue est rappelée deux fois, puis la livraison reste en échec (journal, `kind: "event"`).
- Un module abonné à un module dont il ne dépend pas (`requires`) doit en avoir l’accord : l’utilisateur le donne à la première livraison, ou toi d’avance avec `grant_access` (`to` : « taches/* », `event` : « support/ticket-cree »).
- `check` signale (`events`) un abonnement à un événement que personne ne déclare et une fonction abonnée absente.

```ts
// modules/support : après l’insertion du ticket.
await events.publish("ticket-cree", { id: lastInsertId, titre });
```

```ts
// modules/taches/functions/creer-tache.ts
import { db, type ModuleEvent } from "@alfred/sdk";
export default async function ({ payload }: ModuleEvent<{ id: number; titre: string }>) {
  await db.execute("INSERT OR IGNORE INTO taches_taches (ticket, titre) VALUES (?, ?)", [payload.id, payload.titre]);
}
```

### La mémoire de l’utilisateur : `memory.note`

La mémoire est activée d’office pour chaque module ; l’utilisateur la coupe s’il le veut (Réglages › Mémoire, ou page du module). Un module secret n’y entre jamais. Chaque événement publié y entre de lui-même :
une ligne au journal du jour et, s’il a un contenu, une note. Les champs usuels du contenu sont repris : `titre` ou
`title`, `resume`, `compteRendu` ou `texte` (le corps), `participants` ou `personnes`, `projet`, `transcription` ou
`brut` (texte brut, effacé après la durée de conservation). Pour noter sans publier d’événement :

```ts
import { memory } from "@alfred/sdk";
await memory.note({
  title: "Point budget avec Marie",
  text: "Budget validé.\n\n- [decision] Budget Q1 à 12 k€\n- [action] Envoyer le devis @Alexandre pour le 2026-12-12",
  kind: "reunion",
  people: ["Marie Dupont"],
  raw: transcription,
}); // → { saved: false, reason } si l’utilisateur l’a coupée pour ce module, ou si le module est secret : ce n’est pas une erreur.
```

### Envoyer un fichier dans la mémoire : `memory.addFile`

Pour un module qui produit des fichiers (une transcription, un rapport). Le fichier reste dans la mémoire : il se cherche et se lit comme le reste. Deux étapes.

1. Déclare `memory` dans `module.json`. `help` dit ce qui part, en une phrase :

```json
"memory": { "help": "Le texte de chaque transcription." }
```

Les réglages du module montrent alors « Envoyer dans la mémoire ». Il est éteint : seul l’utilisateur l’active. Ne refais pas ce réglage dans une page.

2. Envoie le fichier quand il est prêt, depuis une page ou une fonction :

```ts
import { memory } from "@alfred/sdk";
const envoi = await memory.addFile({ name: `vocal-${id}.txt`, title: "Point budget", text: transcription, people: ["Marie Dupont"] });
// ou un fichier texte déjà rangé par `files.save` : memory.addFile({ file: fichier.id })
if (!envoi.saved) console.log(envoi.reason);
```

En Python : `alfred.call("memory.addFile", name="vocal-12.txt", text=texte)`.

| `status` | Sens |
| --- | --- |
| `saved`, `unchanged` | Le fichier est dans la mémoire (`saved: true`, `path`). `unchanged` : il y était déjà, identique. |
| `module-off` | « Envoyer dans la mémoire » est éteint dans les réglages du module. |
| `memory-off`, `paused` | L’utilisateur a coupé la mémoire pour ce module, ou elle est en pause. |
| `secret`, `examples` | Module aux données secrètes, ou données d’exemple : rien ne part. |

- Un refus n’est pas une erreur : le travail du module continue. `reason` se montre tel quel, seulement si l’utilisateur a demandé l’envoi lui-même.
- Le même `name` remplace le fichier précédent : donne un nom stable, tiré de l’identifiant de l’élément.
- Du texte seulement, 2 Mo au plus. Pour un PDF ou un document Word, envoie le texte rendu par `documents.extractText`.
- Publie un événement ou envoie un fichier, pas les deux pour le même contenu : il serait deux fois dans la mémoire.

## 14. Historique des données : `history`

Pour une table dont l’utilisateur doit pouvoir savoir qui a changé quoi, et revenir en arrière (fiches clients, contrats, réglages partagés), nomme-la dans `history` du `module.json` : Alfred garde chaque insertion, modification et suppression, avec la ligne avant et après, l’auteur et l’heure.

```json
"history": ["crm_contacts", "crm_contrats"]
```

```ts
history.list(options?: { table?: string; key?: string | number; limit?: number }): Promise<Change[]>; // plus récents d’abord, 100 par défaut
history.revert(id: number): Promise<Change>;
interface Change { id: number; table: string; key: string | null; op: "insert" | "update" | "delete";
  before: Record<string, unknown> | null; after: Record<string, unknown> | null; actor: string; at: string }
```

- `key` : la clé primaire de la ligne (en texte : `key: 12` et `key: "12"` se valent), ou son `rowid` si la clé porte sur plusieurs colonnes.
- `actor` : `page:module/page` (le panneau compte pour sa page), `function:module/fonction`, `agent` (requête de l’agent), `alfred` (import, restauration), suivi de « (annulation) » pour une remise en arrière.
- `revert` remet **toute la ligne** dans son état d’avant ce changement : une insertion est retirée, une modification annulée, une suppression rétablie. La remise est un changement à son tour, qu’on peut annuler. Des modifications faites après celle qu’on annule sont écrasées : montre la ligne `before` et demande confirmation (`useConfirm()` de `socle-ui`, ou une `Action` `danger`).
- Alfred garde 90 jours et 10 000 changements par table. Les colonnes ajoutées par une migration sont suivies dès qu’elle passe. Une table absente apparaît dans `check` (`migrations`, « module.json (history …) »).

```tsx
import { history, useAsync } from "@alfred/sdk";

export function useHistoriqueContact(id: number) {
  return useAsync(() => history.list<{ nom: string; email: string }>({ table: "crm_contacts", key: id, limit: 50 }), [id]);
}
```

## 15. Recherche par le sens : `semantic`

Pour retrouver des lignes par leur sens et non par leurs mots (« dépenses d’énergie » trouve « Facture EDF de mars »), déclare un index sémantique. Alfred calcule pour chaque ligne un vecteur avec un modèle de langue local (EmbeddingGemma, français compris) : rien ne quitte l’ordinateur. Un long texte se coupe en passages (jusqu’à 12 600 caractères environ) et la ligne vaut son meilleur passage. Le modèle (318 Mo) se télécharge une fois, quand l’utilisateur l’accepte dans Réglages › Modèles › Voir, entendre, chercher.

```json
"semantic": [{ "id": "notes", "table": "carnet_notes", "key": "id", "columns": ["titre", "texte"] }]
```

```ts
semantic.search(index: string, text: string, options?: { limit?: number }): // 10 par défaut, 100 au plus
  Promise<{ pending: number; results: { key: string | number; score: number }[] }>;
semantic.status(index: string): Promise<{ indexed: number; pending: number; model: "ready" | "missing" | "downloading" }>;
```

- Même déclaration que `search` (section 12) : `key` (`id` par défaut) revient avec chaque résultat, `columns` sont réunies en un texte (4 000 caractères au plus par ligne), suivies du texte des fichiers nommés dans `files` (le début d’un long document seulement). Chaque écriture met la ligne en file ; Alfred calcule les vecteurs en arrière-plan (quelques dizaines de lignes par seconde). `pending` dit combien attendent encore.
- `score` : similarité de -1 à 1, résultats du plus proche au moins proche. Il y a toujours des résultats, même lointains, et ce modèle donne des scores serrés (souvent entre 0,75 et 0,9) : montre les premiers, compare les scores entre eux plutôt qu’à un seuil fixe. Pour des mots précis (un nom, une référence), préfère `search.query` ; les deux se combinent.
- Sans modèle installé, `search` rejette la promesse (« La recherche par le sens n’est pas encore installée… ») : vérifie d’abord `semantic.status(index).model` et, s’il vaut `missing`, dis à l’utilisateur où l’installer au lieu d’afficher une erreur. Les lignes écrites avant restent en file et sont calculées dès l’installation.
- Recherche exhaustive sur les vecteurs du module : rapide jusqu’à quelques dizaines de milliers de lignes par index.

```tsx
import { db, semantic, useAsync } from "@alfred/sdk";

export function useNotesProches(question: string) {
  return useAsync(async () => {
    if (!question.trim()) return [];
    const { results } = await semantic.search<number>("notes", question, { limit: 5 });
    if (results.length === 0) return [];
    const ids = results.map((resultat) => resultat.key);
    const lignes = await db.query<{ id: number; titre: string }>(
      `SELECT id, titre FROM carnet_notes WHERE id IN (${ids.map(() => "?").join(", ")})`,
      ids,
    );
    return results.map((resultat) => ({ ...lignes.find((ligne) => ligne.id === resultat.key), score: resultat.score }));
  }, [question]);
}
```

## 16. Commandes du poste : `commands`

Une page ou une fonction TypeScript lance un programme installé sur l’ordinateur et lit sa sortie : convertir une vidéo (`ffmpeg`), un document (`pandoc`), lire l’état d’un dépôt (`git`).

```ts
commands.run(program: string, args?: string[], options?: { input?: string; timeout?: number; cwd?: { folder: string; path?: string } }):
  Promise<{ code: number | null; ok: boolean; stdout: string; stderr: string; truncated: boolean }>;
```

- `program` : le nom seul (« git », « ffmpeg »), cherché dans le PATH ; ni chemin, ni ligne de shell. `args` passent tels quels, sans shell : ni `|`, ni `>`, ni `$VAR`, ni jokers (`*.pdf`). Pour un enchaînement, écris une fonction en script (section 2).
- Lancé dans le dossier du module (ou dans un dossier du poste accordé : `cwd: { folder, path? }`, section 18), avec l’environnement réduit des scripts ; `input` arrive sur stdin. `timeout` en secondes (60 par défaut, 120 au plus), après quoi le programme et ce qu’il a lancé sont arrêtés et la promesse rejetée.
- **Un code de sortie non nul ne rejette pas la promesse** : teste `ok`, `code` et lis `stderr`. Le rejet signifie que le programme n’a pas pu tourner : nom invalide, introuvable, accès refusé, délai dépassé. stdout est coupé au-delà de 1 Mo (`truncated`).
- La première fois, l’utilisateur accorde le programme à la page (ou aux fonctions du module) : la question montre son chemin. Accorde-le d’avance avec `grant_access` (`command` : « ffmpeg ») pour ce que tu construis. Les fichiers du module (section 9) sont hors du dossier du module : pour qu’un programme les traite, passe par une fonction en script et le pont du SDK.
- Chaque lancement va au journal (`kind: "command"`).

```ts
import { commands } from "@alfred/sdk";

export async function versionDePandoc() {
  const resultat = await commands.run("pandoc", ["--version"]);
  if (!resultat.ok) throw new Error(resultat.stderr || `pandoc a rendu le code ${resultat.code}.`);
  return resultat.stdout.split("\n")[0];
}
```

### Outils déclarés par le module : `cli`

Un module qui dépend d’un outil en ligne de commande (`gws`, `gh`, `az`) le déclare dans `"cli"` de son `module.json` (guide `module-json-plus`), ou son skill dans `alfred.skill.json`. Ses pages l’appellent alors directement, sans fonction ni accord à demander :

```ts
cli(name: string, args?: string[], options?: {
  stdin?: string; json?: boolean; timeout?: number; stopAfter?: number; channel?: string;
  account?: string; skipEnv?: string[]; cwd?: { folder: string; path?: string };
}): Promise<{ code: number | null; stdout: string; stderr: string; stopped?: boolean; truncated?: boolean }>;
// avec json: true, la sortie standard lue comme du JSON
```

- `name` : la clé de `"cli"`, jamais un autre programme. Alfred trouve le programme (PATH de connexion, dossiers usuels, ou celui que l’utilisateur a choisi dans les Réglages du module). Sans shell : `args` passent tels quels. Avec `allow`, le premier argument doit en faire partie.
- Un code non nul ne rejette pas la promesse, sauf avec `json: true` (message : la dernière ligne de stderr). Rejet aussi : outil non déclaré ou introuvable (avec sa commande d’installation), commande hors `allow`, délai dépassé (60 s par défaut, 600 au plus).
- `stopAfter` (secondes, 600 au plus) : arrêt voulu d’un programme qui ne finit pas seul (une écoute). Alfred l’arrête, avec ce qu’il a lancé, et rend `{ code: null, stdout, stderr, stopped: true }`. Au-delà de 1 Mo, la sortie est coupée après une ligne entière (`truncated: true`). Ne va pas avec `json`.
- `channel` : nom d’un canal du module (`"ecoute"`). La sortie standard et stderr y arrivent au fil de l’eau, par lignes entières, masquées comme le reste ; `stream` (`"stdout"` ou `"stderr"`) dit laquelle : lis les données dans `stdout`, montre les erreurs de `stderr` dès leur arrivée. La page les lit par `useChannel("<module>:ecoute")` pendant que l’outil tourne (section 6, « Fichiers, flux et WebSocket »), puis le canal se ferme avec l’outil. Le fermer (`channels.close("<module>:ecoute")`, un bouton Arrêter) ou quitter la page arrête l’outil, comme `stopAfter`. La promesse rend toujours la sortie entière à la fin. Exemple : `mqttx sub` avec `stopAfter: 600` et `channel`, les messages affichés dès leur arrivée. Ne va pas avec `json`.
- Environnement réduit, sans secret : l’outil garde sa propre connexion (son dossier de configuration, sous `HOME`). Lancé dans le dossier du module, ou dans un dossier accordé avec `cwd: { folder, path? }` (`folder` : l’identifiant rendu par `folders`). Chaque appel va au journal (`kind: "cli"`).
- `account` : l’identifiant d’un compte du module (`client("api").instances()`), pour un outil qui déclare `account` dans `"cli"` (guide `module-json-plus`). Alfred remplit les variables et le fichier déclarés avec l’adresse et l’authentification du compte, jeton OAuth renouvelé compris. La page ne reçoit aucune valeur secrète : elles sont masquées dans `stdout` et `stderr`. L’utilisateur accorde une fois, par page, l’usage des comptes par ce programme. Le compte doit être validé. En mode exemple, l’appel est refusé. Sans `account`, rien n’est ajouté.
- `skipEnv` : noms de variables déclarées à ne pas poser pour cet appel. La page n’en ajoute jamais.
- Un appel qui lit un service suit les règles des lectures (section 3) : jamais à l’ouverture de la page, dans un état partagé ou sur un geste.

```ts
import { cli } from "@alfred/sdk";

export async function derniersCourriels() {
  return cli<{ messages: { id: string; subject: string }[] }>("gws", ["gmail", "list", "--max", "10", "--json"], { json: true });
}
```

## 17. Données partagées en équipe : `sync`

Pour que les membres d’une équipe travaillent sur les mêmes lignes, chacun chez soi (un carnet de contacts, un suivi de commandes), nomme les tables à partager dans `module.json` :

```json
"sync": { "tables": ["carnet_contacts", "carnet_notes"] }
```

```sql
CREATE TABLE carnet_contacts (
  id TEXT PRIMARY KEY,          -- crypto.randomUUID() à l’insertion
  nom TEXT NOT NULL,
  email TEXT,
  modifie_le TEXT NOT NULL DEFAULT (datetime('now'))
);
```

```ts
import { db } from "@alfred/sdk";

await db.execute("INSERT INTO carnet_contacts (id, nom, email) VALUES (?1, ?2, ?3)", [crypto.randomUUID(), nom, email]);
```

- Chaque table partagée a une clé primaire sur une seule colonne, en **texte généré** : avec un entier auto-incrémenté, deux membres créeraient la même ligne. `check` signale une table absente ou une clé entière (`structure`).
- L’utilisateur relie le module au dépôt git de l’équipe (une adresse, la même pour tous) sur la page du module (Réglages › Modules, « … »). Alfred s’y connecte avec les accès git du poste, y range une ligne par fichier et synchronise toutes les deux minutes tant qu’il est ouvert, et à la demande.
- Ce qui change ici part dans le dépôt ; ce qui change dans le dépôt arrive dans la base, comme une écriture (déclencheurs de recherche et d’historique compris, auteur `partage`). Une même ligne modifiée des deux côtés : la version de l’équipe l’emporte, la version locale est notée au journal (`kind: "sync"`).
- Une page qui charge ses données avec un gabarit ou `useAsync` se recharge d’elle-même quand des données arrivent de l’équipe. Rien d’autre à écrire : pas d’appel de synchronisation dans la page.
- Ne partage que les données de l’équipe : un réglage personnel ou un brouillon reste dans une table non partagée.

## 18. Dossiers du poste et Git local : `folders`, `git`

Pour travailler sur des dossiers de l’ordinateur : les dépôts locaux des composants d’un produit, le dépôt de configuration d’une équipe (`.oneapp/`), un dossier de documentation. L’utilisateur accorde un dossier **au module** (ses pages, ses panneaux et ses fonctions) ; il le voit et le retire sur la page du module (Réglages › Modules, « Ce qu’il peut toucher »).

```ts
interface Folder { id: string; path: string; label: string; grantedAt: string; grantedBy: "user" | "agent" }
interface FolderEntry { path: string; name: string; kind: "file" | "dir" | "link"; size: number; modifiedAt: string | null }
// Page ou panneau seulement (un geste de l’utilisateur) :
folders.pick(options?: { title?: string; label?: string }): Promise<Folder | null>; // sélecteur du système ; null s’il annule
folders.open(folder: string, path?: string, app?: "explorer" | "editor" | "terminal"): Promise<{ opened: string }>;
// Partout :
folders.list(): Promise<Folder[]>;
folders.get(folder: string): Promise<Folder>;
folders.forget(folder: string): Promise<void>;                    // retire l’accord, les fichiers restent
folders.entries(folder: string, path?: string, options?: { recursive?: boolean; glob?: string }):
  Promise<{ entries: FolderEntry[]; truncated: boolean }>;        // 10 000 entrées au plus, sans entrer dans .git
folders.stat(folder: string, path: string): Promise<FolderEntry | null>;
folders.readText(folder: string, path: string): Promise<string>; // UTF-8, BOM retiré
folders.readFile(folder: string, path: string): Promise<{ data: string }>; // base64
folders.readJson<T>(folder: string, path: string): Promise<T>;
folders.writeText(folder: string, path: string, text: string): Promise<void>; // atomique, parents créés
folders.writeFile(folder: string, path: string, data: string): Promise<void>; // base64
folders.writeJson(folder: string, path: string, data: unknown): Promise<void>; // indenté de 2, retour final
folders.mkdir(folder: string, path: string): Promise<void>;
folders.remove(folder: string, path: string): Promise<void>;     // vers la corbeille du système
folders.rename(folder: string, path: string, to: string): Promise<void>; // sans écraser
folders.watch(folder: string, handler: (paths: string[]) => void): Promise<() => void>; // page ou panneau
```

- `folder` est l’`id` du dossier (`folders.pick` ou `folders.list`) : garde-le dans une table du module, à côté de la ligne qu’il concerne (un produit, un composant). Ne garde jamais le chemin.
- Chaque `path` est relatif au dossier, avec des `/` : ni `..`, ni chemin absolu, ni lecteur (`C:`), ni lien symbolique qui en sort. Rien ne s’écrit dans `.git` : passe par `git.*`. 20 Mo par fichier.
- `glob` : `*` et `?` sur un nom (`*.md`), `**` pour des sous-dossiers ; un motif avec `/` porte sur le chemin entier et parcourt les sous-dossiers.
- `folders.watch` prévient par lots (environ 300 ms) : les chemins changés, et `.git` (ou `api/.git`) quand l’état d’un dépôt change (branche, index, commit). Relis alors `git.status`.
- `folders.open` : `explorer` ouvre le dossier (ou montre le fichier) dans le Finder ou l’Explorateur ; `editor` l’ouvre dans l’éditeur de code du poste (VS Code, Cursor, Zed ou Sublime Text, à défaut l’application du système) ; `terminal` ouvre un terminal dans le dossier (Terminal sur Mac ; Windows Terminal, à défaut Git Bash, à défaut l’invite de commandes sous Windows).
- Pour lancer un programme du poste dans un dossier accordé : `commands.run("npm", ["test"], { cwd: { folder, path: "api" } })` (section 16).
- Une fonction en script a les mêmes méthodes par le pont (`folders.readText`, `git.status`…), sauf `pick`, `open` et `watch`.

```ts
git.repositories(folder): Promise<Array<{ repo: string; name: string }>>; // dépôts du dossier, sur trois niveaux
git.status(folder, { repo? }): Promise<GitStatus>;
git.branches(folder, { repo? }): Promise<{ current: string | null; local: GitBranch[]; remote: GitBranch[] }>;
git.tags(folder, { repo? }): Promise<GitTag[]>;                    // du plus récent au plus ancien
git.log(folder, { repo?, ref?, file?, since?, limit? }): Promise<GitCommit[]>; // 50 par défaut, 500 au plus
git.compare(folder, { repo?, base, head? }): Promise<{ ahead: number; behind: number; commits: GitCommit[] }>;
git.diff(folder, { repo?, from?, to?, file?, staged? }): Promise<{ text: string; truncated: boolean; files: … }>;
git.show(folder, ref, file, { repo? }): Promise<string>;
git.fetch(folder, { repo?, remote? }): Promise<GitStatus>;
git.pull(folder, { repo?, rebase? }): Promise<GitStatus>;
git.push(folder, { repo?, remote?, branch?, tag? }): Promise<{ remote: string; branch?: string; tag?: string }>;
git.commit(folder, { repo?, message, paths? }): Promise<{ commit: string | null }>;
git.switch(folder, branch, { repo?, create?, start? }): Promise<GitStatus>;
git.createTag(folder, { repo?, name, ref?, message? }): Promise<void>;
git.clone(folder, url, path): Promise<void>;
interface GitStatus { repo: string; branch: string | null; head: string | null; upstream: string | null;
  ahead: number; behind: number; clean: boolean; operation: "merge" | "rebase" | "cherry-pick" | "revert" | null;
  files: { path: string; from?: string; kind: "modified" | "added" | "deleted" | "renamed" | "copied" | "typechange" | "untracked" | "conflicted"; staged: boolean; unstaged: boolean }[] }
interface GitCommit { id: string; message: string; date: string; author: string; files: string[]; lines: ({ added: number; removed: number } | null)[] }
```

- `repo` : le dossier du dépôt, relatif au dossier accordé (`"api"` pour le composant `api` d’un produit) ; le dossier lui-même par défaut. Un dépôt plus grand qui contiendrait le dossier accordé n’est jamais atteint : hors d’un dépôt, `git.status` rejette « … n’est pas un dépôt Git ».
- `file` et `paths` sont relatifs au dépôt. `ref`, `from`, `to`, `base`, `head` : une branche, un tag, `origin/main`, `HEAD~2` ou un identifiant ; jamais une plage (`a..b`) : `git.compare` est fait pour ça.
- `git.commit` enregistre sous l’identité git de l’utilisateur (celle d’Alfred si le poste n’en a pas) ; avec `paths`, seulement ces chemins, nouveaux fichiers compris, même si d’autres changements étaient indexés. `commit` vaut `null` s’il n’y avait rien à enregistrer.
- `git.pull` avance rapidement seulement ; s’il refuse (des commits des deux côtés), propose `rebase: true`, qui rejoue les commits locaux et annule tout en cas de conflit. `git.push` pousse la branche courante vers son distant et la fait suivre si elle ne suivait rien ; jamais de force : s’il refuse, tire puis repousse. Un tag se pousse avec `{ tag }`.
- `git.clone` : https, http, ssh ou `utilisateur@hôte:chemin`, dans un sous-dossier neuf du dossier accordé.
- Aucun crochet ne tourne (husky compris), ni filtre, éditeur ou aide d’identification réglé dans le dépôt : un `.git/config` qui ferait lancer un programme est refusé avec la clé en cause. Les fins de ligne restent celles du poste (`core.autocrlf`). Le réseau passe par les identifiants git, le proxy et les certificats du poste ; un échec dit quoi vérifier (`error.message`), la sortie de git restant dans `error.detail.stderr`.
- Une opération à la fois par dépôt ; les écritures et les opérations réseau vont au journal (`kind: "git"`).
- Pour montrer un diff : `<DiffView label="…" patch={diff.text} truncated={diff.truncated} />` de `socle-ui` lit le texte de `git.diff` tel quel (plusieurs fichiers, binaires, CRLF) ; pour comparer deux révisions d’un fichier, `before={await git.show(dossier, "HEAD", fichier)}` et `after={…}` (DESIGN.md, section 5).

```tsx
import { folders, git, shell } from "@alfred/sdk";

// Le partage d’équipe en fichiers : tirer, modifier la configuration partagée, enregistrer et pousser.
export async function renommerProduit(depot: string, id: string, nom: string) {
  await git.pull(depot);
  const chemin = `.oneapp/produits/${id}.json`;
  const produit = await folders.readJson<{ nom: string }>(depot, chemin);
  await folders.writeJson(depot, chemin, { ...produit, nom });
  await git.commit(depot, { message: `Produit ${id} renommé en ${nom}`, paths: [chemin] });
  await git.push(depot);
  void shell.notify({ title: "Produit renommé", description: "Partagé avec l’équipe.", tone: "success" });
}
```

## 19. Noyau Python : `python`

Le **noyau Python** du module est un processus Python qui reste vivant : un objet créé par une page garde son état d’un appel à l’autre (un graphe chargé, un modèle, une connexion locale). Un noyau par module de l’espace ouvert. Il démarre au premier appel, s’arrête après 10 minutes sans appel, redémarre quand un fichier `.py` du module change, s’arrête quand l’espace se ferme ou qu’Alfred quitte.

Les classes et les fonctions sont dans `python/` du module : `python/analyse.py` définit `Graphe`, la page l’appelle `analyse.Graphe`. Un sous-dossier est un paquet (`python/outils/texte.py` → `outils.texte.f`).

```ts
python.create(classe: string, args?: unknown, options?: { timeout?: number }): Promise<PythonObject>;
objet.call<R>(methode: string, args?: unknown, options?: { timeout?: number; channel?: string }): Promise<R>;
objet.start<R>(methode: string, args?: unknown, options?: { timeout?: number }): Promise<{ channel: string; result: Promise<R> }>;
objet.dispose(): Promise<void>;
python.run<R>(fonction: string, args?: unknown, options?: { timeout?: number; channel?: string }): Promise<R>;
python.start<R>(fonction: string, args?: unknown, options?): Promise<{ channel: string; result: Promise<R> }>;
python.status(): Promise<PythonStatus>;
usePythonObject(classe, args, deps): { object, loading, error, recreate };
usePythonChannel(channel): { progress, data, closed, error };
isPythonObjectLost(erreur): boolean;
```

- **Arguments** : un objet JSON devient des arguments nommés (`{ seuil: 3 }` → `filtrer(seuil=3)`), une liste des arguments positionnels, rien aucun argument, une autre valeur un seul argument. Le résultat est du JSON : dict, list, str, nombres, booléens, `None` ; aussi les dataclasses, ensembles, dates (ISO), chemins, et tout objet qui a `to_json()`, `tolist()` (numpy) ou `to_dict()` (pandas). `NaN` et l’infini sont refusés.
- **Noms appelables** : seulement ce qui est **défini** dans un fichier de `python/` du module, et dont le nom ne commence pas par `_`. Un nom importé d’ailleurs (`from os import system`) ou de la bibliothèque standard est refusé.
- **Erreur** : une exception rejette la promesse. `error.message` vaut `ValueError: montant négatif` ; `error.detail.python` porte `type` et `trace`, la trace courte du code du module. Le noyau continue.
- **`print`** ne casse rien : sa sortie va au journal du module (`kind: "python"`, avec les échecs et les démarrages du noyau). L’entrée standard est fermée.
- **Un appel à la fois** : le noyau traite les appels dans l’ordre d’arrivée. Un calcul long fait attendre les autres pages du module.
- **Délai** : `timeout` en secondes, 120 par défaut, une heure au plus. Dépassé, le noyau est arrêté (Python ne sait pas interrompre un calcul) et ses objets sont perdus.
- **Objets perdus** : après un redémarrage (fichier `.py` changé, 10 minutes sans appel, délai dépassé), un appel sur une ancienne poignée échoue et `isPythonObjectLost(erreur)` est vrai : recréer l’objet (`recreate()` de `usePythonObject`). Un appel en cours au moment du redémarrage reçoit une erreur qui en dit la raison.
- **Libération** : les objets d’une page sont libérés quand la page se ferme ; `usePythonObject` libère aussi l’ancien objet quand ses `deps` changent. Une méthode `close()` de l’objet est appelée à sa libération. 500 objets vivants au plus par module.
- **Cadre** : dossier courant = dossier du module ; droits de l’utilisateur, sans bac à sable ; environnement réduit des scripts plus `ALFRED_SPACE` et `ALFRED_KERNEL=1`. Le code du noyau a le SDK Python (`import alfred`, section « SDK Python ») avec les accès de son module ; son jeton vaut tant que le noyau vit. Interpréteur : celui des fonctions en script (section 2). Les fichiers du module seuls s’importent, avec les bibliothèques installées pour cet interpréteur.

**Avancement et flux.** `start` ouvre un canal pour l’appel ; le code Python y écrit par `alfred_kernel` :

```python
from alfred_kernel import emit, progress

progress(0.4, "Lecture du fichier")   # fraction entre 0 et 1, message lisible
emit({"ligne": 12})                    # une valeur du flux (texte ou JSON)
```

Une méthode génératrice envoie chaque `yield` comme `emit`, et son `return` est le résultat. Sans canal, `progress` et `emit` ne font rien. La page lit le canal par `usePythonChannel(channel)` (dernier `progress`, valeurs `data` dans l’ordre) ; le canal se ferme à la fin de l’appel. Bas niveau : ce sont des événements `data` de `useChannel`, avec `event` à `"progress"` ou `"data"` et `data` en JSON.

**Exemple complet.** `python/analyse.py` garde un graphe chargé une fois ; la page le crée, le filtre à chaque changement du seuil et lance un calcul long avec son avancement.

```python
# modules/reseau/python/analyse.py
import csv
import io

from alfred_kernel import progress


class Graphe:
    def __init__(self, source: str):
        self.aretes = [(ligne["de"], ligne["vers"], float(ligne["poids"])) for ligne in csv.DictReader(io.StringIO(source))]
        print(f"{len(self.aretes)} arêtes chargées")  # au journal du module

    def filtrer(self, seuil: float = 0):
        gardees = [{"de": de, "vers": vers, "poids": poids} for de, vers, poids in self.aretes if poids >= seuil]
        return {"aretes": gardees, "total": len(self.aretes)}

    def degres(self):
        noeuds = sorted({n for de, vers, _ in self.aretes for n in (de, vers)})
        resultat = {}
        for rang, noeud in enumerate(noeuds, start=1):
            resultat[noeud] = sum(1 for de, vers, _ in self.aretes if noeud in (de, vers))
            progress(rang / len(noeuds), f"Nœud {rang} sur {len(noeuds)}")
        return resultat


def resumer(source: str):
    return {"lignes": source.count("\n")}
```

```tsx
// modules/reseau/pages/graphe.tsx
import { isPythonObjectLost, python, usePythonChannel, usePythonObject } from "@alfred/sdk";
import { useEffect, useState } from "react";
import { Page, PageSection, ProgressBar, Select, Table } from "socle-ui";

const SOURCE = "de,vers,poids\na,b,1\nb,c,4\na,c,6\n";
const SEUILS = [0, 2, 5].map((n) => ({ id: String(n), label: `${n} et plus` }));

export default function GraphePage() {
  const { object: graphe, error, recreate } = usePythonObject("analyse.Graphe", { source: SOURCE }, []);
  const [seuil, setSeuil] = useState(0);
  const [aretes, setAretes] = useState<{ de: string; vers: string; poids: number }[]>([]);
  const [canal, setCanal] = useState<string | null>(null);
  const suivi = usePythonChannel(canal);

  useEffect(() => {
    if (!graphe) return;
    graphe
      .call<{ aretes: typeof aretes }>("filtrer", { seuil })
      .then((reponse) => setAretes(reponse.aretes))
      .catch((erreur) => (isPythonObjectLost(erreur) ? recreate() : undefined));
  }, [graphe, seuil, recreate]);

  async function calculerDegres() {
    if (!graphe) return;
    const appel = await graphe.start<Record<string, number>>("degres", undefined, { timeout: 600 });
    setCanal(appel.channel);
    await appel.result;
  }

  return (
    <Page
      toolbarAppearance="band"
      toolbar={<Select label="Poids minimal" options={SEUILS} value={String(seuil)} onChange={(id) => setSeuil(Number(id ?? 0))} />}
      actions={[{ id: "degres", label: "Calculer les degrés", onPress: calculerDegres }]}
    >
      <PageSection title="Arêtes" state={error ? "error" : graphe ? undefined : "loading"}>
        {suivi.progress && !suivi.closed && (
          <ProgressBar label={suivi.progress.message ?? "Calcul"} value={(suivi.progress.fraction ?? 0) * 100} />
        )}
        <Table
          label="Arêtes"
          columns={[{ id: "de", label: "De" }, { id: "vers", label: "Vers" }, { id: "poids", label: "Poids", align: "end" }]}
          rows={aretes.map((arete) => ({ id: `${arete.de}-${arete.vers}`, ...arete }))}
        />
      </PageSection>
    </Page>
  );
}
```

**Une fonction du module par le noyau (facultatif).** Une fonction `runtime: "python"` reste un processus neuf par appel (section 2). Déclarée avec `kernel: true`, elle tourne dans le noyau : son fichier `functions/<id>.py` définit `def main(input):`, qui rend la sortie, et garde son état entre deux appels (un modèle chargé une fois). Elle n’a alors ni stdin ni stdout, ni `ALFRED_FUNCTION` ni jeton du pont propre à l’appel ; elle partage l’ordre des appels du noyau.

## 20. Réunions : `meetings`

Le cœur d’Alfred enregistre les réunions (micro et son de l’ordinateur) ou importe un enregistrement, les transcrit, sépare les voix, reconnaît les voix déjà nommées. Il n’a pas de page à lui : un module les montre. Le module « Réunions » du marketplace en est un (sa page et son panneau). Un autre module s’en sert pour tirer des tâches d’une réunion, la relier à un dossier client, la retrouver par un mot.

Ce qui rend la séparation des voix précise, à demander avant l’enregistrement (et corrigeable après, la réunion est alors séparée de nouveau) : le nombre de participants (`participants`, la séparation ne rend pas plus de voix), les personnes présentes (`people`, seules leurs voix enregistrées sont reconnues, avec un seuil plus bas). Un casque évite que les voix de la visio repassent dans le micro ; sans casque, Alfred retire cet écho lui-même (`voices.wav`), un peu moins bien.

Casque ou haut-parleurs, sans réglage : le micro et le son du système s’écrivent chacun à part, et un passage du micro ne va jamais à une voix de la visio. Sur haut-parleurs, la visio reprise par le micro en est retirée dès que l’écho est prouvé ; au casque, le micro n’est pas touché. Limites : avec un écho fort dans une pièce qui résonne, la preuve prend environ 5 s, et le tout début de la visio peut s’afficher deux fois jusqu’à la fin de l’enregistrement, où le double est retiré ; sur haut-parleurs, si l’utilisateur parle en même temps que la visio, une partie de ses mots se perd. Les passages arrivent dans l’ordre du temps, 4 à 5 s après la parole le plus souvent.

Une voix mémorisée (`nameSpeaker` avec `remember`) garde l’empreinte du dernier locuteur nommé avec ce nom, sans moyenne : la dernière fois que l’utilisateur nomme une personne fait foi. Nommer de nouveau dans une réunion récente corrige donc une voix mal reconnue. À la fin de la séparation, l’empreinte prise en direct est remplacée par celle du locuteur sur toute la réunion ; relancer une réunion plus ancienne ne touche pas une voix nommée depuis.

Garder une voix demande un oui explicite de l’utilisateur : la case qui passe `remember` est décochée au départ. Sans ce oui, l’empreinte de la réunion s’efface à la fin du traitement et la voix n’est pas reconnue ailleurs. `forgetVoice` efface aussi les empreintes de cette personne dans toutes les réunions ; les noms déjà écrits restent. Dans une réunion, un nom désigne une seule personne : donner à une voix le nom d’une autre réunit les deux. Les noms suivent les moments où la personne parle ; `diarize`, `setParticipants` et `setPeople` les gardent.

Deux accords de l’utilisateur, demandés à la première utilisation, une fois par page ou par fonction : lire (« vos réunions »), puis enregistrer et modifier (« enregistrer et modifier vos réunions »). Les méthodes qui changent quelque chose demandent les deux.

```ts
// Lire
meetings.list(): Promise<MeetingInfo[]>;            // la plus récente d’abord
meetings.get(id: string): Promise<MeetingDetail>;
meetings.search(text: string, limit?: number): Promise<MeetingHit[]>; // 20 par défaut, 200 au plus
meetings.recording(): Promise<string | null>;       // réunion en cours d’enregistrement
meetings.watch(after: number, wait?: number): Promise<MeetingWatch>; // préférer useMeetingsLive (ci-dessous)

// Enregistrer et importer
meetings.start(title?: string, participants?: number, people?: string[]): Promise<MeetingInfo>; // une seule à la fois ; participants : 1 à 20 ; people : voix des personnes présentes
meetings.stop(): Promise<MeetingInfo>;                 // la séparation des voix suit en arrière-plan
meetings.pick(): Promise<MeetingInfo[]>;               // sélecteur de la coquille, sans limite de taille ; [] s’il annule
meetings.import(file: string, title?: string): Promise<MeetingInfo>; // fichier du module (`useFileDrop`), 50 Mo au plus

// Modifier
meetings.rename(id, title): Promise<MeetingDetail>;
meetings.remove(id): Promise<void>;                    // le dossier de la réunion part à la corbeille
meetings.diarize(id): Promise<MeetingInfo>;            // relance la séparation des voix
meetings.setParticipants(id, count: number | null): Promise<MeetingDetail>; // au plus `count` voix ; une réunion prête est séparée de nouveau
meetings.setPeople(id, people: string[]): Promise<MeetingDetail>; // voix des personnes présentes ([] : rien de dit) ; idem
meetings.nameSpeaker(id, speaker, name, remember = false): Promise<MeetingDetail>; // `remember` : reconnaître cette voix ensuite, si l’utilisateur l’accepte
meetings.audio(id, startMs, endMs): Promise<VoiceSample>; // réécouter : une tranche du son, 60 s au plus ; lire la suivante en avance, au clic seulement
meetings.voiceSample(id, speaker): Promise<VoiceSample>; // ~6 s de sa voix ; playVoiceSample(sample) la joue (sur un clic)
meetings.voices(): Promise<KnownVoice[]>;               // voix connues, par nom
meetings.knownVoiceSample(voice): Promise<VoiceSample>; // extrait gardé (où elle a été nommée en dernier), même après suppression de la réunion
meetings.renameVoice(voice, name): Promise<KnownVoice[]>; // renomme aussi ses locuteurs partout ; nom déjà pris : erreur
meetings.forgetVoice(voice): Promise<KnownVoice[]>;     // irréversible, l’extrait part avec
meetings.setSummary(id, summary): Promise<MeetingDetail>; // compte rendu rédigé par la page (`ai.oneShot`)
meetings.export(id, format: "docx" | "pdf" | "md"): Promise<FileInfo>; // fichier du module ; `files.export(id)` l’enregistre ailleurs

// Réglages et modèles locaux
meetings.models(): Promise<MeetingModels>;             // réglages, modèles de transcription, modèle de séparation des voix
meetings.saveSettings(settings: MeetingSettings): Promise<MeetingModels>; // { model, language, systemAudio }
meetings.downloadModel(level: string): Promise<MeetingModels>;
meetings.downloadDiarization(): Promise<MeetingModels["diarization"]>;

// En direct, tant que la page est affichée
useMeetingsLive(onEvent: (event: MeetingEvent) => void): { levels: Record<string, MeetingLevel>; error?: Error; retry(): void };

type MeetingInfo = {
  id: string;
  title: string;
  createdAt: string;      // ISO 8601
  source: "record" | "import";
  status: "recording" | "importing" | "transcribing" | "diarizing" | "ready" | "failed";
  error: string | null;
  notice: string | null;  // ce qui a manqué (son de l’ordinateur, modèle, passages), une phrase par ligne
  durationMs: number;
  language: string;       // "fr", "en"…
  diarized: boolean;      // voix séparées
  segments: number;
  speakers: number;
  progress: number | null; // séparation des voix en cours, de 0 à 1
  participants: number | null; // nombre de participants donné (`start`, `setParticipants`), null : inconnu
  people: string[];       // voix des personnes présentes (`start`, `setPeople`), [] : rien de dit
};
type MeetingDetail = Omit<MeetingInfo, "segments" | "speakers"> & {
  segments: { idx: number; startMs: number; endMs: number; text: string; speaker: number | null }[];
  speakers: { speaker: number; name: string; named: boolean; voice: string | null; speechMs: number }[];
  summary: { summary: string; decisions: string[]; actions: { owner: string; task: string; due: string }[] } | null;
  transcript: string;     // une ligne par passage : "[mm:ss] Locuteur : texte"
};
type MeetingHit = {
  meeting: string; title: string;
  kind: "title" | "segment" | "summary";
  segment: number | null; // `idx` du passage trouvé
  snippet: string;        // extrait, le texte trouvé entre crochets
  createdAt: string;
  startMs: number | null;
};
type MeetingEvent =
  | { name: "segment"; payload: { id: string; segment: MeetingDetail["segments"][number] } } // passage transcrit
  | { name: "changed"; payload: { id?: string; progress?: number; speakers?: true; models?: true; voices?: true } | null }
  | { name: "diarization-model"; payload: null };       // téléchargement du modèle de séparation des voix
type MeetingLevel = { id: string; mic?: number; system?: number; elapsedMs: number }; // RMS de 0 à 1
type VoiceSample = { startMs: number; endMs: number; sampleRate: number; pcm: string }; // PCM 16 bits mono, base64
type KnownVoice = { id: string; name: string; samples: number; updatedAt: string; sourceMeeting: string | null; sourceTitle: string | null; hasSample: boolean }; // sourceTitle null : réunion supprimée
```

- `useMeetingsLive` lit le journal du cœur par attente longue (`meetings.watch`, 20 secondes au plus par appel), sans minuterie. Le niveau sonore n’y est pas journalisé : le hook rend le dernier de chaque réunion qui s’enregistre. Un `changed` sans `payload` dit que des événements ont été perdus, ou que la lecture a repris : relire tout ce qui est affiché. Une lecture refusée s’arrête et se dit par `error` ; `retry()` la relance.
- Un passage transcrit arrive par `segment` : l’ajouter à la fiche affichée, sans relire. Un `changed` avec `progress` donne l’avancement ; un autre `changed` de la réunion demande une relecture.
- Une réunion en cours (`status` autre que `ready` ou `failed`) grandit encore : ne la traite pas comme finie.
- Séparation des voix locale : elle suit l’enregistrement. Toutes les 15 s environ, un `changed` avec `speakers` demande de relire la réunion : chaque passage entendu a son locuteur. Une voix nouvelle est connue 27 à 42 s après sa première parole. `diarized` reste faux jusqu’à la fin. Un locuteur reste au même indice d’une passe à l’autre et garde le nom donné pendant l’enregistrement : un locuteur `named: false` est une voix à faire nommer (« Qui parle ? », avec sa dernière phrase et `voiceSample`). Avec un service distant, la séparation se fait à l’arrêt.
- `speaker` est l’indice d’un locuteur de `speakers` ; `null` avant la séparation des voix. `named` : l’utilisateur l’a nommé (ou Alfred a reconnu sa voix, `voice`). Sinon `name` vaut « Locuteur 1 », « Locuteur 2 »…
- `summary` est `null` tant que personne ne l’a rédigé. Pour le rédiger, passe `transcript` à `ai.oneShot` (coupe-le au-delà de 90 000 caractères, résume chaque partie, puis fonds les résumés), puis `setSummary`.
- `search` cherche les mots entiers et leurs débuts (`budg` trouve « budget »), sans casse ni accents.
- `pick` et le sélecteur sont réservés à une page ou un panneau ; une fonction a les autres méthodes par le pont du SDK.
- La transcription et la séparation des voix tournent sur le poste, ou sur le service choisi par l’utilisateur dans les réglages de l’IA. Un module qui en dépend les déclare dans `ai` de `module.json` (`transcription`, `diarization`, et `llm` pour le compte rendu).

```ts
import { meetings } from "@alfred/sdk";

export async function tachesDeLaDerniereReunion() {
  const [derniere] = await meetings.list();
  if (!derniere || derniere.status !== "ready") return [];
  const reunion = await meetings.get(derniere.id);
  return reunion.summary?.actions ?? [];
}
```

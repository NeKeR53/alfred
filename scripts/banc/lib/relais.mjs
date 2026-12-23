// Relais entre OpenCode et le modèle : il compte les jetons de chaque requête, garde la première et la dernière, et
// laisse passer les autres travaux du poste avant le modèle (voir `attendreSonTour`).
import { execFile } from "node:child_process";
import { appendFileSync, existsSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { totalmem } from "node:os";
import { join } from "node:path";
import { promisify } from "node:util";

const run = promisify(execFile);
const PAUSE = "/tmp/alfred-mesure-en-cours";
/** Mémoire libre à garder sur le poste, en Go : sous ce seuil, le modèle attend. */
const LIBRE_MIN = Number(process.env.BANC_LIBRE_GO ?? 8);
const TOTAL = totalmem() / 2 ** 30;
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function occupe() {
  if (existsSync(PAUSE)) return "une mesure d’une autre session";
  if (process.platform !== "darwin") return undefined;
  // Part de mémoire libre selon le système, en pour cent.
  const libre = await run("sysctl", ["-n", "kern.memorystatus_level"]).catch(() => undefined);
  if ((Number(libre?.stdout) / 100) * TOTAL < LIBRE_MIN) return "la mémoire du poste";
  // La diarisation (`bench diar…`) se mesure en qualité, sur le processeur : le modèle ne la gêne pas.
  // Le modèle prend 13 Go. À côté de deux compilations Rust, un poste de 24 Go tient ; à côté de trois, il ne fait plus
  // que du swap. Le motif part du début de la ligne : sinon il trouve aussi le lanceur du banc.
  const rust = await run("pgrep", ["-f", "^[^ ]*rustc --crate-name alfred|^[^ ]*/alfred_lib-"]).catch(() => undefined);
  if ((rust?.stdout ?? "").trim().split("\n").filter(Boolean).length > 2) return "des compilations Rust";
  const bench = await run("pgrep", ["-fl", "^[^ ]*target/release/bench "]).catch(() => undefined);
  const autres = (bench?.stdout ?? "").split("\n").filter((ligne) => ligne && !/release\/bench diar/.test(ligne));
  return autres.length ? "un banc sur la carte graphique" : undefined;
}

/** Attend, et tient `requetes.enAttente` à jour : une attente en cours ne compte pas dans la durée de l’essai. */
async function attendreSonTour(requetes) {
  const debut = Date.now();
  for (let raison = await occupe(); raison; raison = await occupe()) {
    if (Date.now() - debut < 3000) console.log(`  … le modèle attend ${raison}`);
    await pause(3000);
    requetes.enAttente = Date.now() - debut;
  }
  requetes.enAttente = 0;
  requetes.attendu = (requetes.attendu ?? 0) + Date.now() - debut;
  return Date.now() - debut;
}

const texte = (content) =>
  typeof content === "string" ? content : (content ?? []).map((part) => part.text ?? "").join("\n");

/** Le serveur local n’a que le texte du modèle : une image lue devient une phrase, au lieu d’une erreur sans fin. */
function sansImages(body) {
  for (const message of body.messages ?? []) {
    if (!Array.isArray(message.content)) continue;
    message.content = message.content.map((part) =>
      part.type === "image_url" ? { type: "text", text: "[Image : ce modèle ne lit pas les images ici.]" } : part,
    );
  }
}

/** Titre d’une conversation (d’OpenCode, puis d’Alfred) : répondu ici, il viderait le cache du modèle pour rien. */
const demandeDeTitre = (body) =>
  /Donne un titre court à cette demande/.test(texte(body.messages?.at(-1)?.content)) ||
  (!body.tools?.length && /\bname conversations\b|\btitle\b/i.test(texte(body.messages?.[0]?.content).slice(0, 400)));

/** Lance le relais. `amont` : adresse du modèle, `/v1` compris. `dossier` change à chaque essai par `suivre`. */
export async function lancerRelais(amont, cle) {
  let suivi = { dossier: undefined, requetes: [] };
  const server = createServer(async (request, response) => {
    const chunks = [];
    for await (const chunk of request) chunks.push(chunk);
    const raw = Buffer.concat(chunks);
    if (request.method !== "POST" || !request.url.endsWith("/chat/completions")) {
      response.writeHead(404).end();
      return;
    }
    const body = JSON.parse(raw);
    if (demandeDeTitre(body)) {
      response.writeHead(200, { "content-type": "text/event-stream" });
      const part = (delta, finish) =>
        `data: ${JSON.stringify({ id: "t", object: "chat.completion.chunk", created: 1, model: body.model, choices: [{ index: 0, delta, finish_reason: finish }] })}\n\n`;
      response.end(`${part({ role: "assistant", content: "Essai" }, null)}${part({}, "stop")}data: [DONE]\n\n`);
      return;
    }
    const courant = suivi;
    const attente = await attendreSonTour(courant.requetes);
    const debut = Date.now();
    body.stream_options = { include_usage: true };
    sansImages(body);
    const abort = new AbortController();
    response.on("close", () => abort.abort());
    let usage;
    let outils = [];
    let sortie = "";
    try {
      const reply = await fetch(`${amont}/chat/completions`, {
        method: "POST",
        headers: { "content-type": "application/json", ...(cle ? { authorization: `Bearer ${cle}` } : {}) },
        body: JSON.stringify(body),
        signal: abort.signal,
      });
      response.writeHead(reply.status, { "content-type": reply.headers.get("content-type") ?? "text/event-stream" });
      let reste = "";
      const decoder = new TextDecoder();
      for await (const chunk of reply.body) {
        response.write(chunk);
        reste += decoder.decode(chunk, { stream: true });
        const lines = reste.split("\n");
        reste = lines.pop();
        for (const line of lines) {
          if (!line.startsWith("data: {")) continue;
          const part = JSON.parse(line.slice(6));
          if (part.usage) usage = part.usage;
          const delta = part.choices?.[0]?.delta;
          if (delta?.content) sortie += delta.content;
          for (const call of delta?.tool_calls ?? []) {
            outils[call.index] ??= { nom: "", arguments: "" };
            outils[call.index].nom += call.function?.name ?? "";
            outils[call.index].arguments += call.function?.arguments ?? "";
          }
        }
      }
      if (!reply.ok) sortie = `HTTP ${reply.status} ${reste}`;
    } catch (error) {
      sortie = `coupé : ${error.message}`;
    }
    response.end();
    outils = outils.filter(Boolean);
    const ligne = {
      ms: Date.now() - debut,
      attente,
      entree: usage?.prompt_tokens ?? 0,
      cache: usage?.prompt_tokens_details?.cached_tokens ?? 0,
      sortie: usage?.completion_tokens ?? 0,
      outils,
      texte: sortie,
    };
    courant.requetes.push(ligne);
    if (courant.dossier) {
      appendFileSync(join(courant.dossier, "requetes.jsonl"), `${JSON.stringify(ligne)}\n`);
      const nom = courant.requetes.length === 1 ? "premiere-requete.json" : "derniere-requete.json";
      writeFileSync(join(courant.dossier, nom), JSON.stringify(body, null, 1));
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return {
    adresse: `http://127.0.0.1:${server.address().port}/v1`,
    /** Nouvel essai : les requêtes suivantes vont dans ce dossier. Rend leur liste, complétée au fil de l’eau. */
    suivre(dossier) {
      suivi = { dossier, requetes: [] };
      return suivi.requetes;
    },
    fermer: () => server.close(),
  };
}

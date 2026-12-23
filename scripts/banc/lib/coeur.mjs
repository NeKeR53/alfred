// Le cœur d’un essai : un Alfred sans fenêtre (`agents::tests_banc_construction`), son espace neuf, ses événements.
import { execFile, spawn } from "node:child_process";
import { cpSync, existsSync, mkdirSync, openSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const ORIGINE = "http://localhost:14730";
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Dossiers personnels vides : ni les réglages ni les comptes du poste n’entrent dans l’essai. */
function chezLui(dossier) {
  const maison = join(dossier, "maison");
  const xdg = Object.fromEntries(
    ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"].map((nom) => [
      nom,
      join(maison, nom.toLowerCase()),
    ]),
  );
  for (const chemin of [maison, ...Object.values(xdg)]) mkdirSync(chemin, { recursive: true });
  return { HOME: maison, ...xdg };
}

const lire = (programme, arguments_) =>
  new Promise((resolve) => execFile(programme, arguments_, (_, stdout) => resolve(stdout ?? "")));

/** Les serveurs OpenCode de cet essai, reconnus à leur dossier de travail : 300 Mo chacun s’ils restaient. */
async function fermerHarnais(dossier) {
  const serveurs = (await lire("pgrep", ["-f", "^[^ ]*opencode( serve|-)"])).split("\n").filter(Boolean);
  for (const pid of serveurs)
    if ((await lire("lsof", ["-a", "-p", pid, "-d", "cwd", "-Fn"])).includes(dossier)) process.kill(Number(pid));
}

/** Configuration d’OpenCode : un seul modèle, servi par le relais du banc. */
const configuration = ({ adresse, nom, contexte }) =>
  JSON.stringify({
    provider: {
      banc: {
        npm: "@ai-sdk/openai-compatible",
        name: "Banc",
        options: { baseURL: adresse, apiKey: "banc" },
        models: { [nom]: { name: nom, tool_call: true, limit: { context: contexte, output: 16_000 } } },
      },
    },
    enabled_providers: ["banc"],
    share: "disabled",
    autoupdate: false,
  });

export async function lancerCoeur({ dossier, depart, binaires, modele }) {
  const espace = join(dossier, "espace");
  mkdirSync(espace, { recursive: true });
  if (depart) cpSync(depart, espace, { recursive: true });
  const sortie = openSync(join(dossier, "coeur.log"), "w");
  const processus = spawn(binaires.coeur, ["banc_construction::coeur", "--ignored", "--nocapture"], {
    env: {
      ...process.env,
      ...chezLui(dossier),
      // Le programme `opencode` vient du poste, pas de la maison vide.
      PATH: `${process.env.PATH}:/opt/homebrew/bin:${join(homedir(), ".local/bin")}`,
      BANC_DOSSIER: dossier,
      ALFRED_TEST_EXE: binaires.alfred,
      ...(modele ? { OPENCODE_CONFIG_CONTENT: configuration(modele) } : {}),
    },
    stdio: ["ignore", sortie, sortie],
  });
  let fini = false;
  processus.on("exit", () => {
    fini = true;
  });
  const fiche = join(dossier, "coeur.json");
  for (let tour = 0; !existsSync(fiche); tour += 1) {
    if (fini || tour > 300)
      throw new Error(`Le cœur n’a pas démarré : ${readFileSync(join(dossier, "coeur.log"), "utf8").slice(-1500)}`);
    await pause(200);
  }
  await pause(100);
  const { port, jeton } = JSON.parse(readFileSync(fiche, "utf8"));
  const adresse = `http://127.0.0.1:${port}`;

  // Tous les événements du cœur, comme la fenêtre les reçoit.
  const evenements = [];
  const coupure = new AbortController();
  void (async () => {
    const reponse = await fetch(`${adresse}/__dev/events`, { headers: { origin: ORIGINE }, signal: coupure.signal });
    const decodeur = new TextDecoder();
    let reste = "";
    for await (const morceau of reponse.body) {
      reste += decodeur.decode(morceau, { stream: true });
      const lignes = reste.split("\n");
      reste = lignes.pop();
      for (const ligne of lignes) {
        if (!ligne.startsWith("data:")) continue;
        const evenement = JSON.parse(ligne.slice(5));
        evenements.push(evenement);
      }
    }
  })().catch(() => undefined);

  return {
    port,
    espace,
    evenements,
    async invoquer(command, args = {}) {
      const reponse = await fetch(`${adresse}/__dev/invoke`, {
        method: "POST",
        headers: { origin: ORIGINE, "content-type": "application/json" },
        body: JSON.stringify({ command, args }),
      });
      const { ok, error } = await reponse.json();
      if (error) throw new Error(error.message);
      return ok;
    },
    /** `alfred …` comme Builder ; rend le JSON imprimé. */
    cli: (argv, entree) =>
      new Promise((resolve, reject) => {
        const enfant = execFile(
          binaires.alfred,
          ["--alfred-cli", ...argv],
          {
            cwd: espace,
            env: { ...process.env, ALFRED_SDK_URL: `${adresse}/sdk`, ALFRED_SDK_TOKEN: jeton },
            maxBuffer: 50e6,
            timeout: 120_000,
          },
          (erreur, stdout, stderr) => {
            try {
              const valeur = JSON.parse(stdout);
              if (erreur || valeur?.error) reject(new Error(valeur?.error?.message ?? valeur?.error ?? stderr));
              else resolve(valeur);
            } catch {
              reject(new Error((stderr || stdout || erreur?.message || "").slice(0, 600)));
            }
          },
        );
        enfant.stdin.end(entree ?? "");
      }),
    async fermer() {
      coupure.abort();
      writeFileSync(join(dossier, "arret"), "");
      for (let tour = 0; !fini && tour < 50; tour += 1) await pause(100);
      if (!fini) processus.kill();
      await fermerHarnais(dossier);
    },
  };
}

// Le modèle local du banc : `llama-server`, une seule conversation à la fois, mémoire bornée.
import { spawn } from "node:child_process";
import { existsSync, openSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

export const CACHE = join(homedir(), ".cache/alfred-banc");
export const CONTEXTE = 98_304;

/** Fichiers et réglages conseillés par l’auteur du modèle. */
export const MODELES = {
  "qwen4-35b-a3b": {
    fichier: "Qwen4-35B-A3B-GSQ-RCO-IQ2_S-00001-of-00002.gguf",
    quantification: "IQ2_S (2,75 bits), table n-gram Q8_0",
    source: "https://huggingface.co/ISTA-DASLab/Qwen4-35B-A3B-GSQ-RCO-GGUF",
    arguments: ["--temp", "1.0", "--top-p", "0.95", "--top-k", "20", "--min-p", "0"],
  },
};

/** Qwen4 demande llama.cpp b13368 ou plus récent. */
const SERVEUR = process.env.BANC_LLAMA_SERVER ?? join(CACHE, "llama/llama-b13368/llama-server");
const PORT = Number(process.env.BANC_MODELE_PORT ?? 18231);
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const pret = () =>
  fetch(`http://127.0.0.1:${PORT}/health`).then(
    (reponse) => reponse.ok,
    () => false,
  );

/** Démarre le modèle, ou reprend celui qui tourne déjà sur ce port. */
export async function lancerModele(nom) {
  const modele = MODELES[nom];
  if (!modele) throw new Error(`Modèle inconnu : ${nom}. Connus : ${Object.keys(MODELES).join(", ")}.`);
  const adresse = `http://127.0.0.1:${PORT}/v1`;
  if (await pret()) return { ...modele, nom, adresse, contexte: CONTEXTE, fermer: () => undefined };
  const fichier = join(CACHE, "modeles", modele.fichier);
  if (!existsSync(fichier)) throw new Error(`Modèle absent : ${fichier}. Voir scripts/banc/README.md.`);
  const journal = openSync(join(CACHE, "modele.log"), "w");
  const serveur = spawn(
    SERVEUR,
    [
      ...[
        "-m",
        fichier,
        "--host",
        "127.0.0.1",
        "--port",
        String(PORT),
        "-ngl",
        "99",
        "-c",
        String(CONTEXTE),
        "-np",
        "1",
      ],
      // La mémoire de secours des conversations prendrait 8 Go.
      ...["--cache-ram", "0", "--jinja", ...modele.arguments],
      // Sur un Mac de 24 Go, 8 Go restent libres pendant le calcul au lieu de 1 : une partie des experts reste sur le
      // processeur, le cache est compressé. Quatre fils : à huit, en priorité basse, ils s’attendent sans fin.
      ...["--n-cpu-moe", process.env.BANC_EXPERTS ?? "30", "-t", "4", "-tb", "4", "-ctk", "q8_0", "-ctv", "q8_0"],
    ],
    // Les pages du modèle restent rendues au système quand il ne calcule pas.
    { env: { ...process.env, GGML_METAL_NO_RESIDENCY: "1" }, stdio: ["ignore", journal, journal] },
  );
  let arrete = false;
  serveur.on("exit", () => {
    arrete = true;
  });
  for (let tour = 0; !(await pret()); tour += 1) {
    if (arrete || tour > 600) throw new Error(`Le modèle n’a pas démarré : voir ${join(CACHE, "modele.log")}.`);
    await pause(500);
  }
  return { ...modele, nom, adresse, contexte: CONTEXTE, fermer: () => serveur.kill() };
}

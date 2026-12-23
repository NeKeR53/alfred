#!/usr/bin/env node
// Relit un essai : une ligne par requête au modèle (secondes, jetons, outils appelés, début du texte).
//   node scripts/banc/lire.mjs avant/page-simple-1 [longueur]
import { existsSync, readFileSync, realpathSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { CACHE } from "./lib/modele.mjs";

const [essai, longueur = "160"] = process.argv.slice(2);
const court = (texte) => texte.replaceAll("\n", " ").slice(0, Number(longueur));
const enCours = join(realpathSync(tmpdir()), "alfred-banc", essai, "requetes.jsonl");
const lignes = readFileSync(existsSync(enCours) ? enCours : join(CACHE, "essais", essai, "requetes.jsonl"), "utf8")
  .trim()
  .split("\n");
for (const [rang, ligne] of lignes.entries()) {
  const { ms, entree, sortie, outils, texte } = JSON.parse(ligne);
  console.log(
    `${rang + 1}. ${Math.round(ms / 1000)} s · ${entree} → ${sortie}${texte.trim() ? ` · « ${court(texte)} »` : ""}`,
  );
  for (const outil of outils) console.log(`     ${outil.nom} ${court(outil.arguments)}`);
}

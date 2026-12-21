// Refuse de lancer ou de construire Alfred avec une socle-ui plus ancienne que celle du dépôt (le commentaire de
// SOCLE_UI_REF, .github/workflows/ci.yml). `git pull` ne met pas socle-ui à jour : l’ancienne déforme la pastille, sans
// aucune erreur. Une version plus récente passe (travail en cours sur socle-ui).
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const wanted = readFileSync(join(root, ".github/workflows/ci.yml"), "utf8").match(
  /SOCLE_UI_REF:\s*[0-9a-f]{40}\s*#\s*socle-ui\s+(\d+\.\d+\.\d+)/,
)?.[1];
if (!wanted) throw new Error("Version de socle-ui introuvable à côté de SOCLE_UI_REF dans .github/workflows/ci.yml");

let installed = "absente";
try {
  installed = JSON.parse(readFileSync(join(root, "node_modules/socle-ui/package.json"), "utf8")).version;
} catch {
  // Pas installée : dit ci-dessous.
}

const parts = (version) => version.split(/[.-]/).slice(0, 3).map(Number);
const older = () => {
  const [have, need] = [parts(installed), parts(wanted)];
  const index = need.findIndex((value, at) => value !== have[at]);
  return index !== -1 && !(have[index] > need[index]);
};
if (older()) {
  console.error(
    `socle-ui ${installed} est installée, Alfred demande la ${wanted}. Lancez :\n\n  node scripts/socle-fetch.mjs\n  pnpm install\n`,
  );
  process.exit(1);
}

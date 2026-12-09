// Installe socle-ui dans `.yalc/socle-ui` sur n’importe quel poste, sans yalc ni le dépôt app-design à côté :
// clone NeKeR53/app-design au commit épinglé par SOCLE_UI_REF (.github/workflows/ci.yml, le même que la CI),
// construit socle-ui, l’empaquette et le dépose là où package.json l’attend (`file:.yalc/socle-ui`).
//
//   node scripts/socle-fetch.mjs && pnpm install
//
// Le clone et la construction restent dans le dossier temporaire du système, gardés pour la fois suivante : relancer
// au même commit ne refait que la copie. Sous Windows, il faut git, node et tar (fourni avec Windows 10 et 11).
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const ci = readFileSync(join(root, ".github/workflows/ci.yml"), "utf8");
const ref = ci.match(/^\s*SOCLE_UI_REF:\s*([0-9a-f]{40})/m)?.[1];
if (!ref) throw new Error("SOCLE_UI_REF introuvable dans .github/workflows/ci.yml");

const shell = process.platform === "win32";
const run = (command, args, cwd) => execFileSync(command, args, { cwd, stdio: "inherit", shell });

const work = join(tmpdir(), `alfred-socle-${ref.slice(0, 12)}`);
const repo = join(work, "app-design");
const pack = join(work, "pack");
if (!existsSync(join(pack, "done"))) {
  rmSync(work, { recursive: true, force: true });
  mkdirSync(repo, { recursive: true });
  mkdirSync(pack, { recursive: true });
  run("git", ["init", "-q"], repo);
  run("git", ["fetch", "-q", "--depth", "1", "https://github.com/NeKeR53/app-design.git", ref], repo);
  run("git", ["checkout", "-q", "FETCH_HEAD"], repo);
  const socle = join(repo, "design-system");
  run("npm", ["ci", "--no-audit", "--no-fund"], socle);
  run("npm", ["run", "build"], socle);
  run("npm", ["pack", "--pack-destination", pack], socle);
  writeFileSync(join(pack, "done"), "");
}
const tgz = readdirSync(pack).find((name) => name.endsWith(".tgz"));
if (!tgz) throw new Error(`Paquet socle-ui introuvable dans ${pack}`);

const target = join(root, ".yalc", "socle-ui");
rmSync(target, { recursive: true, force: true });
mkdirSync(target, { recursive: true });
run("tar", ["-xzf", join(pack, tgz), "-C", target, "--strip-components=1"]);
console.log(`socle-ui (${tgz}, app-design ${ref.slice(0, 7)}) installé dans .yalc/socle-ui : lancer \`pnpm install\`.`);

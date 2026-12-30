/**
 * Hôte des fonctions d’un module : un cadre invisible qui charge chaque fonction à la demande et l’exécute avec le
 * même pont que les pages. La coquille lui envoie les appels et reçoit le résultat.
 */
import { emitToShell, onShellEvent, request } from "@alfred/sdk";
import { sealNetwork } from "./sealNetwork";

sealNetwork();

interface FunctionCall {
  callId: string;
  function: string;
  input: unknown;
  revision: string;
}

const params = new URLSearchParams(window.location.search);
const moduleId = params.get("module") ?? "";
/** Clé que la coquille remet au cadre pour le code de son module, et de lui seul. */
const moduleKey = params.get("key") ?? "";
const base = new URL(".", import.meta.url).href.replace(/runtime\/$/, "");

/** Code Mode (`alfred run`) : le cadre exécute le code d’un agent, sans module ; voir `src-tauri/src/skills/code_mode.rs`. */
const codeKey = params.get("code");

/** Ligne de console gardée pour l’agent. */
interface LogLine {
  level: string;
  text: string;
}

function logText(value: unknown): string {
  if (typeof value === "string") return value;
  if (value instanceof Error) return value.stack ?? value.message;
  try {
    return JSON.stringify(value);
  } catch {
    return String(value);
  }
}

/** La sortie d’un script, telle que le cœur la reçoit. Une valeur que JSON ne porte pas est une erreur, dite ici. */
function asJson(output: unknown): unknown {
  if (output === undefined) return null;
  let text: string | undefined;
  try {
    text = JSON.stringify(output);
  } catch (error) {
    throw new Error(
      `La sortie du script n’est pas du JSON : ${error instanceof Error ? error.message : String(error)}`,
    );
  }
  if (text === undefined) throw new Error(`La sortie du script n’est pas du JSON (${typeof output}).`);
  return JSON.parse(text);
}

/**
 * API de Code Mode : `api.module.fonction(entrée)`, `api.call("module/fonction", entrée)`,
 * `api.states.get("module/etat", { params, key })`, `api.skills.commande(["arg"], { stdin, secrets })`,
 * `api.run("programme", ["arg"], { cwd, stdin })`, `api.alfred.commande({ champ: valeur })`. Chaque appel est une
 * requête au cœur, qui décide.
 */
function codeApi(): unknown {
  const call = (body: Record<string, unknown>) => request("agentCode.call", body);
  const states = {
    get: (name: string, options: Record<string, unknown> = {}) => request("agentCode.state", { name, ...options }),
  };
  return new Proxy(
    {},
    {
      get(_, module) {
        if (typeof module !== "string" || module === "then") return undefined;
        if (module === "call") return (reference: string, input?: unknown) => call({ function: reference, input });
        if (module === "states") return states;
        // Une commande du shell de l’agent (AP-99) : programme et arguments à part, dossier au choix.
        if (module === "run")
          return (
            program: string,
            args: string[] | string = [],
            options: { cwd?: string; stdin?: string; secrets?: unknown } = {},
          ) =>
            call({
              program,
              args: (Array.isArray(args) ? args : [args]).map(String),
              cwd: options.cwd,
              stdin: options.stdin,
              secrets: options.secrets,
            });
        // Commande `alfred` (AP-113) : un objet, un texte ou une liste de mots ; rend sa réponse, ou lève son erreur.
        if (module === "alfred")
          return new Proxy(
            {},
            {
              get(__, command) {
                if (typeof command !== "string" || command === "then") return undefined;
                return (input?: unknown, options: { cwd?: string; stdin?: string; secrets?: unknown } = {}) =>
                  call({
                    alfred: command,
                    input,
                    cwd: options.cwd,
                    stdin: options.stdin,
                    secrets: options.secrets,
                  });
              },
            },
          );
        // Commande d’un skill (AP-88) : le cœur la lance depuis le dossier du skill. `secrets` nomme des clés du coffre
        // reliées à ce skill (AP-132) : le cœur pose leur valeur dans ce processus seul, le script ne la voit jamais.
        if (module === "skills")
          return new Proxy(
            {},
            {
              get(__, program) {
                if (typeof program !== "string" || program === "then") return undefined;
                return (
                  args: string[] | string = [],
                  options: { stdin?: string; secrets?: Record<string, string> } = {},
                ) =>
                  call({
                    skill: program,
                    args: (Array.isArray(args) ? args : [args]).map(String),
                    stdin: options.stdin,
                    secrets: options.secrets,
                  });
              },
            },
          );
        // Une fonction fléchée porte le module : `api.ask_user(…)`, sans module, dit la ligne à écrire.
        return new Proxy(() => undefined, {
          get(__, name) {
            if (typeof name !== "string" || name === "then") return undefined;
            return (input?: unknown) => call({ module, name, input });
          },
          apply() {
            throw new Error(
              `« api.${module}(…) » n’existe pas. Une commande alfred s’écrit \`await api.alfred.${module}({ … })\`, une fonction de module \`await api.module.fonction({ … })\`.`,
            );
          },
        });
      },
    },
  );
}

if (codeKey) {
  const logs: LogLine[] = [];
  for (const level of ["log", "info", "warn", "error", "debug"] as const)
    console[level] = (...values: unknown[]) => {
      if (logs.length <= 1000) logs.push({ level, text: values.map(logText).join(" ") });
    };
  onShellEvent("run", (payload) => {
    const run = payload as { run: string; input: unknown };
    void (async () => {
      try {
        const code = (await import(/* @vite-ignore */ `${base}code/${codeKey}/${run.run}`)) as {
          default: (api: unknown, input: unknown) => unknown;
        };
        // Les 60 s du script partent d’ici : le cœur ne compte pas le temps mis à le charger.
        await request("agentCode.started", {});
        const output = await code.default(codeApi(), run.input ?? {});
        emitToShell("result", { output: asJson(output), logs });
      } catch (error) {
        const known = error as { message?: string; stack?: string; alfredDiagnostics?: unknown };
        emitToShell("result", {
          logs,
          error: { message: known?.message ?? String(error), stack: known?.alfredDiagnostics ?? known?.stack },
        });
      }
    })();
  });
}

onShellEvent("call", (payload) => {
  const call = payload as FunctionCall;
  void (async () => {
    try {
      const module = (await import(
        /* @vite-ignore */ `${base}m/${moduleId}/${moduleKey}/functions/${call.function}?v=${call.revision}`
      )) as { default?: (input: unknown) => unknown };
      if (typeof module.default !== "function") {
        throw new Error("La fonction doit être exportée par défaut : `export default async function (input)`.");
      }
      const output = await module.default(call.input);
      emitToShell("result", { callId: call.callId, output: output === undefined ? null : output });
    } catch (error) {
      const known = error as { message?: string; alfredDiagnostics?: unknown; stack?: string };
      emitToShell("result", {
        callId: call.callId,
        error: {
          message: known?.message ?? String(error),
          detail: known?.alfredDiagnostics ?? known?.stack,
        },
      });
    }
  })();
});

emitToShell("ready");

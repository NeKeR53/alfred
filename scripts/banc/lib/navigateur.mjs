// Navigateur sans écran, piloté par son protocole de développement : la vraie interface d’Alfred, reliée au cœur du banc.
import { spawn } from "node:child_process";
import { readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const CHROME = process.env.BANC_CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Lance Chrome sans écran. Le pont de développement n’accepte que l’origine `localhost:14730` : elle mène à `portVite`. */
export async function lancerNavigateur(profil, portVite) {
  rmSync(join(profil, "DevToolsActivePort"), { force: true });
  const chrome = spawn(
    CHROME,
    [
      "--headless=new",
      `--user-data-dir=${profil}`,
      "--remote-debugging-port=0",
      `--host-resolver-rules=MAP localhost:14730 127.0.0.1:${portVite}`,
      "--window-size=1440,900",
      "--no-first-run",
      "--mute-audio",
      "--disable-background-timer-throttling",
      "--disable-renderer-backgrounding",
      "about:blank",
    ],
    { stdio: "ignore" },
  );
  let port;
  for (let tour = 0; tour < 100 && !port; tour += 1) {
    await pause(100);
    try {
      port = readFileSync(join(profil, "DevToolsActivePort"), "utf8").split("\n")[0];
    } catch {
      // Pas encore prêt.
    }
  }
  if (!port) throw new Error("Chrome sans écran n’a pas démarré.");
  return { port, fermer: () => chrome.kill() };
}

/** Un onglet : `evaluer` exécute du code dans l’interface, `cadre` dans la page de module affichée. */
export async function ouvrirOnglet(navigateur, url) {
  const target = await fetch(`http://127.0.0.1:${navigateur.port}/json/new?${encodeURIComponent(url)}`, {
    method: "PUT",
  });
  const { webSocketDebuggerUrl, id } = await target.json();
  const socket = new WebSocket(webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = reject;
  });
  let suivant = 0;
  const attendus = new Map();
  /** Contextes d’exécution des cadres, par session et identifiant. */
  const contextes = [];
  const journal = [];
  const envoyer = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      suivant += 1;
      attendus.set(suivant, { resolve, reject });
      socket.send(JSON.stringify({ id: suivant, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  socket.onmessage = (event) => {
    const message = JSON.parse(event.data);
    if (message.id) {
      const attendu = attendus.get(message.id);
      attendus.delete(message.id);
      if (message.error) attendu?.reject(new Error(message.error.message));
      else attendu?.resolve(message.result);
      return;
    }
    if (message.method === "Runtime.executionContextCreated") {
      const { context } = message.params;
      contextes.push({
        id: context.id,
        session: message.sessionId,
        frame: context.auxData?.frameId,
        defaut: context.auxData?.isDefault,
      });
    } else if (message.method === "Runtime.executionContextDestroyed") {
      const index = contextes.findIndex(
        (c) => c.id === message.params.executionContextId && c.session === message.sessionId,
      );
      if (index >= 0) contextes.splice(index, 1);
    } else if (message.method === "Runtime.exceptionThrown") {
      journal.push(message.params.exceptionDetails.exception?.description ?? message.params.exceptionDetails.text);
    } else if (message.method === "Target.attachedToTarget") {
      // Un cadre isolé peut avoir son propre processus.
      const session = message.params.sessionId;
      void envoyer("Runtime.enable", {}, session).catch(() => undefined);
      void envoyer("Runtime.runIfWaitingForDebugger", {}, session).catch(() => undefined);
    }
  };
  await envoyer("Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: false, flatten: true });
  await envoyer("Runtime.enable");
  await envoyer("Page.enable");

  const executer = async (expression, contexte) => {
    const result = await envoyer(
      "Runtime.evaluate",
      { expression, awaitPromise: true, returnByValue: true, ...(contexte ? { contextId: contexte.id } : {}) },
      contexte?.session,
    );
    if (result.exceptionDetails)
      throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
    return result.result.value;
  };
  return {
    journal,
    /** Exécute `corps` (fonction asynchrone) dans l’interface, avec ces arguments. */
    evaluer: (corps, ...args) => executer(`(${corps})(...${JSON.stringify(args)})`),
    /** Même chose dans chaque cadre de page ; rend les réponses des cadres qui ont un contenu. */
    async cadres(corps, ...args) {
      const reponses = [];
      for (const contexte of contextes.filter((c) => c.defaut)) {
        const reponse = await executer(
          `(async () => location.href.includes("/host/page") ? (${corps})(...${JSON.stringify(args)}) : undefined)()`,
          contexte,
        ).catch(() => undefined);
        if (reponse !== undefined && reponse !== null) reponses.push(reponse);
      }
      return reponses;
    },
    async capturer(fichier) {
      const { data } = await envoyer("Page.captureScreenshot", { format: "png" });
      writeFileSync(fichier, Buffer.from(data, "base64"));
    },
    async fermer() {
      socket.close();
      await fetch(`http://127.0.0.1:${navigateur.port}/json/close/${id}`).catch(() => undefined);
    },
  };
}

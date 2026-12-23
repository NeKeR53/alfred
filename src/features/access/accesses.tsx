/**
 * Ce que chaque module peut toucher, lu une fois pour la rubrique « Accès » et la page d’un module : les comptes dont
 * il se sert, les accès accordés (une page ou une fonction qui utilise le compte ou la fonction d’un autre module) et
 * les dossiers du poste. Un accès se retire d’un clic, et « Annuler » le remet.
 *
 * Chemin de chargement : les comptes sont déjà en mémoire (couche des modules) ; `grants.list` et `folders.listAll`
 * partent ensemble, sans réseau, et se relisent à l’événement du cœur. Une lecture en échec garde ce qui est connu et
 * le dit ; elle n’est jamais prise pour « aucun accès ».
 */
import { Bell, Folder, KeyRound, Package, SquareTerminal } from "lucide-react";
import type { ReactNode } from "react";
import type { Access, AccessOwner } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { listIcon } from "../../shell/icons";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { moduleTile } from "../modules/moduleTile";
import { openModules } from "../modules/page/open";
import { type Accounts, type GrantedFolder, useModules } from "../modules/store";
import { type Grant, useList } from "../space/SpaceSettings";

/** Événements qui changent les accès : accord donné ou retiré, module installé ou retiré. */
const GRANT_EVENTS = ["grants:changed", "space:changed"];
const FOLDER_EVENTS = ["folders:granted", "folders:revoked", "space:changed"];

type SpaceFolder = GrantedFolder & { module: string };

const nameOf = (snapshot: Snapshot | null, id: string) =>
  snapshot?.modules.find((module) => module.id === id)?.name || id;

/** Le module qui a demandé un accès : `page:ventes/tableau`, `function:ventes/*`. */
const ownerOf = (subject: string) => subject.slice(subject.indexOf(":") + 1).split("/")[0] ?? subject;

/** Ce qu’un accord ouvre, en un nom court et son icône. */
function resourceOf(resource: string, snapshot: Snapshot | null): { label: string; icon: ReactNode } {
  const [kind, ...rest] = resource.split(":");
  const reference = rest.join(":");
  const [module = "", item = reference] = reference.split("/");
  switch (kind) {
    case "client": {
      const client = snapshot?.modules.flatMap((one) => one.clients).find((candidate) => candidate.id === reference);
      return { label: client?.label ?? reference, icon: listIcon(KeyRound) };
    }
    case "function":
      return { label: `${nameOf(snapshot, module)} · ${item}`, icon: listIcon(Package) };
    case "event":
      return { label: `${nameOf(snapshot, module)} · ${item}`, icon: listIcon(Bell) };
    case "command":
      return { label: reference, icon: listIcon(SquareTerminal) };
    default:
      return { label: resource, icon: listIcon(KeyRound) };
  }
}

/** Les comptes dont chaque module se sert, par la ressource qu’un accord nommerait (`client:<id>`). */
function accountsByModule(accounts: Accounts | undefined): Map<string, { resource: string; label: string }[]> {
  const byModule = new Map<string, { resource: string; label: string }[]>();
  for (const client of accounts?.clients.clients ?? [])
    for (const module of new Set(client.usedBy.map((use) => use.module)))
      byModule.set(module, [
        ...(byModule.get(module) ?? []),
        { resource: `client:${client.id}`, label: client.label || client.id },
      ]);
  return byModule;
}

export interface Accesses {
  /** Un élément par module qui touche à quelque chose ; `undefined` tant que rien n’est lu. */
  owners: AccessOwner[] | undefined;
  /** Ce qui n’a pas pu être lu. */
  failures: { title: string; detail: string }[];
}

export function useAccesses(): Accesses {
  const t = useT();
  const a = t.access;
  const snapshot = useShell((state) => state.snapshot) ?? null;
  const accounts = useModules((state) => state.accounts);
  const grants = useList<Grant>("grants.list", {}, GRANT_EVENTS, snapshot?.path);
  const folders = useList<SpaceFolder>("folders.listAll", {}, FOLDER_EVENTS, snapshot?.path);

  /** Retire, puis propose de remettre. Pas de relecture ici : l’événement du cœur la déclenche. */
  const remove = async (
    module: string,
    label: string,
    revoke: () => Promise<unknown>,
    restore: () => Promise<unknown>,
  ) => {
    const failed = (title: string) => (failure: unknown) =>
      notify({ title, description: errorMessage(failure), tone: "error" });
    await revoke().then(
      () =>
        notify({
          title: a.removed(nameOf(snapshot, module), label),
          tone: "success",
          action: { label: t.common.undo, run: () => void restore().catch(failed(a.notRestored)) },
        }),
      failed(a.notRevoked),
    );
  };

  const byModule = new Map<string, Access[]>();
  const add = (module: string, access: Access) => byModule.set(module, [...(byModule.get(module) ?? []), access]);
  const granted = new Map<string, Grant[]>();
  for (const grant of grants.items ?? []) {
    const key = `${ownerOf(grant.subject)}\n${grant.resource}`;
    granted.set(key, [...(granted.get(key) ?? []), grant]);
  }
  for (const [module, own] of accountsByModule(accounts))
    for (const { resource, label } of own)
      if (!granted.has(`${module}\n${resource}`))
        add(module, {
          id: resource,
          label,
          icon: listIcon(KeyRound),
          onPress: () => openModules({ tab: "accounts", entry: resource }),
        });
  // Deux pages d’un module au même compte : un seul accès, retiré d’un coup.
  for (const [key, same] of granted) {
    const [module = "", resource = ""] = key.split("\n");
    const shown = resourceOf(resource, snapshot);
    const each = (command: string) => () =>
      Promise.all(same.map(({ subject }) => invoke(command, { subject, resource })));
    add(module, {
      id: resource,
      ...shown,
      onRemove: () => void remove(module, shown.label, each("grants.revoke"), each("grants.restore")),
    });
  }
  for (const { module, id, label, path } of folders.items ?? [])
    add(module, {
      id: `folder:${id}`,
      label,
      icon: listIcon(Folder),
      mode: { label: a.readsAndWrites },
      onRemove: () =>
        void remove(
          module,
          label,
          () => invoke("folders.revoke", { module, folder: id }),
          () => invoke("folders.grant", { module, path, label }),
        ),
    });

  // L’ordre des modules de l’espace ; un accès resté d’un module retiré vient à la fin, pour pouvoir l’ôter.
  const order = [...new Set([...(snapshot?.modules ?? []).map((module) => module.id), ...byModule.keys()])];
  const isRead = grants.items !== undefined || folders.items !== undefined;
  const hasFailed = grants.error !== undefined && folders.error !== undefined;
  return {
    owners:
      isRead || hasFailed
        ? order.flatMap((module) => {
            const accesses = byModule.get(module);
            if (!accesses) return [];
            return [
              { id: module, label: nameOf(snapshot, module), ...moduleTile(module, snapshot?.sections), accesses },
            ];
          })
        : undefined,
    failures: [
      ...(grants.error ? [{ title: a.grantsReadFailed, detail: grants.error }] : []),
      ...(folders.error ? [{ title: a.foldersReadFailed, detail: folders.error }] : []),
    ],
  };
}

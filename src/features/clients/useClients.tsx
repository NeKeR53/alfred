/**
 * État et actions des services (clients) de l’espace : lecture, connexion OAuth, approbation, compte par défaut.
 * Partagé par Réglages › Comptes et par la mise en route d’un module.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { useConfirm } from "socle-ui";
import { messages, useT } from "../../i18n";
import { Stack, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { onNativeEvent, openExternal } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { notify } from "../../shell/notifications";
import { KeyValues } from "../modules/lists";
import {
  authTypeLabel,
  bindNeed,
  type ClientInstanceItem,
  type ClientItem,
  type ClientNeedItem,
  type ClientsOverview,
  connectClient,
  disconnectClient,
  listClients,
  makeDefaultInstance,
  validateClient,
} from "./api";

type StatusTone = "success" | "pending" | "danger";

/** État avec son libellé dans la langue en cours. */
const status = (id: ClientItem["status"], tone: StatusTone) => ({
  tone,
  get label() {
    return messages().clients.status[id];
  },
});

/** États d’un service ou d’un compte, en mots simples. */
export const STATUS: Record<ClientItem["status"], { readonly label: string; tone: StatusTone }> = {
  ready: status("ready", "success"),
  toValidate: status("toValidate", "pending"),
  noInstance: status("noInstance", "pending"),
  missingSecret: status("missingSecret", "pending"),
  toConnect: status("toConnect", "pending"),
  invalid: status("invalid", "danger"),
};

/** Changement annoncé par le backend : retour d’une connexion OAuth, ou simple modification d’un client. */
interface ClientsChange {
  client?: string;
  instance?: string;
  connected?: boolean;
  error?: string;
}

/** Ce qu’on teste, connecte ou déconnecte : un service à une seule adresse, ou un compte d’un service. */
export interface Target {
  client: ClientItem;
  /** Absente pour un service à une seule adresse : son compte par défaut. */
  instance?: ClientInstanceItem;
}

export const targetKey = (client: string, instance?: string) => (instance ? `${client}#${instance}` : client);
const targetLabel = ({ client, instance }: Target) => (instance ? `${client.label} — ${instance.label}` : client.label);

/** L’instance `default` d’un client à une seule adresse se suit sous le seul identifiant du client. */
function connectingKey(change: ClientsChange, clients: ClientItem[] | undefined) {
  const client = clients?.find((known) => known.id === change.client);
  return client?.simple || !change.instance ? (change.client ?? "") : targetKey(change.client ?? "", change.instance);
}

export function useClients() {
  const [overview, setOverview] = useState<ClientsOverview>();
  const [error, setError] = useState<string>();
  /** Cible dont la connexion OAuth attend le retour du navigateur. */
  const [connecting, setConnecting] = useState<string>();
  const connectingRef = useRef<string | undefined>(undefined);
  const overviewRef = useRef<ClientsOverview | undefined>(undefined);
  const confirm = useConfirm();
  const t = useT().clients;

  const load = useCallback(async () => {
    try {
      const next = await listClients();
      overviewRef.current = next;
      setOverview(next);
      setError(undefined);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }, []);

  useEffect(() => {
    void load();
    const stopClients = onNativeEvent("clients:changed", (payload) => {
      const change = (payload ?? {}) as ClientsChange;
      const key = change.client ? connectingKey(change, overviewRef.current?.clients) : undefined;
      if (key && key === connectingRef.current && typeof change.connected === "boolean") {
        const label =
          overviewRef.current?.clients.find((client) => client.id === change.client)?.label ?? change.client;
        connectingRef.current = undefined;
        setConnecting(undefined);
        const text = messages().clients;
        if (change.connected) notify({ title: text.connected(label ?? ""), tone: "success" });
        else if (change.error)
          notify({ title: text.connectFailed(label ?? ""), description: change.error, tone: "error" });
      }
      void load();
    });
    // Un secret saisi dans le coffre change l’état « Mot de passe ou clé manquant » d’un service.
    const stopVault = onNativeEvent("vault:changed", () => void load());
    const stopCatchUp = onCoreCatchUp(load);
    return () => {
      stopClients();
      stopVault();
      stopCatchUp();
    };
  }, [load]);

  const connect = async (target: Target) => {
    const key = targetKey(target.client.id, target.instance?.id);
    const attempt = async () => {
      const { authorizationUrl } = await connectClient(target.client.id, target.instance?.id);
      connectingRef.current = key;
      setConnecting(key);
      await openExternal(authorizationUrl);
    };
    await attempt().catch((failure) => {
      connectingRef.current = undefined;
      setConnecting(undefined);
      notify({
        title: t.connectNotStarted(targetLabel(target)),
        description: errorMessage(failure),
        tone: "error",
      });
    });
  };

  const disconnect = async (target: Target) => {
    const label = targetLabel(target);
    const attempt = async () => {
      await disconnectClient(target.client.id, target.instance?.id);
      notify({ title: t.disconnected(label), tone: "success" });
      await load();
    };
    await attempt().catch((failure) => {
      notify({ title: t.notDisconnected(label), description: errorMessage(failure), tone: "error" });
    });
  };

  const validate = async (client: ClientItem) => {
    const validation = client.validation;
    if (!validation) return;
    const shown = (change: { field: string }, value: string | null) =>
      value === null ? t.noValue : change.field === "authType" ? authTypeLabel(value) : value;
    // L’utilisateur approuve des valeurs qu’il a sous les yeux : ce sont elles qui décident où part le secret.
    const confirmed = await confirm({
      title: t.approveTitle(client.label),
      message: (
        <Stack gap="md">
          <Text tone="muted">{validation.everValidated ? t.approveModified : t.approveCreated}</Text>
          <KeyValues
            items={validation.changes.map((change) => ({
              label: change.instanceLabel ? `${change.instanceLabel} · ${change.label}` : change.label,
              value: validation.everValidated ? (
                <Stack gap="none">
                  <Text size="meta" tone="muted">
                    {t.before} {shown(change, change.before)}
                  </Text>
                  <Text weight="medium">
                    {t.now} {shown(change, change.after)}
                  </Text>
                </Stack>
              ) : (
                shown(change, change.after)
              ),
            }))}
          />
        </Stack>
      ),
      confirmLabel: t.approve,
    });
    if (!confirmed) return;
    try {
      await validateClient(client);
      notify({ title: t.approved(client.label), tone: "success" });
    } catch (failure) {
      notify({ title: t.notApproved(client.label), description: errorMessage(failure), tone: "error" });
    }
    await load();
  };

  const makeDefault = async (client: ClientItem, instance: ClientInstanceItem) => {
    try {
      await makeDefaultInstance(client.id, instance.id);
      notify({ title: t.defaultChanged(instance.label, client.label), tone: "success" });
    } catch (failure) {
      notify({ title: t.defaultNotChanged, description: errorMessage(failure), tone: "error" });
    }
    await load();
  };

  const bind = async (need: ClientNeedItem, client: string) => {
    const attempt = async () => {
      await bindNeed(need.key, client || null);
      await load();
    };
    await attempt().catch(async (failure) => {
      notify({ title: t.notBound, description: errorMessage(failure), tone: "error" });
      // La liste est relue : le choix affiché revient à ce qui est réellement enregistré.
      await load();
    });
  };

  return {
    overview,
    error,
    load,
    connect,
    disconnect,
    connecting,
    validate,
    makeDefault,
    bind,
  };
}

export type ClientsController = ReturnType<typeof useClients>;

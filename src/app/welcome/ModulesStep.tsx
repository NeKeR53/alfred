import { type FormEvent, type ReactNode, useCallback, useEffect, useId, useState } from "react";
import { Alert, Button, Checkbox, CheckboxGroup, Link, TextInput } from "socle-ui";
import { catalogAccesses } from "../../features/moduleStore/accesses";
import { type CatalogModule, type Marketplace, marketplaceApi } from "../../features/moduleStore/core";
import { LoadingRows } from "../../features/space/SpaceSettings";
import { type AlfredMessages, messages, useT } from "../../i18n";
import { formatList } from "../../i18n/format";
import { Stack, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { useShell } from "../../shell/store";
import { useWelcome } from "../../shell/welcomeStore";

/** Proposée, jamais imposée : le champ reste modifiable. */
export const SUGGESTED_MARKETPLACE = "https://github.com/NeKeR53/alfred.place.git";

interface Offer {
  marketplace: Marketplace;
  module: CatalogModule;
}

const keyOf = (offer: Offer) => `${offer.marketplace.id}/${offer.module.id}`;

/** Ce qui empêche d’importer ce module, ou `null`. */
function unavailable(t: AlfredMessages, module: CatalogModule): string | null {
  if (module.error) return t.welcome.unreadable;
  if (module.installed || module.own) return null;
  if (module.conflict) return t.welcome.conflict;
  if (module.blocked) return module.blocked;
  return null;
}

/** Les accès d’un module en une ligne : les comptes par leur nom, le reste compté par genre. */
function accessSummary(module: CatalogModule): string | null {
  const t = messages().welcome;
  const accesses = catalogAccesses(module);
  const of = (kind: string) => accesses.filter((access) => access.kind === kind);
  const parts = [
    of("client").length
      ? t.accessAccounts(of("client").length, listNames(of("client").map((access) => access.label)))
      : null,
    of("module").length ? t.accessUses(listNames(of("module").map((access) => access.id))) : null,
    of("tables").length ? t.accessReads(listNames(of("tables").map((access) => access.id))) : null,
    of("tool").length ? t.accessTools(of("tool").length) : null,
    of("schedule").length ? t.accessSchedules(of("schedule").length) : null,
    of("webhook").length ? t.accessWebhooks(of("webhook").length) : null,
  ].filter(Boolean);
  return parts.length ? t.accessAsks(parts.join(" · ")) : null;
}

const listNames = formatList;

/**
 * Vos modules : brancher un marketplace (une adresse git), puis cocher les modules à importer. L’étape relit à chaque
 * fois les marketplaces branchés et leur catalogue ; elle se passe avec « Plus tard ».
 */
export function ModulesStep({ footer, onDone }: { footer: (primary: ReactNode) => ReactNode; onDone: () => void }) {
  const t = useT();
  const [marketplaces, setMarketplaces] = useState<Marketplace[] | null>(null);
  const [offers, setOffers] = useState<Offer[] | null>(null);
  const [readError, setReadError] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);
  const [url, setUrl] = useState(SUGGESTED_MARKETPLACE);
  const [addError, setAddError] = useState<string | null>(null);
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [failures, setFailures] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const formId = useId();

  const load = useCallback(async () => {
    setReadError(null);
    try {
      const list = await marketplaceApi.list();
      setMarketplaces(list);
      // Un marketplace en échec le dit ; les modules des autres se proposent quand même.
      const failed: string[] = [];
      const catalogs = await Promise.all(
        list.map(async (marketplace) => {
          try {
            const modules = await marketplaceApi.modules(marketplace.id);
            return modules.map((module) => ({ marketplace, module }));
          } catch (failure) {
            failed.push(list.length > 1 ? `${marketplace.name} : ${errorMessage(failure)}` : errorMessage(failure));
            return [];
          }
        }),
      );
      setOffers(catalogs.flat());
      if (failed.length > 0) setReadError(failed.join(" · "));
    } catch (failure) {
      setMarketplaces((current) => current ?? []);
      setOffers((current) => current ?? []);
      setReadError(errorMessage(failure));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const showForm = marketplaces !== null && (marketplaces.length === 0 || adding);

  const add = async (event: FormEvent) => {
    event.preventDefault();
    if (!url.trim() || busy) return;
    setBusy(true);
    setAddError(null);
    try {
      await marketplaceApi.add(url.trim());
      setAdding(false);
      setUrl("");
      await load();
    } catch (failure) {
      setAddError(errorMessage(failure));
    }
    setBusy(false);
  };

  /** Modules déjà là : cochés et grisés, jamais importés de nouveau. */
  const present = (offers ?? []).filter((offer) => offer.module.installed || offer.module.own).map(keyOf);

  const chosen = (offers ?? []).filter((offer) => selected.has(keyOf(offer)));

  const importChosen = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    if (chosen.length === 0) {
      onDone();
      return;
    }
    setBusy(true);
    setFailures({});
    const failed: Record<string, string> = {};
    const imported: Array<{ id: string; name: string }> = [];
    // L’un après l’autre : chaque import écrit alfred.lock.json dans l’espace.
    for (const offer of chosen) {
      try {
        await marketplaceApi.install(offer.marketplace.id, offer.module.id);
        imported.push({ id: offer.module.id, name: offer.module.name });
      } catch (failure) {
        failed[keyOf(offer)] = errorMessage(failure);
      }
    }
    // L’état des modules se relit sur l’événement du cœur ; la navigation, elle, doit être à jour avant la suite.
    await useShell
      .getState()
      .refresh()
      .catch(() => undefined);
    useWelcome.setState((state) => ({
      imported: [...state.imported, ...imported.filter((module) => !state.imported.some(({ id }) => id === module.id))],
    }));
    setBusy(false);
    if (Object.keys(failed).length === 0) {
      onDone();
      return;
    }
    // Ce qui est passé reste importé ; on reste sur l’étape pour dire ce qui a échoué.
    setFailures(failed);
    setSelected(new Set(Object.keys(failed)));
    await load();
  };

  const primary = showForm ? (
    <Button type="submit" form={formId} variant="primary" isPending={busy} isDisabled={!url.trim()}>
      {t.welcome.addMarketplace}
    </Button>
  ) : (
    <Button type="submit" form={formId} variant="primary" isPending={busy} isDisabled={offers === null}>
      {chosen.length === 0 ? t.welcome.continue : t.welcome.importModules(chosen.length)}
    </Button>
  );

  const several = (marketplaces?.length ?? 0) > 1;

  return (
    <>
      {marketplaces === null ? (
        <LoadingRows label={t.welcome.readingMarketplaces} rows={3} />
      ) : showForm ? (
        <form id={formId} noValidate onSubmit={(event) => void add(event)}>
          <Stack gap="sm">
            <TextInput
              label={t.welcome.marketplaceUrl}
              isRequired
              value={url}
              autoFocus
              isDisabled={busy}
              placeholder={SUGGESTED_MARKETPLACE}
              error={addError ?? undefined}
              description={
                url.trim() === SUGGESTED_MARKETPLACE ? t.welcome.marketplaceSuggested : t.welcome.marketplaceHelp
              }
              onChange={(value) => {
                setUrl(value);
                setAddError(null);
              }}
            />
            {marketplaces.length > 0 ? (
              <Text size="meta">
                <Link onPress={() => setAdding(false)}>{t.welcome.backToModules}</Link>
              </Text>
            ) : null}
          </Stack>
        </form>
      ) : (
        <form id={formId} noValidate onSubmit={(event) => void importChosen(event)}>
          <Stack gap="md">
            <Text size="meta" tone="muted">
              {t.welcome.connected(marketplaces.map((marketplace) => marketplace.name).join(", "))}
              <Link
                onPress={() => {
                  setAdding(true);
                  setUrl("");
                }}
              >
                {t.welcome.addAnother}
              </Link>
            </Text>
            {readError ? (
              <Alert
                tone="danger"
                title={t.welcome.catalogError}
                action={{ label: t.common.retry, onPress: () => void load() }}
              >
                {readError}
              </Alert>
            ) : null}
            {offers === null ? (
              <LoadingRows label={t.welcome.readingCatalog} rows={3} />
            ) : offers.length === 0 && !readError ? (
              <Text size="meta" tone="muted">
                {t.welcome.emptyCatalog}
              </Text>
            ) : (
              <CheckboxGroup
                label={t.welcome.offered}
                hideLabel
                isDisabled={busy}
                value={[...present, ...selected]}
                onChange={(keys) => setSelected(new Set(keys.filter((key) => !present.includes(key))))}
              >
                {offers.map((offer) => {
                  const key = keyOf(offer);
                  const { module } = offer;
                  const already = Boolean(module.installed || module.own);
                  const blocked = unavailable(t, module);
                  const details = [
                    already ? t.welcome.alreadyThere : blocked ? t.welcome.unavailable(blocked) : null,
                    module.description,
                    accessSummary(module),
                    several ? t.welcome.from(offer.marketplace.name) : null,
                  ].filter(Boolean);
                  return (
                    <Checkbox
                      key={key}
                      value={key}
                      isDisabled={already || Boolean(blocked)}
                      description={details.join(" · ") || undefined}
                      error={failures[key] ? t.welcome.importFailed(failures[key]) : undefined}
                    >
                      {module.name}
                    </Checkbox>
                  );
                })}
              </CheckboxGroup>
            )}
            {chosen.length > 0 ? (
              <Text size="meta" tone="muted">
                {chosen.length > 1
                  ? t.welcome.readOnlyMany(listNames(chosen.map((offer) => offer.module.name)))
                  : t.welcome.readOnlyOne(chosen[0]?.module.name ?? "")}
              </Text>
            ) : null}
          </Stack>
        </form>
      )}
      {footer(primary)}
    </>
  );
}

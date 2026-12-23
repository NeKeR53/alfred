/** Réglages › Modules : les modules installés, et ceux à découvrir. */
import type { SettingsSection } from "socle-ui";
import { useShell } from "../../../shell/store";
import { useCatalogSections } from "../../modules/page/CatalogTab";
import { useModulesSections } from "../../modules/page/ModulesRubric";
import { useTransferSections } from "../../space/BackupsSection";

/** Onglet Installés : les modules, puis l’export et l’import des données de l’un d’eux. */
export function useInstalledSections(): SettingsSection[] {
  const modules = useModulesSections("installed");
  const transfer = useTransferSections(useShell((state) => state.snapshot) ?? null);
  return [...modules, ...transfer];
}

/** Onglet Découvrir : ce que les marketplaces proposent, puis les marketplaces. */
export function useDiscoverSections(): SettingsSection[] {
  const offers = useModulesSections("discover");
  const markets = useCatalogSections();
  return [...offers, ...markets.map((section) => ({ ...section, id: `market-${section.id}` }))];
}

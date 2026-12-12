/**
 * Skills disponibles dans les marketplaces de skills (APM) et pas encore dans l’espace : une ligne chacun dans
 * Plugins → Skills, à côté des skills de l’espace et du poste. Activer un skill disponible l’installe par APM (scan
 * de sécurité compris), puis l’active. Si APM refuse, rien n’est installé et l’interrupteur revient.
 *
 * Chemin de chargement : les catalogues viennent du cache d’APM (`useApm`), sans retenir la liste des skills de
 * l’espace ; un marketplace injoignable n’ajoute rien, et les skills de l’espace restent affichés.
 */
import { notify } from "../../shell/notifications";
import { errorMessage } from "../modules/api";
import { useModulesPage } from "../modules/page/open";
import { failedOutcome } from "./AddSkillsDialog";
import { type ApmMarketplace, type ApmPlugin, apmApi } from "./apm";
import { type SkillRow, spaceRowId } from "./model";
import { type Skill, useSkills } from "./store";

export interface SkillOffer {
  skill: string;
  market: ApmMarketplace;
  plugin: ApmPlugin;
}

export const offerRowId = (offer: SkillOffer) => `offer:${offer.market.name}/${offer.plugin.name}/${offer.skill}`;

/** Les skills des marketplaces de skills qui ne sont pas déjà dans l’espace (par leur nom), sans doublon. */
export function skillOffers(markets: ApmMarketplace[] | undefined, space: Skill[] | undefined): SkillOffer[] {
  const taken = new Set((space ?? []).map((skill) => skill.name));
  const offers: SkillOffer[] = [];
  for (const market of markets ?? [])
    for (const plugin of market.plugins)
      for (const skill of plugin.skills) {
        if (taken.has(skill)) continue;
        taken.add(skill);
        offers.push({ skill, market, plugin });
      }
  return offers;
}

/** Ligne de la liste des skills pour un skill disponible : même origine qu’un skill APM installé de ce marketplace. */
export function offerRow(offer: SkillOffer): SkillRow {
  return {
    id: offerRowId(offer),
    name: offer.skill,
    description: offer.plugin.description ?? "",
    origin: `APM · ${offer.market.name}`,
    status: "Disponible",
    skill: {
      name: offer.skill,
      description: offer.plugin.description ?? null,
      dir: "",
      path: "",
      active: false,
      inSpace: false,
      source: "APM",
      marketplace: offer.market.name,
    },
    local: false,
    active: false,
    offer,
  };
}

/**
 * Installe le skill par APM, puis l’active. La promesse se résout dans tous les cas : l’interrupteur reste « en
 * cours » jusque-là. Le résultat se dit en notification ; la fiche suit le skill installé.
 */
export async function installAndActivate(offer: SkillOffer): Promise<void> {
  let installed: string[];
  try {
    installed = (await apmApi.install(offer.plugin.install, [offer.skill])).skills;
  } catch (error) {
    const outcome = failedOutcome(error);
    notify({ title: outcome.title, description: `${outcome.text} ${offer.skill} reste inactif.`, tone: "error" });
    return;
  }
  if (!installed.includes(offer.skill)) {
    notify({
      title: `${offer.skill} n’a pas été installé`,
      description: `APM n’a pas posé ce skill depuis ${offer.plugin.install}.`,
      tone: "error",
    });
    return;
  }
  // La liste se relit à l’événement des skills ; le skill y entre avant d’être activé.
  await useSkills.getState().load();
  if (useModulesPage.getState().skills === offerRowId(offer))
    useModulesPage.setState({ skills: spaceRowId(offer.skill) });
  try {
    await useSkills.getState().setActive(offer.skill, true);
    notify({
      title: `${offer.skill} installé et actif`,
      description: "Le scan de sécurité d’APM n’a rien trouvé. L’agent peut s’en servir.",
      tone: "success",
    });
  } catch (error) {
    notify({
      title: `${offer.skill} installé, mais pas activé`,
      description: errorMessage(error),
      tone: "warning",
    });
  }
}

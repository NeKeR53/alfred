/**
 * Fin de la mise en route d’un module : le skill qu’il a livré est donné à l’agent (activé), pour que le module soit
 * utilisable de bout en bout sans passer par Plugins. Installé, un skill livré reste inactif ; c’est la mise en route
 * qui l’active, une fois, et le dit. Il se retire ensuite dans Réglages, sur la page du module.
 */
import { useEffect, useRef, useState } from "react";
import { messages } from "../../i18n";
import { notify } from "../../shell/notifications";
import { useSkills } from "../skills/store";
import { errorMessage } from "../vault/api";

/** Nom du skill livré par `module`, donné à l’agent quand `finished` passe à vrai ; `undefined` s’il n’y en a pas. */
export function useGiveSkill(module: string | undefined, finished: boolean): string | undefined {
  const list = useSkills((state) => state.list);
  const skill = module ? list?.space.find((candidate) => candidate.deliveredBy === module) : undefined;
  const given = useRef(false);
  const [name, setName] = useState<string>();
  useEffect(() => {
    if (finished && !list) void useSkills.getState().load();
  }, [finished, list]);
  useEffect(() => {
    if (!finished || !skill || given.current) return;
    given.current = true;
    setName(skill.name);
    if (skill.active) return;
    useSkills
      .getState()
      .setActive(skill.name, true)
      .catch((failure: unknown) => {
        setName(undefined);
        notify({ title: messages().setup.flow.skillNotGiven, description: errorMessage(failure), tone: "error" });
      });
  }, [finished, skill]);
  return name;
}

/**
 * Ce qu’une fiche d’agent propose de choisir : autorisations et skills, lus de la même façon par la fiche entière
 * (`AgentForm.tsx`, Réglages › Agents) et par la fiche à droite de sa conversation (`agent/panel/AgentProfile.tsx`).
 */
import { useEffect, useState } from "react";
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import type { Autonomy } from "../agent/harness";
import type { Skill, SkillsList } from "../skills/store";

export const AUTONOMIES: Autonomy[] = ["auto", "ask", "strict", "workspace"];

export type Loadable<T> = { status: "loading" } | { status: "ready"; value: T } | { status: "error"; error: string };

export interface Choice {
  id: string;
  label: string;
  /** Skill : d’où il vient (son dossier sur le poste), et son groupe dans la liste. */
  description?: string;
  section?: string;
  /** Automatisation liée à l’agent hors de sa fiche : elle se change dans Activité. */
  isDisabled?: boolean;
}

/** Une liste lue à l’ouverture de la fiche ; la fermeture l’oublie. */
export function useList<T>(read: () => Promise<T[]>): Loadable<T[]> {
  const [state, setState] = useState<Loadable<T[]>>({ status: "loading" });
  useEffect(() => {
    let alive = true;
    read().then(
      (value) => alive && setState({ status: "ready", value }),
      (error: unknown) => alive && setState({ status: "error", error: errorMessage(error) }),
    );
    return () => {
      alive = false;
    };
  }, [read]);
  return state;
}

/**
 * Tous les skills qu’un agent peut recevoir : les actifs d’abord, puis ceux de l’espace, puis ceux du poste. La fiche
 * garde un nom : un skill du poste qui porte celui d’un skill de l’espace n’est pas proposé, l’espace l’emporte.
 */
export const readSkills = async (): Promise<Choice[]> => {
  const list = await invoke<SkillsList | null>("skills.list");
  const sections = messages().roster.form.skillsSections;
  const space = list?.space ?? [];
  const taken = new Set(space.map((skill) => skill.name));
  const all = [...space, ...(list?.local ?? []).filter((skill) => !taken.has(skill.name))];
  const choice = (skill: Skill): Choice => ({
    id: skill.name,
    label: skill.name,
    ...(skill.folder ? { description: skill.folder } : {}),
    section: skill.active ? sections.active : skill.origin === undefined ? sections.space : sections.local,
  });
  return [...all.filter((skill) => skill.active), ...all.filter((skill) => !skill.active)].map(choice);
};

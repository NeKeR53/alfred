import { renderHook, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import { invoke } from "../../lib/native";
import { type Skill, useSkills } from "../skills/store";
import { useGiveSkill } from "./giveSkill";

/** La mise en route donne à l’agent le skill que le module a livré, une fois, quand elle arrive au bout. */
const calls: unknown[] = [];

beforeEach(() => {
  calls.length = 0;
  vi.mocked(invoke).mockImplementation(async (command: string, args?: unknown) => {
    if (command === "skills.setActive") {
      calls.push(args);
      return null;
    }
    if (command === "skills.list")
      return { space: [{ name: "bonjour", active: false, deliveredBy: "reunions" } as Skill], local: [] };
    throw new Error(`${command} : absent du test`);
  });
  useSkills.setState({ list: undefined });
});

it("pas avant la fin du parcours ; à la fin, active le skill livré par le module et le nomme", async () => {
  const { result, rerender } = renderHook(({ finished }) => useGiveSkill("reunions", finished), {
    initialProps: { finished: false },
  });
  expect(result.current).toBeUndefined();
  expect(calls).toEqual([]);
  rerender({ finished: true });
  await waitFor(() => expect(result.current).toBe("bonjour"));
  expect(calls).toEqual([{ name: "bonjour", active: true }]);
  expect(useSkills.getState().list?.space[0]?.active).toBe(true);
  rerender({ finished: true });
  expect(calls).toHaveLength(1);
});

it("un skill déjà actif n’est pas réactivé, et un module sans skill ne fait rien", async () => {
  useSkills.setState({
    list: { space: [{ name: "bonjour", active: true, deliveredBy: "reunions" } as Skill], local: [] },
  });
  const given = renderHook(() => useGiveSkill("reunions", true));
  await waitFor(() => expect(given.result.current).toBe("bonjour"));
  const none = renderHook(() => useGiveSkill("crm", true));
  expect(none.result.current).toBeUndefined();
  expect(calls).toEqual([]);
});

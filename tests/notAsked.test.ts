// Les tours que l’utilisateur n’a pas écrits : le cœur (pill/request.rs) et l’interface (agent/model.ts) en tiennent
// chacun la liste de leurs débuts d’identifiant. Les deux disent la même chose.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { NOT_ASKED, requestTurn, TASK_EXTRA_TURN, type Turn } from "../src/features/agent/model";

describe("les tours que l’utilisateur n’a pas écrits", () => {
  it("sont les mêmes dans le cœur et dans l’interface", () => {
    const rust = readFileSync(`${process.cwd()}/src-tauri/src/pill/request.rs`, "utf8");
    const list = /const NOT_HIS: &\[&str\] = &\[([^\]]*)\]/.exec(rust)?.[1] ?? "";
    const core = [...list.matchAll(/"([^"]+)"/g)].map((match) => match[1]);
    expect([...core].sort()).toEqual([...NOT_ASKED].sort());
  });

  it("ne prend pas une précision de la coordinatrice pour sa demande", () => {
    const turn = (id: string) => ({ id, startedAt: 0, user: { text: id, contexts: [] } }) as unknown as Turn;
    expect(requestTurn([turn("sien"), turn(`${TASK_EXTRA_TURN}t:1`)])?.id).toBe("sien");
  });
});

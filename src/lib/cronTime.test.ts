import { expect, it } from "vitest";
import { cronHours } from "./cronTime";

/** Mercredi 23 décembre 2026. */
const day = new Date(2026, 11, 23);

it("les heures d’un planning, le jour donné seulement", () => {
  expect(cronHours("30 7 * * *", day)).toEqual([7.5]);
  expect(cronHours("0 8,18 * * 1-5", day)).toEqual([8, 18]);
  expect(cronHours("0 8 * * 1", day)).toEqual([]);
  expect(cronHours("0 */6 * * *", day)).toEqual([0, 6, 12, 18]);
  expect(cronHours("0 9-17/4 * * 0,3", day)).toEqual([9, 13, 17]);
});

it("jour du mois et jour de la semaine : l’un ou l’autre suffit ; mal écrit : aucune heure", () => {
  expect(cronHours("0 8 1 * 3", day)).toEqual([8]);
  expect(cronHours("0 8 23 12 1", day)).toEqual([8]);
  expect(cronHours("0 8 23 11 *", day)).toEqual([]);
  expect(cronHours("0 25 * * *", day)).toEqual([]);
  expect(cronHours("chaque matin", day)).toEqual([]);
});

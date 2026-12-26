import { expect, it } from "vitest";
import { MAX_ACTIVITY_CONTENT } from "./model";
import { addToCourse, type CourseItem, MAX_COURSE_ITEMS, mergeCourses, type TaskCourse } from "./taskCourse";

const text = (itemId: string, content: string): CourseItem => ({ type: "text", itemId, content });

it("garde les derniers éléments, borne un texte et dit que le début est parti", () => {
  let course: TaskCourse | undefined;
  for (let index = 0; index < MAX_COURSE_ITEMS + 5; index += 1) course = addToCourse(course, text(`${index}`, "a"));
  expect(course?.items).toHaveLength(MAX_COURSE_ITEMS);
  expect(course?.cut).toBe(true);
  const long = addToCourse(undefined, text("x", "é".repeat(MAX_ACTIVITY_CONTENT + 10)));
  expect(long.items[0]).toMatchObject({ content: expect.stringContaining("omis") });
  expect((long.items[0] as { content: string }).content).toHaveLength(MAX_ACTIVITY_CONTENT);
});

it("complète le déroulé gardé par ce que la page a reçu, sans rien doubler ni raccourcir", () => {
  const saved = { cut: false, items: [text("1", "Je lis le module."), text("2", "Puis")] };
  const live = { cut: false, items: [text("1", "module."), text("2", "Puis j’écris."), text("3", "Fini.")] };
  expect(mergeCourses(saved, live).items.map((item) => (item as { content: string }).content)).toEqual([
    "Je lis le module.",
    "Puis j’écris.",
    "Fini.",
  ]);
});

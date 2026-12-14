import { renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";

vi.mock("../lib/native");

import { useNewConversationShortcut } from "./newConversationShortcut";
import { isMac } from "./shortcuts";

const keys = (init: KeyboardEventInit = {}) =>
  new KeyboardEvent("keydown", {
    key: "n",
    code: "KeyN",
    metaKey: isMac(),
    ctrlKey: !isMac(),
    cancelable: true,
    ...init,
  });

it("lance une nouvelle conversation ; ni Maj, ni Option, ni répétition, et rien sans agent", () => {
  const onNew = vi.fn();
  const { unmount } = renderHook(() => useNewConversationShortcut(onNew));
  for (const init of [{ shiftKey: true }, { altKey: true }, { repeat: true }, { metaKey: false, ctrlKey: false }])
    window.dispatchEvent(keys(init));
  expect(onNew).not.toHaveBeenCalled();
  const event = keys();
  window.dispatchEvent(event);
  expect(onNew).toHaveBeenCalledTimes(1);
  expect(event.defaultPrevented).toBe(true);
  unmount();
  renderHook(() => useNewConversationShortcut());
  window.dispatchEvent(keys());
  expect(onNew).toHaveBeenCalledTimes(1);
});

import { render } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { isNewConversationKey, NewConversationShortcut } from "./newConversationShortcut";

const keys = (init: Partial<KeyboardEventInit>) => new KeyboardEvent("keydown", { key: "n", ...init });

describe("Cmd+N : nouvelle conversation", () => {
  it("reconnaît Cmd+N sous macOS et Ctrl+N ailleurs, sans Maj, Option ni répétition", () => {
    expect(isNewConversationKey(keys({ metaKey: true }), true)).toBe(true);
    expect(isNewConversationKey(keys({ ctrlKey: true }), false)).toBe(true);
    expect(isNewConversationKey(keys({ ctrlKey: true }), true)).toBe(false);
    expect(isNewConversationKey(keys({ metaKey: true }), false)).toBe(false);
    expect(isNewConversationKey(keys({ metaKey: true, shiftKey: true }), true)).toBe(false);
    expect(isNewConversationKey(keys({ metaKey: true, altKey: true }), true)).toBe(false);
    expect(isNewConversationKey(keys({ metaKey: true, repeat: true }), true)).toBe(false);
    expect(isNewConversationKey(keys({}), true)).toBe(false);
  });

  it("lance une nouvelle conversation, et rien sans agent", () => {
    const onNew = vi.fn();
    const { unmount } = render(<NewConversationShortcut onNew={onNew} />);
    const mac = /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
    const event = keys(mac ? { metaKey: true, cancelable: true } : { ctrlKey: true, cancelable: true });
    window.dispatchEvent(event);
    expect(onNew).toHaveBeenCalledTimes(1);
    expect(event.defaultPrevented).toBe(true);
    unmount();
    render(<NewConversationShortcut />);
    window.dispatchEvent(keys({ metaKey: true, ctrlKey: true }));
    expect(onNew).toHaveBeenCalledTimes(1);
  });
});

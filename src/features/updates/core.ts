/** Les appels de `updates` au cœur : la seule prise de la fonctionnalité sur lui. */

import { invoke, onNativeEvent } from "../../lib/native";

export const core = {
  updatePolicyGet: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("updatePolicy.get", ...args),
  updatePolicySet: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("updatePolicy.set", ...args),
};

export const coreEvents = {
  spaceSwitched: (handler: (payload: unknown) => void) => onNativeEvent("space:switched", handler),
  updatePolicyChanged: (handler: (payload: unknown) => void) => onNativeEvent("updatePolicy:changed", handler),
};

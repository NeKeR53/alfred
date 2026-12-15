import { describe, expect, it } from "vitest";
import { urlError } from "./AccountEditor";

describe("adresse d’un compte", () => {
  it("accepte https et l’adresse locale, refuse le reste", () => {
    expect(urlError("https://acme.atlassian.net", "vide")).toBeUndefined();
    expect(urlError("http://localhost:8080/api", "vide")).toBeUndefined();
    expect(urlError("", "vide")).toBe("vide");
    expect(urlError("mqtt://broker.local:1883", "vide")).toContain("https://");
  });

  it("accepte les schémas d’un service joint par un outil (broker MQTT)", () => {
    const schemes = ["mqtt", "mqtts", "ws", "wss"];
    expect(urlError("mqtt://broker.local:1883", "vide", schemes)).toBeUndefined();
    expect(urlError("wss://broker.exemple.fr:8084/mqtt", "vide", schemes)).toBeUndefined();
    for (const wrong of [
      "mqtt://alice:x@broker:1883",
      "mqtt://broker:1883?x=1",
      "amqp://broker:5672",
      "broker:1883",
      "https://broker.exemple.fr",
    ]) {
      expect(urlError(wrong, "vide", schemes), wrong).toContain("mqtt://");
    }
  });
});

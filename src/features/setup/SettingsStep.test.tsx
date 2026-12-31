import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import { invoke } from "../../lib/native";
import { useNotifications } from "../../shell/notifications";
import { type ModuleCli, useModules } from "../moduleStore/store";
import { renderWithSocle } from "../modules/settingsHarness";
import { SettingsStep } from "./SettingsStep";

/**
 * Étape « Réglages » de l’onboarding, sous Windows : un outil manquant s’installe d’un clic par Scoop ; la ligne dit
 * « Installation… » pendant l’installation, puis l’état relu.
 */
const missing: ModuleCli = {
  name: "gh",
  command: "gh",
  path: null,
  chosen: false,
  version: null,
  expected: null,
  state: "missing",
  install: null,
  installs: {},
  allow: [],
  fromSkill: true,
  scoop: "gh",
};

let listed: ModuleCli[];
let finishInstall: (failure?: Error) => void;

beforeEach(() => {
  listed = [missing];
  useNotifications.setState({ items: [] });
  useModules.setState({ cli: {} });
  vi.mocked(invoke).mockImplementation(async (command: string) => {
    if (command === "cli.list") return listed;
    if (command === "cli.installScoop")
      return new Promise((resolve, reject) => {
        finishInstall = (failure) => (failure ? reject(failure) : resolve(null));
      });
    return null;
  });
});

const none: ModuleCli[] = [];

function Host() {
  const tools = useModules((state) => state.cli.courrier ?? none);
  return <SettingsStep module="courrier" moduleName="Courrier" models={[]} tools={tools} onSetupChanged={() => {}} />;
}

async function renderStep() {
  renderWithSocle(<Host />);
  await useModules.getState().loadCli("courrier");
  return within(await screen.findByRole("row", { name: "gh" }));
}

it("installe un outil manquant par Scoop, montre l’installation, puis l’outil trouvé", async () => {
  const user = userEvent.setup();
  const row = await renderStep();
  // Scoop remplace « Vérifier à nouveau » : il relit l’état lui-même.
  expect(row.queryByRole("button", { name: "Vérifier à nouveau gh" })).not.toBeInTheDocument();
  await user.click(row.getByRole("button", { name: "Installer gh avec Scoop" }));
  expect(vi.mocked(invoke)).toHaveBeenCalledWith("cli.installScoop", { module: "courrier", name: "gh" });
  expect(await row.findByText("Installation…", { selector: ":not(button)" })).toBeInTheDocument();
  expect(row.getByRole("button", { name: "Installation…" })).toBeDisabled();

  listed = [{ ...missing, state: "ok", path: "C:\\Users\\lea\\scoop\\shims\\gh.exe", version: "2.62.0", scoop: null }];
  finishInstall();
  expect(await row.findByText("Trouvé")).toBeInTheDocument();
  expect(row.queryByRole("button", { name: /Installer gh/ })).not.toBeInTheDocument();
});

it("un échec de Scoop se dit, et l’outil reste à installer", async () => {
  const user = userEvent.setup();
  const row = await renderStep();
  await user.click(row.getByRole("button", { name: "Installer gh avec Scoop" }));
  finishInstall(new Error("Couldn't find manifest for 'gh'."));
  expect(await row.findByRole("button", { name: "Installer gh avec Scoop" })).toBeEnabled();
  expect(row.getByText("À installer")).toBeInTheDocument();
  const [notice] = useNotifications.getState().items;
  expect(notice).toMatchObject({ title: "gh n’a pas été installé", tone: "error" });
  expect(notice.description).toContain("Couldn't find manifest");
});

it("sans paquet Scoop (Mac, Linux), la ligne garde « Vérifier à nouveau »", async () => {
  listed = [{ ...missing, scoop: null }];
  const row = await renderStep();
  expect(row.getByRole("button", { name: "Vérifier à nouveau gh" })).toBeInTheDocument();
  expect(row.queryByRole("button", { name: /Scoop/ })).not.toBeInTheDocument();
});

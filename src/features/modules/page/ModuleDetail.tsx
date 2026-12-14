/**
 * Panneau de détail d’un module sur la page Création (recette « Liste et fiche ») : un clic sur un module, carte du
 * tableau de bord ou ligne d’un onglet, l’ouvre à droite ; la liste reste à sa place. En tête, le nom, la version et
 * où il est publié, et les actions du module : publier ou mettre à jour, check, vérifier les fonctions, puis le menu
 * (fusionner, scinder, exporter, retirer…). Dessous, sa création en sections repliables : pages, fonctions (avec leur
 * provenance et leur vérification), automatisations, skills, outils en ligne de commande, données d’exemple, agent
 * imposé, version.
 *
 * Chemin de chargement : le panneau s’affiche avec ce que la coquille connaît déjà (`snapshot.modules`) ; la fiche des
 * modules (skill, version), les comptes et les outils en ligne de commande se lisent en fond et complètent les
 * sections à leur arrivée. Rien n’attend le réseau.
 */
import { ShieldCheck } from "lucide-react";
import { useState } from "react";
import { type Action, Drawer, type SettingsSection } from "socle-ui";
import { useT } from "../../../i18n";
import type { ModuleSummary } from "../../../lib/types";
import { useShell } from "../../../shell/store";
import { VerifyDialog } from "../../functions/ModuleFunctions";
import { type ModuleOverview, useModules } from "../store";
import { launchCheck, useCreatorStatus } from "./creatorStatus";
import { useDetailSections } from "./drawerSections";
import { useModuleCliSection } from "./ModuleCliSection";
import { useCreationCategories } from "./ModuleCreation";
import { useModuleMenu } from "./moduleMenu";

const icon = { size: 16, "aria-hidden": true } as const;

/** Rubriques repliées à l’ouverture : on y revient rarement. */
const COLLAPSED = new Set(["agent", "version"]);

function Detail({ module, overview }: { module: ModuleSummary; overview: ModuleOverview | undefined }) {
  const t = useT();
  const c = t.modules.creator;
  const d = c.dashboard;
  const categories = useCreationCategories(module);
  const cli = useModuleCliSection(module.id);
  const toDetail = useDetailSections();
  const menu = useModuleMenu();
  const checking = useCreatorStatus((state) => state.checks[module.id]?.running === true);
  const functions = useShell((state) => state.snapshot?.functions) ?? [];
  const own = functions.filter((fn) => fn.module === module.id);
  const hasTests = own.some((fn) => (fn.tests ?? []).length > 0);
  const [verifying, setVerifying] = useState(false);

  const entries: Array<{ section: SettingsSection; title: string; category: string; collapsed: boolean }> =
    categories.flatMap((category) => [
      ...category.sections.map((section) => ({
        section,
        title: category.label,
        category: category.id,
        collapsed: COLLAPSED.has(category.id),
      })),
      ...(category.id === "skills" && cli
        ? [{ section: cli, title: cli.title ?? "", category: category.id, collapsed: false }]
        : []),
    ]);
  // Un identifiant stable par section (rubrique et section) : une section qui arrive après une lecture ne décale pas
  // les autres, qui gardent leur repli.
  const seen = new Map<string, number>();
  const sections = toDetail(entries).map((section, index) => {
    const base = `${entries[index]?.category ?? ""}:${section.id}`;
    const count = seen.get(base) ?? 0;
    seen.set(base, count + 1);
    return {
      ...section,
      id: count ? `${base}#${count}` : base,
      ...(entries[index]?.collapsed ? { defaultCollapsed: true } : {}),
    };
  });

  const where = overview
    ? overview.origin?.kind === "marketplace"
      ? (overview.origin.name ?? "")
      : (overview.publications ?? []).map((p) => c.publication(p.marketplaceName, p.version)).join(", ") ||
        c.notPublished
    : "";
  const main = overview ? menu.primary(overview) : null;
  const actions: Action[] = [
    ...(main ? [main] : []),
    ...(overview
      ? [
          {
            id: "check",
            label: d.actions.check,
            isDisabled: checking,
            onPress: () => launchCheck(overview),
          },
        ]
      : []),
    ...(hasTests
      ? [
          {
            id: "verify",
            label: d.actions.verify,
            icon: <ShieldCheck {...icon} />,
            onPress: () => setVerifying(true),
          },
        ]
      : []),
    ...(overview ? [...menu.icons(overview), ...menu.menu(overview)] : []),
  ];
  return (
    <>
      <Drawer
        header={{
          title: module.name,
          subtitle: d.meta(overview?.version ?? module.version, where),
          actions,
        }}
        sections={sections}
      />
      {menu.dialogs}
      {verifying ? <VerifyDialog module={module} functions={own} onClose={() => setVerifying(false)} /> : null}
    </>
  );
}

/** Le panneau du module `moduleId` ; introuvable s’il a disparu de l’espace. */
export default function ModuleDetail({ moduleId }: { moduleId: string }) {
  const module = useShell((state) => state.snapshot?.modules.find((candidate) => candidate.id === moduleId));
  const overview = useModules((state) => state.overview?.find((candidate) => candidate.module === moduleId));
  if (!module) return <Drawer isNotFound />;
  return <Detail module={module} overview={overview} />;
}

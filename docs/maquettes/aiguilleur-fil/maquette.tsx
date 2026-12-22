// Maquette : ce que l’aiguilleur a fait, dans le fil d’Alfred. Composants socle-ui seulement, nombres d’exemple.
import "socle-ui/base.css";
import "socle-ui/styles.css";
import { Download, GraduationCap, Route, Undo2 } from "lucide-react";
import type { ReactNode } from "react";
import { createRoot } from "react-dom/client";
import {
  AgentReport, Button, ChatMessage, DescriptionList, FloatingAgents, FloatingAnswer, FloatingDock, FloatingPill,
  FloatingWindow, MessageActions, Popover, SocleProvider, Stack, Text,
} from "socle-ui";

const q = new URLSearchParams(location.search);
const vue = q.get("vue") ?? "fil";
const I = { route: <Route size={14} aria-hidden />, learn: <GraduationCap size={14} aria-hidden />, fix: <Undo2 size={14} aria-hidden />, model: <Download size={14} aria-hidden /> };

function Mark({ icon, text, title, rows, note, open = false }: {
  icon: ReactNode; text: string; title: string; rows: [string, string][]; note: string; open?: boolean;
}) {
  return (
    <Stack direction="row" justify="end">
      <Popover
        title={title} width="md" placement="bottom end" {...(open ? { isOpen: true, onOpenChange: () => {} } : {})}
        trigger={<Button variant="subtle" size="sm" icon={icon}>{text}</Button>}
      >
        <Stack gap={12}>
          <DescriptionList items={rows.map(([label, value]) => ({ label, value }))} />
          <Text size="meta" tone="muted">{note}</Text>
        </Stack>
      </Popover>
    </Stack>
  );
}
const You = ({ children }: { children: string }) => (
  <ChatMessage role="user" actions={<MessageActions content={children} />} meta="09:41">{children}</ChatMessage>
);
const Alfred = ({ children }: { children: string }) => (
  <ChatMessage role="assistant" author="Alfred" actions={<MessageActions content={children} />} meta="09:41">{children}</ChatMessage>
);
const Case = ({ n, title, children }: { n: string; title: string; children: ReactNode }) => (
  <Stack gap={4}><Text as="h3" tone="muted" size="meta">{`${n}. ${title}`}</Text>{children}</Stack>
);
const NOTE = "Une demande confiée seul et jamais corrigée n’entre pas dans ce compte : personne ne l’a vérifiée.";

const Solo = ({ open = false }) => (
  <>
    <You>Lis-moi mes derniers mails</You>
    <Mark open={open} icon={I.route} text="Aiguillé vers Mails · même choix qu’Alfred 14 fois sur 17" title="Aiguillé vers Mails"
      rows={[["Cette demande", "Confiée seul à Mails, sans attendre Alfred"], ["Vérification", "Aucune correction à ce jour"],
        ["Même choix qu’Alfred", "14 fois sur 17"], ["Confiées seul", "6 demandes, dont 1 corrigée"]]} note={NOTE} />
    <AgentReport agent="Mails" status="success" durationMs={6000} time="09:41" summary="Deux mails attendent une réponse." defaultExpanded />
  </>
);
const Learned = () => (
  <>
    <You>Quand est mon prochain rendez-vous ?</You>
    <Mark icon={I.learn} text="Alfred a choisi Agenda, exemple appris · même choix 15 fois sur 18" title="Alfred a choisi Agenda"
      rows={[["L’aiguilleur", "Hésitait, penchait pour Agenda"], ["Exemple", "Appris"], ["Même choix qu’Alfred", "15 fois sur 18"]]} note={NOTE} />
    <Alfred>Votre prochain rendez-vous est à 15 h avec Claire.</Alfred>
  </>
);
const Fixed = () => (
  <>
    <You>Préviens Paul que je serai en retard à la réunion</You>
    <Mark icon={I.fix} text="Corrigé par Alfred : Agenda, pas Mails · même choix 15 fois sur 19" title="Corrigé par Alfred"
      rows={[["L’aiguilleur", "Avait confié la demande à Mails"], ["Alfred", "L’a reprise et confiée à Agenda"], ["Exemple", "Appris, avec un poids triple"], ["Même choix qu’Alfred", "15 fois sur 19"]]} note={NOTE} />
    <Alfred>Paul est prévenu dans l’invitation de 15 h.</Alfred>
  </>
);
const Shadow = () => (
  <>
    <You>Range mes mails de la semaine</You>
    <Mark icon={I.learn} text="Exemple appris · l’aiguilleur s’entraîne, 12 exemples sur 25" title="L’aiguilleur s’entraîne"
      rows={[["Alfred", "A choisi Mails"], ["Exemples", "12 sur 25 avant de pouvoir confier seul"], ["Même choix qu’Alfred", "5 fois sur 8"]]} note={NOTE} />
    <Alfred>Vos mails de la semaine sont rangés.</Alfred>
  </>
);
const Missing = () => (
  <>
    <You>Quel temps fera-t-il demain ?</You>
    <Mark icon={I.model} text="Exemple gardé · modèle en téléchargement, 300 Mo sur 858 Mo" title="Modèle en téléchargement"
      rows={[["Exemple", "Gardé, appris dès que le modèle est prêt"]]} note="Sans modèle, l’aiguilleur ne propose rien : cette demande n’entre pas dans le compte." />
    <Alfred>Demain, il fera 9 degrés avec quelques averses.</Alfred>
  </>
);
const Fifty = () => (
  <>
    <You>Trouve le mail du garagiste</You>
    <Mark icon={I.route} text="Aiguillé vers Mails · même choix qu’Alfred 88 % (44 sur les 50 derniers)" title="Aiguillé vers Mails" rows={[]} note={NOTE} />
  </>
);

const views: Record<string, ReactNode> = {
  fil: <Stack width="reading" gap={24} padding={24}>
    <Case n="1" title="Aiguillé seul"><Solo /></Case>
    <Case n="2" title="Pas aiguillé : Alfred a choisi"><Learned /></Case>
    <Case n="3" title="L’aiguilleur s’est trompé : Alfred corrige"><Fixed /></Case></Stack>,
  debut: <Stack width="reading" gap={24} padding={24}>
    <Case n="4" title="Pas encore assez d’exemples"><Shadow /></Case>
    <Case n="5" title="Modèle absent ou en téléchargement"><Missing /></Case>
    <Case n="6" title="Plus tard, à partir de 50 demandes vérifiées : le pourcentage paraît"><Fifty /></Case></Stack>,
  detail: <Stack width="reading" padding={24}><Solo open /></Stack>,
  pastille: <Stack padding={24}><FloatingWindow>
    <FloatingAnswer name="Vos mots" message="Lis-moi mes derniers mails" isLive target={{ name: "Mails" }} />
    <FloatingDock><FloatingAgents agents={[{ id: "mails", name: "Mails", isWorking: true }, { id: "agenda", name: "Agenda" }]} />
      <FloatingPill name="Alfred" state={{ kind: "idle", message: "" }} /></FloatingDock></FloatingWindow></Stack>,
};
createRoot(document.getElementById("root")!).render(
  <SocleProvider color="tinted" density="desktop" locale="fr" {...(q.get("theme") ? { theme: q.get("theme") as "dark" } : {})}>{views[vue]}</SocleProvider>,
);

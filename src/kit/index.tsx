/**
 * Kit des pages de modules (`@alfred/kit`) : des noms courts gardés pour les pages déjà écrites, posés sur les
 * composants de socle-ui (`Stack`, `Text`, `Alert`, D-576). Aucune classe ni CSS d’Alfred.
 */
import type { ReactNode } from "react";
import { Alert, Stack as SocleStack, Text as SocleText, type StackSpace } from "socle-ui";

export type Gap = "none" | "xs" | "sm" | "md" | "lg";

const gapSize: Record<Gap, StackSpace> = { none: 0, xs: 4, sm: 8, md: 12, lg: 24 };

/** Empile des blocs à la verticale, avec un écart de l’échelle Socle (4, 8, 12 ou 24 px). */
export function Stack({ gap = "md", children }: { gap?: Gap; children: ReactNode }) {
  return <SocleStack gap={gapSize[gap]}>{children}</SocleStack>;
}

/** Aligne des éléments sur une ligne, centrés, avec un écart de l’échelle Socle ; `wrap` passe à la ligne. */
export function Row({
  gap = "sm",
  wrap = false,
  justify = "start",
  children,
}: {
  gap?: Gap;
  wrap?: boolean;
  justify?: "start" | "between" | "end";
  children: ReactNode;
}) {
  return (
    <SocleStack direction="row" gap={gapSize[gap]} justify={justify} wrap={wrap}>
      {children}
    </SocleStack>
  );
}

export type TextTone = "default" | "muted" | "danger" | "warning" | "success";

/** Texte courant hors gabarit : une phrase d’aide, une valeur, une méta (`size="meta"`). */
export function Text({
  as: Element = "p",
  tone = "default",
  size = "default",
  weight = "normal",
  children,
}: {
  as?: "p" | "span";
  tone?: TextTone;
  size?: "default" | "meta";
  weight?: "normal" | "medium" | "strong";
  children: ReactNode;
}) {
  return (
    <SocleText as={Element} tone={tone} size={size} weight={weight}>
      {children}
    </SocleText>
  );
}

export type NoticeTone = "info" | "success" | "warning" | "danger";

/**
 * Encart dans une zone : un message qui concerne cette zone seulement (une erreur de chargement, une précision). Ce
 * n’est jamais un bandeau pleine largeur sous la barre du haut (D-159). Un état durable de la page (données
 * d’exemple) est aussi un encart, en haut de la page (D-253) ; le résultat d’une action est un toast.
 *
 * @deprecated Utiliser `Alert` de socle-ui (depuis 1.0.0, D-355) : une action `{ label, onPress }` au plus. Gardé
 * pour la conversation et les pages servies par `@alfred/kit`, qui l’utilisent encore.
 */
export function Notice({
  tone = "info",
  title,
  children,
  action,
}: {
  tone?: NoticeTone;
  title?: string;
  children?: ReactNode;
  /** Un `Button` de Socle : « Réessayer », « Configurer ». */
  action?: ReactNode;
}) {
  return (
    <Alert tone={tone} {...(title ? { title } : {})}>
      {children ?? title}
      {action ? (
        <SocleStack direction="row" justify="end" padding={{ top: 8 }}>
          {action}
        </SocleStack>
      ) : null}
    </Alert>
  );
}

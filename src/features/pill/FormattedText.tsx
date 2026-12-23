/** Texte mis en forme (liste, titre, tableau) ; brut le temps de charger la mise en forme. */
import { lazy, Suspense } from "react";
import { Text } from "socle-ui";
import type { MarkdownMark } from "socle-ui/markdown";

const LongText = lazy(() => import("./LongText"));

export function FormattedText({ text, marks }: { text: string; marks?: readonly MarkdownMark[] }) {
  return (
    <Suspense fallback={<Text>{text}</Text>}>
      <LongText text={text} {...(marks ? { marks } : {})} />
    </Suspense>
  );
}

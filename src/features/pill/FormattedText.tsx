/** Texte mis en forme (liste, titre, tableau) ; brut le temps de charger la mise en forme. */
import { lazy, Suspense } from "react";
import { Text } from "socle-ui";

const LongText = lazy(() => import("./LongText"));

export function FormattedText({ text }: { text: string }) {
  return (
    <Suspense fallback={<Text>{text}</Text>}>
      <LongText text={text} />
    </Suspense>
  );
}

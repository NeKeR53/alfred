/** Texte mis en forme (liste, titre, tableau) ; brut le temps de charger la mise en forme, ou si elle échoue. */
import { Component, lazy, type ReactNode, Suspense } from "react";
import { Text } from "socle-ui";
import { plain } from "../../lib/inlineText";
import type { LongTextProps } from "./LongText";

const LongText = lazy(() => import("./LongText"));

/** La mise en forme a échoué : le texte se lit quand même (AP-133). */
class PlainOnFailure extends Component<{ text: string; children: ReactNode }, { failed: boolean }> {
  override state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  override render() {
    return this.state.failed ? <Text>{plain(this.props.text)}</Text> : this.props.children;
  }
}

export function FormattedText(props: LongTextProps) {
  return (
    <PlainOnFailure text={props.text}>
      <Suspense fallback={<Text>{plain(props.text)}</Text>}>
        <LongText {...props} />
      </Suspense>
    </PlainOnFailure>
  );
}

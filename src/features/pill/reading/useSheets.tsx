/** Les contenus d’un agent, en feuilles de la grande vue (`PreviewOverlay`, AP-124). */
import { lazy, Suspense } from "react";
import { DescriptionList, Link, type PreviewSheet, Stack, Text } from "socle-ui";
import { useT } from "../../../i18n";
import { plain } from "../../../lib/inlineText";
import type { PillShow } from "../core";
import { FormattedText } from "../FormattedText";
import { openLink } from "../openLink";
import { excerptOf, headOf, isPicture, knownDomains, type Reading, readingOf } from "./arrange";
import { firstWords, type Quoted, shortUrl } from "./text";
import { shortWhen } from "./when";

export interface Content {
  id: string;
  show: PillShow;
}

const OriginalMail = lazy(() => import("./OriginalMail"));

/** Un message cité : son en-tête d’origine, son texte, sa signature. */
function QuotedMail({ quoted }: { quoted: Quoted }) {
  return (
    <Stack gap={12}>
      <Stack>
        {quoted.header.split("\n").map((line) => (
          <Text key={line} size="meta" tone="muted" breakAnywhere>
            {line}
          </Text>
        ))}
      </Stack>
      {quoted.body && <FormattedText text={quoted.body} />}
      {quoted.rest && <FormattedText text={quoted.rest} />}
    </Stack>
  );
}

function Body({ reading, show }: { reading: Reading; show: PillShow }) {
  if (reading.agenda.length > 0)
    return (
      <DescriptionList
        items={reading.agenda.map(({ time, what, where }) => ({
          label: time,
          value: where ? `${what} · ${where}` : what,
        }))}
      />
    );
  if (!reading.body) return null;
  return (
    <FormattedText
      text={reading.body}
      {...(show.marks ? { marks: show.marks } : {})}
      {...(reading.message ? {} : { imagesFrom: show.base ?? "" })}
    />
  );
}

type Labels = ReturnType<typeof useT>["pill"]["preview"];

/** Ce que l’on regarde se lit en entier. */
function fullSheet({ id, show }: Content, known: ReadonlySet<string>, p: Labels): PreviewSheet {
  const reading = readingOf(show, known);
  const { original } = reading;
  const extras = [
    ...(reading.details.length > 0
      ? [{ id: "details", label: p.details, children: <DescriptionList items={reading.details} /> }]
      : []),
    ...(reading.rest ? [{ id: "rest", label: p.rest, children: <FormattedText text={reading.rest} /> }] : []),
    ...(original
      ? [
          {
            id: "original",
            label: p.original,
            children: (
              <Suspense fallback={null}>
                <OriginalMail html={original} label={reading.title} />
              </Suspense>
            ),
          },
        ]
      : []),
  ];
  return {
    ...lightSheet({ id, show }, known),
    ...(isPicture(show) ? {} : { children: <Body reading={reading} show={show} /> }),
    ...(show.sources?.length ? { sources: { label: p.sources, items: show.sources } } : {}),
    extras,
    earlier: reading.earlier.map((quoted, index) => ({
      id: String(index),
      author: quoted.author,
      ...(quoted.date ? { date: shortWhen(quoted.date) } : {}),
      excerpt: firstWords(quoted.body),
      children: <QuotedMail quoted={quoted} />,
    })),
  };
}

/** Une adresse dans un champ : un lien court. */
function fieldValue(value: string) {
  return /^https?:\/\/\S+$/i.test(value) ? <Link onPress={() => openLink(value)}>{shortUrl(value)}</Link> : value;
}

/** Une ligne de liste : qui, quoi, quand, les premiers mots. */
function lightSheet({ id, show }: Content, known: ReadonlySet<string>): PreviewSheet {
  const { title, caption, message, fields, files } = headOf(show, known);
  // La feuille ne met en forme que son corps : ailleurs, les signes partent (AP-183).
  return {
    id,
    title: plain(title),
    ...(caption ? { caption: plain(caption) } : {}),
    ...(message ? { message: { ...message, ...(message.date ? { date: shortWhen(message.date) } : {}) } } : {}),
    fields: fields.map(({ label, value }) => ({ label: plain(label), value: fieldValue(plain(value)) })),
    files,
    excerpt: plain(excerptOf(show)),
  };
}

/** `isRead` : les contenus à l’écran. Les autres ne donnent que leur ligne. */
export function useSheets(contents: readonly Content[], isRead: (id: string) => boolean): PreviewSheet[] {
  const p = useT().pill.preview;
  const known = knownDomains(contents.map(({ show }) => show));
  return contents.map((content) => (isRead(content.id) ? fullSheet(content, known, p) : lightSheet(content, known)));
}

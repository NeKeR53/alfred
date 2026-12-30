// Génère src-tauri/src/studio/formes.json : la forme de ce qu’une page écrit, lue dans les types de socle-ui, de `@alfred/kit` et de
// `@alfred/sdk`. `check` y compare les objets écrits en clair (options d’un composant, colonnes, champs d’un formulaire,
// options d’un appel) : une option inventée y est dite avec sa ligne et la bonne, comme le ferait TypeScript.
//
//   node scripts/gen-formes.mjs          réécrit les formes
//   node scripts/gen-formes.mjs --check  échoue si elles ne sont pas à jour
//
// Une forme : `x` tout est admis ; `p` textes (s), nombres (n), booléens (b) ; `v` valeurs d’une liste fermée ; `a` liste,
// et la forme de ses éléments ; `o` objets possibles : `f` champs, `r` champs obligatoires, `d` admet d’autres champs.
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { ENTRIES, KIT, openTypes, ROOT, SOCLE } from "./lib/types-pages.mjs";

const OUT = `${ROOT}src-tauri/src/studio/formes.json`;
const SDK = "@alfred/sdk";

export function build() {
  const { program, checker, ours } = openTypes();
  const formes = [];
  const known = new Map();
  /** Une même forme n’est écrite qu’une fois. */
  const texts = new Map();

  const isOpen = (type) =>
    Boolean(
      type.flags &
        (ts.TypeFlags.Any |
          ts.TypeFlags.Unknown |
          ts.TypeFlags.TypeParameter |
          ts.TypeFlags.NonPrimitive |
          ts.TypeFlags.ESSymbolLike |
          ts.TypeFlags.BigIntLike |
          ts.TypeFlags.IndexedAccess |
          ts.TypeFlags.Conditional |
          ts.TypeFlags.TemplateLiteral),
    );

  function objectOf(type) {
    const fields = {};
    const required = [];
    let open = checker.getIndexInfosOfType(type).length > 0;
    for (const symbol of checker.getPropertiesOfType(type)) {
      const declaration = symbol.valueDeclaration ?? symbol.declarations?.[0];
      if (declaration && !ours(declaration)) {
        open ||= !/^(children|key|ref|aria-)/.test(symbol.name);
        continue;
      }
      const at = declaration ?? type.symbol?.declarations?.[0];
      const value = checker.getTypeOfSymbolAtLocation(symbol, at);
      // `never` ou `undefined` : le champ est interdit dans cette variante.
      if (value.flags & (ts.TypeFlags.Never | ts.TypeFlags.Undefined)) continue;
      const optional = Boolean(symbol.flags & ts.SymbolFlags.Optional);
      fields[symbol.name] = formOf(value);
      if (!optional && !(value.isUnion() && value.types.some((part) => part.flags & ts.TypeFlags.Undefined)))
        required.push(symbol.name);
    }
    return { f: fields, ...(required.length ? { r: required } : {}), ...(open ? { d: 1 } : {}) };
  }

  function describe(type) {
    const found = { p: new Set(), v: new Set(), a: [], o: [] };
    for (const part of type.isUnion() ? type.types : [type]) {
      if (part.flags & (ts.TypeFlags.Undefined | ts.TypeFlags.Null | ts.TypeFlags.Void | ts.TypeFlags.Never)) continue;
      if (part.isStringLiteral() || part.isNumberLiteral()) found.v.add(part.value);
      else if (part.flags & ts.TypeFlags.StringLike) found.p.add("s");
      else if (part.flags & ts.TypeFlags.NumberLike) found.p.add("n");
      else if (part.flags & ts.TypeFlags.BooleanLike) {
        // `false` seul n’admet pas `true` : l’un et l’autre se lisent comme des valeurs.
        found.v.add(part.intrinsicName === "true");
      } else if (isOpen(part)) return { x: 1 };
      else if (checker.isArrayType(part) || checker.isTupleType(part)) {
        const items = checker.getTypeArguments(part);
        if (checker.isTupleType(part) || items.length !== 1) return { x: 1 };
        found.a.push(formOf(items[0]));
      } else if (part.getCallSignatures().length || part.getConstructSignatures().length) return { x: 1 };
      else {
        const declarations = part.symbol?.declarations ?? [];
        const plain = part.isIntersection() || (declarations.length && declarations.every(ours));
        // Une date, un nœud React, un itérable : ce qui n’est pas à nous ne se juge pas.
        if (!plain) return { x: 1 };
        found.o.push(objectOf(part));
      }
    }
    if (found.v.has(true) && found.v.has(false)) {
      found.v.delete(true);
      found.v.delete(false);
      found.p.add("b");
    }
    if (found.a.length > 1) return { x: 1 };
    const values = [...found.v].sort((a, b) => String(a).localeCompare(String(b), "fr", { numeric: true }));
    return {
      ...(found.p.size ? { p: [...found.p].sort().join("") } : {}),
      ...(values.length ? { v: values } : {}),
      ...(found.a.length ? { a: found.a[0] } : {}),
      ...(found.o.length ? { o: found.o } : {}),
    };
  }

  function formOf(type) {
    if (known.has(type)) return known.get(type);
    const index = formes.length;
    known.set(type, index);
    formes.push(undefined);
    formes[index] = describe(type);
    return index;
  }

  const exportsOf = (file) => checker.getExportsOfModule(checker.getSymbolAtLocation(program.getSourceFile(file)));
  const targetOf = (symbol) => (symbol.flags & ts.SymbolFlags.Alias ? checker.getAliasedSymbol(symbol) : symbol);
  const typeOf = (symbol) => {
    const target = targetOf(symbol);
    const at = target.valueDeclaration ?? target.declarations?.[0];
    return at && target.flags & ts.SymbolFlags.Value ? checker.getTypeOfSymbolAtLocation(target, at) : undefined;
  };
  /** Formes des arguments d’une fonction ; plusieurs signatures ne se jugent pas. */
  const argumentsOf = (type) => {
    const [signature, other] = type.getCallSignatures();
    if (!signature || other) return undefined;
    const parameters = signature.getParameters();
    return {
      a: parameters.map((parameter) => {
        const rest = parameter.valueDeclaration?.dotDotDotToken;
        return rest ? any() : formOf(checker.getTypeOfSymbolAtLocation(parameter, parameter.valueDeclaration));
      }),
      r: parameters.filter(
        (parameter) =>
          !parameter.valueDeclaration?.questionToken &&
          !parameter.valueDeclaration?.initializer &&
          !parameter.valueDeclaration?.dotDotDotToken,
      ).length,
    };
  };
  const any = () => {
    if (!texts.has("any")) {
      texts.set("any", formes.length);
      formes.push({ x: 1 });
    }
    return texts.get("any");
  };

  const composants = {};
  const appels = {};
  const sources = [
    ...Object.entries(ENTRIES).map(([entry, file]) => [entry, SOCLE + file]),
    [KIT, `${ROOT}src/kit/index.tsx`],
    [SDK, `${ROOT}src/sdk/index.ts`],
  ];
  /** Objets du SDK et ce qu’ils savent faire (`db.query`, `shell.notify`). */
  const objets = {};
  for (const [entry, file] of sources) {
    composants[entry] = {};
    appels[entry] = {};
    for (const symbol of exportsOf(file)) {
      const type = typeOf(symbol);
      if (!type) continue;
      const parts = checker.getPropertiesOfType(type).filter((part) => /^[A-Z]/.test(part.name));
      const signature = type.getCallSignatures()[0];
      if (/^[A-Z]/.test(symbol.name) && signature) {
        for (const [name, own] of [
          [symbol.name, type],
          ...parts.map((part) => [`${symbol.name}.${part.name}`, typeOf(part)]),
        ]) {
          const props = own?.getCallSignatures()[0]?.getParameters()[0];
          if (props) composants[entry][name] = formOf(checker.getTypeOfSymbolAtLocation(props, props.valueDeclaration));
        }
        continue;
      }
      // Un hook qui rend une fonction (`useOpenForm`) : ses arguments à elle comptent aussi.
      if (signature) {
        const own = argumentsOf(type);
        const returned = argumentsOf(signature.getReturnType());
        if (own || returned) appels[entry][symbol.name] = { ...own, ...(returned ? { rend: returned } : {}) };
        continue;
      }
      if (entry !== SDK || /^[A-Z]/.test(symbol.name)) continue;
      const members = checker.getPropertiesOfType(type);
      if (!members.length || !members.some((member) => typeOf(member)?.getCallSignatures().length)) continue;
      objets[symbol.name] = members.map((member) => member.name);
      for (const member of members) {
        const own = typeOf(member) && argumentsOf(typeOf(member));
        if (own) appels[entry][`${symbol.name}.${member.name}`] = own;
      }
    }
  }
  return `${JSON.stringify({ composants, appels, objets, formes: undefined }, null, 1).replace(/\n\}$/, "")},\n "formes": [\n${formes.map((forme) => JSON.stringify(forme)).join(",\n")}\n ]\n}\n`;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const text = build();
  if (process.argv.includes("--check")) {
    if (readFileSync(OUT, "utf8") !== text) {
      console.error("src-tauri/src/studio/formes.json ne suit pas les types installés : node scripts/gen-formes.mjs");
      process.exit(1);
    }
  } else writeFileSync(OUT, text);
}

import Index from "./Index";
import { catalogue, anchor } from "../reference";

export const metadata = { title: "Function index" };

export default function Functions() {
  const entries = catalogue
    .flatMap(([page, where, groups]) =>
      groups.flatMap((g) =>
        g.items.map((item) => ({
          n: item.n,
          d: item.d,
          where: item.only ? `${where} · ${item.only}` : where,
          href: `${page}#${anchor(g.id, item)}`,
        })),
      ),
    )
    .sort((a, b) => a.n.localeCompare(b.n, "en", { sensitivity: "base" }));
  return (
    <>
      <div className="eyebrow">Scripting reference</div>
      <h1>Function index</h1>
      <p className="lead">
        Every function, value and event in the scripting reference, from A to Z.
        Select one to jump to its full entry.
      </p>
      <Index entries={entries} />
    </>
  );
}

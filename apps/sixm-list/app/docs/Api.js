import Code from "./Code";
import { anchor } from "./scripting/reference";

function Signature({ item, kind }) {
  if (kind === "value") return <code className="sig">{item.n}</code>;
  if (kind === "event")
    return (
      <code className="sig">
        {item.n}
        <span className="params">{item.a ? ` (${item.a})` : " ()"}</span>
      </code>
    );
  return (
    <code className="sig">
      {item.n}
      <span className="params">({item.a || ""})</span>
    </code>
  );
}

// One group of entries, each with its own anchor, result and example.
export function ApiGroup({ group, kind = "fn", heading = "h2" }) {
  const H = heading;
  return (
    <section className="apiGroup" aria-labelledby={group.id}>
      <H id={group.id}>{group.title}</H>
      {group.intro && <p>{group.intro}</p>}
      <div className="api">
        {group.items.map((item) => (
          <div
            className="entry"
            id={anchor(group.id, item)}
            key={anchor(group.id, item)}
          >
            <div className="entryHead">
              <a
                href={"#" + anchor(group.id, item)}
                aria-label={"Link to " + item.n}
              >
                <Signature item={item} kind={kind} />
              </a>
              {item.r && (
                <span className="returns">
                  {kind === "event" ? item.r : "→ " + item.r}
                </span>
              )}
              {item.only && <span className="tag">{item.only} only</span>}
            </div>
            <p>{item.d}</p>
            {item.e && <Code>{item.e}</Code>}
          </div>
        ))}
      </div>
    </section>
  );
}

// A dense table for long lists without examples.
export function ApiTable({ group }) {
  return (
    <section className="apiGroup" aria-labelledby={group.id}>
      <h2 id={group.id}>{group.title}</h2>
      {group.intro && <p>{group.intro}</p>}
      <div className="tableWrap">
        <table className="apiTable">
          <thead>
            <tr>
              <th scope="col">Call</th>
              <th scope="col">Result</th>
              <th scope="col">Notes</th>
            </tr>
          </thead>
          <tbody>
            {group.items.map((item) => (
              <tr id={anchor(group.id, item)} key={anchor(group.id, item)}>
                <td>
                  <code className="sig">
                    {item.n}
                    <span className="params">({item.a || ""})</span>
                  </code>
                </td>
                <td>{item.r}</td>
                <td>{item.d}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}

export function Jump({ groups }) {
  return (
    <nav className="jump" aria-label="On this page">
      {groups.map((g) => (
        <a key={g.id} href={"#" + g.id}>
          {g.title}
        </a>
      ))}
    </nav>
  );
}

export function Table({ head, rows }) {
  return (
    <div className="tableWrap">
      <table>
        <thead>
          <tr>
            {head.map((h) => (
              <th scope="col" key={h}>
                {h}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row, i) => (
            <tr key={i}>
              {row.map((cell, j) => (
                <td key={j}>{cell}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

export function Note({ children, tone }) {
  return (
    <aside className={"note" + (tone ? " " + tone : "")}>{children}</aside>
  );
}

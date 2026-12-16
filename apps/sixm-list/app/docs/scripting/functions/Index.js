"use client";
import { useMemo, useState } from "react";
import Link from "next/link";
import { Search } from "lucide-react";

export default function Index({ entries }) {
  const [query, setQuery] = useState("");
  const shown = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return entries;
    return entries.filter(
      (e) => e.n.toLowerCase().includes(q) || e.d.toLowerCase().includes(q),
    );
  }, [entries, query]);
  return (
    <>
      <label className="indexSearch">
        <Search aria-hidden="true" />
        <span className="sr">Filter functions and events</span>
        <input
          type="search"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Filter by name or description"
          autoComplete="off"
          spellCheck="false"
        />
        <small aria-live="polite">{shown.length} shown</small>
      </label>
      {shown.length ? (
        <ul className="index">
          {shown.map((e) => (
            <li key={e.href}>
              <Link href={e.href}>
                <code>{e.n}</code>
                <span className="where">{e.where}</span>
              </Link>
              <p>{e.d}</p>
            </li>
          ))}
        </ul>
      ) : (
        <p className="noMatch">
          Nothing matches “{query}”. Try a shorter word.
        </p>
      )}
    </>
  );
}

"use client";
import { usePathname } from "next/navigation";
import Link from "next/link";
import { order } from "./nav";

export default function Pager() {
  const path = usePathname();
  const i = order.findIndex(([url]) => url === path);
  if (i < 0) return null;
  const prev = order[i - 1];
  const next = order[i + 1];
  return (
    <nav className="pager" aria-label="Previous and next page">
      {prev ? (
        <Link href={prev[0]} rel="prev">
          <small>Previous</small>
          {prev[1]}
        </Link>
      ) : (
        <span />
      )}
      {next && (
        <Link href={next[0]} rel="next" className="nextPage">
          <small>Next</small>
          {next[1]}
        </Link>
      )}
    </nav>
  );
}
